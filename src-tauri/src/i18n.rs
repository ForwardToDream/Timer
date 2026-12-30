use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Supported locales with English (`en`) as the primary/fallback language.
pub const SUPPORTED_LOCALES: &[&str] = &[
    "en", "de", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "ru", "tr", "vi", "zh-CN", "zh-TW",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayStrings {
    pub work: String,
    pub rest: String,
    pub paused: String,
    pub pause: String,
    pub resume: String,
    pub break_now: String,
    pub skip: String,
    pub reset: String,
    pub park_note: String,
    pub settings: String,
    pub quit: String,
    pub short_rest: String,
    pub short_pause: String,
}

/// Single source of truth: embedded directly from `ui/locales/*.json`.
fn raw_locale_json(code: &str) -> &'static str {
    match code {
        "de" => include_str!("../../ui/locales/de.json"),
        "es" => include_str!("../../ui/locales/es.json"),
        "fr" => include_str!("../../ui/locales/fr.json"),
        "it" => include_str!("../../ui/locales/it.json"),
        "ja" => include_str!("../../ui/locales/ja.json"),
        "ko" => include_str!("../../ui/locales/ko.json"),
        "nl" => include_str!("../../ui/locales/nl.json"),
        "pl" => include_str!("../../ui/locales/pl.json"),
        "pt" => include_str!("../../ui/locales/pt.json"),
        "ru" => include_str!("../../ui/locales/ru.json"),
        "tr" => include_str!("../../ui/locales/tr.json"),
        "vi" => include_str!("../../ui/locales/vi.json"),
        "zh-CN" => include_str!("../../ui/locales/zh-CN.json"),
        "zh-TW" => include_str!("../../ui/locales/zh-TW.json"),
        _ => include_str!("../../ui/locales/en.json"),
    }
}

fn bundle_cache() -> &'static HashMap<&'static str, TrayStrings> {
    static CACHE: OnceLock<HashMap<&'static str, TrayStrings>> = OnceLock::new();
    CACHE.get_or_init(|| {
        SUPPORTED_LOCALES
            .iter()
            .map(|&code| {
                let parsed: TrayStrings = serde_json::from_str(raw_locale_json(code))
                    .unwrap_or_else(|e| panic!("invalid locale JSON {code}: {e}"));
                (code, parsed)
            })
            .collect()
    })
}

/// Normalize an arbitrary locale tag (e.g. "de_DE.UTF-8", "en-US", "pt_BR") into a supported code.
pub fn normalize_locale(raw: &str) -> &'static str {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        return "en";
    }
    let base = trimmed
        .split(['.', '@'])
        .next()
        .unwrap_or("")
        .replace('_', "-")
        .to_ascii_lowercase();

    if base == "zh-tw"
        || base == "zh-hk"
        || base == "zh-mo"
        || base.starts_with("zh-hant")
    {
        return "zh-TW";
    }
    if base.starts_with("zh") {
        return "zh-CN";
    }

    let lang = base.split('-').next().unwrap_or("");
    match lang {
        "ja" => "ja",
        "ko" => "ko",
        "de" => "de",
        "fr" => "fr",
        "es" => "es",
        "pt" => "pt",
        "ru" => "ru",
        "it" => "it",
        "nl" => "nl",
        "pl" => "pl",
        "tr" => "tr",
        "vi" => "vi",
        _ => "en",
    }
}

/// Sanitize a user-configured locale value (`"auto"` or one of `SUPPORTED_LOCALES`).
pub fn sanitize_config_locale(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        return "auto".to_string();
    }
    normalize_locale(trimmed).to_string()
}

/// Detect the current OS locale without external crates.
pub fn detect_system_locale() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        if let Some(tag) = windows_locale() {
            return normalize_locale(&tag);
        }
    }

    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty()
                && !trimmed.eq_ignore_ascii_case("c")
                && !trimmed.eq_ignore_ascii_case("posix")
            {
                return normalize_locale(trimmed);
            }
        }
    }

    // macOS GUI apps launched from Finder/LaunchAgent often omit LANG/LC_ALL.
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleLocale"])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout);
                if !s.trim().is_empty() {
                    return normalize_locale(&s);
                }
            }
        }
    }

    "en"
}

#[cfg(target_os = "windows")]
fn windows_locale() -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
    }
    let mut buf = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if len > 1 {
        Some(String::from_utf16_lossy(&buf[..(len as usize - 1)]))
    } else {
        None
    }
}

pub fn resolve_locale(configured: &str) -> &'static str {
    let trimmed = configured.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        detect_system_locale()
    } else {
        normalize_locale(trimmed)
    }
}

pub fn tray_strings(locale: &str) -> &'static TrayStrings {
    let code = normalize_locale(locale);
    let cache = bundle_cache();
    cache.get(code).unwrap_or_else(|| &cache["en"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_all_locale_json_bundles_and_defaults_to_english() {
        assert_eq!(normalize_locale("en_US.UTF-8"), "en");
        assert_eq!(normalize_locale("zh_CN.UTF-8"), "zh-CN");
        assert_eq!(normalize_locale("zh-Hant-TW"), "zh-TW");
        assert_eq!(normalize_locale("zh_HK"), "zh-TW");
        assert_eq!(normalize_locale("ja_JP.UTF-8"), "ja");
        assert_eq!(normalize_locale("ko-KR"), "ko");
        assert_eq!(normalize_locale("pt_BR"), "pt");
        assert_eq!(normalize_locale("de-DE"), "de");
        assert_eq!(normalize_locale("unknown-XX"), "en");
        assert_eq!(sanitize_config_locale("auto"), "auto");
        assert_eq!(sanitize_config_locale("fr_FR"), "fr");

        // Verify every JSON file parses cleanly and contains all required keys
        for &code in SUPPORTED_LOCALES {
            let s = tray_strings(code);
            assert!(!s.work.is_empty(), "empty work in {code}");
            assert!(!s.rest.is_empty(), "empty rest in {code}");
            assert!(!s.settings.is_empty(), "empty settings in {code}");
            assert!(!s.quit.is_empty(), "empty quit in {code}");
        }
    }
}
