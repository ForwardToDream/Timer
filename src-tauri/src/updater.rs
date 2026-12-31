//! Pure Layer-0 GitHub Releases auto-updater (zero Tauri coupling).
//!
//! Queries GitHub's native Releases API (`releases/latest`) with `ETag` conditional
//! requests, matches the lightweight OS-native installer (1.3-2.8 MB `.exe`/`.deb`/
//! `.rpm`/`.pkg.tar.zst`/`.dmg`, or `.AppImage` when running as an AppImage),
//! verifies GitHub's native `sha256:` asset digest while streaming to disk, and
//! executes the matching platform upgrade path.

use crate::installer::next_unique_suffix;
pub use crate::installer::{
    detect_install_target, install_downloaded_package, open_external_url, InstallOutcome,
    InstallTarget,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Sightward/Timer/releases/latest";
pub const RELEASES_PAGE_URL: &str =
    "https://github.com/Sightward/Timer/releases/latest";
pub const AUTO_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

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

    let cleanup_failed_part = |tmp_path: &Path| {
        let _ = fs::remove_file(tmp_path);
        if let Some(parent) = dest.parent() {
            let _ = fs::remove_dir(parent);
        }
    };

    while let Some(item) = stream.next().await {
        let chunk = match item {
            Ok(c) => c,
            Err(e) => {
                cleanup_failed_part(&tmp);
                return Err(format!("download interrupted: {e}"));
            }
        };
        if let Err(e) = file.write_all(&chunk) {
            cleanup_failed_part(&tmp);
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
            cleanup_failed_part(&tmp);
            return Err(format!("sha256 mismatch (expected {expected}, got {actual})"));
        }
    }

    if let Err(err) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(dest);
        if let Err(e2) = fs::rename(&tmp, dest) {
            cleanup_failed_part(&tmp);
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
        .join(format!("restpulse-update-{stamp}-{}", next_unique_suffix()))
        .join(safe_name)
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
