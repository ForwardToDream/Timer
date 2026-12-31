#!/usr/bin/env python3
"""Automated architecture, DAG dependency, and IPC contract checks for RestPulse.

Enforces AGENTS.md architectural constraints mechanically on every test run:
1. Strict unidirectional Rust module layering (zero cycles, pure Layer 0).
2. Frontend <-> Backend Tauri IPC command parity.
3. Frontend asset integrity & single-source shared utilities (no duplication).
"""

import json
import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUST_SRC = ROOT / "src-tauri" / "src"
UI_DIR = ROOT / "ui"

# Strict unidirectional layer map: a module may only import modules in a strictly lower
# layer (or peer pure modules inside Layer 0 obeying the explicit acyclic order).
RUST_LAYERS = {
    # Layer 0: pure domain & system primitives (NO tauri runtime imports!)
    "audio": 0,
    "display": 0,
    "i18n": 0,
    "installer": 0,
    "luminance": 0,
    "notes": 0,
    "config": 0,
    "theme": 0,
    "timer": 0,
    "tray_icon": 0,
    "updater": 0,
    "upgrade": 0,
    # Layer 1: encapsulated shared runtime state
    "state": 1,
    # Layer 2: platform UI adapters (must NOT import each other or Layer 3)
    "tray": 2,
    "windows": 2,
    # Layer 3: orchestration & entrypoints
    "actions": 3,
    "commands": 3,
    "runner": 3,
    "lib": 4,
    "main": 5,
}

LAYER0_PURE = {"audio", "display", "i18n", "installer", "luminance", "notes", "config", "theme", "timer", "tray_icon", "updater", "upgrade"}


def extract_crate_deps(source: str) -> set[str]:
    deps: set[str] = set()
    # Strip #[cfg(test)] block so test-only helper imports don't affect runtime DAG
    prod = source.split("#[cfg(test)]")[0]
    for m in re.finditer(r"\buse\s+crate::(\w+)", prod):
        deps.add(m.group(1))
    for m in re.finditer(r"\buse\s+crate::\{([^}]+)\}", prod):
        for item in m.group(1).split(","):
            name = item.strip().split("::")[0].strip()
            if name and name != "self":
                deps.add(name)
    for m in re.finditer(r"\bcrate::(\w+)::", prod):
        deps.add(m.group(1))
    return deps


def test_rust_layered_dag() -> None:
    rs_files = sorted(RUST_SRC.glob("*.rs"))
    graph: dict[str, set[str]] = {}

    for path in rs_files:
        mod = path.stem
        assert mod in RUST_LAYERS, f"unclassified Rust module '{mod}' — assign layer in tests/arch_test.py"
        src = path.read_text(encoding="utf-8")
        prod = src.split("#[cfg(test)]")[0]

        if mod in LAYER0_PURE:
            assert "use tauri" not in prod and "tauri::" not in prod, (
                f"Layer-0 pure module '{mod}.rs' must not depend on tauri runtime"
            )

        deps = extract_crate_deps(src)
        deps.discard(mod)
        graph[mod] = deps

        my_layer = RUST_LAYERS[mod]
        for dep in sorted(deps):
            assert dep in RUST_LAYERS, f"{mod}.rs imports unknown crate module '{dep}'"
            dep_layer = RUST_LAYERS[dep]
            if my_layer == 0:
                assert dep_layer == 0, f"Layer-0 module '{mod}' cannot import higher-layer '{dep}'"
            elif my_layer == 2:
                assert dep_layer < 2, f"Layer-2 adapter '{mod}' cannot import peer/higher module '{dep}'"
            elif my_layer == 3:
                # actions may be imported by commands; runner & actions stay strictly below lib
                if mod == "commands":
                    assert dep_layer <= 3 and dep != "runner", f"commands.rs invalid import '{dep}'"
                else:
                    assert dep_layer < 3, f"Layer-3 module '{mod}' cannot import peer/higher module '{dep}'"

    # Cycle detection (DFS 3-color)
    state: dict[str, int] = {}

    def dfs(node: str, stack: list[str]) -> None:
        state[node] = 1
        for nxt in sorted(graph.get(node, ())):
            if state.get(nxt) == 1:
                cycle = " -> ".join(stack[stack.index(nxt) :] + [nxt])
                raise AssertionError(f"circular Rust module dependency detected: {cycle}")
            if state.get(nxt, 0) == 0:
                dfs(nxt, stack + [nxt])
        state[node] = 2

    for node in sorted(graph):
        if state.get(node, 0) == 0:
            dfs(node, [node])

    print(f"OK  Rust layered DAG ({len(graph)} modules, 0 cycles, {len(LAYER0_PURE)} pure Layer-0)")


def test_ipc_contract_parity() -> None:
    cmd_src = (RUST_SRC / "commands.rs").read_text(encoding="utf-8")
    defined_cmds = set(re.findall(r"#\[tauri::command\]\s*pub\s+(?:async\s+)?fn\s+(\w+)", cmd_src))
    assert defined_cmds, "no #[tauri::command] found in commands.rs"

    lib_src = (RUST_SRC / "lib.rs").read_text(encoding="utf-8")
    m = re.search(r"tauri::generate_handler!\[(.*?)\]", lib_src, re.S)
    assert m, "missing tauri::generate_handler! in lib.rs"
    registered_cmds = set(re.findall(r"commands::(\w+)", m.group(1)))

    assert defined_cmds == registered_cmds, (
        f"IPC commands defined vs registered mismatch: {defined_cmds ^ registered_cmds}"
    )

    ui_invoked: set[str] = set()
    for js_path in sorted(UI_DIR.glob("*.js")):
        text = js_path.read_text(encoding="utf-8")
        for im in re.finditer(r'\binvoke\(\s*["\']([a-z0-9_]+)["\']', text):
            ui_invoked.add(im.group(1))

    missing_backend = sorted(ui_invoked - registered_cmds)
    assert not missing_backend, f"frontend invokes unregistered IPC commands: {missing_backend}"
    print(f"OK  IPC contract parity ({len(registered_cmds)} backend commands, {len(ui_invoked)} UI calls)")


def test_frontend_modularity_and_assets() -> None:
    # Verify all <script src> and <link href> in ui/*.html resolve to real files
    checked_refs = 0
    for html_path in sorted(UI_DIR.glob("*.html")):
        text = html_path.read_text(encoding="utf-8")
        assert "<select" not in text, f"native <select> forbidden in {html_path.name}"
        for attr in ("src", "href"):
            for m in re.finditer(rf'{attr}="([^"]+)"', text):
                target = UI_DIR / m.group(1)
                assert target.exists(), f"{html_path.name} references missing asset '{m.group(1)}'"
                checked_refs += 1

    # Verify page controllers reuse shared.js rather than copy-pasting helpers
    for page_js in ("settings.js", "break.js", "pill.js", "orb.js", "note.js", "tray.js"):
        text = (UI_DIR / page_js).read_text(encoding="utf-8")
        assert "RestPulseShared" in text, f"{page_js} must reuse window.RestPulseShared"
        assert "function formatMMSS(" not in text, f"{page_js} duplicates formatMMSS (use shared.js)"
        assert "function pad(" not in text, f"{page_js} duplicates pad (use shared.js)"

    # Verify modular stylesheets exist, have balanced braces, and monolithic theme.css is gone
    for css in ("tokens.css", "settings.css", "break.css", "pill.css", "orb.css", "note.css", "tray.css"):
        css_path = UI_DIR / "styles" / css
        assert css_path.exists(), f"missing modular stylesheet ui/styles/{css}"
        css_text = re.sub(r"/\*.*?\*/", "", css_path.read_text(encoding="utf-8"), flags=re.S)
        assert css_text.count("{") == css_text.count("}"), f"unbalanced braces in ui/styles/{css}"
    assert not (UI_DIR / "styles" / "theme.css").exists(), "legacy monolithic ui/styles/theme.css should be removed"

    print(f"OK  Frontend modularity & assets ({checked_refs} verified HTML asset refs)")


def test_window_compositor_safety() -> None:
    """Prevent compositor black-curtain, full-screen input lock, and GTK sizing regressions."""
    src = (RUST_SRC / "windows.rs").read_text(encoding="utf-8")
    # Split by top-level function definitions and inspect each window builder function.
    fn_blocks = re.split(r"(?m)^(?:pub\s+)?fn\s+", src)
    checked = 0
    for block in fn_blocks[1:]:
        name = block.split("(", 1)[0].strip()
        if "WebviewWindowBuilder::new" not in block:
            continue
        checked += 1
        # Strip line comments before checking builder method calls
        code = re.sub(r"//.*", "", block)
        has_transparent = ".transparent(true)" in code
        has_fullscreen = ".fullscreen(true)" in code
        assert not (has_transparent and has_fullscreen), (
            f"windows.rs::{name} must NEVER combine .transparent(true) with .fullscreen(true) "
            "(triggers GNOME Mutter opaque black fullscreen curtain on native Wayland)"
        )
        if name == "open_ambient_orb":
            assert ".maximized(true)" not in code, (
                "windows.rs::open_ambient_orb must stay a compact window (never .maximized(true), "
                "which blocks desktop clicks when Wayland ignores cursor passthrough)"
            )
        if name in {"open_ambient_orb", "open_note_window", "toggle_tray_menu", "build_tray_menu_window"}:
            assert ".resizable(false)" not in code, (
                f"windows.rs::{name} must not set .resizable(false) (causes GTK3/WebKitGTK minimum-size inflation)"
            )
    assert checked >= 6, f"expected >=6 WebviewWindowBuilder functions in windows.rs, found {checked}"
    print(f"OK  Window compositor safety ({checked} builders, 0 transparent+fullscreen, compact orb)")


def test_window_dispatch() -> None:
    commands = (RUST_SRC / "commands.rs").read_text(encoding="utf-8")
    for name in ("start_break_now", "skip_phase", "toggle_pause", "pause_break",
                 "open_settings", "preview_break", "toggle_note", "update_note",
                 "clear_note", "restore_note_history", "close_note_window",
                 "check_for_updates", "install_update", "open_release_page"):
        assert f"pub async fn {name}(" in commands, f"{name} must create windows asynchronously"
    capabilities = json.loads((ROOT / "src-tauri/capabilities/default.json").read_text())
    assert {"tray-menu", "note"}.issubset(capabilities["windows"])
    assert "core:event:default" in capabilities["permissions"]
    print("OK  Async window commands and event permissions")


def test_version_single_source_of_truth() -> None:
    """Enforce src-tauri/Cargo.toml as the single app version source."""
    cargo_toml = tomllib.loads((ROOT / "src-tauri" / "Cargo.toml").read_text(encoding="utf-8"))
    version = cargo_toml["package"]["version"]
    assert re.fullmatch(r"\d+\.\d+\.\d+", version), f"invalid semver in src-tauri/Cargo.toml: {version}"

    tauri_conf = json.loads((ROOT / "src-tauri" / "tauri.conf.json").read_text(encoding="utf-8"))
    assert "version" not in tauri_conf, (
        "src-tauri/tauri.conf.json must omit 'version'; edit src-tauri/Cargo.toml only "
        "(Tauri v2 inherits Cargo.toml version automatically)"
    )

    cargo_lock = tomllib.loads((ROOT / "src-tauri" / "Cargo.lock").read_text(encoding="utf-8"))
    lock_versions = [p["version"] for p in cargo_lock.get("package", []) if p.get("name") == "restpulse"]
    assert lock_versions == [version], (
        f"src-tauri/Cargo.lock restpulse version {lock_versions} != Cargo.toml '{version}'; "
        "run `cargo update --workspace --offline --manifest-path src-tauri/Cargo.toml` to sync"
    )

    settings_html = (UI_DIR / "settings.html").read_text(encoding="utf-8")
    assert not re.search(r'id="updateLabel"[^>]*>[^<]*\d+\.\d+\.\d+', settings_html), (
        "ui/settings.html must not hardcode the app version; runtime IPC populates #updateLabel"
    )
    settings_js = (UI_DIR / "settings.js").read_text(encoding="utf-8")
    assert not re.search(r'current_version\s*\|\|\s*["\']\d+\.\d+\.\d+["\']', settings_js), (
        "ui/settings.js must not hardcode a fallback app version"
    )
    print(f"OK  Single-source versioning (v{version} in Cargo.toml + Cargo.lock, 0 duplicates)")


def main() -> int:
    test_rust_layered_dag()
    test_ipc_contract_parity()
    test_frontend_modularity_and_assets()
    test_window_compositor_safety()
    test_window_dispatch()
    test_version_single_source_of_truth()
    return 0


if __name__ == "__main__":
    sys.exit(main())
