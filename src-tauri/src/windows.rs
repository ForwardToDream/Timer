use crate::config::save_atomic;
use crate::luminance::{self, SampleRegion};
use crate::notes::NoteWindowMode;
use crate::state::{enqueue, AppState};
use crate::theme;
use crate::timer::{Phase, TimerEngine, TimerSnapshot};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{
    window::Color, AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Theme, WebviewUrl,
    WebviewWindowBuilder, WindowEvent,
};

fn to_color((r, g, b, a): (u8, u8, u8, u8)) -> Color {
    Color(r, g, b, a)
}

#[derive(Clone, Copy)]
enum OverlayKind {
    Notification,
    Utility,
    FullscreenBreak,
}

/// True only when running natively on a Linux Wayland backend (e.g. pure Wayland
/// without XWayland, or explicit `GDK_BACKEND=wayland`). Under X11/XWayland
/// (`GDK_BACKEND=x11`), transparent fullscreen and XFixes input regions work directly.
fn is_native_wayland() -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(backend) = std::env::var("GDK_BACKEND") {
            if backend.eq_ignore_ascii_case("x11") {
                return false;
            }
            if backend.eq_ignore_ascii_case("wayland") {
                return true;
            }
        }
        std::env::var_os("WAYLAND_DISPLAY").is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Apply native Linux X11/GTK3 EWMH hints BEFORE the window is mapped so
/// floating popups stay off the Dock/taskbar and Alt-Tab, float strictly above
/// normal windows across all workspaces, and never steal keyboard focus unless requested.
fn apply_overlay_hints(win: &tauri::WebviewWindow, kind: OverlayKind, accept_focus: bool) {
    #[cfg(target_os = "linux")]
    {
        use gtk::gdk::WindowTypeHint;
        use gtk::prelude::GtkWindowExt;

        let window = win.clone();
        let _ = win.run_on_main_thread(move || {
            if let Ok(gtk_win) = window.gtk_window() {
                gtk_win.set_skip_taskbar_hint(true);
                gtk_win.set_skip_pager_hint(true);
                gtk_win.set_keep_above(true);
                gtk_win.stick();
                gtk_win.set_accept_focus(accept_focus);
                match kind {
                    OverlayKind::Notification => gtk_win.set_type_hint(WindowTypeHint::Notification),
                    OverlayKind::Utility => gtk_win.set_type_hint(WindowTypeHint::Utility),
                    OverlayKind::FullscreenBreak => {}
                }
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (win, kind, accept_focus);
    }
}

/// Restrict pointer input on Linux X11/XWayland to a single logical rectangle
/// (e.g. only the Note capsule below the orb), leaving the rest of the window
/// (including the 76px pocket-watch disc) 100% click-through via XFixes.
fn apply_partial_input_region(win: &tauri::WebviewWindow, rect: (i32, i32, i32, i32)) {
    #[cfg(target_os = "linux")]
    {
        use gtk::cairo::{RectangleInt, Region};
        use gtk::prelude::WidgetExt;

        let window = win.clone();
        let _ = win.run_on_main_thread(move || {
            if let Ok(gtk_win) = window.gtk_window() {
                let (x, y, w, h) = rect;
                let region = Region::create_rectangle(&RectangleInt::new(x, y, w, h));
                gtk_win.input_shape_combine_region(Some(&region));
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (win, rect);
    }
}

/// Show an overlay window after pre-map hints are applied, then re-assert
/// exact position, always-on-top, and cursor passthrough / partial input region once mapped.
fn show_and_pin_overlay(
    win: &tauri::WebviewWindow,
    pos: Option<(f64, f64)>,
    ignore_cursor: bool,
    partial_input_rect: Option<(i32, i32, i32, i32)>,
    focus: bool,
) {
    let _ = win.show();
    if let Some((x, y)) = pos {
        let _ = win.set_position(LogicalPosition::new(x, y));
    }
    let _ = win.set_always_on_top(true);
    if let Some(rect) = partial_input_rect {
        let _ = win.set_ignore_cursor_events(false);
        apply_partial_input_region(win, rect);
    } else {
        let _ = win.set_ignore_cursor_events(ignore_cursor);
    }
    if focus {
        let _ = win.set_focus();
    }
    if ignore_cursor || partial_input_rect.is_some() {
        // Re-apply once GTK/X11 finishes mapping the child WebView surface.
        let win_retry = win.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            if let Some(rect) = partial_input_rect {
                apply_partial_input_region(&win_retry, rect);
            } else {
                let _ = win_retry.set_ignore_cursor_events(true);
            }
        });
    }
}

/// Sync cached OS dark-mode state from Tauri's native window theme API (zero subprocesses)
/// and clear stale WebView caches once after an app version upgrade.
fn sync_system_theme(app: &AppHandle, win: &tauri::WebviewWindow) {
    let state = app.state::<AppState>();
    if state.take_needs_cache_clear() {
        let _ = win.clear_all_browsing_data();
    }
    if let Ok(t) = win.theme() {
        state.set_system_dark(matches!(t, Theme::Dark));
    }
}

fn primary_monitor(app: &AppHandle) -> Option<tauri::Monitor> {
    app.primary_monitor()
        .ok()
        .flatten()
        .or_else(|| app.available_monitors().ok().and_then(|mut m| m.drain(..).next()))
}

pub fn has_visible_windows(app: &AppHandle) -> bool {
    app.webview_windows().iter().any(|(label, win)| {
        label != "tray-menu" || win.is_visible().unwrap_or(true)
    })
}

pub fn emit_tick_if_windows_open(app: &AppHandle, snap: &TimerSnapshot) {
    if !app.webview_windows().is_empty() {
        let _ = app.emit("timer:tick", snap);
    }
}

pub fn open_settings_window(app: &AppHandle) -> Result<(), String> {
    close_tray_menu(app);
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.unminimize();
        win.show().map_err(|err| err.to_string())?;
        return win.set_focus().map_err(|err| err.to_string());
    }

    let state = app.state::<AppState>();
    let (adaptive_enabled, theme_mode) = state.with_timer(|e| (e.config.adaptive_luminance, e.config.theme));
    let sample = luminance::sample_ambient(adaptive_enabled);
    state.set_ambient_sample(sample);
    let is_dark = theme::resolve_break_is_dark(
        theme_mode,
        sample.map(|s| s.luminance),
        state.system_dark(),
    );

    let win_w = 420.0;
    let win_h = primary_monitor(app)
        .map(|m| {
            let logical_h = m.size().to_logical::<f64>(m.scale_factor()).height;
            768.0_f64.min((logical_h - 72.0).max(520.0))
        })
        .unwrap_or(768.0);

    let win = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("settings.html".into()))
        .title("RestPulse")
        .inner_size(win_w, win_h)
        .min_inner_size(win_w, win_h)
        .max_inner_size(win_w, win_h)
        .background_color(to_color(theme::settings_bg_rgba(is_dark)))
        .decorations(false)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .zoom_hotkeys_enabled(false)
        .center()
        .build().map_err(|err| err.to_string())?;
    {
        sync_system_theme(app, &win);
        let actual_dark = theme::resolve_break_is_dark(
            theme_mode,
            sample.map(|s| s.luminance),
            state.system_dark(),
        );
        if actual_dark != is_dark {
            let _ = win.set_background_color(Some(to_color(theme::settings_bg_rgba(actual_dark))));
        }
        let app_handle = app.clone();
        win.on_window_event(move |event| {
            if let WindowEvent::ThemeChanged(t) = event {
                let st = app_handle.state::<AppState>();
                st.set_system_dark(matches!(t, Theme::Dark));
                let snap = st.snapshot();
                emit_tick_if_windows_open(&app_handle, &snap);
            }
        });
        win.set_focus().map_err(|err| err.to_string())
    }
}

pub fn close_settings_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.destroy();
    }
}

pub fn show_break(app: &AppHandle, previous: TimerEngine) -> Result<(), String> {
    open_break_overlays(app, false).map_err(|err| {
        app.state::<AppState>().with_timer_mut(|engine| *engine = previous);
        err
    })
}

pub fn open_break_overlays(app: &AppHandle, is_preview: bool) -> Result<(), String> {
    let state = app.state::<AppState>();
    if let Some(win) = app.get_webview_window("break-0") {
        win.show().map_err(|err| err.to_string())?;
        win.set_focus().map_err(|err| err.to_string())?;
        if !is_preview {
            state.set_preview(false);
            close_note_window(app);
            close_ambient_orb(app);
            close_floating_pill(app);
        }
        close_tray_menu(app);
        return Ok(());
    }
    if is_preview && state.with_timer(|engine| engine.phase == Phase::Breaking) {
        return Err("Break in progress".into());
    }
    let previous_sample = state.ambient_sample();
    let adaptive_enabled = state.with_timer(|e| e.config.adaptive_luminance);

    let sampled = luminance::sample_ambient(adaptive_enabled);
    state.set_ambient_sample(sampled);
    state.set_preview(is_preview);

    let native_wayland = is_native_wayland();

    // Seamless one-step fullscreen Ripple Bloom on Windows, macOS, and Linux X11/XWayland
    // (covers top bar & dock from frame 0 with zero end-of-animation resize jump).
    // Pure native Wayland without XWayland falls back to two-stage maximized -> fullscreen
    // to avoid GNOME Mutter's native-Wayland transparent+fullscreen black curtain.
    let mut builder = WebviewWindowBuilder::new(app, "break-0", WebviewUrl::App("break.html".into()))
        .title("RestPulse")
        .visible(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .resizable(true)
        .minimizable(false)
        .maximizable(false)
        .zoom_hotkeys_enabled(false)
        .focused(true);

    if native_wayland {
        builder = builder.maximized(true);
    }

    if let Some(m) = primary_monitor(app) {
        let scale = m.scale_factor();
        let pos = m.position().to_logical::<f64>(scale);
        let size = m.size().to_logical::<f64>(scale);
        builder = builder
            .position(pos.x, pos.y)
            .inner_size(size.width, size.height);
    }

    let win = builder.build().map_err(|err| {
        state.set_preview(false);
        state.set_ambient_sample(previous_sample);
        err.to_string()
    })?;
    close_tray_menu(app);
    if !is_preview {
        close_note_window(app);
        close_ambient_orb(app);
        close_floating_pill(app);
    }
    {
        apply_overlay_hints(&win, OverlayKind::FullscreenBreak, true);
        sync_system_theme(app, &win);
        if !native_wayland {
            let _ = win.set_simple_fullscreen(true);
        }
        let app_handle = app.clone();
        win.on_window_event(move |event| {
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    let state = app_handle.state::<AppState>();
                    if state.is_preview() || state.is_quitting() {
                        return;
                    }
                    let blocked = state.with_timer(|e| e.phase == Phase::Breaking && !e.paused);
                    if blocked {
                        api.prevent_close();
                    }
                }
                WindowEvent::ThemeChanged(t) => {
                    app_handle
                        .state::<AppState>()
                        .set_system_dark(matches!(t, Theme::Dark));
                }
                _ => {}
            }
        });
        let win_fallback = win.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(450)).await;
            if !win_fallback.is_visible().unwrap_or(true) {
                let _ = win_fallback.show();
                let _ = win_fallback.set_always_on_top(true);
                let _ = win_fallback.set_focus();
            }
        });
    }
    Ok(())
}

pub fn enter_break_fullscreen(app: &AppHandle, window: &tauri::WebviewWindow) {
    sync_system_theme(app, window);
    let state = app.state::<AppState>();
    let theme_mode = state.with_timer(|e| e.config.theme);
    let sample = state.ambient_sample();
    let is_dark = theme::resolve_break_is_dark(
        theme_mode,
        sample.map(|s| s.luminance),
        state.system_dark(),
    );
    // Lock opaque backing color once the Ripple Bloom covers 100% of the screen.
    let _ = window.set_background_color(Some(to_color(theme::break_bg_rgba(is_dark))));
    if is_native_wayland() {
        let _ = window.set_simple_fullscreen(true);
    }
    let _ = window.set_always_on_top(true);
    let _ = window.set_focus();
}

pub fn close_break_overlays(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.set_preview(false);
    if app.get_webview_window("pill").is_none() {
        state.set_ambient_sample(None);
    }

    for (label, win) in app.webview_windows() {
        if label.starts_with("break-") {
            let _ = win.destroy();
        }
    }
}

pub fn open_ambient_orb(app: &AppHandle, with_note_trigger: bool) {
    let state = app.state::<AppState>();
    let adaptive_enabled = state.with_timer(|e| e.config.adaptive_luminance);
    let sample = luminance::sample_ambient_region(adaptive_enabled, SampleRegion::TopRight);
    state.set_ambient_sample(sample);

    let (w, h) = if with_note_trigger {
        (120.0, 146.0)
    } else {
        (104.0, 104.0)
    };
    let pos = primary_monitor(app).map(|m| {
        let scale = m.scale_factor();
        let p = m.position().to_logical::<f64>(scale);
        let s = m.size().to_logical::<f64>(scale);
        // Sit below window titlebars so the orb never covers a maximized window's close button.
        (p.x + (s.width - w - 20.0).max(0.0), p.y + 44.0)
    });

    if let Some(win) = app.get_webview_window("orb") {
        // Rebuild cleanly if switching between Notification (micro) and Utility (pre-break)
        // so the X11 window type hint is applied before map.
        let _ = win.destroy();
    }

    // Compact corner widget (never maximized so desktop clicks are never blocked).
    // Built hidden so Linux GTK3 EWMH hints (type hint, skip taskbar/pager, keep above)
    // take effect before the window maps.
    let mut builder = WebviewWindowBuilder::new(app, "orb", WebviewUrl::App("orb.html".into()))
        .title("RestPulse")
        .visible(false)
        .inner_size(w, h)
        .min_inner_size(w, h)
        .max_inner_size(w, h)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .minimizable(false)
        .maximizable(false)
        .zoom_hotkeys_enabled(false)
        .focused(false);

    if let Some((x, y)) = pos {
        builder = builder.position(x, y);
    }

    if let Ok(win) = builder.build() {
        // Notification type stays strictly off Ubuntu Dock & Alt-Tab, floats at top
        // priority, never steals focus, and accepts clicks on the Note capsule region
        // while the 76px pocket-watch disc above it stays 100% click-through via XFixes.
        apply_overlay_hints(&win, OverlayKind::Notification, false);
        sync_system_theme(app, &win);
        let note_hit_rect = if with_note_trigger {
            Some((4, 96, 112, 38))
        } else {
            None
        };
        show_and_pin_overlay(&win, pos, !with_note_trigger, note_hit_rect, false);
    }
}

pub fn close_ambient_orb(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("orb") {
        let _ = win.destroy();
    }
}

pub fn open_floating_pill(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let (adaptive_enabled, saved_pos) =
        state.with_timer(|e| (e.config.adaptive_luminance, e.config.pill_position));
    let previous_sample = state.ambient_sample();
    let sample = luminance::sample_ambient_region(adaptive_enabled, SampleRegion::BottomRight);
    state.set_ambient_sample(sample);

    if let Some(win) = app.get_webview_window("pill") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_always_on_top(true);
        return Ok(());
    }

    let pill_w = 196.0;
    let pill_h = 50.0;

    let mut builder = WebviewWindowBuilder::new(app, "pill", WebviewUrl::App("pill.html".into()))
        .title("RestPulse")
        .visible(false)
        .inner_size(pill_w, pill_h)
        .min_inner_size(pill_w, pill_h)
        .max_inner_size(pill_w, pill_h)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .maximizable(false)
        .minimizable(false)
        .zoom_hotkeys_enabled(false)
        .focused(false);

    let mut initial_pos: Option<(i32, i32)> = None;
    let mut target_pos: Option<(f64, f64)> = None;
    if let Some(m) = primary_monitor(app) {
        let scale = m.scale_factor();
        let pos = m.position().to_logical::<f64>(scale);
        let size = m.size().to_logical::<f64>(scale);
        let max_x = pos.x + (size.width - pill_w - 8.0).max(0.0);
        let max_y = pos.y + (size.height - pill_h - 8.0).max(0.0);
        // Default to bottom-right corner; restore user-dragged position clamped to monitor bounds.
        let (x, y) = match saved_pos {
            Some((sx, sy)) => (
                (sx as f64).clamp(pos.x, max_x),
                (sy as f64).clamp(pos.y, max_y),
            ),
            None => (
                pos.x + (size.width - pill_w - 24.0).max(0.0),
                pos.y + (size.height - pill_h - 68.0).max(0.0),
            ),
        };
        initial_pos = Some((x.round() as i32, y.round() as i32));
        target_pos = Some((x, y));
        builder = builder.position(x, y);
    }

    let win = builder.build().map_err(|err| {
        state.set_ambient_sample(previous_sample);
        err.to_string()
    })?;
    close_ambient_orb(app);
    {
        apply_overlay_hints(&win, OverlayKind::Utility, false);
        sync_system_theme(app, &win);
        show_and_pin_overlay(&win, target_pos, false, None, false);

        // Debounced drag-position persistence: never write at 60Hz while dragging;
        // persist once 600ms after the user finishes moving the pill.
        let app_handle = app.clone();
        let win_handle = win.clone();
        let opened_at = Instant::now();
        let move_gen = Arc::new(AtomicU64::new(0));

        win.on_window_event(move |event| {
            if let WindowEvent::Moved(phys_pos) = event {
                if opened_at.elapsed() < Duration::from_millis(400) {
                    return;
                }
                let scale = win_handle.scale_factor().unwrap_or(1.0);
                let logical = phys_pos.to_logical::<f64>(scale);
                let next_pos = (logical.x.round() as i32, logical.y.round() as i32);
                if Some(next_pos) == initial_pos {
                    return;
                }

                let gen = move_gen.fetch_add(1, Ordering::SeqCst) + 1;
                let gen_ref = Arc::clone(&move_gen);
                let app_ref = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    if gen_ref.load(Ordering::SeqCst) != gen {
                        return;
                    }
                    let state = app_ref.state::<AppState>();
                    let cfg_path = state.config_path().clone();
                    let updated = state.with_timer_mut(|engine| {
                        if engine.config.pill_position == Some(next_pos) {
                            return None;
                        }
                        engine.config.pill_position = Some(next_pos);
                        Some(engine.config.clone())
                    });
                    if let Some(cfg) = updated {
                        let _ = save_atomic(&cfg_path, &cfg);
                    }
                });
            }
        });
    }
    Ok(())
}

pub fn close_floating_pill(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("pill") {
        let _ = win.destroy();
    }
}

fn note_window_geometry(app: &AppHandle, mode: NoteWindowMode) -> (f64, f64, Option<(f64, f64)>) {
    let (w, h, top_offset) = match mode {
        // Place Compose cleanly beneath the 120x146 orb (y=44..190); Recall at top-right.
        NoteWindowMode::Compose => (304.0, 192.0, 196.0),
        NoteWindowMode::Recall => (304.0, 210.0, 44.0),
    };
    let pos = primary_monitor(app).map(|m| {
        let scale = m.scale_factor();
        let p = m.position().to_logical::<f64>(scale);
        let s = m.size().to_logical::<f64>(scale);
        let x = p.x + (s.width - w - 20.0).max(0.0);
        let y = p.y + top_offset;
        (x, y)
    });
    (w, h, pos)
}

pub fn open_note_window(app: &AppHandle, mode: NoteWindowMode) {
    let state = app.state::<AppState>();
    state.set_note_mode(mode);
    if state.ambient_sample().is_none() {
        let adaptive_enabled = state.with_timer(|e| e.config.adaptive_luminance);
        let sample = luminance::sample_ambient_region(adaptive_enabled, SampleRegion::TopRight);
        state.set_ambient_sample(sample);
    }

    let (w, h, pos) = note_window_geometry(app, mode);
    let wants_focus = mode == NoteWindowMode::Compose;

    if let Some(win) = app.get_webview_window("note") {
        apply_overlay_hints(&win, OverlayKind::Utility, wants_focus);
        let _ = win.set_min_size(Some(LogicalSize::new(w, h)));
        let _ = win.set_max_size(Some(LogicalSize::new(w, h)));
        let _ = win.set_size(LogicalSize::new(w, h));
        show_and_pin_overlay(&win, pos, false, None, wants_focus);
        let _ = app.emit("note:update", state.notes_snapshot());
        return;
    }

    let mut builder = WebviewWindowBuilder::new(app, "note", WebviewUrl::App("note.html".into()))
        .title("RestPulse")
        .visible(false)
        .inner_size(w, h)
        .min_inner_size(w, h)
        .max_inner_size(w, h)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .minimizable(false)
        .maximizable(false)
        .zoom_hotkeys_enabled(false)
        .focused(wants_focus);

    if let Some((x, y)) = pos {
        builder = builder.position(x, y);
    }

    if let Ok(win) = builder.build() {
        apply_overlay_hints(&win, OverlayKind::Utility, wants_focus);
        sync_system_theme(app, &win);
        show_and_pin_overlay(&win, pos, false, None, wants_focus);
        // Release break_hold automatically if the OS/user closes the note window directly.
        let app_handle = app.clone();
        win.on_window_event(move |event| {
            if let WindowEvent::Destroyed = event {
                enqueue(&app_handle, |app| {
                    let st = app.state::<AppState>();
                    let previous = st.with_timer(|engine| engine.clone());
                    let triggered = st.with_timer_mut(|e| e.set_break_hold(false));
                    if triggered {
                        if let Err(error) = show_break(app, previous) {
                            eprintln!("Deferred break failed: {error}");
                        }
                        emit_tick_if_windows_open(app, &st.snapshot());
                    }
                });
            }
        });
    }
}

pub fn close_note_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("note") {
        let _ = win.destroy();
    }
}

static LAST_TRAY_MENU_CLOSE_MS: AtomicU64 = AtomicU64::new(0);

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn close_tray_menu(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("tray-menu") {
        if win.is_visible().unwrap_or(false) {
            LAST_TRAY_MENU_CLOSE_MS.store(now_epoch_ms(), Ordering::SeqCst);
            let _ = win.hide();
        }
    }
}

/// Toggle the bespoke frosted tray popover anchored near the tray icon,
/// dynamically sampling local desktop tint behind the anchor corner.
pub fn toggle_tray_menu(app: &AppHandle, anchor: Option<(f64, f64, bool)>) {
    let existing = app.get_webview_window("tray-menu");
    if existing.as_ref().is_some_and(|win| win.is_visible().unwrap_or(false)) {
        close_tray_menu(app);
        return;
    }

    // Prevent blur-then-click bounce when clicking the tray icon to dismiss an open popover.
    let closed_ms = LAST_TRAY_MENU_CLOSE_MS.load(Ordering::SeqCst);
    if now_epoch_ms().saturating_sub(closed_ms) < 220 {
        return;
    }

    let w = 224.0;
    let h = 248.0;
    let mut region = SampleRegion::TopRight;

    let pos = primary_monitor(app).map(|m| {
        let scale = m.scale_factor();
        let p = m.position().to_logical::<f64>(scale);
        let s = m.size().to_logical::<f64>(scale);
        let min_x = p.x + 8.0;
        let max_x = p.x + (s.width - w - 8.0).max(0.0);
        let min_y = p.y + 8.0;
        let max_y = p.y + (s.height - h - 8.0).max(0.0);

        match anchor {
            Some((ax, ay, is_physical)) => {
                let lx = if is_physical { ax / scale } else { ax };
                let ly = if is_physical { ay / scale } else { ay };
                let x = (lx - w * 0.5).clamp(min_x, max_x);
                let is_top = ly < p.y + s.height * 0.5;
                region = if is_top {
                    SampleRegion::TopRight
                } else {
                    SampleRegion::BottomRight
                };
                let y = if is_top {
                    (ly + 6.0).clamp(min_y, max_y)
                } else {
                    (ly - h - 8.0).clamp(min_y, max_y)
                };
                (x, y)
            }
            None => (
                (p.x + s.width - w - 16.0).clamp(min_x, max_x),
                (p.y + 40.0).clamp(min_y, max_y),
            ),
        }
    });

    let state = app.state::<AppState>();
    let adaptive_enabled = state.with_timer(|e| e.config.adaptive_luminance);
    let sample = luminance::sample_ambient_region(adaptive_enabled, region);
    state.set_ambient_sample(sample);

    if let Some(win) = existing {
        show_and_pin_overlay(&win, pos, false, None, true);
        emit_tick_if_windows_open(app, &state.snapshot());
        return;
    }
    let mut builder =
        WebviewWindowBuilder::new(app, "tray-menu", WebviewUrl::App("tray.html".into()))
            .title("RestPulse")
            .visible(false)
            .inner_size(w, h)
            .min_inner_size(w, h)
            .max_inner_size(w, h)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .skip_taskbar(true)
            .minimizable(false)
            .maximizable(false)
            .zoom_hotkeys_enabled(false)
            .focused(true);

    if let Some((x, y)) = pos {
        builder = builder.position(x, y);
    }

    if let Ok(win) = builder.build() {
        apply_overlay_hints(&win, OverlayKind::Utility, true);
        sync_system_theme(app, &win);
        show_and_pin_overlay(&win, pos, false, None, true);

        let app_handle = app.clone();
        let opened_at = Instant::now();
        win.on_window_event(move |event| {
            if let WindowEvent::Focused(false) = event {
                if opened_at.elapsed() >= Duration::from_millis(200) {
                    enqueue(&app_handle, close_tray_menu);
                }
            }
        });
    }
}
