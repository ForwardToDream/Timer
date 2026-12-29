#!/usr/bin/env python3
"""Automated performance, bundle-size, and anti-bloat guardrails for RestPulse.

Prevents silent performance degradation and monolithic file bloat:
1. Frontend asset payload budget (`ui/` total & per-file caps).
2. Source modularity cap (no single .rs / .js / .css source file exceeds 900 lines).
3. Release binary size check (when a release build artifact is present).
"""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
UI_DIR = ROOT / "ui"
RUST_SRC = ROOT / "src-tauri" / "src"
RELEASE_BIN = ROOT / "src-tauri" / "target" / "release" / "restpulse"

MAX_UI_TOTAL_KB = 256.0
MAX_UI_FILE_KB = 40.0
MAX_SOURCE_LINES = 900
MAX_RELEASE_MB = 25.0


def test_frontend_payload_budget() -> None:
    total_bytes = 0
    largest_name = ""
    largest_bytes = 0

    for path in sorted(UI_DIR.rglob("*")):
        if not path.is_file():
            continue
        size = path.stat().st_size
        total_bytes += size
        if size > largest_bytes:
            largest_bytes = size
            largest_name = str(path.relative_to(ROOT))
        size_kb = size / 1024.0
        assert size_kb <= MAX_UI_FILE_KB, (
            f"{path.relative_to(ROOT)} is {size_kb:.1f} KB (cap {MAX_UI_FILE_KB:.0f} KB)"
        )

    total_kb = total_bytes / 1024.0
    assert total_kb <= MAX_UI_TOTAL_KB, (
        f"total ui/ payload {total_kb:.1f} KB exceeds cap {MAX_UI_TOTAL_KB:.0f} KB"
    )
    print(
        f"OK  Frontend payload budget ({total_kb:.1f} KB / {MAX_UI_TOTAL_KB:.0f} KB cap; "
        f"largest: {largest_name} {largest_bytes / 1024.0:.1f} KB)"
    )


def test_source_modularity_line_caps() -> None:
    targets = [
        *sorted(RUST_SRC.glob("*.rs")),
        *sorted(UI_DIR.glob("*.js")),
        *sorted((UI_DIR / "styles").glob("*.css")),
    ]
    max_file = ""
    max_lines = 0
    for path in targets:
        lines = len(path.read_text(encoding="utf-8").splitlines())
        if lines > max_lines:
            max_lines = lines
            max_file = str(path.relative_to(ROOT))
        assert lines <= MAX_SOURCE_LINES, (
            f"{path.relative_to(ROOT)} has {lines} lines (cap {MAX_SOURCE_LINES}); split into smaller modules"
        )

    print(
        f"OK  Source modularity cap ({len(targets)} files checked; "
        f"largest: {max_file} {max_lines} lines / {MAX_SOURCE_LINES} cap)"
    )


def test_release_binary_budget_if_built() -> None:
    if not RELEASE_BIN.exists():
        print("SKIP Release binary size check (no target/release/restpulse built yet)")
        return
    mb = RELEASE_BIN.stat().st_size / (1024.0 * 1024.0)
    assert mb <= MAX_RELEASE_MB, f"release binary {mb:.2f} MB exceeds cap {MAX_RELEASE_MB:.0f} MB"
    print(f"OK  Release binary size ({mb:.2f} MB / {MAX_RELEASE_MB:.0f} MB cap)")


def test_rendering_and_compositor_guardrails() -> None:
    # 1. Forbid dynamic backdrop-filter on all overlay stylesheets
    for css_name in ("break.css", "orb.css", "note.css", "pill.css", "tray.css"):
        css_text = (UI_DIR / "styles" / css_name).read_text(encoding="utf-8")
        assert "backdrop-filter:" not in css_text, (
            f"ui/styles/{css_name} must not use backdrop-filter on overlay surfaces"
        )

    break_css = (UI_DIR / "styles" / "break.css").read_text(encoding="utf-8")
    assert "filter: drop-shadow" not in break_css, (
        "break.css must not apply filter: drop-shadow on animated SVG ring elements"
    )
    assert "ambient-aura" not in break_css, (
        "break.css must not keep the occluded fullscreen ambient-aura animation layer"
    )

    # 2. Enforce continuous animation & HiDPI resolution adaptation route through ui/render-kit.js
    render_kit_path = UI_DIR / "render-kit.js"
    assert render_kit_path.exists(), "missing shared ui/render-kit.js"
    render_kit_src = render_kit_path.read_text(encoding="utf-8")
    for api in ("getDisplayMetrics", "resolveSurfaceSize", "fitCanvas", "watchDisplay", "applyNativeGrain"):
        assert api in render_kit_src, f"ui/render-kit.js must export unified display primitive '{api}'"

    for js_path in sorted(UI_DIR.glob("*.js")):
        if js_path.name == "render-kit.js":
            continue
        src = js_path.read_text(encoding="utf-8")
        assert "devicePixelRatio" not in src, (
            f"ui/{js_path.name} must not read devicePixelRatio directly; use RestPulseRender display primitives"
        )

    for anim_js in ("zen-canvas.js", "orb.js"):
        src = (UI_DIR / anim_js).read_text(encoding="utf-8")
        assert "RestPulseRender" in src and "createFrameLoop" in src, (
            f"ui/{anim_js} must schedule animations via RestPulseRender.createFrameLoop"
        )
        assert "requestAnimationFrame(" not in src, (
            f"ui/{anim_js} must not bypass ui/render-kit.js with raw requestAnimationFrame loops"
        )

    zen_src = (UI_DIR / "zen-canvas.js").read_text(encoding="utf-8")
    for call in ("fitCanvas(", "bakeSprite(", "watchDisplay(", "applyNativeGrain("):
        assert call in zen_src, f"ui/zen-canvas.js must route display/rendering via RestPulseRender.{call[:-1]}"
    assert "MAX_BUF_W" not in zen_src, "ui/zen-canvas.js must not hardcode fixed MAX_BUF_W caps"

    print("OK  Rendering, HiDPI & compositor guardrails (unified render-kit, 0 raw dpr/rAF, 0 overlay backdrop-filter)")


def main() -> int:
    test_frontend_payload_budget()
    test_source_modularity_line_caps()
    test_rendering_and_compositor_guardrails()
    test_release_binary_budget_if_built()
    return 0


if __name__ == "__main__":
    sys.exit(main())
