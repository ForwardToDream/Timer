"""Cross-platform native desktop smoke & latency test for Windows, macOS, and Linux.

Verifies the real compiled RestPulse binary without fragile screen coordinates:
1. Launches `--autostart` in an isolated config sandbox with `RESTPULSE_TEST_IPC=1`,
   waits for idle `tray-menu` pre-warming, and confirms zero visible windows.
2. Measures pre-warmed first open and warm reuse open latency for `tray-menu` (~224x284).
3. Measures cold first open and warm `hide()`-reused open latency for `note` (~304x212).
4. Launches a standard second instance to verify `tauri-plugin-single-instance`
   opens the native Settings window (~420x768) cleanly.
5. Shuts down cleanly via `--test-quit` and saves diagnostics on failure.
"""

import ctypes
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
ARTIFACT_DIR = ROOT / "tests" / "artifacts" / "desktop"

SWIFT_WINDOWS_SCRIPT = r"""
import CoreGraphics
import Foundation

let pid = Int32(CommandLine.arguments[1]) ?? -1
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
var out: [[String: Any]] = []
for w in list {
    guard let owner = w[kCGWindowOwnerPID as String] as? Int32, owner == pid else { continue }
    let layer = w[kCGWindowLayer as String] as? Int ?? 0
    // Include normal (0) and floating/always-on-top (3) windows; exclude menu bar status items (25).
    guard layer >= 0 && layer < 20 else { continue }
    if let bounds = w[kCGWindowBounds as String] as? [String: Any] {
        let x = (bounds["X"] as? NSNumber)?.intValue ?? 0
        let y = (bounds["Y"] as? NSNumber)?.intValue ?? 0
        let width = (bounds["Width"] as? NSNumber)?.intValue ?? 0
        let height = (bounds["Height"] as? NSNumber)?.intValue ?? 0
        if width > 0 && height > 0 {
            out.append(["x": x, "y": y, "w": width, "h": height, "layer": layer])
        }
    }
}
if let data = try? JSONSerialization.data(withJSONObject: out),
   let text = String(data: data, encoding: .utf8) {
    print(text)
}
"""

_MACOS_WINLIST_BIN: Path | None = None


def prepare_macos_winlist(root: Path) -> None:
    global _MACOS_WINLIST_BIN
    if sys.platform != "darwin":
        return
    src = root / "winlist.swift"
    out = root / "winlist"
    src.write_text(SWIFT_WINDOWS_SCRIPT, encoding="utf-8")
    proc = subprocess.run(
        ["swiftc", "-O", str(src), "-o", str(out)],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    if proc.returncode == 0 and out.exists():
        _MACOS_WINLIST_BIN = out


def visible_windows(pid: int) -> list[dict]:
    if sys.platform == "win32":
        from ctypes import wintypes

        user = ctypes.windll.user32
        result: list[dict] = []

        @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        def visit(hwnd, _):
            owner = wintypes.DWORD()
            user.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
            if owner.value == pid and user.IsWindowVisible(hwnd):
                rect = wintypes.RECT()
                if user.GetWindowRect(hwnd, ctypes.byref(rect)):
                    w = rect.right - rect.left
                    h = rect.bottom - rect.top
                    if w > 0 and h > 0:
                        buf = ctypes.create_unicode_buffer(256)
                        user.GetWindowTextW(hwnd, buf, 256)
                        result.append({
                            "x": rect.left,
                            "y": rect.top,
                            "w": w,
                            "h": h,
                            "title": buf.value,
                        })
            return True

        user.EnumWindows(visit, 0)
        return result

    if sys.platform == "darwin":
        cmd = (
            [str(_MACOS_WINLIST_BIN), str(pid)]
            if _MACOS_WINLIST_BIN is not None
            else ["swift", "-e", SWIFT_WINDOWS_SCRIPT, str(pid)]
        )
        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            timeout=15,
            check=False,
        )
        if proc.returncode != 0 or not proc.stdout.strip():
            return []
        try:
            return json.loads(proc.stdout.strip())
        except json.JSONDecodeError:
            return []

    if sys.platform.startswith("linux"):
        proc = subprocess.run(
            ["xwininfo", "-root", "-tree"],
            capture_output=True,
            text=True,
            timeout=3,
            check=False,
        )
        if proc.returncode != 0:
            return []
        result = []
        for wid, w_s, h_s, x_s, y_s in re.findall(
            r'(0x\w+)\s+"RestPulse".*?(\d+)x(\d+)\+(-?\d+)\+(-?\d+)', proc.stdout
        ):
            info = subprocess.run(
                ["xwininfo", "-id", wid],
                capture_output=True,
                text=True,
                timeout=2,
                check=False,
            )
            if "Map State: IsViewable" in info.stdout:
                result.append({
                    "x": int(x_s),
                    "y": int(y_s),
                    "w": int(w_s),
                    "h": int(h_s),
                    "title": "RestPulse",
                })
        return result

    raise RuntimeError(f"Unsupported platform for desktop_smoke_test: {sys.platform}")


def is_tray_window(win: dict) -> bool:
    w, h = win["w"], win["h"]
    ratio = w / max(1, h)
    return 180 <= w <= 680 and 230 <= h <= 860 and 0.65 <= ratio <= 0.95


def is_note_window(win: dict) -> bool:
    w, h = win["w"], win["h"]
    ratio = w / max(1, h)
    return 250 <= w <= 920 and 170 <= h <= 640 and 1.25 <= ratio <= 1.65


def is_settings_window(win: dict) -> bool:
    w, h = win["w"], win["h"]
    ratio = w / max(1, h)
    return 360 <= w <= 1150 and 520 <= h <= 1950 and 0.45 <= ratio <= 0.85


def poll_interval() -> float:
    if sys.platform == "darwin" and _MACOS_WINLIST_BIN is None:
        return 0.08
    return 0.025


def wait_for(predicate, label: str, app: subprocess.Popen, timeout: float = 15.0):
    deadline = time.monotonic() + timeout
    step = poll_interval()
    while time.monotonic() < deadline:
        if app.poll() is not None:
            raise AssertionError(f"Primary app exited early during {label}: code={app.returncode}")
        value = predicate()
        if value:
            return value
        time.sleep(step)
    raise AssertionError(f"Timed out waiting for {label}")


def linux_rss_mb(pid: int) -> float | None:
    if not sys.platform.startswith("linux"):
        return None
    try:
        for line in Path(f"/proc/{pid}/status").read_text(encoding="utf-8").splitlines():
            if line.startswith("VmRSS:"):
                kb = int(line.split()[1])
                return kb / 1024.0
    except OSError:
        return None
    return None


def save_failure_evidence(pid: int) -> None:
    ARTIFACT_DIR.mkdir(parents=True, exist_ok=True)
    try:
        wins = visible_windows(pid)
    except Exception as exc:
        wins = [{"error": str(exc)}]
    (ARTIFACT_DIR / "windows.json").write_text(json.dumps(wins, indent=2), encoding="utf-8")

    shot = ARTIFACT_DIR / "failure.png"
    if sys.platform == "win32":
        ps = (
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; "
            "$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; "
            "$bmp = New-Object System.Drawing.Bitmap $b.Width,$b.Height; "
            "$g = [System.Drawing.Graphics]::FromImage($bmp); "
            "$g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); "
            f"$bmp.Save('{shot.as_posix()}', [System.Drawing.Imaging.ImageFormat]::Png)"
        )
        subprocess.run(["powershell", "-NoProfile", "-Command", ps], check=False, timeout=15)
    elif sys.platform == "darwin":
        subprocess.run(["screencapture", "-x", str(shot)], check=False, timeout=15)


def prepare_sandbox(root: Path) -> dict[str, str]:
    env = dict(os.environ)
    env["RESTPULSE_TEST_IPC"] = "1"
    cfg = {
        "autostart": False,
        "locale": "en",
        "work_minutes": 10,
        "break_minutes": 1,
        "pre_break_notify_enabled": False,
        "chime_enabled": False,
    }
    if sys.platform == "win32":
        appdata = root / "appdata"
        local = root / "localappdata"
        cfg_dir = appdata / "com.restpulse.app"
        cfg_dir.mkdir(parents=True, exist_ok=True)
        local.mkdir(parents=True, exist_ok=True)
        (cfg_dir / "config.json").write_text(json.dumps(cfg), encoding="utf-8")
        env["APPDATA"] = str(appdata)
        env["LOCALAPPDATA"] = str(local)
    elif sys.platform == "darwin":
        home = root / "home"
        cfg_dir = home / "Library" / "Application Support" / "com.restpulse.app"
        cfg_dir.mkdir(parents=True, exist_ok=True)
        (cfg_dir / "config.json").write_text(json.dumps(cfg), encoding="utf-8")
        env["HOME"] = str(home)
    else:
        cfg_dir = root / "config" / "com.restpulse.app"
        cfg_dir.mkdir(parents=True, exist_ok=True)
        (cfg_dir / "config.json").write_text(json.dumps(cfg), encoding="utf-8")
        for key in ("CONFIG", "CACHE", "DATA"):
            path = root / key.lower()
            path.mkdir(mode=0o700, exist_ok=True)
            env[f"XDG_{key}_HOME"] = str(path)
        env.setdefault("GDK_BACKEND", "x11")
    return env


def default_binary() -> Path:
    name = "restpulse.exe" if sys.platform == "win32" else "restpulse"
    return (ROOT / "src-tauri" / "target" / "debug" / name).resolve()


def send_cmd(binary: Path, env: dict[str, str], *args: str) -> None:
    proc = subprocess.run([str(binary), *args], env=env, timeout=15, check=False)
    assert proc.returncode == 0, f"IPC command {args} exited with {proc.returncode}"


def measure_toggle(
    binary: Path,
    env: dict[str, str],
    app: subprocess.Popen,
    flag: str,
    matcher,
    label: str,
) -> float:
    t0 = time.perf_counter()
    send_cmd(binary, env, flag)
    wait_for(
        lambda: next((w for w in visible_windows(app.pid) if matcher(w)), None),
        f"{label} visible",
        app,
        timeout=15.0,
    )
    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    if any(matcher(w) for w in visible_windows(app.pid)):
        send_cmd(binary, env, flag)
    wait_for(
        lambda: not any(matcher(w) for w in visible_windows(app.pid)),
        f"{label} hidden",
        app,
        timeout=10.0,
    )
    time.sleep(0.25)
    return elapsed_ms


def main() -> int:
    real_desktop = "--real-desktop" in sys.argv
    pos_args = [a for a in sys.argv[1:] if not a.startswith("-")]

    if sys.platform.startswith("linux") and not real_desktop:
        print("SKIP desktop_smoke_test.py on Linux without --real-desktop (Linux CI uses desktop_test.py)")
        return 0
    if sys.platform not in ("win32", "darwin") and not sys.platform.startswith("linux"):
        print(f"SKIP desktop_smoke_test.py unsupported platform: {sys.platform}")
        return 0
    if sys.platform.startswith("linux") and not os.environ.get("DISPLAY"):
        raise RuntimeError("--real-desktop requires an active X11/XWayland DISPLAY")

    if sys.platform == "win32":
        ctypes.windll.user32.SetProcessDPIAware()

    binary = Path(pos_args[0]).resolve() if pos_args else default_binary()
    assert binary.exists(), f"Built binary not found: {binary}"

    with tempfile.TemporaryDirectory(prefix="restpulse-ci-") as tmp:
        tmp_path = Path(tmp)
        prepare_macos_winlist(tmp_path)
        env = prepare_sandbox(tmp_path)
        app = subprocess.Popen([str(binary), "--autostart"], env=env)
        try:
            # 1. Wait for idle pre-warming (1.2s) and confirm zero visible windows.
            time.sleep(2.2)
            assert app.poll() is None, f"App exited during autostart: code={app.returncode}"
            initial_visible = [
                w for w in visible_windows(app.pid)
                if is_tray_window(w) or is_note_window(w) or is_settings_window(w)
            ]
            assert not initial_visible, f"Unexpected visible window in --autostart: {initial_visible}"

            # 2. Measure pre-warmed first open + warm open for tray-menu.
            tray_first_ms = measure_toggle(binary, env, app, "--test-toggle-tray", is_tray_window, "tray first")
            tray_warm_ms = measure_toggle(binary, env, app, "--test-toggle-tray", is_tray_window, "tray warm")

            # 3. Measure cold first open + hide()-reused warm open for note.
            note_cold_ms = measure_toggle(binary, env, app, "--test-toggle-note", is_note_window, "note cold")
            note_warm_ms = measure_toggle(binary, env, app, "--test-toggle-note", is_note_window, "note warm")

            # 4. Launch standard second instance to verify single-instance opens Settings.
            t_set = time.perf_counter()
            send_cmd(binary, env)
            settings_win = wait_for(
                lambda: next((w for w in visible_windows(app.pid) if is_settings_window(w)), None),
                "native Settings window",
                app,
                timeout=20.0,
            )
            settings_ms = (time.perf_counter() - t_set) * 1000.0

            rss = linux_rss_mb(app.pid)
            rss_note = f", RSS={rss:.1f}MB" if rss is not None else ""
            print(
                f"OK  Native {sys.platform} desktop smoke & latency "
                f"(tray prewarmed={tray_first_ms:.0f}ms warm={tray_warm_ms:.0f}ms, "
                f"note cold={note_cold_ms:.0f}ms warm={note_warm_ms:.0f}ms, "
                f"settings={settings_ms:.0f}ms{rss_note}; win={settings_win})"
            )

            # 5. Clean shutdown via single-instance quit hook.
            send_cmd(binary, env, "--test-quit")
            code = app.wait(timeout=8)
            assert code == 0, f"App exited with non-zero code on quit: {code}"
        except Exception:
            save_failure_evidence(app.pid)
            raise
        finally:
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait(timeout=5)
    return 0


if __name__ == "__main__":
    sys.exit(main())
