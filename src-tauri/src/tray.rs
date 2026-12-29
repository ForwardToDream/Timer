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

#[cfg(target_os = "linux")]
fn use_x11_status_icon() -> bool {
    if let Ok(backend) = std::env::var("GDK_BACKEND") {
        if backend.eq_ignore_ascii_case("x11") {
            return true;
        }
        if backend.eq_ignore_ascii_case("wayland") {
            return false;
        }
    }
    std::env::var_os("WAYLAND_DISPLAY").is_none()
        && std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
}

#[cfg(target_os = "linux")]
mod linux_status_icon {
    use super::*;
    use gtk::gdk::prelude::{DeviceExt, SeatExt};
    use gtk::glib::object::ObjectType;
    use std::cell::Cell;
    use std::ffi::{c_char, c_int, c_uint, c_void};
    use std::ptr;

    #[repr(C)]
    #[derive(Default)]
    struct GdkRectangle {
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
    }

    extern "C" {
        fn gtk_status_icon_new_from_pixbuf(pixbuf: *mut c_void) -> *mut c_void;
        fn gtk_status_icon_set_from_pixbuf(icon: *mut c_void, pixbuf: *mut c_void);
        fn gtk_status_icon_set_title(icon: *mut c_void, title: *const c_char);
        fn gtk_status_icon_set_visible(icon: *mut c_void, visible: c_int);
        fn gtk_status_icon_get_geometry(
            icon: *mut c_void,
            screen: *mut *mut c_void,
            area: *mut GdkRectangle,
            orientation: *mut c_int,
        ) -> c_int;
        fn g_signal_connect_data(
            instance: *mut c_void,
            detailed_signal: *const c_char,
            c_handler: *const c_void,
            data: *mut c_void,
            destroy_data: *const c_void,
            connect_flags: c_int,
        ) -> usize;
    }

    thread_local! {
        static STATUS_ICON_PTR: Cell<*mut c_void> = const { Cell::new(ptr::null_mut()) };
    }

    struct ClickCtx {
        app: AppHandle,
        handler: Arc<dyn Fn(&AppHandle, TrayAction) + Send + Sync + 'static>,
    }

    pub struct LinuxStatusIconState(pub Mutex<Option<TrayIconKey>>);

    fn rgba_to_pixbuf(rgba: Vec<u8>, w: u32, h: u32) -> gtk::gdk_pixbuf::Pixbuf {
        let bytes = gtk::glib::Bytes::from_owned(rgba);
        gtk::gdk_pixbuf::Pixbuf::from_bytes(
            &bytes,
            gtk::gdk_pixbuf::Colorspace::Rgb,
            true,
            8,
            w as i32,
            h as i32,
            (w * 4) as i32,
        )
    }

    unsafe fn anchor_from_icon(icon: *mut c_void) -> Option<TrayAnchor> {
        let mut area = GdkRectangle::default();
        let mut orient: c_int = 0;
        let ok = gtk_status_icon_get_geometry(icon, ptr::null_mut(), &mut area, &mut orient);
        if ok != 0 && area.width > 0 && area.height > 0 {
            return Some(TrayAnchor {
                x: area.x as f64 + area.width as f64 * 0.5,
                y: area.y as f64 + area.height as f64,
                is_physical: false,
            });
        }
        gtk::gdk::Display::default()
            .and_then(|d| d.default_seat())
            .and_then(|s| s.pointer())
            .map(|p| {
                let (_scr, px, py) = p.position();
                TrayAnchor {
                    x: px as f64,
                    y: py as f64,
                    is_physical: false,
                }
            })
    }

    unsafe extern "C" fn on_activate(icon: *mut c_void, data: *mut c_void) {
        if let Some(ctx) = (data as *const ClickCtx).as_ref() {
            let anchor = anchor_from_icon(icon);
            (ctx.handler)(&ctx.app, TrayAction::ToggleMenu(anchor));
        }
    }

    unsafe extern "C" fn on_popup_menu(
        icon: *mut c_void,
        _button: c_uint,
        _activate_time: c_uint,
        data: *mut c_void,
    ) {
        if let Some(ctx) = (data as *const ClickCtx).as_ref() {
            let anchor = anchor_from_icon(icon);
            (ctx.handler)(&ctx.app, TrayAction::ToggleMenu(anchor));
        }
    }

    pub fn init<F>(app: &AppHandle, initial: &TimerSnapshot, on_action: F) -> Result<(), String>
    where
        F: Fn(&AppHandle, TrayAction) + Send + Sync + 'static,
    {
        let (rgba, w, h) = render_tray_icon(
            initial.remaining_secs,
            initial.total_secs,
            initial.phase,
            initial.paused,
        );
        let initial_key = TrayIconKey::from_snapshot(initial);
        let pixbuf = rgba_to_pixbuf(rgba, w, h);

        // Intentionally leaked for the process lifetime while the tray icon stays mounted.
        let ctx_ptr = Box::into_raw(Box::new(ClickCtx {
            app: app.clone(),
            handler: Arc::new(on_action),
        })) as *mut c_void;

        unsafe {
            let pb_ptr = pixbuf.as_ptr() as *mut c_void;
            let icon = gtk_status_icon_new_from_pixbuf(pb_ptr);
            if icon.is_null() {
                drop(Box::from_raw(ctx_ptr as *mut ClickCtx));
                return Err("gtk_status_icon_new_from_pixbuf returned null".into());
            }
            gtk_status_icon_set_title(icon, c"RestPulse".as_ptr());
            gtk_status_icon_set_visible(icon, 1);

            g_signal_connect_data(
                icon,
                c"activate".as_ptr(),
                on_activate as *const c_void,
                ctx_ptr,
                ptr::null(),
                0,
            );
            g_signal_connect_data(
                icon,
                c"popup-menu".as_ptr(),
                on_popup_menu as *const c_void,
                ctx_ptr,
                ptr::null(),
                0,
            );

            STATUS_ICON_PTR.with(|slot| slot.set(icon));
        }

        app.manage(LinuxStatusIconState(Mutex::new(Some(initial_key))));
        Ok(())
    }

    pub fn sync(app: &AppHandle, snap: &TimerSnapshot) -> bool {
        let Some(state) = app.try_state::<LinuxStatusIconState>() else {
            return false;
        };
        let key = TrayIconKey::from_snapshot(snap);
        let needs_update = {
            let mut guard = state.0.lock().unwrap_or_else(|p| p.into_inner());
            if *guard == Some(key) {
                false
            } else {
                *guard = Some(key);
                true
            }
        };
        if needs_update {
            let (rgba, w, h) = render_tray_icon(
                snap.remaining_secs,
                snap.total_secs,
                snap.phase,
                snap.paused,
            );
            let _ = app.run_on_main_thread(move || {
                let pixbuf = rgba_to_pixbuf(rgba, w, h);
                STATUS_ICON_PTR.with(|slot| {
                    let icon = slot.get();
                    if !icon.is_null() {
                        unsafe {
                            let pb_ptr = pixbuf.as_ptr() as *mut c_void;
                            gtk_status_icon_set_from_pixbuf(icon, pb_ptr);
                        }
                    }
                });
            });
        }
        true
    }
}

struct FallbackMenuItems {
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
    fallback_menu: Option<FallbackMenuItems>,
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
    #[cfg(target_os = "linux")]
    if use_x11_status_icon() {
        return linux_status_icon::init(app, initial, on_action);
    }

    let handler = Arc::new(on_action);
    let (rgba, w, h) = render_tray_icon(
        initial.remaining_secs,
        initial.total_secs,
        initial.phase,
        initial.paused,
    );
    let tray_image = Image::new_owned(rgba, w, h);

    // Pure-Wayland fallback without XWayland keeps a minimal DBusMenu because
    // GNOME's AppIndicator extension only exposes menu events in that mode.
    // Windows and macOS use zero OS menu and toggle our bespoke frosted tray popover.
    let use_fallback_menu = cfg!(target_os = "linux");

    let mut builder = TrayIconBuilder::with_id("restpulse-tray").icon(tray_image);
    let mut fallback_menu: Option<FallbackMenuItems> = None;

    if use_fallback_menu {
        let menu_handler = Arc::clone(&handler);
        let s = i18n::tray_strings(&initial.locale);
        let status_item = MenuItem::with_id(app, "status", &format!("{} 30:00", s.work), false, None::<&str>)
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

        fallback_menu = Some(FallbackMenuItems {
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
        fallback_menu,
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        last_short_label: String::new(),
        last_icon_key: None,
    };

    app.manage(TrayState(Mutex::new(Some(runtime))));
    sync_tray(app, initial);
    Ok(())
}

pub fn sync_tray(app: &AppHandle, snap: &TimerSnapshot) {
    #[cfg(target_os = "linux")]
    if linux_status_icon::sync(app, snap) {
        return;
    }

    let Some(tray_state) = app.try_state::<TrayState>() else {
        return;
    };
    let mut guard = tray_state.0.lock().unwrap_or_else(|p| p.into_inner());
    let Some(rt) = guard.as_mut() else {
        return;
    };

    let s = i18n::tray_strings(&snap.locale);
    let mm_ss = format_mm_ss(snap.remaining_secs);

    if let Some(menu) = rt.fallback_menu.as_mut() {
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
