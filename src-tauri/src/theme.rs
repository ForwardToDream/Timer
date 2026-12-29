use crate::config::ThemeMode;

pub fn resolve_is_dark(mode: ThemeMode, system_dark: bool) -> bool {
    match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::Auto => system_dark,
    }
}

pub fn resolve_theme_name(mode: ThemeMode, system_dark: bool) -> &'static str {
    if resolve_is_dark(mode, system_dark) {
        "dark"
    } else {
        "light"
    }
}

/// Resolve dark/light for the break overlay taking pre-break screen luminance into account
/// when `mode == Auto` (e.g. a dark IDE on a light OS stays dark to prevent pupil shock).
pub fn resolve_break_is_dark(
    mode: ThemeMode,
    ambient_luminance: Option<f32>,
    system_dark: bool,
) -> bool {
    match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::Auto => {
            if let Some(lum) = ambient_luminance {
                if lum < 0.36 {
                    return true;
                }
                if lum >= 0.62 {
                    return false;
                }
            }
            system_dark
        }
    }
}

pub fn resolve_break_theme_name(
    mode: ThemeMode,
    ambient_luminance: Option<f32>,
    system_dark: bool,
) -> &'static str {
    if resolve_break_is_dark(mode, ambient_luminance, system_dark) {
        "dark"
    } else {
        "light"
    }
}

/// Native window backing RGBA matching the Komorebi / Washi surfaces so windows
/// never flash stark white before the first webview frame paints.
pub fn settings_bg_rgba(dark: bool) -> (u8, u8, u8, u8) {
    if dark {
        (16, 18, 16, 255) // #101210
    } else {
        (244, 241, 234, 255) // #f4f1ea
    }
}

pub fn break_bg_rgba(dark: bool) -> (u8, u8, u8, u8) {
    if dark {
        (13, 19, 16, 255) // #0d1310
    } else {
        (241, 236, 224, 255) // #f1ece0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_theme_modes_resolve_deterministically() {
        assert!(resolve_is_dark(ThemeMode::Dark, false));
        assert!(!resolve_is_dark(ThemeMode::Light, true));
        assert!(resolve_is_dark(ThemeMode::Auto, true));
        assert!(!resolve_is_dark(ThemeMode::Auto, false));
        assert_eq!(resolve_theme_name(ThemeMode::Dark, false), "dark");
        assert_eq!(resolve_theme_name(ThemeMode::Light, true), "light");
    }

    #[test]
    fn backing_colors_are_opaque() {
        assert_eq!(settings_bg_rgba(true).3, 255);
        assert_eq!(settings_bg_rgba(false).3, 255);
        assert_eq!(break_bg_rgba(true).3, 255);
        assert_eq!(break_bg_rgba(false).3, 255);
    }

    #[test]
    fn break_theme_adapts_to_ambient_luminance_in_auto_mode() {
        assert!(resolve_break_is_dark(ThemeMode::Auto, Some(0.12), false));
        assert!(!resolve_break_is_dark(ThemeMode::Auto, Some(0.84), true));
        assert!(resolve_break_is_dark(ThemeMode::Auto, Some(0.50), true));
        // Explicit user choice always takes priority
        assert!(resolve_break_is_dark(ThemeMode::Dark, Some(0.95), false));
        assert!(!resolve_break_is_dark(ThemeMode::Light, Some(0.05), true));
    }
}
