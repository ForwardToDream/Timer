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
    OpenSettings,
    Quit,
}

struct LinuxMenuItems {
    status_item: MenuItem<Wry>,
    toggle_pause_item: MenuItem<Wry>,
    break_now_item: MenuItem<Wry>,
    skip_item: MenuItem<Wry>,
    reset_item: MenuItem<Wry>,
    settings_item: MenuItem<Wry>,
    quit_item: MenuItem<Wry>,
    last_locale: String,
    last_status_text: String,
    last_pause_label: String,
    last_action_locked: Option<bool>,
}

struct TrayRuntime {
    tray: TrayIcon<Wry>,
    linux_menu: Option<LinuxMenuItems>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    last_short_label: String,
    last_icon_key: Option<TrayIconKey>,
}

struct TrayState(Mutex<Option<TrayRuntime>>);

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

    let mut builder = TrayIconBuilder::with_id("restpulse-tray").icon(tray_image);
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
            settings_item,
            quit_item,
            last_locale: initial.locale.clone(),
            last_status_text: String::new(),
            last_pause_label: String::new(),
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

    app.manage(TrayState(Mutex::new(Some(runtime))));
    sync_tray(app, initial);
    Ok(())
}

pub fn sync_tray(app: &AppHandle, snap: &TimerSnapshot) {
    let Some(tray_state) = app.try_state::<TrayState>() else {
        return;
    };
    let mut guard = tray_state.0.lock().unwrap_or_else(|p| p.into_inner());
    let Some(rt) = guard.as_mut() else {
        return;
    };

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
        if menu.last_status_text != status_text {
            let _ = menu.status_item.set_text(&status_text);
            menu.last_status_text = status_text;
        }

        let pause_label = if snap.paused { &s.resume } else { &s.pause };
        if menu.last_pause_label != *pause_label {
            let _ = menu.toggle_pause_item.set_text(pause_label);
            menu.last_pause_label = pause_label.clone();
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
