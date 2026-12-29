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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    TogglePause,
    BreakNow,
    SkipPhase,
    ResetCycle,
    OpenSettings,
    Quit,
}

struct TrayRuntime {
    tray: TrayIcon<Wry>,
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
    last_tooltip: String,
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
    let menu_handler = Arc::clone(&handler);
    let click_handler = Arc::clone(&handler);

    let s = i18n::tray_strings(&initial.locale);
    let status_item = MenuItem::with_id(app, "status", &format!("{} 30:00", s.work), false, None::<&str>)
        .map_err(|e| format!("create status menu item: {e}"))?;
    let sep1 = PredefinedMenuItem::separator(app)
        .map_err(|e| format!("create separator: {e}"))?;
    let toggle_pause_item =
        MenuItem::with_id(app, "toggle_pause", &s.pause, true, None::<&str>)
            .map_err(|e| format!("create pause menu item: {e}"))?;
    let break_now_item =
        MenuItem::with_id(app, "break_now", &s.break_now, true, None::<&str>)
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

    let (rgba, w, h) = render_tray_icon(
        initial.remaining_secs,
        initial.total_secs,
        initial.phase,
        initial.paused,
    );
    let tray_image = Image::new_owned(rgba, w, h);

    let tray = TrayIconBuilder::with_id("restpulse-tray")
        .icon(tray_image)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("RestPulse")
        .on_menu_event(move |app, event| {
            let action = match event.id.as_ref() {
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
        })
        .on_tray_icon_event(move |tray, event| match event {
            TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            }
            | TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } => {
                click_handler(tray.app_handle(), TrayAction::OpenSettings);
            }
            _ => {}
        })
        .build(app)
        .map_err(|e| format!("build tray icon: {e}"))?;

    let runtime = TrayRuntime {
        tray,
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
        last_tooltip: String::new(),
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
    if rt.last_locale != snap.locale {
        let _ = rt.break_now_item.set_text(&s.break_now);
        let _ = rt.skip_item.set_text(&s.skip);
        let _ = rt.reset_item.set_text(&s.reset);
        let _ = rt.settings_item.set_text(&s.settings);
        let _ = rt.quit_item.set_text(&s.quit);
        rt.last_locale = snap.locale.clone();
    }

    let mm_ss = format_mm_ss(snap.remaining_secs);
    let status_text = if snap.paused {
        format!("{} {mm_ss}", s.paused)
    } else {
        match snap.phase {
            Phase::Working => format!("{} {mm_ss}", s.work),
            Phase::Breaking => format!("{} {mm_ss}", s.rest),
        }
    };

    if rt.last_status_text != status_text {
        let _ = rt.status_item.set_text(&status_text);
        rt.last_status_text = status_text;
    }

    let pause_label = if snap.paused { &s.resume } else { &s.pause };
    if rt.last_pause_label != *pause_label {
        let _ = rt.toggle_pause_item.set_text(pause_label);
        rt.last_pause_label = pause_label.clone();
    }

    let action_locked = snap.phase == Phase::Breaking
        && !snap.paused
        && (snap.strict_mode || snap.cooldown_remaining_secs > 0);
    if rt.last_action_locked != Some(action_locked) {
        let _ = rt.toggle_pause_item.set_enabled(!action_locked);
        let _ = rt.skip_item.set_enabled(!action_locked);
        let _ = rt.reset_item.set_enabled(!action_locked);
        rt.last_action_locked = Some(action_locked);
    }

    let tooltip = format!("RestPulse · {mm_ss}");
    if rt.last_tooltip != tooltip {
        let _ = rt.tray.set_tooltip(Some(&tooltip));
        rt.last_tooltip = tooltip;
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
