use crate::config::save_atomic;
use crate::display::{physical_to_logical_point, DisplayMetrics};
use crate::luminance::{self, SampleRegion};
use crate::notes::NotesSnapshot;
use crate::state::{enqueue, AppState};
use crate::theme;
use crate::timer::{Phase, TimerEngine, TimerSnapshot};
use crate::updater::UpdateSnapshot;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{
    window::Color, AppHandle, Emitter, LogicalPosition, Manager, Theme, WebviewUrl,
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

#[cfg(target_os = "linux")]
fn apply_overlay_hints_now(win: &tauri::WebviewWindow, kind: OverlayKind, accept_focus: bool) {
    use gtk::gdk::WindowTypeHint;
    use gtk::prelude::GtkWindowExt;

    if let Ok(gtk_win) = win.gtk_window() {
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
}

/// Apply native Linux X11/GTK3 EWMH hints BEFORE the window is mapped so
/// floating popups stay off the Dock/taskbar and Alt-Tab, float strictly above
/// normal windows across all workspaces, and never steal keyboard focus unless requested.
fn apply_overlay_hints(win: &tauri::WebviewWindow, kind: OverlayKind, accept_focus: bool) {
    #[cfg(target_os = "linux")]
    {
        let window = win.clone();
        let _ = win.run_on_main_thread(move || {
            apply_overlay_hints_now(&window, kind, accept_focus);
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (win, kind, accept_focus);
    }
}

#[cfg(target_os = "linux")]
fn apply_partial_input_region_now(win: &tauri::WebviewWindow, rect: (i32, i32, i32, i32)) {
    use gtk::cairo::{RectangleInt, Region};
    use gtk::prelude::WidgetExt;

    if let Ok(gtk_win) = win.gtk_window() {
        let (x, y, w, h) = rect;
        let region = Region::create_rectangle(&RectangleInt::new(x, y, w, h));
        gtk_win.input_shape_combine_region(Some(&region));
    }
}

/// Restrict pointer input on Linux X11/XWayland to a single logical rectangle
/// (e.g. only the Note capsule below the orb), leaving the rest of the window
/// (including the 76px pocket-watch disc) 100% click-through via XFixes.
fn apply_partial_input_region(win: &tauri::WebviewWindow, rect: (i32, i32, i32, i32)) {
    #[cfg(target_os = "linux")]
    {
        let window = win.clone();
        let _ = win.run_on_main_thread(move || {
            apply_partial_input_region_now(&window, rect);
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (win, rect);
    }
}

/// Position, reveal, and pin an overlay window in a single main-thread hop:
/// EWMH hints (Linux) -> position before show -> show -> always-on-top -> focus.
fn show_and_pin_overlay(
    win: &tauri::WebviewWindow,
    kind: OverlayKind,
    pos: Option<(f64, f64)>,
    ignore_cursor: bool,
    partial_input_rect: Option<(i32, i32, i32, i32)>,
    focus: bool,
) {
    let window = win.clone();
    let _ = win.run_on_main_thread(move || {
        #[cfg(target_os = "linux")]
        apply_overlay_hints_now(&window, kind, focus);
        #[cfg(not(target_os = "linux"))]
        let _ = kind;

        if let Some((x, y)) = pos {
            let _ = window.set_position(LogicalPosition::new(x, y));
        }
        let _ = window.show();
        #[cfg(target_os = "linux")]
        if let Some((x, y)) = pos {
            let _ = window.set_position(LogicalPosition::new(x, y));
        }
        let _ = window.set_always_on_top(true);
        if let Some(rect) = partial_input_rect {
            let _ = window.set_ignore_cursor_events(false);
            #[cfg(target_os = "linux")]
            apply_partial_input_region_now(&window, rect);
            #[cfg(not(target_os = "linux"))]
            let _ = rect;
        } else if ignore_cursor {
            let _ = window.set_ignore_cursor_events(true);
        }
        if focus {
            let _ = window.set_focus();
        }
    });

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

/// Refresh ambient screen luminance/tint asynchronously on a background thread
/// with a short TTL cache so window opens never block on OS screen capture.
fn refresh_ambient_async(app: &AppHandle, region: SampleRegion) {
    let state = app.state::<AppState>();
    let adaptive_enabled = state.with_timer(|e| e.config.adaptive_luminance);
    if !adaptive_enabled {
        state.set_ambient_sample(None);
        return;
    }
    if state.ambient_sample_is_fresh(region, Duration::from_secs(3)) {
        return;
    }
    if !state.try_begin_ambient_sample() {
        return;
    }
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let sampled = luminance::sample_ambient_region(true, region);
        let st = app_handle.state::<AppState>();
        let prev = st.ambient_sample();
        st.set_ambient_sample_for(region, sampled);
        st.finish_ambient_sample();
        if sampled != prev {
            emit_tick_if_windows_open(&app_handle, &st.snapshot());
        }
    });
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

fn primary_display(app: &AppHandle) -> Option<DisplayMetrics> {
    let monitor = app
        .primary_monitor()
        .ok()
        .flatten()
        .or_else(|| app.available_monitors().ok().and_then(|mut m| m.drain(..).next()))?;
    let pos = monitor.position();
    let size = monitor.size();
    let wa = monitor.work_area();
    Some(
        DisplayMetrics::from_physical(
            pos.x,
            pos.y,
            size.width,
            size.height,
            monitor.scale_factor(),
        )
        .with_work_area(
            wa.position.x,
            wa.position.y,
            wa.size.width,
            wa.size.height,
        ),
    )
}

pub fn has_visible_windows(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    if state.is_tray_menu_open() || state.is_note_open() {
        return true;
    }
    app.webview_windows()
        .keys()
        .any(|label| label != "tray-menu" && label != "note")
}

pub fn emit_tick_if_windows_open(app: &AppHandle, snap: &TimerSnapshot) {
    if has_visible_windows(app) {
        let _ = app.emit("timer:tick", snap);
    }
}

pub fn emit_note_update(app: &AppHandle, snap: &NotesSnapshot) {
    if app.state::<AppState>().is_note_open() {
        if let Some(win) = app.get_webview_window("note") {
            let _ = win.emit("note:update", snap);
        }
    }
}

pub fn emit_update_status(app: &AppHandle, snap: &UpdateSnapshot) {
    if has_visible_windows(app) {
        let _ = app.emit("update:status", snap);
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
    let theme_mode = state.with_timer(|e| e.config.theme);
    refresh_ambient_async(app, SampleRegion::FullScreen);
    let sample = state.ambient_sample();
    let is_dark = theme::resolve_break_is_dark(
        theme_mode,
        sample.map(|s| s.luminance),
        state.system_dark(),
    );

    let win_w = 420.0;
    let win_h = primary_display(app)
        .map(|d| d.fit_height(768.0, 520.0, 72.0))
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
    refresh_ambient_async(app, SampleRegion::FullScreen);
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

    if let Some(d) = primary_display(app) {
        let (x, y, w, h) = d.fullscreen_rect();
        builder = builder.position(x, y).inner_size(w, h);
    }

    let win = builder.build().map_err(|err| {
        state.set_preview(false);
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
    app.state::<AppState>().set_preview(false);

    for (label, win) in app.webview_windows() {
        if label.starts_with("break-") {
            let _ = win.destroy();
        }
    }
}

fn configure_popup<'a, R: tauri::Runtime>(
    mut builder: WebviewWindowBuilder<'a, R, AppHandle<R>>,
    w: f64,
    h: f64,
    pos: Option<(f64, f64)>,
    focused: bool,
) -> WebviewWindowBuilder<'a, R, AppHandle<R>> {
    builder = builder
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
        .focused(focused);
    if let Some((x, y)) = pos {
        builder = builder.position(x, y);
    }
    builder
}

pub fn open_ambient_orb(app: &AppHandle, with_note_trigger: bool) {
    let state = app.state::<AppState>();
    refresh_ambient_async(app, SampleRegion::TopRight);

    let (w, h) = if with_note_trigger {
        (120.0, 146.0)
    } else {
        (104.0, 104.0)
    };
    let pos = primary_display(app).map(|d| {
        // Sit below window titlebars so the orb never covers a maximized window's close button.
        d.top_right(w, 20.0, 44.0)
    });

    if let Some(win) = app.get_webview_window("orb") {
        // Rebuild cleanly if switching between Notification (micro) and Utility (pre-break)
        // so the X11 window type hint is applied before map.
        let _ = win.destroy();
    }

    // Compact corner widget (never maximized so desktop clicks are never blocked).
    // Built hidden so Linux GTK3 EWMH hints (type hint, skip taskbar/pager, keep above)
    // take effect before the window maps.
    let builder = configure_popup(
        WebviewWindowBuilder::new(app, "orb", WebviewUrl::App("orb.html".into())),
        w,
        h,
        pos,
        false,
    );

    if let Ok(win) = builder.build() {
        // Notification type stays strictly off Ubuntu Dock & Alt-Tab, floats at top
        // priority, never steals focus, and accepts clicks on the Note capsule region
        // while the 76px pocket-watch disc above it stays 100% click-through via XFixes.
        sync_system_theme(app, &win);
        let note_hit_rect = if with_note_trigger {
            Some((4, 96, 112, 38))
        } else {
            None
        };
        show_and_pin_overlay(
            &win,
            OverlayKind::Notification,
            pos,
            !with_note_trigger,
            note_hit_rect,
            false,
        );

        // If the persistent scratchpad is currently open and would overlap the orb, slide it below.
        if with_note_trigger && state.is_note_open() {
            if let Some(note_win) = app.get_webview_window("note") {
                let saved = state.with_timer(|e| e.config.note_position);
                if let (_, _, Some((nx, ny))) = note_window_geometry(app, true, saved) {
                    LAST_NOTE_SHOW_MS.store(now_epoch_ms(), Ordering::SeqCst);
                    let _ = note_win.set_position(LogicalPosition::new(nx, ny));
                }
            }
        }
    }
}

pub fn close_ambient_orb(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("orb") {
        let _ = win.destroy();
    }
}

fn schedule_drag_pos_save(
    app: &AppHandle,
    move_gen: &Arc<AtomicU64>,
    next_pos: (i32, i32),
    is_note: bool,
) {
    let gen = move_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let gen_ref = Arc::clone(move_gen);
    let app_ref = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(600)).await;
        if gen_ref.load(Ordering::SeqCst) != gen {
            return;
        }
        let state = app_ref.state::<AppState>();
        let cfg_path = state.config_path().clone();
        let updated = state.with_timer_mut(|engine| {
            let slot = if is_note {
                &mut engine.config.note_position
            } else {
                &mut engine.config.pill_position
            };
            if *slot == Some(next_pos) {
                return None;
            }
            *slot = Some(next_pos);
            Some(engine.config.clone())
        });
        if let Some(cfg) = updated {
            let _ = save_atomic(&cfg_path, &cfg);
        }
    });
}

pub fn open_floating_pill(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let saved_pos = state.with_timer(|e| e.config.pill_position);
    refresh_ambient_async(app, SampleRegion::BottomRight);

    if let Some(win) = app.get_webview_window("pill") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_always_on_top(true);
        return Ok(());
    }

    let (pill_w, pill_h) = (216.0, 70.0);
    let mut initial_pos: Option<(i32, i32)> = None;
    let mut target_pos: Option<(f64, f64)> = None;
    if let Some(d) = primary_display(app) {
        let (x, y) = match saved_pos {
            Some((sx, sy)) => d.clamp_pos(sx as f64, sy as f64, pill_w, pill_h, 4.0, 4.0),
            None => d.bottom_right(pill_w, pill_h, 14.0, 56.0),
        };
        initial_pos = Some((x.round() as i32, y.round() as i32));
        target_pos = Some((x, y));
    }

    let builder = configure_popup(
        WebviewWindowBuilder::new(app, "pill", WebviewUrl::App("pill.html".into())),
        pill_w,
        pill_h,
        target_pos,
        false,
    );

    let win = builder.build().map_err(|err| err.to_string())?;
    close_ambient_orb(app);
    sync_system_theme(app, &win);
    show_and_pin_overlay(&win, OverlayKind::Utility, target_pos, false, None, false);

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
            let next_pos = physical_to_logical_point(phys_pos.x, phys_pos.y, scale);
            if Some(next_pos) != initial_pos {
                schedule_drag_pos_save(&app_handle, &move_gen, next_pos, false);
            }
        }
    });
    Ok(())
}

pub fn close_floating_pill(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("pill") {
        let _ = win.destroy();
    }
}

static LAST_NOTE_SHOW_MS: AtomicU64 = AtomicU64::new(0);

fn note_window_geometry(
    app: &AppHandle,
    below_orb: bool,
    saved_pos: Option<(i32, i32)>,
) -> (f64, f64, Option<(f64, f64)>) {
    // 300x208 card + 8/10/12px shadow breathing room = 320x228 window.
    let (w, h) = (320.0, 228.0);
    let pos = primary_display(app).map(|d| {
        if let Some((sx, sy)) = saved_pos {
            let (cx, cy) = d.clamp_pos(sx as f64, sy as f64, w, h, 4.0, 4.0);
            if below_orb {
                // Only dodge below the 120x146 orb (top-right) if the saved position overlaps it.
                let (ox, oy) = d.top_right(120.0, 20.0, 44.0);
                let overlaps = cx < ox + 120.0 && cx + w > ox && cy < oy + 146.0 && cy + h > oy;
                if !overlaps {
                    return (cx, cy);
                }
            } else {
                return (cx, cy);
            }
        }
        d.top_right(w, 10.0, if below_orb { 190.0 } else { 36.0 })
    });
    (w, h, pos)
}

pub fn is_note_window_open(app: &AppHandle) -> bool {
    app.state::<AppState>().is_note_open()
}

fn release_note_break_hold(app: &AppHandle) {
    let st = app.state::<AppState>();
    let previous = st.with_timer(|engine| engine.clone());
    let triggered = st.with_timer_mut(|e| e.set_break_hold(false));
    if triggered {
        if let Err(error) = show_break(app, previous) {
            eprintln!("Deferred break failed: {error}");
        }
    }
    emit_tick_if_windows_open(app, &st.snapshot());
}

pub fn open_note_window(app: &AppHandle, wants_focus: bool) {
    let state = app.state::<AppState>();
    state.set_note_open(true);
    refresh_ambient_async(app, SampleRegion::TopRight);

    let below_orb = app.get_webview_window("orb").is_some();
    let saved_pos = state.with_timer(|e| e.config.note_position);
    let (w, h, pos) = note_window_geometry(app, below_orb, saved_pos);
    LAST_NOTE_SHOW_MS.store(now_epoch_ms(), Ordering::SeqCst);

    if let Some(win) = app.get_webview_window("note") {
        let _ = win.emit("timer:tick", state.snapshot());
        let _ = win.emit("note:update", state.notes_snapshot());
        show_and_pin_overlay(&win, OverlayKind::Utility, pos, false, None, wants_focus);
        return;
    }

    let builder = configure_popup(
        WebviewWindowBuilder::new(app, "note", WebviewUrl::App("note.html".into())),
        w,
        h,
        pos,
        wants_focus,
    );

    if let Ok(win) = builder.build() {
        sync_system_theme(app, &win);
        show_and_pin_overlay(&win, OverlayKind::Utility, pos, false, None, wants_focus);
        let app_handle = app.clone();
        let win_handle = win.clone();
        let move_gen = Arc::new(AtomicU64::new(0));
        win.on_window_event(move |event| match event {
            WindowEvent::Moved(phys_pos) => {
                let shown_ms = LAST_NOTE_SHOW_MS.load(Ordering::SeqCst);
                if !app_handle.state::<AppState>().is_note_open()
                    || now_epoch_ms().saturating_sub(shown_ms) < 400
                {
                    return;
                }
                let scale = win_handle.scale_factor().unwrap_or(1.0);
                let next_pos = physical_to_logical_point(phys_pos.x, phys_pos.y, scale);
                schedule_drag_pos_save(&app_handle, &move_gen, next_pos, true);
            }
            WindowEvent::CloseRequested { api, .. } => {
                if app_handle.state::<AppState>().is_quitting() {
                    return;
                }
                api.prevent_close();
                enqueue(&app_handle, |app| {
                    close_note_window(app);
                    release_note_break_hold(app);
                });
            }
            WindowEvent::Destroyed => {
                enqueue(&app_handle, |app| {
                    if app.get_webview_window("note").is_none() {
                        app.state::<AppState>().set_note_open(false);
                    }
                    release_note_break_hold(app);
                });
            }
            _ => {}
        });
    } else {
        state.set_note_open(false);
    }
}

pub fn close_note_window(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.set_note_open(false);
    if let Some(win) = app.get_webview_window("note") {
        let _ = win.hide();
    }
}

static LAST_TRAY_MENU_OPEN_MS: AtomicU64 = AtomicU64::new(0);
static LAST_TRAY_MENU_CLOSE_MS: AtomicU64 = AtomicU64::new(0);

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

const TRAY_WIN_W: f64 = 240.0;
const TRAY_WIN_H: f64 = 306.0;

fn build_tray_menu_window(
    app: &AppHandle,
    pos: Option<(f64, f64)>,
    focused: bool,
) -> Option<tauri::WebviewWindow> {
    let builder = configure_popup(
        WebviewWindowBuilder::new(app, "tray-menu", WebviewUrl::App("tray.html".into())),
        TRAY_WIN_W,
        TRAY_WIN_H,
        pos,
        focused,
    );

    let win = builder.build().ok()?;
    apply_overlay_hints(&win, OverlayKind::Utility, true);
    sync_system_theme(app, &win);

    let app_handle = app.clone();
    win.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            if app_handle.state::<AppState>().is_quitting() {
                return;
            }
            api.prevent_close();
            enqueue(&app_handle, close_tray_menu);
        }
        WindowEvent::Focused(false) => {
            let st = app_handle.state::<AppState>();
            let opened_ms = LAST_TRAY_MENU_OPEN_MS.load(Ordering::SeqCst);
            if st.is_tray_menu_open() && now_epoch_ms().saturating_sub(opened_ms) >= 180 {
                enqueue(&app_handle, close_tray_menu);
            }
        }
        WindowEvent::Destroyed => {
            app_handle.state::<AppState>().set_tray_menu_open(false);
        }
        _ => {}
    });
    Some(win)
}

/// Silently pre-create the hidden tray popover so the WebView runtime stays warm
/// across OSes and the first tray click opens without cold-start lag.
pub fn prewarm_tray_menu(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.is_quitting() || app.get_webview_window("tray-menu").is_some() {
        return;
    }
    let pos = primary_display(app).map(|d| d.anchor_popover(None, TRAY_WIN_W, TRAY_WIN_H).0);
    let _ = build_tray_menu_window(app, pos, false);
}

pub fn close_tray_menu(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.is_tray_menu_open() {
        return;
    }
    state.set_tray_menu_open(false);
    LAST_TRAY_MENU_CLOSE_MS.store(now_epoch_ms(), Ordering::SeqCst);
    if let Some(win) = app.get_webview_window("tray-menu") {
        let _ = win.hide();
    }
}

/// Toggle the bespoke frosted tray popover anchored near the tray icon,
/// refreshing local desktop tint asynchronously so popup open is non-blocking.
pub fn toggle_tray_menu(app: &AppHandle, anchor: Option<(f64, f64, bool)>) {
    let state = app.state::<AppState>();
    if state.is_tray_menu_open() {
        close_tray_menu(app);
        return;
    }

    // Prevent blur-then-click bounce when clicking the tray icon to dismiss an open popover.
    let closed_ms = LAST_TRAY_MENU_CLOSE_MS.load(Ordering::SeqCst);
    if now_epoch_ms().saturating_sub(closed_ms) < 200 {
        return;
    }

    let mut region = SampleRegion::TopRight;

    let pos = primary_display(app).map(|d| {
        let (p, is_top) = d.anchor_popover(anchor, TRAY_WIN_W, TRAY_WIN_H);
        region = if is_top {
            SampleRegion::TopRight
        } else {
            SampleRegion::BottomRight
        };
        p
    });

    refresh_ambient_async(app, region);

    let win = match app.get_webview_window("tray-menu") {
        Some(existing) => existing,
        None => match build_tray_menu_window(app, pos, true) {
            Some(created) => created,
            None => return,
        },
    };

    state.set_tray_menu_open(true);
    LAST_TRAY_MENU_OPEN_MS.store(now_epoch_ms(), Ordering::SeqCst);
    let _ = win.emit("timer:tick", state.snapshot());
    show_and_pin_overlay(&win, OverlayKind::Utility, pos, false, None, true);
}
