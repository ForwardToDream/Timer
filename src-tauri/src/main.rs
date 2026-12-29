#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
fn configure_linux_display_backend() {
    // Route Linux desktop sessions through X11/XWayland whenever an X display is
    // available (e.g. GNOME/KDE Wayland with XWayland) so floating overlays honor
    // exact corner positioning, always-on-top, taskbar/dock hiding, and XFixes
    // click-through. Respects explicit user overrides and falls back cleanly on
    // pure Wayland sessions without XWayland.
    if std::env::var_os("GDK_BACKEND").is_none()
        && std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
    {
        // SAFETY: called once at process entry before spawning threads or initializing GTK.
        unsafe {
            std::env::set_var("GDK_BACKEND", "x11");
            // Prevent transparent XWayland WebKitGTK overlays from rendering opaque black corners.
            if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
                std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
            }
        }
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    configure_linux_display_backend();

    restpulse_lib::run();
}
