"""Drive the installed Linux tray protocol and inspect the real Tauri windows."""
import ctypes
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

os.environ["GDK_BACKEND"] = "x11"
os.environ["GDK_SCALE"] = "1"
os.environ.pop("WAYLAND_DISPLAY", None)

import gi

gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, Gio, GLib

ROOT = Path(__file__).resolve().parents[1]
registrations = []
BUS = "org.freedesktop.DBus"
MENU = "com.canonical.dbusmenu"


def call(name, path, interface, method, args=None):
    result = bus.call_sync(name, path, interface, method, args, None,
                           Gio.DBusCallFlags.NONE, 1500, None)
    return result.unpack()


def wait(predicate, label, seconds=6):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if app.poll() is not None:
            raise AssertionError(f"App exited during {label}: {app.returncode}")
        result = predicate()
        if result:
            return result
        time.sleep(0.05)
    raise AssertionError(f"Timed out waiting for {label}")


def find_menu():
    while GLib.MainContext.default().iteration(False):
        pass
    for name in registrations:
        if not name.startswith(":"):
            continue
        pid, = call(BUS, "/org/freedesktop/DBus", BUS, "GetConnectionUnixProcessID",
                    GLib.Variant("(s)", (name,)))
        if pid != app.pid:
            continue
        path = "/org/ayatana/NotificationItem/tray_icon_tray_app_restpulse_tray"
        menu, = call(name, path, "org.freedesktop.DBus.Properties", "Get",
                     GLib.Variant("(ss)", ("org.kde.StatusNotifierItem", "Menu")))
        return name, menu


def layout():
    _, tree = call(*endpoint, MENU, "GetLayout", GLib.Variant("(iias)", (0, 1, [])))
    return {item[1]["label"]: item for item in tree[2] if "label" in item[1]}


def click(label):
    print("Click", label, flush=True)
    item = layout()[label]
    assert item[1].get("enabled", True), label
    activate(item[0])


def activate(item_id):
    call(*endpoint, MENU, "Event", GLib.Variant(
        "(isvu)", (item_id, "clicked", GLib.Variant("i", 0), 0)))


def windows():
    tree = subprocess.check_output(["xwininfo", "-root", "-tree"], text=True, timeout=2)
    result = {}
    for wid, size in re.findall(r'(0x\w+) "RestPulse".*? (\d+x\d+)\+', tree):
        info = subprocess.run(["xwininfo", "-id", wid], capture_output=True, text=True, timeout=2)
        if "Map State: IsViewable" in info.stdout:
            assert size not in result, f"Duplicate {size} windows"
            result[size] = wid
    return result


def click_window(size, x, y):
    wid = wait(lambda: windows().get(size), size)
    info = subprocess.check_output(["xwininfo", "-id", wid], text=True, timeout=2)
    left, top = map(int, re.findall(r"Absolute upper-left [XY]:\s+(-?\d+)", info))
    x11 = ctypes.CDLL("libX11.so.6")
    xtest = ctypes.CDLL("libXtst.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    display = ctypes.c_void_p(x11.XOpenDisplay(None))
    assert display.value
    xtest.XTestFakeMotionEvent(display, -1, left + x, top + y, 0)
    xtest.XTestFakeButtonEvent(display, 1, 1, 20)
    xtest.XTestFakeButtonEvent(display, 1, 0, 20)
    x11.XSync(display, 0)
    x11.XCloseDisplay(display)


def seconds(phase):
    for label in layout():
        match = re.fullmatch(rf"{phase} (\d+):(\d{{2}})", label)
        if match:
            minutes, remaining = map(int, match.groups())
            return minutes * 60 + remaining
    return None


def exercise():
    overlay = "1280x960"
    popup = "240x306"
    pill = "216x70"
    note = "320x228"
    wait(lambda: seconds("Work"), "initial work countdown")
    click("Settings")
    wait(lambda: windows().get("420x768"), "settings")
    t0 = time.perf_counter()
    click("Note •")
    wait(lambda: windows().get(note), "tray note cold open")
    note_cold_ms = (time.perf_counter() - t0) * 1000.0
    click("Note •")
    wait(lambda: note not in windows(), "tray note toggle close")
    t1 = time.perf_counter()
    click("Note •")
    wait(lambda: windows().get(note), "tray note warm open")
    note_warm_ms = (time.perf_counter() - t1) * 1000.0
    click("Note •")
    wait(lambda: note not in windows(), "tray note warm close")
    print(f"TIMING note cold={note_cold_ms:.0f}ms warm={note_warm_ms:.0f}ms", flush=True)
    assert note_warm_ms < 400, f"warm note open too slow: {note_warm_ms:.0f}ms"
    for _ in range(3):
        before = seconds("Work")
        wait(lambda: seconds("Work") < before, "timer tick")
        click("Pause")
        paused = wait(lambda: seconds("Paused"), "pause")
        time.sleep(1.1)
        assert seconds("Paused") == paused
        click("Resume")
        wait(lambda: seconds("Work") == paused, "resume")
        click("Reset")
        wait(lambda: seconds("Work") in (59, 60), "reset")

    click("Break now")
    first = wait(lambda: windows().get(overlay), "break overlay")
    wait(lambda: seconds("Break") and seconds("Break") <= 57, "break countdown")
    screen = Gdk.get_default_root_window()
    assert (screen.get_width(), screen.get_height()) == (1280, 960)
    center = Gdk.pixbuf_get_from_window(screen, 520, 360, 240, 240)
    assert center and len(set(center.get_pixels())) > 16, "Blank break overlay"
    click("Break now")
    wait(lambda: seconds("Break") and seconds("Break") <= 56, "continued break countdown")
    assert windows()[overlay] == first
    items = layout()
    assert all(not items[name][1].get("enabled", True) for name in ("Pause", "Skip", "Reset", "Note •"))
    wait(lambda: layout()["Pause"][1].get("enabled", True), "cooldown expiry", 25)
    click("Pause")
    wait(lambda: windows().get(pill) and overlay not in windows(), "paused badge")
    paused = wait(lambda: seconds("Paused"), "paused break countdown")
    click("Resume")
    wait(lambda: windows().get(overlay) and pill not in windows(), "resumed overlay")
    wait(lambda: seconds("Break") in (paused, paused - 1), "preserved break time")
    click("Skip")
    wait(lambda: seconds("Work") and overlay not in windows() and windows().get(note), "end break auto-pops persistent note")
    click("Note •")
    wait(lambda: note not in windows(), "dismiss post-break note via tray toggle")
    click("Skip")
    wait(lambda: seconds("Break") and windows().get(overlay), "skip into break")
    wait(lambda: layout()["Reset"][1].get("enabled", True), "second cooldown", 25)
    click("Reset")
    wait(lambda: seconds("Work") and overlay not in windows(), "reset from break")
    toggle_id = layout()["Pause"][0]
    for _ in range(11):
        activate(toggle_id)
    paused = wait(lambda: seconds("Paused"), "rapid tray actions")
    time.sleep(1.1)
    assert seconds("Paused") == paused
    click("Resume")
    wait(lambda: seconds("Work") and seconds("Work") < paused, "timer after rapid actions")

    # Exercise the same WebView and IPC path used by the Windows tray (pre-warmed + warm).
    t2 = time.perf_counter()
    click(next(label for label in layout() if label.startswith("Work ")))
    wait(lambda: windows().get(popup), "tray popover first open")
    tray_first_ms = (time.perf_counter() - t2) * 1000.0
    click(next(label for label in layout() if label.startswith("Work ")))
    wait(lambda: popup not in windows(), "tray popover toggle close")
    time.sleep(0.25)
    t3 = time.perf_counter()
    click(next(label for label in layout() if label.startswith("Work ")))
    wait(lambda: windows().get(popup), "tray popover warm open")
    tray_warm_ms = (time.perf_counter() - t3) * 1000.0
    print(f"TIMING tray prewarmed={tray_first_ms:.0f}ms warm={tray_warm_ms:.0f}ms", flush=True)
    assert tray_warm_ms < 400, f"warm tray open too slow: {tray_warm_ms:.0f}ms"
    time.sleep(0.6)
    click_window(popup, 170, 94)
    wait(lambda: windows().get(overlay) and popup not in windows(), "popover break")
    wait(lambda: seconds("Break") and seconds("Break") <= 58, "live break timer")
    click("Settings")
    wait(lambda: windows().get("420x768"), "settings during break")
    click("Quit")
    code = app.wait(5)
    assert code == 0
    print("OK  Native tray, real windows, countdown, cooldown, pause, resume, reset, skip and quit")


def main():
    global app, bus, endpoint
    binary = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "src-tauri/target/debug/restpulse").resolve()
    assert os.environ.get("DISPLAY") and os.environ.get("DBUS_SESSION_BUS_ADDRESS")
    Gdk.init([])
    bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    watcher = "org.kde.StatusNotifierWatcher"
    interface = Gio.DBusNodeInfo.new_for_xml(f"""<node><interface name="{watcher}">
        <method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method>
    </interface></node>""").interfaces[0]
    def register(connection, sender, path, iface, method, args, invocation):
        registrations.append(sender)
        invocation.return_value(None)
    bus.register_object("/StatusNotifierWatcher", interface, register, None, None)
    owner, = call(BUS, "/org/freedesktop/DBus", BUS, "RequestName", GLib.Variant("(su)", (watcher, 4)))
    if owner != 1:
        raise RuntimeError("Use a private D-Bus session with dbus-run-session")
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        config = root / "config/com.restpulse.app"
        config.mkdir(parents=True)
        (config / "config.json").write_text(json.dumps({
            "autostart": False, "locale": "en", "work_minutes": 1, "break_minutes": 1,
            "pre_break_notify_enabled": False, "chime_enabled": False,
        }))
        (config / "notes.json").write_text(json.dumps({
            "current": "Keep debugging persistent scratchpad",
            "updated_at_ms": 1735451940000,
            "history": [],
        }))
        env = dict(os.environ, GDK_BACKEND="x11", XDG_SESSION_TYPE="x11", GSETTINGS_BACKEND="memory")
        env.pop("WAYLAND_DISPLAY", None)
        for key in ("CONFIG", "CACHE", "RUNTIME", "DATA"):
            path = root / key.lower()
            path.mkdir(mode=0o700, exist_ok=True)
            env[f"XDG_{key}_HOME" if key != "RUNTIME" else "XDG_RUNTIME_DIR"] = str(path)
        app = subprocess.Popen([binary, "--autostart"], env=env)
        try:
            endpoint = wait(find_menu, "native tray registration")
            exercise()
        except Exception:
            output = ROOT / "tests/artifacts/desktop"
            output.mkdir(parents=True, exist_ok=True)
            screen = Gdk.get_default_root_window()
            if screen:
                shot = Gdk.pixbuf_get_from_window(screen, 0, 0, screen.get_width(), screen.get_height())
                if shot:
                    shot.savev(str(output / "failure.png"), "png", [], [])
            if app.poll() is None:
                with (output / "threads.txt").open("w") as log:
                    for task in Path(f"/proc/{app.pid}/task").glob("*"):
                        print(task.name, (task / "comm").read_text().strip(),
                              (task / "wchan").read_text().strip(), file=log)
            raise
        finally:
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(3)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait()


if __name__ == "__main__":
    main()
