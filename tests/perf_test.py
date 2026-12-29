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


def test_break_compositor_perf_guardrails() -> None:
    break_css = (UI_DIR / "styles" / "break.css").read_text(encoding="utf-8")
    assert "backdrop-filter:" not in break_css, (
        "break.css must not use backdrop-filter over the live animated canvas (causes per-frame blur readbacks)"
    )
    assert "filter: drop-shadow" not in break_css, (
        "break.css must not apply filter: drop-shadow on animated SVG ring elements"
    )
    assert "ambient-aura" not in break_css, (
        "break.css must not keep the occluded fullscreen ambient-aura animation layer"
    )
    print("OK  Break compositor guardrails (0 backdrop-filter, 0 SVG drop-shadow, 0 occluded aura)")


def main() -> int:
    test_frontend_payload_budget()
    test_source_modularity_line_caps()
    test_break_compositor_perf_guardrails()
    test_release_binary_budget_if_built()
    return 0


if __name__ == "__main__":
    sys.exit(main())
