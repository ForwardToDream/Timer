#!/usr/bin/env python3
"""Cross-platform local CI runner for RestPulse (Ubuntu/Linux, Windows, macOS).

Runs the full verification suite matching the current host OS so developers can
validate architecture, i18n, performance guardrails, Rust tests, and real native
desktop behavior locally before pushing to GitHub Actions.

Usage:
  python3 tests/run_ci.py                 # Full OS-matched CI verification
  python3 tests/run_ci.py --skip-desktop  # Static + unit (+ visual on Linux) only
  python3 tests/run_ci.py --real-desktop  # Linux: also benchmark on live DISPLAY
"""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
CARGO_TOML = ROOT / "src-tauri" / "Cargo.toml"


def run_step(title: str, cmd: list[str], env: dict[str, str] | None = None) -> None:
    print(f"==> {title}", flush=True)
    result = subprocess.run(cmd, cwd=ROOT, env=env, check=False)
    if result.returncode != 0:
        raise SystemExit(result.returncode)


def run_cargo(subcmd: str, extra: list[str] | None = None) -> None:
    args = ["cargo", subcmd, "--offline", "--locked", "--manifest-path", str(CARGO_TOML), *(extra or [])]
    env = os.environ.copy()
    if sys.platform.startswith("linux") and shutil.which("lld"):
        env.setdefault("RUSTFLAGS", "-C link-arg=-fuse-ld=lld")
    result = subprocess.run(args, cwd=ROOT, env=env, check=False)
    if result.returncode != 0:
        # Retry online once in case the local Cargo cache is not yet populated.
        online_args = ["cargo", subcmd, "--locked", "--manifest-path", str(CARGO_TOML), *(extra or [])]
        retry = subprocess.run(online_args, cwd=ROOT, env=env, check=False)
        if retry.returncode != 0:
            raise SystemExit(retry.returncode)


def linux_xvfb_env() -> dict[str, str]:
    env = os.environ.copy()
    env["WEBKIT_DISABLE_COMPOSITING_MODE"] = "1"
    env["GDK_BACKEND"] = "x11"
    env["GDK_SCALE"] = "1"
    env["GSETTINGS_BACKEND"] = "memory"
    env.pop("WAYLAND_DISPLAY", None)
    return env


def run_linux_desktop_suite(real_desktop: bool) -> None:
    xvfb = shutil.which("xvfb-run")
    dbus = shutil.which("dbus-run-session")
    if not xvfb or not dbus:
        raise SystemExit("error: Linux desktop CI requires xvfb-run and dbus-run-session")

    env = linux_xvfb_env()
    run_step(
        "Headless WebKitGTK visual & behavioral regression tests",
        [xvfb, "-a", "-s", "-screen 0 1440x900x24 -extension GLX", sys.executable, "tests/visual_test.py"],
        env=env,
    )

    bus_args = []
    if os.environ.get("RESTPULSE_TEST_BUS_CONFIG"):
        bus_args.append(f"--config-file={os.environ['RESTPULSE_TEST_BUS_CONFIG']}")
    run_step(
        "Native Linux tray, windows & warm/cold latency tests",
        [
            dbus,
            *bus_args,
            "--",
            xvfb,
            "-a",
            "-s",
            "-screen 0 1280x960x24 -extension GLX",
            sys.executable,
            "tests/desktop_test.py",
        ],
        env=env,
    )

    if real_desktop:
        if not os.environ.get("DISPLAY"):
            raise SystemExit("error: --real-desktop requires an active DISPLAY")
        real_env = os.environ.copy()
        real_env["GDK_BACKEND"] = "x11"
        run_step(
            "Live Linux desktop latency & RSS benchmark (real compositor)",
            [dbus, "--", sys.executable, "tests/desktop_smoke_test.py", "--real-desktop"],
            env=real_env,
        )


def main() -> int:
    parser = argparse.ArgumentParser(description="Run RestPulse CI locally for the current OS.")
    parser.add_argument("--skip-desktop", action="store_true", help="Skip native desktop window tests")
    parser.add_argument(
        "--real-desktop",
        action="store_true",
        help="On Linux, also benchmark latency and RSS on the live host DISPLAY",
    )
    args = parser.parse_args()

    node = shutil.which("node")
    if node:
        print("==> JS syntax check", flush=True)
        for js in sorted((ROOT / "ui").glob("*.js")):
            res = subprocess.run([node, "--check", str(js)], cwd=ROOT, check=False)
            if res.returncode != 0:
                return res.returncode
        print("OK  JS syntax", flush=True)
    else:
        print("SKIP JS syntax check (node not installed)", flush=True)

    run_step("Architecture & IPC contract checks", [sys.executable, "tests/arch_test.py"])
    run_step("Performance, payload & anti-bloat guardrails", [sys.executable, "tests/perf_test.py"])
    run_step("i18n & UI hygiene tests", [sys.executable, "tests/i18n_test.py"])

    print("==> Rust unit tests", flush=True)
    run_cargo("test")
    print("==> Build native application", flush=True)
    run_cargo("build")

    if args.skip_desktop:
        print("==> Skipped native desktop tests (--skip-desktop)", flush=True)
        return 0

    if sys.platform.startswith("linux"):
        run_linux_desktop_suite(real_desktop=args.real_desktop)
    elif sys.platform in ("win32", "darwin"):
        run_step(
            f"Native {sys.platform} desktop smoke & latency tests",
            [sys.executable, "tests/desktop_smoke_test.py"],
        )
    else:
        print(f"SKIP desktop tests on unsupported OS: {sys.platform}", flush=True)

    print(f"==> All local CI checks passed on {sys.platform}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
