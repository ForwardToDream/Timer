//! Pure Layer-0 GitHub Releases auto-updater (zero Tauri coupling).
//!
//! Queries GitHub's native Releases API (`releases/latest`) with `ETag` conditional
//! requests, matches the lightweight OS-native installer (1.3-2.8 MB `.exe`/`.deb`/
//! `.rpm`/`.pkg.tar.zst`/`.dmg`, or `.AppImage` when running as an AppImage),
//! verifies GitHub's native `sha256:` asset digest while streaming to disk, and
//! executes the matching platform upgrade path.

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Sightward/Timer/releases/latest";
pub const RELEASES_PAGE_URL: &str =
    "https://github.com/Sightward/Timer/releases/latest";
pub const AUTO_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStage {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Installing,
    Error,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    #[serde(default)]
    pub size: u64,
    pub browser_download_url: String,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct GitHubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateSnapshot {
    pub current_version: String,
    pub stage: UpdateStage,
    pub latest_version: Option<String>,
    pub release_url: Option<String>,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub asset_size: u64,
    pub asset_sha256: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub can_auto_install: bool,
    pub requires_elevation: bool,
    pub error: Option<String>,
}

impl UpdateSnapshot {
    pub fn initial(current_version: &str, target: &InstallTarget) -> Self {
        Self {
            current_version: current_version.to_string(),
            stage: UpdateStage::Idle,
            latest_version: None,
            release_url: Some(RELEASES_PAGE_URL.to_string()),
            asset_name: None,
            asset_url: None,
            asset_size: 0,
            asset_sha256: None,
            downloaded_bytes: 0,
            total_bytes: 0,
            can_auto_install: target.can_auto_install(),
            requires_elevation: target.requires_elevation(),
            error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchReleaseResult {
    NotModified,
    Release {
        release: GitHubRelease,
        etag: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum InstallOutcome {
    RestartNow,
    ExitForInstaller,
    OpenedExternal,
}

fn ensure_crypto_provider() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn build_http_client(current_version: &str, timeout: Duration) -> Result<reqwest::Client, String> {
    ensure_crypto_provider();
    reqwest::Client::builder()
        .user_agent(format!("RestPulse/{current_version}"))
        .connect_timeout(Duration::from_secs(12))
        .timeout(timeout)
        .build()
        .map_err(|e| format!("http client init failed: {e}"))
}

/// Parse a `vX.Y.Z` or `X.Y.Z` version string (ignoring optional `-prerelease`/`+build`).
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn normalize_version(raw: &str) -> String {
    match parse_semver(raw) {
        Some((maj, min, pat)) => format!("{maj}.{min}.{pat}"),
        None => raw.trim().trim_start_matches(['v', 'V']).to_string(),
    }
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

/// Extract a validated 64-character lowercase hex SHA-256 hash from GitHub's `sha256:...` digest.
pub fn parse_sha256_digest(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    let hex = s
        .strip_prefix("sha256:")
        .or_else(|| s.strip_prefix("SHA256:"))
        .unwrap_or(s)
        .trim();
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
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

/// Select the best matching release asset for `target`.
pub fn select_asset<'a>(
    assets: &'a [ReleaseAsset],
    target: &InstallTarget,
) -> Option<&'a ReleaseAsset> {
    let find_suffix = |suffix: &str| {
        assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(suffix))
    };

    match target {
        InstallTarget::WindowsNsis => {
            find_suffix("-setup.exe")
                .or_else(|| find_suffix(".exe"))
                .or_else(|| find_suffix(".msi"))
        }
        InstallTarget::MacosDmg => {
            find_suffix("_universal.dmg")
                .or_else(|| find_suffix(".dmg"))
                .or_else(|| find_suffix(".app.tar.gz"))
        }
        InstallTarget::LinuxAppImage(_) => find_suffix(".appimage"),
        InstallTarget::LinuxDeb => find_suffix("_amd64.deb").or_else(|| find_suffix(".deb")),
        InstallTarget::LinuxRpm => find_suffix(".x86_64.rpm").or_else(|| find_suffix(".rpm")),
        InstallTarget::LinuxArch => {
            find_suffix("-x86_64.pkg.tar.zst").or_else(|| find_suffix(".pkg.tar.zst"))
        }
        InstallTarget::ExternalOnly => None,
    }
}

/// Evaluate a GitHub release against `current_version` and `target`.
pub fn evaluate_release(
    current_version: &str,
    release: &GitHubRelease,
    target: &InstallTarget,
) -> UpdateSnapshot {
    let mut snap = UpdateSnapshot::initial(current_version, target);
    let release_url = if release.html_url.trim().is_empty() {
        RELEASES_PAGE_URL.to_string()
    } else {
        release.html_url.clone()
    };
    snap.release_url = Some(release_url);

    if release.draft || release.prerelease || !is_newer_version(current_version, &release.tag_name) {
        snap.stage = UpdateStage::UpToDate;
        snap.latest_version = Some(normalize_version(&release.tag_name));
        return snap;
    }

    snap.stage = UpdateStage::Available;
    snap.latest_version = Some(normalize_version(&release.tag_name));
    if let Some(asset) = select_asset(&release.assets, target) {
        snap.asset_name = Some(asset.name.clone());
        snap.asset_url = Some(asset.browser_download_url.clone());
        snap.asset_size = asset.size;
        snap.total_bytes = asset.size;
        snap.asset_sha256 = parse_sha256_digest(asset.digest.as_deref());
        snap.can_auto_install = target.can_auto_install();
    } else {
        snap.can_auto_install = false;
    }
    snap
}

/// Query GitHub's latest release endpoint with optional `If-None-Match` ETag header.
pub async fn fetch_latest_release(
    api_url: &str,
    current_version: &str,
    etag: Option<&str>,
) -> Result<FetchReleaseResult, String> {
    let client = build_http_client(current_version, Duration::from_secs(20))?;
    let mut req = client
        .get(api_url)
        .header("Accept", "application/vnd.github+json");
    if let Some(tag) = etag.filter(|s| !s.trim().is_empty()) {
        req = req.header("If-None-Match", tag);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("network request failed: {e}"))?;

    if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(FetchReleaseResult::NotModified);
    }
    if !resp.status().is_success() {
        return Err(format!("GitHub API HTTP {}", resp.status().as_u16()));
    }

    let next_etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let release = resp
        .json::<GitHubRelease>()
        .await
        .map_err(|e| format!("invalid release JSON: {e}"))?;

    Ok(FetchReleaseResult::Release {
        release,
        etag: next_etag,
    })
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Compute and verify a file's SHA-256 digest against `expected_hex`.
#[cfg(test)]
pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    use std::io::Read;
    let mut file = File::open(path).map_err(|e| format!("open file for sha256 failed: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("read file for sha256 failed: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex_lower(&hasher.finalize());
    if actual != expected_hex.to_ascii_lowercase() {
        return Err(format!("sha256 mismatch (expected {expected_hex}, got {actual})"));
    }
    Ok(())
}

/// Stream a release asset to `dest`, computing SHA-256 on the fly and reporting progress.
pub async fn download_asset_with_progress<F>(
    url: &str,
    current_version: &str,
    dest: &Path,
    expected_sha256: Option<&str>,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(u64, u64),
{
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create update dir failed: {e}"))?;
    }

    let client = build_http_client(current_version, Duration::from_secs(300))?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("download failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("download HTTP {}", resp.status().as_u16()));
    }

    let total = resp.content_length().unwrap_or(0);
    let tmp = dest.with_extension("part");
    let mut file = File::create(&tmp).map_err(|e| format!("create temp file failed: {e}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();
    let mut stream = resp.bytes_stream();

    while let Some(item) = stream.next().await {
        let chunk = match item {
            Ok(c) => c,
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(format!("download interrupted: {e}"));
            }
        };
        if let Err(e) = file.write_all(&chunk) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("write update file failed: {e}"));
        }
        hasher.update(&chunk);
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if last_emit.elapsed() >= Duration::from_millis(120) {
            on_progress(downloaded, total.max(downloaded));
            last_emit = Instant::now();
        }
    }

    file.flush().map_err(|e| format!("flush update file failed: {e}"))?;
    drop(file);
    on_progress(downloaded, total.max(downloaded));

    if let Some(expected) = expected_sha256 {
        let actual = hex_lower(&hasher.finalize());
        if actual != expected.to_ascii_lowercase() {
            let _ = fs::remove_file(&tmp);
            return Err(format!("sha256 mismatch (expected {expected}, got {actual})"));
        }
    }

    if let Err(err) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(dest);
        if let Err(e2) = fs::rename(&tmp, dest) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("finalize update file failed ({err}; retry {e2})"));
        }
    }
    Ok(())
}

pub fn temp_download_path(asset_name: &str) -> PathBuf {
    let safe_name: String = asset_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    std::env::temp_dir()
        .join(format!("restpulse-update-{stamp}"))
        .join(safe_name)
}

/// Open an external HTTPS URL or local package file using the host OS default handler.
pub fn open_external_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("open url failed: {e}"))?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("open url failed: {e}"))?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("open url failed: {e}"))?;
        return Ok(());
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = url;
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

#[cfg(target_os = "windows")]
fn install_windows(pkg_path: &Path, current_exe: Option<&Path>) -> Result<InstallOutcome, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let pkg = pkg_path.to_string_lossy();
    let is_msi = pkg.to_ascii_lowercase().ends_with(".msi");
    let relaunch = current_exe
        .map(|p| format!(" & start \"\" \"{}\"", p.to_string_lossy()))
        .unwrap_or_default();
    let script = if is_msi {
        format!("timeout /t 1 /nobreak >nul & msiexec /i \"{pkg}\" /passive{relaunch}")
    } else {
        format!("timeout /t 1 /nobreak >nul & start /wait \"\" \"{pkg}\" /S{relaunch}")
    };

    Command::new("cmd")
        .args(["/C", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("launch Windows installer failed: {e}"))?;
    Ok(InstallOutcome::ExitForInstaller)
}

#[cfg(not(target_os = "windows"))]
fn install_windows(_pkg_path: &Path, _current_exe: Option<&Path>) -> Result<InstallOutcome, String> {
    Err("Windows installer only available on Windows".into())
}

#[cfg(target_os = "macos")]
fn install_macos(pkg_path: &Path, current_exe: Option<&Path>) -> Result<InstallOutcome, String> {
    let app_bundle = current_exe
        .and_then(|p| p.ancestors().find(|a| a.extension().is_some_and(|e| e == "app")))
        .map(Path::to_path_buf);

    if let Some(bundle_path) = app_bundle {
        let mount_dir = pkg_path
            .parent()
            .unwrap_or_else(|| Path::new("/tmp"))
            .join("mnt");
        let _ = fs::create_dir_all(&mount_dir);
        let attached = Command::new("hdiutil")
            .args(["attach", "-nobrowse", "-quiet", "-mountpoint"])
            .arg(&mount_dir)
            .arg(pkg_path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

        if attached {
            let found_app = fs::read_dir(&mount_dir)
                .ok()
                .and_then(|mut it| {
                    it.find_map(|entry| {
                        let path = entry.ok()?.path();
                        if path.extension().is_some_and(|e| e == "app") {
                            Some(path)
                        } else {
                            None
                        }
                    })
                });
            let copied = found_app
                .as_ref()
                .and_then(|src| {
                    Command::new("ditto")
                        .arg(src)
                        .arg(&bundle_path)
                        .status()
                        .ok()
                })
                .map(|s| s.success())
                .unwrap_or(false);
            let _ = Command::new("hdiutil")
                .args(["detach", "-quiet"])
                .arg(&mount_dir)
                .status();
            let _ = fs::remove_file(pkg_path);
            if copied {
                return Ok(InstallOutcome::RestartNow);
            }
        }
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn mk_asset(name: &str, size: u64, digest: Option<&str>) -> ReleaseAsset {
        ReleaseAsset {
            name: name.into(),
            size,
            browser_download_url: format!("https://example.invalid/{name}"),
            digest: digest.map(str::to_string),
        }
    }

    fn sample_assets() -> Vec<ReleaseAsset> {
        vec![
            mk_asset("restpulse-0.3.8-1-x86_64.pkg.tar.zst", 2_500_000, Some("sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")),
            mk_asset("RestPulse-0.3.8-1.x86_64.rpm", 2_900_000, None),
            mk_asset("RestPulse_0.3.8_amd64.AppImage", 80_000_000, None),
            mk_asset("RestPulse_0.3.8_amd64.deb", 2_900_000, Some("sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")),
            mk_asset("RestPulse_0.3.8_x64-setup.exe", 1_400_000, None),
            mk_asset("RestPulse_0.3.8_universal.dmg", 5_200_000, None),
        ]
    }

    #[test]
    fn parses_semver_and_selects_matching_small_assets() {
        assert_eq!(parse_semver("v0.3.7"), Some((0, 3, 7)));
        assert_eq!(parse_semver("0.4.0-rc.1"), Some((0, 4, 0)));
        assert_eq!(parse_semver("invalid"), None);
        assert!(is_newer_version("0.3.7", "v0.3.8"));
        assert!(is_newer_version("0.3.7", "v0.4.0"));
        assert!(!is_newer_version("0.3.7", "v0.3.7"));
        assert!(!is_newer_version("0.3.7", "v0.3.6"));

        let assets = sample_assets();
        assert_eq!(
            select_asset(&assets, &InstallTarget::WindowsNsis).unwrap().name,
            "RestPulse_0.3.8_x64-setup.exe"
        );
        assert_eq!(
            select_asset(&assets, &InstallTarget::MacosDmg).unwrap().name,
            "RestPulse_0.3.8_universal.dmg"
        );
        assert_eq!(
            select_asset(&assets, &InstallTarget::LinuxDeb).unwrap().name,
            "RestPulse_0.3.8_amd64.deb"
        );
        assert_eq!(
            select_asset(&assets, &InstallTarget::LinuxRpm).unwrap().name,
            "RestPulse-0.3.8-1.x86_64.rpm"
        );
        assert_eq!(
            select_asset(&assets, &InstallTarget::LinuxArch).unwrap().name,
            "restpulse-0.3.8-1-x86_64.pkg.tar.zst"
        );
        assert_eq!(
            select_asset(&assets, &InstallTarget::LinuxAppImage(PathBuf::from("/tmp/x"))).unwrap().name,
            "RestPulse_0.3.8_amd64.AppImage"
        );
        assert!(select_asset(&assets, &InstallTarget::ExternalOnly).is_none());

        assert_eq!(
            parse_sha256_digest(Some("sha256:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB")),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into())
        );
        assert_eq!(parse_sha256_digest(Some("sha256:short")), None);
    }

    #[test]
    fn evaluates_release_and_verifies_local_http_fetch_and_sha256() {
        let payload = b"restpulse-v0.3.8-package-bytes";
        let expected_hash = hex_lower(&Sha256::digest(payload));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hash_clone = expected_hash.clone();

        let server = std::thread::spawn(move || {
            for _ in 0..4 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                reader.read_line(&mut req_line).unwrap();
                let mut has_etag = false;
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if h.to_ascii_lowercase().starts_with("if-none-match:") && h.contains("\"v038\"") {
                        has_etag = true;
                    }
                }

                if req_line.starts_with("GET /latest ") {
                    if has_etag {
                        let _ = stream.write_all(b"HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\n\r\n");
                    } else {
                        let body = format!(
                            r#"{{"tag_name":"v0.3.8","html_url":"https://github.com/Sightward/Timer/releases/tag/v0.3.8","body":"Test","draft":false,"prerelease":false,"assets":[{{"name":"RestPulse_0.3.8_amd64.deb","size":{},"browser_download_url":"http://127.0.0.1:{}/pkg.deb","digest":"sha256:{}"}}]}}"#,
                            payload.len(),
                            port,
                            hash_clone
                        );
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nETag: \"v038\"\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                } else if req_line.starts_with("GET /pkg.deb ") {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                        payload.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(payload);
                }
            }
        });

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        let api_url = format!("http://127.0.0.1:{port}/latest");
        let first = rt
            .block_on(fetch_latest_release(&api_url, "0.3.7", None))
            .unwrap();
        let (release, etag) = match first {
            FetchReleaseResult::Release { release, etag } => (release, etag),
            FetchReleaseResult::NotModified => panic!("expected release on first fetch"),
        };
        assert_eq!(etag.as_deref(), Some("\"v038\""));

        let snap = evaluate_release("0.3.7", &release, &InstallTarget::LinuxDeb);
        assert_eq!(snap.stage, UpdateStage::Available);
        assert_eq!(snap.latest_version.as_deref(), Some("0.3.8"));
        assert_eq!(snap.asset_sha256.as_deref(), Some(expected_hash.as_str()));
        assert!(snap.can_auto_install);

        let second = rt
            .block_on(fetch_latest_release(&api_url, "0.3.7", etag.as_deref()))
            .unwrap();
        assert_eq!(second, FetchReleaseResult::NotModified);

        let dl_path = temp_download_path("RestPulse_0.3.8_amd64.deb");
        let dl_url = snap.asset_url.clone().unwrap();
        let mut reported = 0u64;
        rt.block_on(download_asset_with_progress(
            &dl_url,
            "0.3.7",
            &dl_path,
            Some(&expected_hash),
            |done, _| reported = done,
        ))
        .unwrap();
        assert_eq!(reported, payload.len() as u64);
        verify_file_sha256(&dl_path, &expected_hash).unwrap();
        assert!(verify_file_sha256(&dl_path, "0000000000000000000000000000000000000000000000000000000000000000").is_err());

        // Bad digest must reject download and clean up temp file
        let bad_path = temp_download_path("bad.deb");
        let bad_res = rt.block_on(download_asset_with_progress(
            &dl_url,
            "0.3.7",
            &bad_path,
            Some("0000000000000000000000000000000000000000000000000000000000000000"),
            |_, _| {},
        ));
        assert!(bad_res.is_err());
        assert!(!bad_path.exists());

        let _ = fs::remove_dir_all(dl_path.parent().unwrap());
        let _ = fs::remove_dir_all(bad_path.parent().unwrap());
        server.join().unwrap();
    }
}
