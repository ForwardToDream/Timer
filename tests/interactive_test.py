"""Exercise a running RestPulse build on an interactive Windows or macOS desktop."""
import argparse
import ctypes
from ctypes import wintypes
from pathlib import Path
import sys
import time


def windows(pid):
    if sys.platform == "darwin":
        import Quartz as q
        entries = q.CGWindowListCopyWindowInfo(q.kCGWindowListOptionOnScreenOnly, q.kCGNullWindowID)
        return [(r["X"], r["Y"], r["Width"], r["Height"]) for w in entries
                if w["kCGWindowOwnerPID"] == pid for r in [w["kCGWindowBounds"]]]

    user = ctypes.windll.user32
    result = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def visit(handle, _):
        owner = wintypes.DWORD()
        user.GetWindowThreadProcessId(handle, ctypes.byref(owner))
        if owner.value == pid and user.IsWindowVisible(handle):
            rect = wintypes.RECT()
            if user.GetWindowRect(handle, ctypes.byref(rect)):
                result.append((rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top))
        return True

    user.EnumWindows(visit, 0)
    return result


def wait(predicate, name):
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        result = predicate()
        if result:
            return result
        time.sleep(0.1)
    raise TimeoutError(name)


def exercise(pid, tray, mouse):
    def find(width, height):
        matches = [r for r in windows(pid) if abs(r[2] - width) < 5 and abs(r[3] - height) < 5]
        if len(matches) > 1:
            raise AssertionError(f"Duplicate windows: {matches}")
        return matches[0] if matches else None

    def popup():
        t0 = time.perf_counter()
        mouse.click(*tray)
        rect = wait(lambda: find(240, 306), "open tray menu")
        print(f"  tray popup visible in {(time.perf_counter() - t0) * 1000:.0f}ms", flush=True)
        time.sleep(0.3)
        return rect

    def action(x, y):
        left, top, _, _ = popup()
        mouse.click(left + x, top + y)
        wait(lambda: not find(240, 306), "dismiss menu")
        time.sleep(0.35)

    def overlay():
        return find(*mouse.size())

    def countdown():
        left, top, _, _ = popup()
        def capture():
            image = mouse.screenshot()
            scale = image.width / mouse.size().width
            box = (left + 144, top + 12, left + 210, top + 38)
            return image.crop(tuple(round(value * scale) for value in box))

        first = capture()
        time.sleep(1.2)
        second = capture()
        mouse.press("esc")
        wait(lambda: not find(240, 306), "Escape")
        time.sleep(0.35)
        return first.tobytes() != second.tobytes()

    if not countdown():
        raise AssertionError("Work countdown stalled")
    action(70, 94)
    if countdown():
        raise AssertionError("Paused countdown changed")
    action(70, 94)
    if not countdown():
        raise AssertionError("Resume failed")
    action(172, 164)
    for x, y in [(172, 94), (70, 164)] * 2:
        action(x, y)
        wait(overlay, "full-screen break")
        time.sleep(1)
        mouse.hotkey("ctrl", "shift", "alt", "e")
        wait(lambda: not overlay(), "emergency exit")
    action(120, 218)
    wait(lambda: find(320, 228), "note window open")
    action(120, 218)
    wait(lambda: not find(320, 228), "note window toggle close")
    action(70, 266)
    wait(lambda: any(r[2] == 420 for r in windows(pid)), "settings")
    if not countdown():
        raise AssertionError("Timer stopped responding")
    print("OK  Desktop tray, live countdown, pause, resume, reset, break, skip, exit and settings")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("pid", type=int)
    parser.add_argument("--tray", nargs=2, type=int, required=True)
    args = parser.parse_args()
    if sys.platform not in ("win32", "darwin"):
        parser.error("Use desktop_test.py for Linux")
    if sys.platform == "win32":
        ctypes.windll.user32.SetProcessDPIAware()
    import pyautogui

    try:
        exercise(args.pid, args.tray, pyautogui)
    except Exception:
        output = Path(__file__).parent / "artifacts/desktop"
        output.mkdir(parents=True, exist_ok=True)
        pyautogui.screenshot().save(output / "failure.png")
        print("Visible windows:", windows(args.pid))
        raise


if __name__ == "__main__":
    main()
