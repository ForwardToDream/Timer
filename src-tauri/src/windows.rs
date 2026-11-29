use crate::timer::Phase;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

pub fn open_settings_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }

    if let Ok(win) = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("settings.html".into()))
        .title("RestPulse 偏好设置")
        .inner_size(480.0, 650.0)
        .resizable(false)
        .maximizable(false)
        .center()
        .build()
    {
        let _ = win.set_focus();
    }
}

pub fn open_break_overlays(app: &AppHandle, is_preview: bool) {
    // Close any previous overlay windows first so monitor layout is always fresh
    close_break_overlays(app);

    {
        let state = app.state::<crate::AppState>();
        state.set_preview(is_preview);
        state.set_allow_break_close(false);
    }

    let is_wayland = cfg!(target_os = "linux")
        && std::env::var("XDG_SESSION_TYPE")
            .map(|v| v.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false);

    let monitors = if is_wayland {
        Vec::new()
    } else {
        app.available_monitors().unwrap_or_default()
    };

    if monitors.is_empty() {
        create_overlay_window(app, 0, None);
    } else {
        for (idx, monitor) in monitors.iter().enumerate() {
            let scale = monitor.scale_factor();
            let pos = monitor.position().to_logical::<f64>(scale);
            let size = monitor.size().to_logical::<f64>(scale);
            create_overlay_window(app, idx, Some((pos.x, pos.y, size.width, size.height)));
        }
    }
}

fn create_overlay_window(
    app: &AppHandle,
    index: usize,
    geometry: Option<(f64, f64, f64, f64)>,
) {
    let label = format!("break-{index}");
    let mut builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("break.html".into()))
        .title("RestPulse 休息提醒")
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(index == 0);

    if let Some((x, y, w, h)) = geometry {
        builder = builder.position(x, y).inner_size(w, h);
    }

    builder = builder.fullscreen(true);

    if let Ok(win) = builder.build() {
        let app_handle = app.clone();
        win.on_window_event(move |event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = app_handle.state::<crate::AppState>();
                if state.allow_break_close() || state.is_preview() {
                    return;
                }
                let is_strict_break = {
                    let engine = state.timer.lock().unwrap_or_else(|p| p.into_inner());
                    engine.phase == Phase::Breaking && engine.config.strict_mode
                };
                if is_strict_break {
                    api.prevent_close();
                }
            }
        });
        if index == 0 {
            let _ = win.set_focus();
        }
    }
}

pub fn close_break_overlays(app: &AppHandle) {
    let state = app.state::<crate::AppState>();
    state.set_allow_break_close(true);
    state.set_preview(false);

    for (label, win) in app.webview_windows() {
        if label.starts_with("break-") {
            let _ = win.close();
        }
    }

    state.set_allow_break_close(false);
}
