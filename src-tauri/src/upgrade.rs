//! Pure cross-platform upgrade detection helpers (Layer 0, zero Tauri coupling).
//!
//! 1. `ExeFingerprint` snapshots the running executable's metadata at boot so a
//!    long-lived tray daemon can detect in-place / unlink-replace package upgrades
//!    (`apt`, `dnf`, `pacman`, installers) and hand off cleanly via `app.restart()`.
//! 2. `check_version_upgraded` tracks the last-run app version beside `config.json`
//!    so upgraded binaries clear stale WebView asset caches once on first launch.

use std::fs;
#[cfg(windows)]
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct ExeFingerprint {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    ino: u64,
    #[cfg(windows)]
    header: Option<Vec<u8>>,
}

// Windows can preserve timestamps across a same-size replacement. Sample the
// executable header instead of reading the entire binary on every check.
#[cfg(windows)]
fn executable_header(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path).ok()?.take(4096).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

impl ExeFingerprint {
    pub fn capture(path: PathBuf) -> Option<Self> {
        let meta = fs::metadata(&path).ok()?;
        Some(Self {
            #[cfg(windows)]
            header: executable_header(&path),
            path,
            len: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            ino: std::os::unix::fs::MetadataExt::ino(&meta),
        })
    }

    /// Returns `true` when the executable on disk has been replaced since startup.
    pub fn has_binary_changed(&self) -> bool {
        let Ok(meta) = fs::metadata(&self.path) else {
            return false;
        };
        if meta.len() != self.len || meta.modified().ok() != self.modified {
            return true;
        }
        #[cfg(unix)]
        if std::os::unix::fs::MetadataExt::ino(&meta) != self.ino {
            return true;
        }
        #[cfg(windows)]
        if let (Some(before), Some(after)) = (&self.header, executable_header(&self.path)) {
            return *before != after;
        }
        false
    }
}

/// Persist `current_version` to `version_file`. Returns `true` only when upgrading
/// from a different previously recorded version (not on initial install or same version).
pub fn check_version_upgraded(version_file: &Path, current_version: &str) -> bool {
    let prev = fs::read_to_string(version_file).ok();
    let prev_trimmed = prev.as_deref().map(str::trim).filter(|s| !s.is_empty());

    if prev_trimmed == Some(current_version) {
        return false;
    }

    if let Some(parent) = version_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(version_file, current_version);

    prev_trimmed.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("restpulse_upgrade_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detects_binary_replacement_via_unlink_rename() {
        let dir = temp_dir("exe");
        let bin = dir.join("restpulse");
        fs::write(&bin, b"v0.2.6-binary").unwrap();

        let fp = ExeFingerprint::capture(bin.clone()).unwrap();
        assert!(!fp.has_binary_changed());

        // Simulate dpkg/apt atomic unlink + rename upgrade with identical length
        let new_bin = dir.join("restpulse.dpkg-new");
        fs::write(&new_bin, b"v0.2.7-binary").unwrap();
        let original_time = fs::metadata(&bin).unwrap().modified().unwrap();
        fs::OpenOptions::new().write(true).open(&new_bin).unwrap()
            .set_times(fs::FileTimes::new().set_modified(original_time)).unwrap();
        fs::rename(&new_bin, &bin).unwrap();
        assert!(fp.has_binary_changed());

        // Missing file (mid-uninstall) returns false rather than triggering restart loop
        fs::remove_file(&bin).unwrap();
        assert!(!fp.has_binary_changed());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn version_marker_triggers_cache_clear_only_on_upgrade() {
        let dir = temp_dir("ver");
        let marker = dir.join("version.txt");

        // Fresh install: records version, no stale cache to clear
        assert!(!check_version_upgraded(&marker, "0.2.6"));
        // Same version relaunch: no clear needed
        assert!(!check_version_upgraded(&marker, "0.2.6"));
        // Upgraded version: triggers one-shot cache clear
        assert!(check_version_upgraded(&marker, "0.2.7"));
        // Subsequent launch on new version: already cleared
        assert!(!check_version_upgraded(&marker, "0.2.7"));

        let _ = fs::remove_dir_all(&dir);
    }
}
