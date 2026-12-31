//! Pure Layer-0 OS-native package installer and external URL launcher (zero Tauri coupling).
//!
//! Handles platform-specific update execution cleanly and safely:
//! - Windows: writes a pure-ASCII temporary `.cmd` helper and passes paths via UTF-16
//!   environment variables so spaces, `&`, `(`, `)`, `%`, `!`, Unicode, and `\\?\`
//!   verbatim prefixes never trigger `cmd /C` quote-escaping bugs.
//! - macOS: mounts `.dmg` (or extracts `.app.tar.gz`) with RAII detach/cleanup, stages
//!   into a sibling path on the same volume, swaps atomically with rollback, and keeps
//!   the package intact if falling back to `open`.
//! - Linux: atomic AppImage swap or `pkexec` native package upgrade.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static UNIQUE_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn next_unique_suffix() -> String {
    let seq = UNIQUE_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{}-{seq}", std::process::id())
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub enum InstallTarget {
    WindowsNsis,
    MacosDmg,
    LinuxAppImage(PathBuf),
    LinuxDeb,
    LinuxRpm,
    LinuxArch,
    ExternalOnly,
}

impl InstallTarget {
    pub fn can_auto_install(&self) -> bool {
        !matches!(self, Self::ExternalOnly)
    }

    pub fn requires_elevation(&self) -> bool {
        matches!(self, Self::LinuxDeb | Self::LinuxRpm | Self::LinuxArch)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum InstallOutcome {
    RestartNow,
    ExitForInstaller,
    OpenedExternal,
}

#[cfg(target_os = "linux")]
fn command_exists(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(bin).is_file()))
        .unwrap_or(false)
}

/// Detect the active OS/distro installation layout to pick the matching small package.
pub fn detect_install_target() -> InstallTarget {
    #[cfg(target_os = "windows")]
    {
        if cfg!(target_arch = "x86_64") {
            return InstallTarget::WindowsNsis;
        }
        return InstallTarget::ExternalOnly;
    }

    #[cfg(target_os = "macos")]
    {
        return InstallTarget::MacosDmg;
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(appimage) = std::env::var("APPIMAGE") {
            let trimmed = appimage.trim();
            if !trimmed.is_empty() {
                return InstallTarget::LinuxAppImage(PathBuf::from(trimmed));
            }
        }
        if !cfg!(target_arch = "x86_64") || !command_exists("pkexec") {
            return InstallTarget::ExternalOnly;
        }
        if command_exists("pacman") {
            return InstallTarget::LinuxArch;
        }
        if command_exists("dpkg") {
            return InstallTarget::LinuxDeb;
        }
        if command_exists("dnf") || command_exists("rpm") {
            return InstallTarget::LinuxRpm;
        }
        InstallTarget::ExternalOnly
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        InstallTarget::ExternalOnly
    }
}

/// Validate an external HTTP(S) URL or existing local file path before launching.
pub fn validate_external_url(raw: &str) -> Result<&str, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| b == 0 || b == b'\r' || b == b'\n')
    {
        return Err("invalid external url".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://")
        || lower.starts_with("http://")
        || Path::new(trimmed).exists()
    {
        Ok(trimmed)
    } else {
        Err("unsupported external url scheme".to_string())
    }
}

/// Open an external HTTPS URL or local package file using the host OS default handler.
pub fn open_external_url(url: &str) -> Result<(), String> {
    let valid = validate_external_url(url)?;

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Stdio;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Avoid `cmd /C start` so URLs with `&`, `%`, or spaces are never shell-parsed.
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", valid])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("open url failed: {e}"))?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(valid)
            .spawn()
            .map_err(|e| format!("open url failed: {e}"))?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(valid)
            .spawn()
            .map_err(|e| format!("open url failed: {e}"))?;
        return Ok(());
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = valid;
        Err("unsupported OS".to_string())
    }
}

/// Install a verified downloaded package according to `target`.
pub fn install_downloaded_package(
    pkg_path: &Path,
    target: &InstallTarget,
    current_exe: Option<&Path>,
) -> Result<InstallOutcome, String> {
    if !pkg_path.is_file() {
        return Err("downloaded package missing".to_string());
    }

    match target {
        InstallTarget::WindowsNsis => install_windows(pkg_path, current_exe),
        InstallTarget::MacosDmg => install_macos(pkg_path, current_exe),
        InstallTarget::LinuxAppImage(dest) => install_linux_appimage(pkg_path, dest),
        InstallTarget::LinuxDeb => install_linux_pkg(pkg_path, "deb"),
        InstallTarget::LinuxRpm => install_linux_pkg(pkg_path, "rpm"),
        InstallTarget::LinuxArch => install_linux_pkg(pkg_path, "arch"),
        InstallTarget::ExternalOnly => Err("automatic install unsupported on this target".into()),
    }
}

// ---------------------------------------------------------------------------
// Windows installer plan & execution
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsUpdatePlan {
    pub script_contents: String,
    pub env: Vec<(&'static str, String)>,
}

/// Strip Windows extended-length verbatim prefixes (`\\?\` / `\\?\UNC\`) and reject
/// characters that are invalid in Windows paths and unsafe in batch commands.
pub fn normalize_windows_path_str(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty Windows path".to_string());
    }
    if trimmed
        .bytes()
        .any(|b| b == 0 || b == b'\r' || b == b'\n' || b == b'"')
    {
        return Err("invalid control or quote character in Windows path".to_string());
    }
    if let Some(unc) = trimmed
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| trimmed.strip_prefix(r"\\?\unc\"))
    {
        return Ok(format!(r"\\{unc}"));
    }
    if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        return Ok(rest.to_string());
    }
    Ok(trimmed.to_string())
}

fn windows_parent_dir(path: &str) -> Option<String> {
    let idx = path.rfind(['\\', '/'])?;
    if idx == 0 {
        return None;
    }
    let parent = &path[..idx];
    // Preserve drive root as `C:\` instead of bare `C:`.
    if parent.len() == 2 && parent.as_bytes()[1] == b':' {
        Some(format!("{parent}\\"))
    } else {
        Some(parent.to_string())
    }
}

/// Build a pure-ASCII Windows `.cmd` script and UTF-16 environment bindings so
/// paths with spaces, `&`, `(`, `)`, `%`, `!`, Unicode, or `\\?\` work reliably.
pub fn build_windows_update_plan(
    pkg_raw: &str,
    current_exe_raw: Option<&str>,
    wait_pid: Option<u32>,
) -> Result<WindowsUpdatePlan, String> {
    let pkg = normalize_windows_path_str(pkg_raw)?;
    let is_msi = pkg.to_ascii_lowercase().ends_with(".msi");
    let pkg_dir = windows_parent_dir(&pkg);

    let mut env = vec![("RESTPULSE_UPD_PKG", pkg)];
    if let Some(dir) = pkg_dir {
        env.push(("RESTPULSE_UPD_DIR", dir));
    }

    let mut has_exe = false;
    let mut has_exe_dir = false;
    if let Some(exe_raw) = current_exe_raw {
        let exe = normalize_windows_path_str(exe_raw)?;
        if let Some(dir) = windows_parent_dir(&exe) {
            env.push(("RESTPULSE_UPD_EXE_DIR", dir));
            has_exe_dir = true;
        }
        env.push(("RESTPULSE_UPD_EXE", exe));
        has_exe = true;
    }

    let mut lines: Vec<String> = vec![
        "@echo off".into(),
        "setlocal DisableDelayedExpansion".into(),
        "cd /d \"%TEMP%\" >nul 2>&1".into(),
    ];

    if let Some(pid) = wait_pid {
        lines.push("set /a WAIT_TRIES=0".into());
        lines.push(":wait_exit".into());
        lines.push(format!(
            "tasklist /FI \"PID eq {pid}\" /FO CSV /NH 2>nul | findstr /L /C:\",\\\"{pid}\\\",\" >nul"
        ));
        lines.push("if errorlevel 1 goto after_wait".into());
        lines.push("set /a WAIT_TRIES+=1".into());
        lines.push("if %WAIT_TRIES% GEQ 30 goto after_wait".into());
        lines.push("ping -n 2 127.0.0.1 >nul".into());
        lines.push("goto wait_exit".into());
        lines.push(":after_wait".into());
        // Brief settle window so child WebView2 handles release install-dir locks.
        lines.push("ping -n 2 127.0.0.1 >nul".into());
    }

    lines.push("set \"INSTALL_RC=1\"".into());
    lines.push("if not exist \"%RESTPULSE_UPD_PKG%\" goto cleanup".into());
    if is_msi {
        lines.push(
            "start \"\" /wait msiexec /i \"%RESTPULSE_UPD_PKG%\" /passive /norestart".into(),
        );
    } else {
        lines.push("start \"\" /wait \"%RESTPULSE_UPD_PKG%\" /S".into());
    }
    lines.push("set \"INSTALL_RC=%ERRORLEVEL%\"".into());

    if has_exe {
        if has_exe_dir {
            lines.push(
                "if exist \"%RESTPULSE_UPD_EXE%\" start \"\" /D \"%RESTPULSE_UPD_EXE_DIR%\" \"%RESTPULSE_UPD_EXE%\"".into(),
            );
        } else {
            lines.push("if exist \"%RESTPULSE_UPD_EXE%\" start \"\" \"%RESTPULSE_UPD_EXE%\"".into());
        }
    }

    lines.push(":cleanup".into());
    lines.push("if \"%INSTALL_RC%\"==\"0\" del /f /q \"%RESTPULSE_UPD_PKG%\" >nul 2>&1".into());
    lines.push(
        "(goto) 2>nul & del /f /q \"%~f0\" >nul 2>&1 & if defined RESTPULSE_UPD_DIR rmdir \"%RESTPULSE_UPD_DIR%\" >nul 2>&1".into(),
    );

    Ok(WindowsUpdatePlan {
        script_contents: format!("{}\r\n", lines.join("\r\n")),
        env,
    })
}

#[cfg(target_os = "windows")]
pub fn install_windows_with_pid(
    pkg_path: &Path,
    current_exe: Option<&Path>,
    wait_pid: Option<u32>,
) -> Result<InstallOutcome, String> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    let pkg_str = pkg_path.to_string_lossy();
    let exe_str = current_exe.map(|p| p.to_string_lossy().into_owned());
    let plan = build_windows_update_plan(&pkg_str, exe_str.as_deref(), wait_pid)?;

    let script_dir = pkg_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    let script_path = script_dir.join(format!("restpulse-install-{}.cmd", next_unique_suffix()));
    fs::write(&script_path, plan.script_contents.as_bytes())
        .map_err(|e| format!("write Windows update script failed: {e}"))?;

    let script_norm = normalize_windows_path_str(&script_path.to_string_lossy())?;
    let mut cmd = Command::new("cmd");
    cmd.arg("/D")
        .arg("/C")
        // Outer quotes are stripped by cmd /C; inner quotes protect the single-expanded env var.
        .raw_arg("\"\"%RESTPULSE_UPD_SCRIPT%\"\"")
        .env("RESTPULSE_UPD_SCRIPT", &script_norm)
        .env_remove("RESTPULSE_UPD_PKG")
        .env_remove("RESTPULSE_UPD_DIR")
        .env_remove("RESTPULSE_UPD_EXE")
        .env_remove("RESTPULSE_UPD_EXE_DIR")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);

    for (key, val) in &plan.env {
        cmd.env(key, val);
    }

    if let Err(err) = cmd.spawn() {
        let _ = fs::remove_file(&script_path);
        return Err(format!("launch Windows installer failed: {err}"));
    }
    Ok(InstallOutcome::ExitForInstaller)
}

#[cfg(target_os = "windows")]
fn install_windows(pkg_path: &Path, current_exe: Option<&Path>) -> Result<InstallOutcome, String> {
    install_windows_with_pid(pkg_path, current_exe, Some(std::process::id()))
}

#[cfg(not(target_os = "windows"))]
fn install_windows(_pkg_path: &Path, _current_exe: Option<&Path>) -> Result<InstallOutcome, String> {
    Err("Windows installer only available on Windows".into())
}

// ---------------------------------------------------------------------------
// macOS installer helpers & execution
// ---------------------------------------------------------------------------

/// Resolve the enclosing `.app` bundle when `current_exe` runs from `<Name>.app/Contents/...`.
pub fn macos_app_bundle_from_exe(current_exe: &Path) -> Option<PathBuf> {
    current_exe
        .ancestors()
        .find(|candidate| {
            candidate
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("app"))
                && current_exe.starts_with(candidate.join("Contents"))
        })
        .map(Path::to_path_buf)
}

fn is_valid_app_bundle_dir(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    meta.file_type().is_dir()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        && path.join("Contents").join("Info.plist").is_file()
}

fn pick_preferred_bundle(mut candidates: Vec<PathBuf>, preferred_name: Option<&OsStr>) -> Option<PathBuf> {
    if candidates.is_empty() {
        return None;
    }
    candidates.sort();
    if let Some(pref) = preferred_name {
        let pref_lower = pref.to_string_lossy().to_ascii_lowercase();
        if let Some(pos) = candidates.iter().position(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase() == pref_lower)
                .unwrap_or(false)
        }) {
            return Some(candidates.swap_remove(pos));
        }
    }
    Some(candidates.remove(0))
}

/// Find a valid `.app` bundle at the top level of `root` (or one directory deeper).
pub fn find_app_bundle_in_dir(root: &Path, preferred_name: Option<&OsStr>) -> Option<PathBuf> {
    let entries = fs::read_dir(root).ok()?;
    let mut top_level = Vec::new();
    let mut subdirs = Vec::new();

    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        if is_valid_app_bundle_dir(&path) {
            top_level.push(path);
        } else if fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_dir())
            .unwrap_or(false)
        {
            subdirs.push(path);
        }
    }

    if let Some(found) = pick_preferred_bundle(top_level, preferred_name) {
        return Some(found);
    }

    let mut nested = Vec::new();
    for dir in subdirs {
        let Ok(children) = fs::read_dir(dir) else {
            continue;
        };
        for entry in children.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            if is_valid_app_bundle_dir(&path) {
                nested.push(path);
            }
        }
    }
    pick_preferred_bundle(nested, preferred_name)
}

/// Atomically replace `target` with `staged` using `backup` for rollback on failure.
pub fn swap_directory_atomic(staged: &Path, target: &Path, backup: &Path) -> Result<(), String> {
    if !staged.is_dir() {
        return Err("staged bundle missing".to_string());
    }
    fs::rename(target, backup).map_err(|e| format!("backup existing bundle failed: {e}"))?;
    if let Err(err) = fs::rename(staged, target) {
        let _ = fs::rename(backup, target);
        return Err(format!("activate staged bundle failed: {err}"));
    }
    let _ = fs::remove_dir_all(backup);
    Ok(())
}

#[cfg(target_os = "macos")]
struct DmgMountGuard {
    mount_dir: PathBuf,
    mounted: bool,
}

#[cfg(target_os = "macos")]
impl Drop for DmgMountGuard {
    fn drop(&mut self) {
        if self.mounted {
            let detached = Command::new("hdiutil")
                .args(["detach", "-quiet"])
                .arg(&self.mount_dir)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !detached {
                let _ = Command::new("hdiutil")
                    .args(["detach", "-quiet", "-force"])
                    .arg(&self.mount_dir)
                    .status();
            }
        }
        let _ = fs::remove_dir(&self.mount_dir);
    }
}

#[cfg(target_os = "macos")]
struct TempDirGuard(PathBuf);

#[cfg(target_os = "macos")]
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(target_os = "macos")]
fn replace_macos_app_bundle(
    source_app: &Path,
    target_bundle: &Path,
    expected_exe_rel: Option<&Path>,
) -> Result<(), String> {
    let parent = target_bundle
        .parent()
        .ok_or_else(|| "target .app bundle has no parent directory".to_string())?;
    let name = target_bundle
        .file_name()
        .ok_or_else(|| "target .app bundle has no filename".to_string())?
        .to_string_lossy();
    let suffix = next_unique_suffix();
    let staged = parent.join(format!(".{name}.new.{suffix}"));
    let backup = parent.join(format!(".{name}.bak.{suffix}"));

    let ditto_ok = Command::new("ditto")
        .arg(source_app)
        .arg(&staged)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ditto_ok {
        let _ = fs::remove_dir_all(&staged);
        return Err("ditto copy to staging bundle failed".to_string());
    }

    let _ = Command::new("xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(&staged)
        .status();

    let valid_plist = staged.join("Contents").join("Info.plist").is_file();
    let valid_exe = expected_exe_rel
        .map(|rel| staged.join(rel).is_file())
        .unwrap_or(true);
    if !valid_plist || !valid_exe {
        let _ = fs::remove_dir_all(&staged);
        return Err("staged .app bundle is missing Info.plist or executable".to_string());
    }

    if let Err(err) = swap_directory_atomic(&staged, target_bundle, &backup) {
        let _ = fs::remove_dir_all(&staged);
        return Err(err);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn install_macos_in_place(
    pkg_path: &Path,
    current_exe: Option<&Path>,
) -> Result<(), String> {
    let exe = current_exe.ok_or_else(|| "current executable path unavailable".to_string())?;
    let bundle_path = macos_app_bundle_from_exe(exe)
        .ok_or_else(|| "running binary is not inside a .app bundle".to_string())?;
    let expected_exe_rel = exe.strip_prefix(&bundle_path).ok();

    let work_base = pkg_path.parent().unwrap_or_else(|| Path::new("/tmp"));
    let suffix = next_unique_suffix();
    let lower_name = pkg_path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    if lower_name.ends_with(".tar.gz") || lower_name.ends_with(".tgz") {
        let extract_dir = work_base.join(format!("extract-{suffix}"));
        fs::create_dir_all(&extract_dir)
            .map_err(|e| format!("create extract dir failed: {e}"))?;
        let _guard = TempDirGuard(extract_dir.clone());
        let ok = Command::new("tar")
            .args(["-xzf"])
            .arg(pkg_path)
            .arg("-C")
            .arg(&extract_dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            return Err("extract macOS archive failed".to_string());
        }
        let source_app = find_app_bundle_in_dir(&extract_dir, bundle_path.file_name())
            .ok_or_else(|| "no .app bundle found in archive".to_string())?;
        return replace_macos_app_bundle(&source_app, &bundle_path, expected_exe_rel);
    }

    let mount_dir = work_base.join(format!("mnt-{suffix}"));
    fs::create_dir_all(&mount_dir).map_err(|e| format!("create mount dir failed: {e}"))?;
    let attached = Command::new("hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-quiet", "-mountpoint"])
        .arg(&mount_dir)
        .arg(pkg_path)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !attached {
        let _ = fs::remove_dir(&mount_dir);
        return Err("hdiutil attach failed".to_string());
    }
    let _mount_guard = DmgMountGuard {
        mount_dir: mount_dir.clone(),
        mounted: true,
    };

    let source_app = find_app_bundle_in_dir(&mount_dir, bundle_path.file_name())
        .ok_or_else(|| "no .app bundle found in DMG".to_string())?;
    replace_macos_app_bundle(&source_app, &bundle_path, expected_exe_rel)
}

#[cfg(target_os = "macos")]
fn install_macos(pkg_path: &Path, current_exe: Option<&Path>) -> Result<InstallOutcome, String> {
    if install_macos_in_place(pkg_path, current_exe).is_ok() {
        let _ = fs::remove_file(pkg_path);
        if let Some(parent) = pkg_path.parent() {
            let _ = fs::remove_dir(parent);
        }
        return Ok(InstallOutcome::RestartNow);
    }

    // Keep pkg_path intact so Finder can open the DMG for manual/elevated drag-install.
    Command::new("open")
        .arg(pkg_path)
        .spawn()
        .map_err(|e| format!("open dmg failed: {e}"))?;
    Ok(InstallOutcome::OpenedExternal)
}

#[cfg(not(target_os = "macos"))]
fn install_macos(_pkg_path: &Path, _current_exe: Option<&Path>) -> Result<InstallOutcome, String> {
    Err("macOS installer only available on macOS".into())
}

// ---------------------------------------------------------------------------
// Linux installers
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
fn install_linux_appimage(pkg_path: &Path, dest: &Path) -> Result<InstallOutcome, String> {
    use std::os::unix::fs::PermissionsExt;

    let mut perms = fs::metadata(pkg_path)
        .map_err(|e| format!("stat AppImage failed: {e}"))?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(pkg_path, perms).map_err(|e| format!("chmod AppImage failed: {e}"))?;

    let sibling = dest.with_extension("AppImage.new");
    fs::copy(pkg_path, &sibling).map_err(|e| format!("stage AppImage failed: {e}"))?;
    let _ = fs::set_permissions(&sibling, fs::Permissions::from_mode(0o755));
    fs::rename(&sibling, dest).map_err(|e| format!("replace AppImage failed: {e}"))?;
    let _ = fs::remove_file(pkg_path);
    if let Some(parent) = pkg_path.parent() {
        let _ = fs::remove_dir(parent);
    }
    Ok(InstallOutcome::RestartNow)
}

#[cfg(not(target_os = "linux"))]
fn install_linux_appimage(_pkg_path: &Path, _dest: &Path) -> Result<InstallOutcome, String> {
    Err("AppImage installer only available on Linux".into())
}

#[cfg(target_os = "linux")]
fn install_linux_pkg(pkg_path: &Path, kind: &str) -> Result<InstallOutcome, String> {
    let abs = fs::canonicalize(pkg_path).unwrap_or_else(|_| pkg_path.to_path_buf());
    let abs_str = abs.to_string_lossy().to_string();

    let args: Vec<&str> = match kind {
        "deb" => {
            if command_exists("apt-get") {
                vec!["apt-get", "install", "-y", &abs_str]
            } else {
                vec!["dpkg", "-i", &abs_str]
            }
        }
        "rpm" => {
            if command_exists("dnf") {
                vec!["dnf", "install", "-y", &abs_str]
            } else {
                vec!["rpm", "-Uvh", &abs_str]
            }
        }
        "arch" => vec!["pacman", "-U", "--noconfirm", &abs_str],
        _ => return Err(format!("unknown Linux package kind: {kind}")),
    };

    let status = Command::new("pkexec")
        .args(&args)
        .status()
        .map_err(|e| format!("pkexec launch failed: {e}"))?;

    if status.success() {
        let _ = fs::remove_file(&abs);
        if let Some(parent) = abs.parent() {
            let _ = fs::remove_dir(parent);
        }
        return Ok(InstallOutcome::RestartNow);
    }

    match status.code() {
        Some(126) | Some(127) => Err("cancelled".to_string()),
        code => Err(format!("installer exited with {code:?}")),
    }
}

#[cfg(not(target_os = "linux"))]
fn install_linux_pkg(_pkg_path: &Path, _kind: &str) -> Result<InstallOutcome, String> {
    Err("Linux package installer only available on Linux".into())
}
