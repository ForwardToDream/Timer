//! Pure Layer-0 persistent scratchpad store (zero Tauri coupling).
//!
//! Persists the single active scratchpad (`current`) plus up to 5 recently
//! cleared entries (`history`) atomically in `notes.json` beside `config.json`.
//! Legacy v0.3.4 `notes.json` files (`notes` + `pending_recall`) are migrated
//! transparently on load.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_HISTORY_NOTES: usize = 5;
pub const MAX_NOTE_CHARS: usize = 2000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParkedNote {
    pub text: String,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct NoteStore {
    pub current: String,
    pub updated_at_ms: u64,
    pub history: Vec<ParkedNote>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct NotesSnapshot {
    pub current: String,
    pub updated_at_ms: u64,
    pub has_content: bool,
    pub history: Vec<ParkedNote>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct LegacyNoteStore {
    notes: Vec<ParkedNote>,
    pending_recall: bool,
}

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    raw.chars().take(max_chars).collect()
}

impl NoteStore {
    pub fn has_content(&self) -> bool {
        !self.current.trim().is_empty()
    }

    pub fn snapshot(&self) -> NotesSnapshot {
        NotesSnapshot {
            current: self.current.clone(),
            updated_at_ms: self.updated_at_ms,
            has_content: self.has_content(),
            history: self.history.clone(),
        }
    }

    /// Update the persistent scratchpad text verbatim (preserving whitespace while typing).
    /// Returns `true` when the stored text actually changed.
    pub fn set_current(&mut self, raw: &str, timestamp_ms: u64) -> bool {
        let next = truncate_chars(raw, MAX_NOTE_CHARS);
        if self.current == next {
            return false;
        }
        self.current = next;
        self.updated_at_ms = if self.has_content() { timestamp_ms } else { 0 };
        true
    }

    /// Clear the active scratchpad, archiving non-empty content into recent history
    /// (capped at `MAX_HISTORY_NOTES`) so accidental clears remain recoverable.
    pub fn clear_current(&mut self, timestamp_ms: u64) -> bool {
        if self.current.is_empty() {
            return false;
        }
        let trimmed = self.current.trim();
        if !trimmed.is_empty() {
            let entry_ts = if self.updated_at_ms > 0 {
                self.updated_at_ms
            } else {
                timestamp_ms
            };
            self.push_history(trimmed.to_string(), entry_ts);
        }
        self.current.clear();
        self.updated_at_ms = 0;
        true
    }

    /// Restore a history item into the active scratchpad, stashing any distinct
    /// non-empty current text into history so nothing is lost.
    pub fn restore_history(&mut self, index: usize, timestamp_ms: u64) -> bool {
        if index >= self.history.len() {
            return false;
        }
        let restored = self.history.remove(index);
        let prev_trimmed = self.current.trim().to_string();
        if !prev_trimmed.is_empty() && prev_trimmed != restored.text {
            let prev_ts = if self.updated_at_ms > 0 {
                self.updated_at_ms
            } else {
                timestamp_ms
            };
            self.push_history(prev_trimmed, prev_ts);
        }
        self.current = truncate_chars(&restored.text, MAX_NOTE_CHARS);
        self.updated_at_ms = timestamp_ms;
        true
    }

    fn push_history(&mut self, text: String, timestamp_ms: u64) {
        if self.history.first().map(|h| h.text.as_str()) == Some(text.as_str()) {
            return;
        }
        self.history.retain(|h| h.text != text);
        self.history.insert(0, ParkedNote { text, timestamp_ms });
        self.history.truncate(MAX_HISTORY_NOTES);
    }

    fn normalize(&mut self) {
        self.current = truncate_chars(&self.current, MAX_NOTE_CHARS);
        if !self.has_content() {
            self.updated_at_ms = 0;
        }
        for item in &mut self.history {
            item.text = truncate_chars(item.text.trim(), MAX_NOTE_CHARS);
        }
        self.history.retain(|item| !item.text.is_empty());
        self.history.truncate(MAX_HISTORY_NOTES);
    }
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn parse_notes_json(raw: &str) -> NoteStore {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return NoteStore::default();
    };
    let Some(obj) = val.as_object() else {
        return NoteStore::default();
    };

    let mut store = if obj.contains_key("current") || obj.contains_key("history") {
        serde_json::from_value::<NoteStore>(val).unwrap_or_default()
    } else if obj.contains_key("notes") {
        let legacy = serde_json::from_value::<LegacyNoteStore>(val).unwrap_or_default();
        let mut iter = legacy.notes.into_iter();
        if legacy.pending_recall {
            if let Some(first) = iter.next() {
                NoteStore {
                    current: first.text,
                    updated_at_ms: first.timestamp_ms,
                    history: iter.collect(),
                }
            } else {
                NoteStore::default()
            }
        } else {
            NoteStore {
                current: String::new(),
                updated_at_ms: 0,
                history: iter.collect(),
            }
        }
    } else {
        NoteStore::default()
    };

    store.normalize();
    store
}

pub fn load_notes(path: &Path) -> NoteStore {
    match fs::read_to_string(path) {
        Ok(raw) => parse_notes_json(&raw),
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
    fn scratchpad_autosave_clear_restore_and_roundtrip() {
        let mut store = NoteStore::default();
        assert!(!store.has_content());
        assert!(!store.clear_current(100));

        // Whitespace-only preserves text but does not count as non-empty content
        assert!(store.set_current("   \n ", 100));
        assert!(!store.has_content());
        assert!(!store.set_current("   \n ", 200));

        // Preserves trailing spaces/newlines while typing
        assert!(store.set_current("step 1\nnext ", 300));
        assert!(store.has_content());
        assert_eq!(store.current, "step 1\nnext ");
        assert_eq!(store.updated_at_ms, 300);

        // Clearing archives trimmed text to history and caps history at 5
        for i in 1..=7 {
            assert!(store.set_current(&format!("  thought {i}  "), i * 1000));
            assert!(store.clear_current(i * 1000 + 50));
        }
        assert!(!store.has_content());
        assert_eq!(store.history.len(), MAX_HISTORY_NOTES);
        assert_eq!(store.history[0].text, "thought 7");
        assert_eq!(store.history[4].text, "thought 3");

        // Restore stashes current non-empty draft before replacing
        assert!(store.set_current("active draft", 9000));
        assert!(store.restore_history(1, 9500));
        assert_eq!(store.current, "thought 6");
        assert_eq!(store.history[0].text, "active draft");
        assert!(!store.restore_history(99, 9600));

        let path = temp_notes_path("roundtrip");
        save_notes_atomic(&path, &store).unwrap();
        let loaded = load_notes(&path);
        assert_eq!(loaded, store);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn migrates_legacy_notes_json_cleanly() {
        let pending = r#"{
            "notes": [
                { "text": "Finish PR review", "timestamp_ms": 1000 },
                { "text": "Check CI logs", "timestamp_ms": 900 }
            ],
            "pending_recall": true
        }"#;
        let migrated = parse_notes_json(pending);
        assert_eq!(migrated.current, "Finish PR review");
        assert_eq!(migrated.updated_at_ms, 1000);
        assert_eq!(migrated.history.len(), 1);
        assert_eq!(migrated.history[0].text, "Check CI logs");

        let dismissed = r#"{
            "notes": [
                { "text": "Older note", "timestamp_ms": 800 }
            ],
            "pending_recall": false
        }"#;
        let migrated_old = parse_notes_json(dismissed);
        assert!(!migrated_old.has_content());
        assert_eq!(migrated_old.history.len(), 1);
        assert_eq!(migrated_old.history[0].text, "Older note");
    }
}
