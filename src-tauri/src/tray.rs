use crate::i18n;
use crate::timer::{Phase, TimerSnapshot};
use crate::tray_icon::{format_mm_ss, render_tray_icon, TrayIconKey};
use std::sync::{Arc, Mutex};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, Wry,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrayAnchor {
    pub x: f64,
    pub y: f64,
    pub is_physical: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrayAction {
    ToggleMenu(Option<TrayAnchor>),
    TogglePause,
    BreakNow,
    SkipPhase,
    ResetCycle,
    ToggleNote,
    OpenSettings,
    Quit,
}

struct LinuxMenuItems {
    status_item: MenuItem<Wry>,
    toggle_pause_item: MenuItem<Wry>,
    break_now_item: MenuItem<Wry>,
    skip_item: MenuItem<Wry>,
    reset_item: MenuItem<Wry>,
    note_item: MenuItem<Wry>,
    settings_item: MenuItem<Wry>,
    quit_item: MenuItem<Wry>,
    last_locale: String,
    last_status_text: String,
    last_pause_label: String,
    last_note_label: String,
    last_note_enabled: Option<bool>,
    last_action_locked: Option<bool>,
}

struct TrayRuntime {
    tray: TrayIcon<Wry>,
    linux_menu: Option<LinuxMenuItems>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    last_short_label: String,
    last_icon_key: Option<TrayIconKey>,
}

struct TrayState {
    runtime: Mutex<Option<TrayRuntime>>,
    pending: Mutex<Option<TimerSnapshot>>,
    failed: std::sync::atomic::AtomicBool,
}

/// Initialize the OS system tray with an injected action dispatcher, keeping
/// `tray` decoupled from application orchestration and window management.
pub fn init_tray<F>(app: &AppHandle, initial: &TimerSnapshot, on_action: F) -> Result<(), String>
where
    F: Fn(&AppHandle, TrayAction) + Send + Sync + 'static,
{
    let handler = Arc::new(on_action);
    let (rgba, w, h) = render_tray_icon(
        initial.remaining_secs,
        initial.total_secs,
        initial.phase,
        initial.paused,
    );
    let tray_image = Image::new_owned(rgba, w, h);

    // Linux uses libayatana-appindicator3 (StatusNotifierItem) so the tray icon stays
    // visible on GNOME Shell / Ubuntu AppIndicators (which dropped legacy XEmbed
    // GtkStatusIcon). Clicking the status header opens the bespoke frosted tray popover;
    // Windows and macOS use zero OS menu and toggle the bespoke popover on click directly.
    let use_sni_menu = cfg!(target_os = "linux");

    let mut builder = TrayIconBuilder::with_id("restpulse-tray").tooltip("RestPulse").icon(tray_image);
    let mut linux_menu: Option<LinuxMenuItems> = None;

    if use_sni_menu {
        let menu_handler = Arc::clone(&handler);
        let s = i18n::tray_strings(&initial.locale);
        let status_item = MenuItem::with_id(app, "status", &format!("{} 30:00", s.work), true, None::<&str>)
            .map_err(|e| format!("create status menu item: {e}"))?;
        let sep1 = PredefinedMenuItem::separator(app)
            .map_err(|e| format!("create separator: {e}"))?;
        let toggle_pause_item = MenuItem::with_id(app, "toggle_pause", &s.pause, true, None::<&str>)
            .map_err(|e| format!("create pause menu item: {e}"))?;
        let break_now_item = MenuItem::with_id(app, "break_now", &s.break_now, true, None::<&str>)
            .map_err(|e| format!("create break_now menu item: {e}"))?;
        let skip_item = MenuItem::with_id(app, "skip_phase", &s.skip, true, None::<&str>)
            .map_err(|e| format!("create skip menu item: {e}"))?;
        let reset_item = MenuItem::with_id(app, "reset_cycle", &s.reset, true, None::<&str>)
            .map_err(|e| format!("create reset menu item: {e}"))?;
        let sep2 = PredefinedMenuItem::separator(app)
            .map_err(|e| format!("create separator 2: {e}"))?;
        let note_item = MenuItem::with_id(app, "toggle_note", &s.park_note, true, None::<&str>)
            .map_err(|e| format!("create note menu item: {e}"))?;
        let settings_item = MenuItem::with_id(app, "settings", &s.settings, true, None::<&str>)
            .map_err(|e| format!("create settings menu item: {e}"))?;
        let quit_item = MenuItem::with_id(app, "quit", &s.quit, true, None::<&str>)
            .map_err(|e| format!("create quit menu item: {e}"))?;

        let menu = Menu::with_items(
            app,
            &[
                &status_item,
                &sep1,
                &toggle_pause_item,
                &break_now_item,
                &skip_item,
                &reset_item,
                &sep2,
                &note_item,
                &settings_item,
                &quit_item,
            ],
        )
        .map_err(|e| format!("build tray menu: {e}"))?;

        builder = builder
            .menu(&menu)
            .show_menu_on_left_click(false)
            .on_menu_event(move |app, event| {
                let action = match event.id.as_ref() {
                    "status" => Some(TrayAction::ToggleMenu(None)),
                    "toggle_pause" => Some(TrayAction::TogglePause),
                    "break_now" => Some(TrayAction::BreakNow),
                    "skip_phase" => Some(TrayAction::SkipPhase),
                    "reset_cycle" => Some(TrayAction::ResetCycle),
                    "toggle_note" => Some(TrayAction::ToggleNote),
                    "settings" => Some(TrayAction::OpenSettings),
                    "quit" => Some(TrayAction::Quit),
                    _ => None,
                };
                if let Some(act) = action {
                    menu_handler(app, act);
                }
            });

        linux_menu = Some(LinuxMenuItems {
            status_item,
            toggle_pause_item,
            break_now_item,
            skip_item,
            reset_item,
            note_item,
            settings_item,
            quit_item,
            last_locale: initial.locale.clone(),
            last_status_text: String::new(),
            last_pause_label: String::new(),
            last_note_label: String::new(),
            last_note_enabled: None,
            last_action_locked: None,
        });
    } else {
        let click_handler = Arc::clone(&handler);
        builder = builder.on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left | MouseButton::Right,
                button_state: MouseButtonState::Up,
                position,
                ..
            } = event
            {
                let anchor = TrayAnchor {
                    x: position.x,
                    y: position.y,
                    is_physical: true,
                };
                click_handler(tray.app_handle(), TrayAction::ToggleMenu(Some(anchor)));
            }
        });
    }

    let tray = builder
        .build(app)
        .map_err(|e| format!("build tray icon: {e}"))?;

    let runtime = TrayRuntime {
        tray,
        linux_menu,
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        last_short_label: String::new(),
        last_icon_key: None,
    };

    app.manage(TrayState {
        runtime: Mutex::new(Some(runtime)),
        pending: Mutex::new(None),
        failed: std::sync::atomic::AtomicBool::new(false),
    });
    sync_tray(app, initial);
    Ok(())
}

pub fn report_failure(app: &AppHandle, error: &str) {
    eprintln!("Tray action failed: {error}");
    app.state::<TrayState>().failed.store(true, std::sync::atomic::Ordering::Release);
}

pub fn sync_tray(app: &AppHandle, snap: &TimerSnapshot) {
    let Some(tray_state) = app.try_state::<TrayState>() else {
        return;
    };
    // Coalesce outstanding updates. Never wait for native APIs under a lock.
    let queued = tray_state.pending.lock().unwrap().replace(snap.clone()).is_some();
    if queued {
        return;
    }
    let handle = app.clone();
    if app.run_on_main_thread(move || {
        let state = handle.state::<TrayState>();
        let Some(mut runtime) = state.runtime.lock().unwrap().take() else {
            return;
        };
        let snap = state.pending.lock().unwrap().take().unwrap();
        let failed = state.failed.swap(false, std::sync::atomic::Ordering::AcqRel);
        update_native_tray(&mut runtime, &snap, failed);
        *state.runtime.lock().unwrap() = Some(runtime);
    }).is_err() {
        tray_state.pending.lock().unwrap().take();
    }
}

fn update_native_tray(rt: &mut TrayRuntime, snap: &TimerSnapshot, failed: bool) {
    let s = i18n::tray_strings(&snap.locale);
    let mm_ss = format_mm_ss(snap.remaining_secs);

    if let Some(menu) = rt.linux_menu.as_mut() {
        if menu.last_locale != snap.locale {
            let _ = menu.break_now_item.set_text(&s.break_now);
            let _ = menu.skip_item.set_text(&s.skip);
            let _ = menu.reset_item.set_text(&s.reset);
            let _ = menu.settings_item.set_text(&s.settings);
            let _ = menu.quit_item.set_text(&s.quit);
            menu.last_locale = snap.locale.clone();
        }

        let status_text = if snap.paused {
            format!("{} {mm_ss}", s.paused)
        } else {
            match snap.phase {
                Phase::Working => format!("{} {mm_ss}", s.work),
                Phase::Breaking => format!("{} {mm_ss}", s.rest),
            }
        };
        let status_text = if failed { format!("! {status_text}") } else { status_text };
        if menu.last_status_text != status_text {
            let _ = menu.status_item.set_text(&status_text);
            menu.last_status_text = status_text;
        }

        let pause_label = if snap.paused { &s.resume } else { &s.pause };
        if menu.last_pause_label != *pause_label {
            let _ = menu.toggle_pause_item.set_text(pause_label);
            menu.last_pause_label = pause_label.clone();
        }

        let note_label = if snap.has_note {
            format!("{} •", s.park_note)
        } else {
            s.park_note.clone()
        };
        if menu.last_note_label != note_label {
            let _ = menu.note_item.set_text(&note_label);
            menu.last_note_label = note_label;
        }

        let note_enabled = !(snap.phase == Phase::Breaking && !snap.paused);
        if menu.last_note_enabled != Some(note_enabled) {
            let _ = menu.note_item.set_enabled(note_enabled);
            menu.last_note_enabled = Some(note_enabled);
        }

        let action_locked = snap.phase == Phase::Breaking
            && !snap.paused
            && (snap.strict_mode || snap.cooldown_remaining_secs > 0);
        if menu.last_action_locked != Some(action_locked) {
            let _ = menu.toggle_pause_item.set_enabled(!action_locked);
            let _ = menu.skip_item.set_enabled(!action_locked);
            let _ = menu.reset_item.set_enabled(!action_locked);
            menu.last_action_locked = Some(action_locked);
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let short_label = if snap.paused {
            format!("{} {mm_ss}", s.short_pause)
        } else {
            match snap.phase {
                Phase::Working => mm_ss.clone(),
                Phase::Breaking => format!("{} {mm_ss}", s.short_rest),
            }
        };
        if rt.last_short_label != short_label {
            let _ = rt.tray.set_title(Some(&short_label));
            rt.last_short_label = short_label;
        }
    }

    let key = TrayIconKey::from_snapshot(snap);
    if rt.last_icon_key != Some(key) {
        let (rgba, w, h) = render_tray_icon(
            snap.remaining_secs,
            snap.total_secs,
            snap.phase,
            snap.paused,
        );
        let _ = rt.tray.set_icon(Some(Image::new_owned(rgba, w, h)));
        rt.last_icon_key = Some(key);
    }
}
