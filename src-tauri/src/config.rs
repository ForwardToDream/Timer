use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Auto,
    Light,
    Dark,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AppConfig {
    pub work_minutes: u32,
    pub break_minutes: u32,
    pub snooze_minutes: u32,
    pub strict_mode: bool,
    pub pre_break_notify_enabled: bool,
    pub pre_break_notify_secs: u32,
    pub micro_break_enabled: bool,
    pub breath_guide_enabled: bool,
    pub chime_enabled: bool,
    pub adaptive_luminance: bool,
    pub theme: ThemeMode,
    pub locale: String,
    pub autostart: bool,
    pub auto_check_updates: bool,
    pub custom_message: String,
    pub pill_position: Option<(i32, i32)>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            work_minutes: 30,
            break_minutes: 10,
            snooze_minutes: 5,
            strict_mode: false,
            pre_break_notify_enabled: true,
            pre_break_notify_secs: 30,
            micro_break_enabled: true,
            breath_guide_enabled: false,
            chime_enabled: true,
            adaptive_luminance: true,
            theme: ThemeMode::Auto,
            locale: "auto".to_string(),
            autostart: true,
            auto_check_updates: true,
            custom_message: String::new(),
            pill_position: None,
        }
    }
}

impl AppConfig {
    /// Clamp numeric settings to safe, sensible bounds and trim custom message.
    pub fn validated(mut self) -> Self {
        self.work_minutes = self.work_minutes.clamp(1, 180);
        self.break_minutes = self.break_minutes.clamp(1, 60);
        self.snooze_minutes = self.snooze_minutes.clamp(1, 30);
        self.pre_break_notify_secs = self.pre_break_notify_secs.clamp(10, 300);
        self.locale = crate::i18n::sanitize_config_locale(&self.locale);
        self.custom_message = self.custom_message.trim().chars().take(120).collect();
        self
    }
}

/// Load config from `path`, or create defaults if missing. Returns `(config, is_first_run)`.
pub fn load_or_init(path: &Path) -> (AppConfig, bool) {
    match fs::read_to_string(path) {
        Ok(raw) => {
            let parsed = serde_json::from_str::<AppConfig>(&raw)
                .unwrap_or_default()
                .validated();
            (parsed, false)
        }
        Err(_) => {
            let cfg = AppConfig::default();
            let _ = save_atomic(path, &cfg);
            (cfg, true)
        }
    }
}

/// Atomically persist config JSON by writing to a sibling `.tmp` file then renaming.
pub fn save_atomic(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create config dir failed: {e}"))?;
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("serialize config failed: {e}"))?;
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, json).map_err(|e| format!("write temp config failed: {e}"))?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        // On Windows, fs::rename replaces existing files on modern Rust,
        // but fallback to remove+rename if needed.
        let _ = fs::remove_file(path);
        fs::rename(&tmp_path, path)
            .map_err(|e| format!("rename config failed ({err}; retry {e})"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_config_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("restpulse_test_{tag}_{nanos}"))
            .join("config.json")
    }

    #[test]
    fn defaults_and_clamping() {
        let def = AppConfig::default();
        assert_eq!(def.work_minutes, 30);
        assert_eq!(def.break_minutes, 10);
        assert_eq!(def.snooze_minutes, 5);
        assert!(!def.strict_mode);
        assert!(def.pre_break_notify_enabled);
        assert_eq!(def.pre_break_notify_secs, 30);
        assert_eq!(def.theme, ThemeMode::Auto);
        assert!(def.autostart);

        let extreme = AppConfig {
            work_minutes: 0,
            break_minutes: 999,
            snooze_minutes: 0,
            pre_break_notify_secs: 2,
            custom_message: "  Drink water, rest eyes  ".to_string(),
            ..Default::default()
        }
        .validated();
        assert_eq!(extreme.work_minutes, 1);
        assert_eq!(extreme.break_minutes, 60);
        assert_eq!(extreme.snooze_minutes, 1);
        assert_eq!(extreme.pre_break_notify_secs, 10);
        assert_eq!(extreme.custom_message, "Drink water, rest eyes");
    }

    #[test]
    fn roundtrip_and_partial_json_fallback() {
        let path = temp_config_path("roundtrip");
        let (cfg, first_run) = load_or_init(&path);
        assert!(first_run);
        assert_eq!(cfg, AppConfig::default());
        assert!(path.exists());

        // Write partial JSON missing newer fields
        fs::write(&path, r#"{"work_minutes": 45, "theme": "dark", "pill_position": [1280, 920]}"#).unwrap();
        let (loaded, first_run_2) = load_or_init(&path);
        assert!(!first_run_2);
        assert_eq!(loaded.work_minutes, 45);
        assert_eq!(loaded.break_minutes, 10);
        assert_eq!(loaded.theme, ThemeMode::Dark);
        assert!(loaded.autostart);
        assert_eq!(loaded.pill_position, Some((1280, 920)));

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
