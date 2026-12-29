"""Headless-safe native desktop smoke test for Windows and macOS CI runners.

Verifies the real compiled RestPulse binary on hosted desktop runners without
requiring Accessibility permissions or fixed tray coordinates:
1. Launches `--autostart` in an isolated config sandbox and confirms it stays
   alive without opening a Settings window.
2. Launches a second instance to exercise `tauri-plugin-single-instance` and
   confirms the second process exits cleanly while waking the primary instance.
3. Confirms the native Settings window (~420x768) becomes visible on screen via
   Win32 (`EnumWindows`) or macOS CoreGraphics (`CGWindowListCopyWindowInfo`).
4. Saves window diagnostics and a desktop screenshot under
   `tests/artifacts/desktop/` on failure.
"""

import ctypes
import json
import os
from pathlib import Path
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
    guard layer == 0 else { continue }
    if let bounds = w[kCGWindowBounds as String] as? [String: Any] {
        let x = (bounds["X"] as? NSNumber)?.intValue ?? 0
        let y = (bounds["Y"] as? NSNumber)?.intValue ?? 0
        let width = (bounds["Width"] as? NSNumber)?.intValue ?? 0
        let height = (bounds["Height"] as? NSNumber)?.intValue ?? 0
        if width > 0 && height > 0 {
            out.append(["x": x, "y": y, "w": width, "h": height])
        }
    }
}
if let data = try? JSONSerialization.data(withJSONObject: out),
   let text = String(data: data, encoding: .utf8) {
    print(text)
}
"""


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
        proc = subprocess.run(
            ["swift", "-e", SWIFT_WINDOWS_SCRIPT, str(pid)],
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

    raise RuntimeError(f"Unsupported platform for desktop_smoke_test: {sys.platform}")


def is_settings_window(win: dict) -> bool:
    # Settings window is 420x768 logical pixels; allow frame/DPI tolerance.
    return 360 <= win["w"] <= 640 and 620 <= win["h"] <= 1150


def wait_for(predicate, label: str, app: subprocess.Popen, timeout: float = 20.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if app.poll() is not None:
            raise AssertionError(f"Primary app exited early during {label}: code={app.returncode}")
        value = predicate()
        if value:
            return value
        time.sleep(0.25)
    raise AssertionError(f"Timed out waiting for {label}")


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
    cfg = {
        "autostart": False,
        "locale": "en",
        "work_minutes": 1,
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
    return env


def default_binary() -> Path:
    name = "restpulse.exe" if sys.platform == "win32" else "restpulse"
    return (ROOT / "src-tauri" / "target" / "debug" / name).resolve()


def main() -> int:
    if sys.platform not in ("win32", "darwin"):
        print("SKIP desktop_smoke_test.py is for Windows and macOS (Linux uses desktop_test.py)")
        return 0

    if sys.platform == "win32":
        ctypes.windll.user32.SetProcessDPIAware()

    binary = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else default_binary()
    assert binary.exists(), f"Built binary not found: {binary}"

    with tempfile.TemporaryDirectory(prefix="restpulse-ci-") as tmp:
        env = prepare_sandbox(Path(tmp))
        app = subprocess.Popen([str(binary), "--autostart"], env=env)
        try:
            # 1. Verify silent autostart stays healthy without popping up Settings.
            time.sleep(2.5)
            assert app.poll() is None, f"App exited during autostart: code={app.returncode}"
            initial_settings = [w for w in visible_windows(app.pid) if is_settings_window(w)]
            assert not initial_settings, f"Unexpected Settings window in --autostart: {initial_settings}"

            # 2. Launch second instance to verify single-instance handoff opens Settings.
            second = subprocess.run([str(binary)], env=env, timeout=15, check=False)
            assert second.returncode == 0, f"Second instance exited with {second.returncode}"

            # 3. Verify native Settings window appears on screen.
            settings_win = wait_for(
                lambda: next((w for w in visible_windows(app.pid) if is_settings_window(w)), None),
                "native Settings window",
                app,
                timeout=20.0,
            )

            # 4. Keep running briefly to ensure WebView initialization stays stable.
            time.sleep(1.5)
            assert app.poll() is None, f"App crashed after opening Settings: code={app.returncode}"
            print(f"OK  Native {sys.platform} desktop smoke test (Settings window: {settings_win})")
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
