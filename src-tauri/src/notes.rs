//! Pure Layer-0 "Thought Parking" scratchpad store (zero Tauri coupling).
//!
//! Persists up to 5 recent parked thoughts atomically in `notes.json` beside
//! `config.json` so users can offload their mental stack right before a break
//! and seamlessly pick up where they left off when work resumes.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_PARKED_NOTES: usize = 5;
pub const MAX_NOTE_CHARS: usize = 500;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NoteWindowMode {
    Trigger,
    Compose,
    Recall,
}

impl NoteWindowMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "trigger" => Some(Self::Trigger),
            "compose" => Some(Self::Compose),
            "recall" => Some(Self::Recall),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParkedNote {
    pub text: String,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct NoteStore {
    pub notes: Vec<ParkedNote>,
    pub pending_recall: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct NotesSnapshot {
    pub notes: Vec<ParkedNote>,
    pub pending_recall: bool,
    pub mode: NoteWindowMode,
}

impl NoteStore {
    /// Save a non-empty thought at the top of the recent list (capped at 5) and mark for post-break recall.
    pub fn push(&mut self, raw: &str, timestamp_ms: u64) -> bool {
        let cleaned: String = raw.trim().chars().take(MAX_NOTE_CHARS).collect();
        if cleaned.is_empty() {
            return false;
        }
        self.notes.insert(
            0,
            ParkedNote {
                text: cleaned,
                timestamp_ms,
            },
        );
        self.notes.truncate(MAX_PARKED_NOTES);
        self.pending_recall = true;
        true
    }

    pub fn dismiss_recall(&mut self) -> bool {
        if self.pending_recall {
            self.pending_recall = false;
            true
        } else {
            false
        }
    }
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn load_notes(path: &Path) -> NoteStore {
    match fs::read_to_string(path) {
        Ok(raw) => {
            let mut store = serde_json::from_str::<NoteStore>(&raw).unwrap_or_default();
            store.notes.truncate(MAX_PARKED_NOTES);
            store
        }
        Err(_) => NoteStore::default(),
    }
}

pub fn save_notes_atomic(path: &Path, store: &NoteStore) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create notes dir failed: {e}"))?;
    }
    let json = serde_json::to_string_pretty(store)
        .map_err(|e| format!("serialize notes failed: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("write temp notes failed: {e}"))?;
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path)
            .map_err(|e| format!("rename notes failed ({err}; retry {e})"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_notes_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("restpulse_notes_{tag}_{nanos}"))
            .join("notes.json")
    }

    #[test]
    fn push_trims_caps_at_five_and_persists_atomically() {
        let mut store = NoteStore::default();
        assert!(!store.push("   \n\t ", 100));
        assert!(!store.pending_recall);

        for i in 1..=7 {
            assert!(store.push(&format!("  step {i}  "), i * 1000));
        }
        assert_eq!(store.notes.len(), MAX_PARKED_NOTES);
        assert_eq!(store.notes[0].text, "step 7");
        assert_eq!(store.notes[4].text, "step 3");
        assert!(store.pending_recall);

        let path = temp_notes_path("roundtrip");
        save_notes_atomic(&path, &store).unwrap();
        let loaded = load_notes(&path);
        assert_eq!(loaded, store);

        assert!(store.dismiss_recall());
        assert!(!store.dismiss_recall());
        assert_eq!(NoteWindowMode::parse("COMPOSE"), Some(NoteWindowMode::Compose));
        assert_eq!(NoteWindowMode::parse("invalid"), None);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
