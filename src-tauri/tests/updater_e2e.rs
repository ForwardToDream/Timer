//! Cross-platform unit and real-OS end-to-end tests for the RestPulse auto-updater.
//!
//! - All OSes: Windows path normalization & `.cmd` plan generation, macOS `.app` bundle
//!   resolution & atomic directory swap/rollback, external URL validation, unique download dirs.
//! - Windows (`windows-latest`): compiles real mock `.exe` installer and app binaries in paths
//!   containing spaces, `&`, `(`, `)`, `%`, `!`, Unicode, and `\\?\` verbatim prefixes; runs the
//!   real generated `.cmd` launcher, verifies parent PID wait, `/S` invocation, clean relaunch
//!   working directory, package/script cleanup, and failure preservation.
//! - macOS (`macos-latest`): creates real `.dmg` disk images via `hdiutil create` and real
//!   `.app.tar.gz` archives; runs `install_downloaded_package` and `install_macos_in_place`
//!   against mock `.app` bundles with spaces in paths, verifying atomic replacement (zero stale
//!   files), `ExeFingerprint` detection, clean `hdiutil detach`, and rollback + DMG preservation
//!   on permission errors.
//! - Linux (`ubuntu-24.04`): runs real AppImage atomic replacement with `0o755` permissions and
//!   `ExeFingerprint` verification.

use restpulse_lib::installer::{
    build_windows_update_plan, find_app_bundle_in_dir, install_downloaded_package,
    macos_app_bundle_from_exe, next_unique_suffix, normalize_windows_path_str,
    swap_directory_atomic, validate_external_url, InstallOutcome, InstallTarget,
};
use restpulse_lib::updater::temp_download_path;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

fn mk_temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("restpulse-e2e-{tag}-{}", next_unique_suffix()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct CleanupDir(PathBuf);

impl Drop for CleanupDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn normalizes_windows_paths_and_rejects_unsafe_chars() {
    assert_eq!(
        normalize_windows_path_str(r"\\?\C:\Program Files\RestPulse\restpulse.exe").unwrap(),
        r"C:\Program Files\RestPulse\restpulse.exe"
    );
    assert_eq!(
        normalize_windows_path_str(r"\\?\UNC\server\share\RestPulse_0.3.9_x64-setup.exe").unwrap(),
        r"\\server\share\RestPulse_0.3.9_x64-setup.exe"
    );
    assert_eq!(
        normalize_windows_path_str(r"C:\Users\A & B (100%)!\setup.exe").unwrap(),
        r"C:\Users\A & B (100%)!\setup.exe"
    );
    assert!(normalize_windows_path_str("").is_err());
    assert!(normalize_windows_path_str("C:\\bad\"quote\\a.exe").is_err());
    assert!(normalize_windows_path_str("C:\\bad\nline\\a.exe").is_err());
    assert!(normalize_windows_path_str("C:\\bad\rline\\a.exe").is_err());
}

#[test]
fn builds_windows_nsis_and_msi_plans_with_pure_ascii_script() {
    let pkg = r"\\?\C:\Users\Alice & Bob (100%)!\AppData\Local\Temp\upd\RestPulse_0.3.9_x64-setup.exe";
    let exe = r"\\?\C:\Program Files\RestPulse\restpulse.exe";

    let plan = build_windows_update_plan(pkg, Some(exe), Some(4321)).unwrap();
    assert!(
        plan.script_contents.is_ascii(),
        "Windows .cmd launcher must stay pure ASCII to avoid OEM codepage corruption"
    );
    assert!(plan.script_contents.contains("setlocal DisableDelayedExpansion"));
    assert!(plan.script_contents.contains("PID eq 4321"));
    assert!(plan.script_contents.contains("start \"\" /wait \"%RESTPULSE_UPD_PKG%\" /S"));
    assert!(plan
        .script_contents
        .contains("start \"\" /D \"%RESTPULSE_UPD_EXE_DIR%\" \"%RESTPULSE_UPD_EXE%\""));
    assert!(!plan.script_contents.contains("timeout /t"));

    let env_map: HashMap<&str, &str> = plan
        .env
        .iter()
        .map(|(k, v)| (*k, v.as_str()))
        .collect();
    assert_eq!(
        env_map.get("RESTPULSE_UPD_PKG"),
        Some(&r"C:\Users\Alice & Bob (100%)!\AppData\Local\Temp\upd\RestPulse_0.3.9_x64-setup.exe")
    );
    assert_eq!(
        env_map.get("RESTPULSE_UPD_DIR"),
        Some(&r"C:\Users\Alice & Bob (100%)!\AppData\Local\Temp\upd")
    );
    assert_eq!(
        env_map.get("RESTPULSE_UPD_EXE"),
        Some(&r"C:\Program Files\RestPulse\restpulse.exe")
    );
    assert_eq!(
        env_map.get("RESTPULSE_UPD_EXE_DIR"),
        Some(&r"C:\Program Files\RestPulse")
    );

    let msi_plan = build_windows_update_plan(
        r"C:\Temp\RestPulse_0.3.9_x64_en-US.msi",
        None,
        None,
    )
    .unwrap();
    assert!(msi_plan
        .script_contents
        .contains("start \"\" /wait msiexec /i \"%RESTPULSE_UPD_PKG%\" /passive /norestart"));
    assert!(!msi_plan.script_contents.contains("tasklist"));
    assert!(!msi_plan.script_contents.contains("RESTPULSE_UPD_EXE"));
}

#[test]
fn validates_external_urls_strictly() {
    assert_eq!(
        validate_external_url("https://github.com/Sightward/Timer/releases/latest?a=1&b=2").unwrap(),
        "https://github.com/Sightward/Timer/releases/latest?a=1&b=2"
    );
    assert!(validate_external_url("http://127.0.0.1:8080/test").is_ok());
    assert!(validate_external_url("").is_err());
    assert!(validate_external_url("javascript:alert(1)").is_err());
    assert!(validate_external_url("https://example.com\ncalc.exe").is_err());
    assert!(validate_external_url("https://example.com\rcalc.exe").is_err());
}

#[test]
fn temp_download_paths_never_collide() {
    let p1 = temp_download_path("RestPulse_0.3.9_x64-setup.exe");
    let p2 = temp_download_path("RestPulse_0.3.9_x64-setup.exe");
    assert_ne!(p1, p2);
    assert_ne!(p1.parent(), p2.parent());
}

fn create_mock_app_bundle(bundle_dir: &Path, version: &str, exe_bytes: &[u8]) {
    let macos_dir = bundle_dir.join("Contents").join("MacOS");
    fs::create_dir_all(&macos_dir).unwrap();
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <plist version=\"1.0\"><dict><key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>\n"
    );
    fs::write(bundle_dir.join("Contents").join("Info.plist"), plist).unwrap();
    let exe_path = macos_dir.join("restpulse");
    fs::write(&exe_path, exe_bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe_path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn resolves_macos_app_bundle_and_finds_top_or_nested_bundles() {
    assert_eq!(
        macos_app_bundle_from_exe(Path::new("/Applications/RestPulse.app/Contents/MacOS/restpulse")),
        Some(PathBuf::from("/Applications/RestPulse.app"))
    );
    // A random folder ending in `.app` without `Contents/` ancestor must not match.
    assert_eq!(
        macos_app_bundle_from_exe(Path::new("/Users/dev/project.app/target/debug/restpulse")),
        None
    );

    let root = mk_temp_root("bundle-search");
    let _guard = CleanupDir(root.clone());

    // Hidden and invalid `.app` directories must be ignored.
    fs::create_dir_all(root.join(".Hidden.app/Contents")).unwrap();
    fs::write(root.join(".Hidden.app/Contents/Info.plist"), "x").unwrap();
    fs::create_dir_all(root.join("Broken.app")).unwrap();

    // Nested valid bundles inside a subfolder with spaces.
    let nested_dir = root.join("RestPulse Package");
    create_mock_app_bundle(&nested_dir.join("Other.app"), "1.0.0", b"other");
    create_mock_app_bundle(&nested_dir.join("RestPulse.app"), "0.3.9", b"new");

    let found = find_app_bundle_in_dir(&root, Some(OsStr::new("RestPulse.app"))).unwrap();
    assert_eq!(found, nested_dir.join("RestPulse.app"));
}

#[test]
fn atomic_directory_swap_replaces_cleanly_and_rolls_back_on_error() {
    let root = mk_temp_root("atomic-swap");
    let _guard = CleanupDir(root.clone());

    let target = root.join("RestPulse.app");
    let staged = root.join(".RestPulse.app.new");
    let backup = root.join(".RestPulse.app.bak");

    create_mock_app_bundle(&target, "0.3.8", b"old-bin");
    fs::create_dir_all(target.join("Contents/Resources")).unwrap();
    fs::write(target.join("Contents/Resources/stale.txt"), b"stale").unwrap();

    create_mock_app_bundle(&staged, "0.3.9", b"new-bin");

    swap_directory_atomic(&staged, &target, &backup).unwrap();
    assert_eq!(fs::read(target.join("Contents/MacOS/restpulse")).unwrap(), b"new-bin");
    assert!(!target.join("Contents/Resources/stale.txt").exists());
    assert!(!staged.exists());
    assert!(!backup.exists());

    // Missing staged dir must fail without touching target.
    let err = swap_directory_atomic(&root.join("missing"), &target, &backup);
    assert!(err.is_err());
    assert_eq!(fs::read(target.join("Contents/MacOS/restpulse")).unwrap(), b"new-bin");
}

#[test]
fn missing_package_fails_before_launching_any_installer() {
    let missing = std::env::temp_dir().join(format!("restpulse-missing-{}.exe", next_unique_suffix()));
    assert!(install_downloaded_package(&missing, &InstallTarget::WindowsNsis, None).is_err());
    assert!(install_downloaded_package(&missing, &InstallTarget::MacosDmg, None).is_err());
}

// ---------------------------------------------------------------------------
// Real Linux E2E updater test (runs on ubuntu-24.04 CI and local Linux)
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
#[test]
fn linux_e2e_appimage_install_replaces_atomically_and_updates_fingerprint() {
    use restpulse_lib::upgrade::ExeFingerprint;
    use std::os::unix::fs::PermissionsExt;

    let root = mk_temp_root("linux-appimage");
    let _guard = CleanupDir(root.clone());

    let installed = root.join("RestPulse.AppImage");
    fs::write(&installed, b"#!/bin/sh\necho old\n").unwrap();
    fs::set_permissions(&installed, fs::Permissions::from_mode(0o755)).unwrap();

    let fp = ExeFingerprint::capture(installed.clone()).unwrap();
    assert!(!fp.has_binary_changed());

    let dl_dir = root.join("download");
    fs::create_dir_all(&dl_dir).unwrap();
    let pkg = dl_dir.join("RestPulse_0.3.9_amd64.AppImage");
    fs::write(&pkg, b"#!/bin/sh\necho new-version-0.3.9\n").unwrap();

    let outcome = install_downloaded_package(
        &pkg,
        &InstallTarget::LinuxAppImage(installed.clone()),
        None,
    )
    .unwrap();
    assert_eq!(outcome, InstallOutcome::RestartNow);
    assert_eq!(fs::read(&installed).unwrap(), b"#!/bin/sh\necho new-version-0.3.9\n");
    assert_eq!(fs::metadata(&installed).unwrap().permissions().mode() & 0o111, 0o111);
    assert!(fp.has_binary_changed());
    assert!(!pkg.exists());
    assert!(!dl_dir.exists());
}

// ---------------------------------------------------------------------------
// Real Windows E2E updater tests (runs on windows-latest GitHub Actions)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod windows_e2e {
    use super::*;
    use restpulse_lib::installer::install_windows_with_pid;
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn compile_rust_exe(build_dir: &Path, name: &str, src: &str, dest_exe: &Path) {
        let src_path = build_dir.join(format!("{name}.rs"));
        let built_exe = build_dir.join(format!("{name}.exe"));
        fs::write(&src_path, src).unwrap();
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let output = Command::new(rustc)
            .arg(&src_path)
            .arg("-o")
            .arg(&built_exe)
            .output()
            .expect("failed to invoke rustc for Windows updater E2E mock binary");
        let _ = fs::remove_file(&src_path);
        assert!(
            output.status.success(),
            "rustc failed building {}: {}",
            dest_exe.display(),
            String::from_utf8_lossy(&output.stderr)
        );
        fs::rename(&built_exe, dest_exe).unwrap();
    }

    fn wait_for_file(path: &Path, timeout: Duration) -> String {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Ok(text) = fs::read_to_string(path) {
                if !text.is_empty() {
                    return text;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("timed out waiting for {}", path.display());
    }

    fn wait_until_gone(path: &Path, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if !path.exists() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        !path.exists()
    }

    #[test]
    fn windows_e2e_nsis_install_waits_for_pid_handles_special_chars_and_relaunches() {
        let root = mk_temp_root("win-nsis");
        let _guard = CleanupDir(root.clone());

        // Stress-test spaces, &, (), %, !, and non-ASCII Unicode (U+4E2D) in BOTH paths,
        // plus extended-length verbatim `\\?\` prefixes.
        let tricky = format!("RestPulse & Test (100%)! \u{4E2D}");
        let pkg_dir = root.join(format!("Update {tricky}"));
        let app_dir = root.join(format!("App {tricky}"));
        let out_dir = root.join("evidence");
        fs::create_dir_all(&pkg_dir).unwrap();
        fs::create_dir_all(&app_dir).unwrap();
        fs::create_dir_all(&out_dir).unwrap();

        let pkg_exe = pkg_dir.join("RestPulse_0.3.9_x64-setup.exe");
        let app_exe = app_dir.join("restpulse.exe");
        let dummy_exe = root.join("dummy_parent.exe");

        let out_escaped = out_dir.to_string_lossy().escape_default().to_string();

        // Mock installer records CLI args and whether the simulated parent PID had already exited.
        let installer_src = format!(
            r#"#![windows_subsystem = "windows"]
fn main() {{
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = std::path::Path::new("{out_escaped}");
    let parent_exited = out.join("parent_exited.flag").exists();
    std::fs::write(
        out.join("installer.log"),
        format!("args={{}}|parent_exited={{}}", args.join(" "), parent_exited),
    ).unwrap();
}}
"#
        );
        // Mock app binary records its working directory on relaunch.
        let app_src = format!(
            r#"#![windows_subsystem = "windows"]
fn main() {{
    let out = std::path::Path::new("{out_escaped}");
    let cwd = std::env::current_dir().unwrap();
    std::fs::write(out.join("relaunch.log"), cwd.to_string_lossy().as_bytes()).unwrap();
}}
"#
        );
        // Simulated running RestPulse process that exits after 1.5s.
        let dummy_src = format!(
            r#"#![windows_subsystem = "windows"]
fn main() {{
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let out = std::path::Path::new("{out_escaped}");
    std::fs::write(out.join("parent_exited.flag"), b"1").unwrap();
}}
"#
        );

        let build_dir = root.join("build");
        fs::create_dir_all(&build_dir).unwrap();
        compile_rust_exe(&build_dir, "mock_installer", &installer_src, &pkg_exe);
        compile_rust_exe(&build_dir, "mock_app", &app_src, &app_exe);
        compile_rust_exe(&build_dir, "dummy_parent", &dummy_src, &dummy_exe);

        let mut dummy = Command::new(&dummy_exe).spawn().unwrap();
        let dummy_pid = dummy.id();

        let verbatim_pkg = PathBuf::from(format!(r"\\?\{}", pkg_exe.display()));
        let verbatim_app = PathBuf::from(format!(r"\\?\{}", app_exe.display()));

        let outcome =
            install_windows_with_pid(&verbatim_pkg, Some(&verbatim_app), Some(dummy_pid)).unwrap();
        assert_eq!(outcome, InstallOutcome::ExitForInstaller);

        let dummy_status = dummy.wait().unwrap();
        assert!(dummy_status.success());

        let installer_log = wait_for_file(&out_dir.join("installer.log"), Duration::from_secs(25));
        assert_eq!(installer_log, "args=/S|parent_exited=true");

        let relaunch_cwd = wait_for_file(&out_dir.join("relaunch.log"), Duration::from_secs(15));
        assert_eq!(
            PathBuf::from(relaunch_cwd).canonicalize().unwrap(),
            app_dir.canonicalize().unwrap(),
            "relaunched app should start in its own install directory, not the temp update dir"
        );

        assert!(
            wait_until_gone(&pkg_exe, Duration::from_secs(10)),
            "successful Windows install should delete downloaded package"
        );
        assert!(
            wait_until_gone(&pkg_dir, Duration::from_secs(10)),
            "successful Windows install should self-delete script and empty temp update dir"
        );
    }

    #[test]
    fn windows_e2e_failed_installer_preserves_package_and_relaunches() {
        let root = mk_temp_root("win-fail");
        let _guard = CleanupDir(root.clone());

        let pkg_dir = root.join("Update Failed");
        let app_dir = root.join("App Dir");
        let out_dir = root.join("evidence");
        fs::create_dir_all(&pkg_dir).unwrap();
        fs::create_dir_all(&app_dir).unwrap();
        fs::create_dir_all(&out_dir).unwrap();

        let pkg_exe = pkg_dir.join("RestPulse_0.3.9_x64-setup.exe");
        let app_exe = app_dir.join("restpulse.exe");
        let out_escaped = out_dir.to_string_lossy().escape_default().to_string();

        let failing_installer_src = format!(
            r#"#![windows_subsystem = "windows"]
fn main() {{
    let out = std::path::Path::new("{out_escaped}");
    std::fs::write(out.join("installer.log"), "failed").unwrap();
    std::process::exit(1);
}}
"#
        );
        let app_src = format!(
            r#"#![windows_subsystem = "windows"]
fn main() {{
    let out = std::path::Path::new("{out_escaped}");
    std::fs::write(out.join("relaunch.log"), "relaunched").unwrap();
}}
"#
        );

        let build_dir = root.join("build");
        fs::create_dir_all(&build_dir).unwrap();
        compile_rust_exe(&build_dir, "failing_installer", &failing_installer_src, &pkg_exe);
        compile_rust_exe(&build_dir, "mock_app_fail", &app_src, &app_exe);

        let outcome = install_windows_with_pid(&pkg_exe, Some(&app_exe), None).unwrap();
        assert_eq!(outcome, InstallOutcome::ExitForInstaller);

        assert_eq!(
            wait_for_file(&out_dir.join("installer.log"), Duration::from_secs(20)),
            "failed"
        );
        assert_eq!(
            wait_for_file(&out_dir.join("relaunch.log"), Duration::from_secs(15)),
            "relaunched"
        );

        // Give self-delete a moment, then assert package was preserved while `.cmd` was cleaned up.
        std::thread::sleep(Duration::from_millis(800));
        assert!(
            pkg_exe.exists(),
            "failed installer must preserve downloaded package"
        );
        let remaining_cmds: Vec<_> = fs::read_dir(&pkg_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "cmd"))
            .collect();
        assert!(
            remaining_cmds.is_empty(),
            "temporary .cmd launcher should self-delete even after installer failure"
        );
    }
}

// ---------------------------------------------------------------------------
// Real macOS E2E updater tests (runs on macos-latest GitHub Actions)
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod macos_e2e {
    use super::*;
    use restpulse_lib::installer::install_macos_in_place;
    use restpulse_lib::upgrade::ExeFingerprint;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    fn create_dmg_from_folder(src_folder: &Path, dmg_path: &Path, vol_name: &str) {
        let output = Command::new("hdiutil")
            .args(["create", "-volname", vol_name, "-srcfolder"])
            .arg(src_folder)
            .args(["-ov", "-format", "UDZO"])
            .arg(dmg_path)
            .output()
            .expect("failed to execute hdiutil create");
        assert!(
            output.status.success(),
            "hdiutil create failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn assert_no_mount_under(prefix: &Path) {
        let out = Command::new("hdiutil").arg("info").output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let needle = prefix.to_string_lossy();
        assert!(
            !text.contains(needle.as_ref()),
            "leaked hdiutil mount under {needle}:\n{text}"
        );
    }

    #[test]
    fn macos_e2e_dmg_install_replaces_app_atomically_and_cleans_up() {
        let root = mk_temp_root("macos-dmg");
        let _guard = CleanupDir(root.clone());

        let apps_dir = root.join("My Applications");
        let dl_dir = root.join("Download Dir With Spaces");
        let dmg_src = root.join("dmg-src");
        fs::create_dir_all(&apps_dir).unwrap();
        fs::create_dir_all(&dl_dir).unwrap();
        fs::create_dir_all(&dmg_src).unwrap();

        // Existing v0.3.8 app bundle with a stale resource file that must disappear after upgrade.
        let installed_app = apps_dir.join("RestPulse.app");
        create_mock_app_bundle(&installed_app, "0.3.8", b"#!/bin/sh\necho old-0.3.8\n");
        fs::create_dir_all(installed_app.join("Contents/Resources")).unwrap();
        fs::write(installed_app.join("Contents/Resources/obsolete.txt"), b"stale").unwrap();

        let current_exe = installed_app.join("Contents/MacOS/restpulse");
        let fp = ExeFingerprint::capture(current_exe.clone()).unwrap();
        assert!(!fp.has_binary_changed());

        // New v0.3.9 app bundle packed into a real UDZO DMG.
        create_mock_app_bundle(
            &dmg_src.join("RestPulse.app"),
            "0.3.9",
            b"#!/bin/sh\necho upgraded-0.3.9\n",
        );
        let dmg_path = dl_dir.join("RestPulse_0.3.9_universal.dmg");
        create_dmg_from_folder(&dmg_src, &dmg_path, "RestPulse 0.3.9");

        let outcome = install_downloaded_package(
            &dmg_path,
            &InstallTarget::MacosDmg,
            Some(&current_exe),
        )
        .unwrap();
        assert_eq!(outcome, InstallOutcome::RestartNow);

        assert_eq!(
            fs::read(&current_exe).unwrap(),
            b"#!/bin/sh\necho upgraded-0.3.9\n"
        );
        assert!(fs::read_to_string(installed_app.join("Contents/Info.plist"))
            .unwrap()
            .contains("0.3.9"));
        assert!(
            !installed_app.join("Contents/Resources/obsolete.txt").exists(),
            "atomic replacement must not leave stale files from previous .app bundle"
        );
        assert!(fp.has_binary_changed());
        assert!(!dmg_path.exists(), "successful install should remove downloaded .dmg");
        assert!(!dl_dir.exists(), "empty download directory should be cleaned up");

        // Ensure no temporary staging/backup dotfiles remain beside RestPulse.app.
        let leftovers: Vec<_> = fs::read_dir(&apps_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n != "RestPulse.app")
            .collect();
        assert!(leftovers.is_empty(), "unexpected leftover files: {leftovers:?}");
        assert_no_mount_under(&root);
    }

    #[test]
    fn macos_e2e_nested_dmg_and_tar_gz_install() {
        let root = mk_temp_root("macos-nested");
        let _guard = CleanupDir(root.clone());

        let apps_dir = root.join("Apps");
        let installed_app = apps_dir.join("RestPulse.app");
        let current_exe = installed_app.join("Contents/MacOS/restpulse");
        create_mock_app_bundle(&installed_app, "0.3.8", b"old");

        // 1. Nested `.app` inside a subfolder of a DMG.
        let nested_src = root.join("nested-src");
        create_mock_app_bundle(&nested_src.join("Release Folder/RestPulse.app"), "0.3.9", b"from-nested-dmg");
        let nested_dmg = root.join("nested-dl/RestPulse_nested.dmg");
        fs::create_dir_all(nested_dmg.parent().unwrap()).unwrap();
        create_dmg_from_folder(&nested_src, &nested_dmg, "RestPulse Nested");

        let outcome = install_downloaded_package(
            &nested_dmg,
            &InstallTarget::MacosDmg,
            Some(&current_exe),
        )
        .unwrap();
        assert_eq!(outcome, InstallOutcome::RestartNow);
        assert_eq!(fs::read(&current_exe).unwrap(), b"from-nested-dmg");
        assert_no_mount_under(&root);

        // 2. `.app.tar.gz` archive install.
        let tar_src = root.join("tar-src");
        create_mock_app_bundle(&tar_src.join("RestPulse.app"), "0.3.10", b"from-tar-gz");
        let tar_path = root.join("tar-dl/RestPulse_universal.app.tar.gz");
        fs::create_dir_all(tar_path.parent().unwrap()).unwrap();
        let tar_status = Command::new("tar")
            .args(["-czf"])
            .arg(&tar_path)
            .arg("-C")
            .arg(&tar_src)
            .arg("RestPulse.app")
            .status()
            .unwrap();
        assert!(tar_status.success());

        let outcome2 = install_downloaded_package(
            &tar_path,
            &InstallTarget::MacosDmg,
            Some(&current_exe),
        )
        .unwrap();
        assert_eq!(outcome2, InstallOutcome::RestartNow);
        assert_eq!(fs::read(&current_exe).unwrap(), b"from-tar-gz");
        assert!(!tar_path.exists());
    }

    #[test]
    fn macos_e2e_readonly_target_preserves_original_app_and_dmg() {
        let root = mk_temp_root("macos-ro");
        let _guard = CleanupDir(root.clone());

        let apps_dir = root.join("ReadOnlyApps");
        let installed_app = apps_dir.join("RestPulse.app");
        let current_exe = installed_app.join("Contents/MacOS/restpulse");
        create_mock_app_bundle(&installed_app, "0.3.8", b"original-v0.3.8");

        let dmg_src = root.join("dmg-src");
        create_mock_app_bundle(&dmg_src.join("RestPulse.app"), "0.3.9", b"new-v0.3.9");
        let dmg_path = root.join("dl/RestPulse_0.3.9_universal.dmg");
        fs::create_dir_all(dmg_path.parent().unwrap()).unwrap();
        create_dmg_from_folder(&dmg_src, &dmg_path, "RestPulse RO Test");

        // Make parent dir read-only so staging into sibling fails before touching original `.app`.
        fs::set_permissions(&apps_dir, fs::Permissions::from_mode(0o555)).unwrap();
        let res = install_macos_in_place(&dmg_path, Some(&current_exe));
        // Restore write permission immediately so CleanupDir can remove temp files.
        let _ = fs::set_permissions(&apps_dir, fs::Permissions::from_mode(0o755));

        assert!(res.is_err(), "in-place install into read-only parent dir must fail");
        assert_eq!(
            fs::read(&current_exe).unwrap(),
            b"original-v0.3.8",
            "failed in-place install must leave existing .app bundle untouched"
        );
        assert!(
            dmg_path.exists(),
            "failed in-place install must keep .dmg intact for Finder fallback"
        );
        assert_no_mount_under(&root);
    }
}
