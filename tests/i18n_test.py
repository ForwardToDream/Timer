#!/usr/bin/env python3
"""Integrity tests for single-source i18n bundles and UI asset consistency."""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOCALES_DIR = ROOT / "ui" / "locales"
RUST_I18N = ROOT / "src-tauri" / "src" / "i18n.rs"
JS_I18N = ROOT / "ui" / "i18n.js"
UI_DIR = ROOT / "ui"


def test_locale_files_and_key_parity() -> None:
    en_path = LOCALES_DIR / "en.json"
    assert en_path.exists(), "missing primary locale ui/locales/en.json"
    en_data = json.loads(en_path.read_text(encoding="utf-8"))
    en_keys = set(en_data.keys())
    assert len(en_keys) >= 30, f"unexpectedly small en.json ({len(en_keys)} keys)"

    locale_files = sorted(LOCALES_DIR.glob("*.json"))
    assert len(locale_files) >= 15, f"expected >= 15 locale files, found {len(locale_files)}"

    file_codes = set()
    for path in locale_files:
        code = path.stem
        file_codes.add(code)
        data = json.loads(path.read_text(encoding="utf-8"))
        keys = set(data.keys())
        missing = sorted(en_keys - keys)
        extra = sorted(keys - en_keys)
        assert not missing, f"{path.name} missing keys: {missing}"
        assert not extra, f"{path.name} has extra keys: {extra}"
        for k, v in data.items():
            assert isinstance(v, str) and v.strip(), f"{path.name}[{k}] must be non-empty string"

    # Verify Rust SUPPORTED_LOCALES matches ui/locales/*.json
    rust_src = RUST_I18N.read_text(encoding="utf-8")
    m = re.search(r"SUPPORTED_LOCALES:\s*&\[&str\]\s*=\s*&\[(.*?)\];", rust_src, re.S)
    assert m, "could not locate SUPPORTED_LOCALES in src-tauri/src/i18n.rs"
    rust_codes = set(re.findall(r'"([^"]+)"', m.group(1)))
    assert rust_codes == file_codes, f"Rust locales mismatch: {rust_codes ^ file_codes}"

    # Verify JS LANGUAGES matches ui/locales/*.json (excluding 'auto')
    js_src = JS_I18N.read_text(encoding="utf-8")
    jm = re.search(r"const LANGUAGES\s*=\s*\[(.*?)\];", js_src, re.S)
    assert jm, "could not locate LANGUAGES in ui/i18n.js"
    js_codes = set(re.findall(r'code:\s*"([^"]+)"', jm.group(1)))
    assert "auto" in js_codes, "ui/i18n.js LANGUAGES must include 'auto'"
    js_codes.discard("auto")
    assert js_codes == file_codes, f"JS locales mismatch: {js_codes ^ file_codes}"

    print(f"OK  i18n parity ({len(file_codes)} locales x {len(en_keys)} keys)")


def test_ui_hygiene() -> None:
    for path in sorted(UI_DIR.rglob("*")):
        if path.is_file() and path.suffix == ".html":
            text = path.read_text(encoding="utf-8")
            assert "<select" not in text, f"native <select> found in {path}; use custom popover"
            assert not re.search(r"(?<![a-zA-Z0-9_-])title=", text), (
                f"native HTML title= attribute found in {path}; use data-tip custom tooltip"
            )
    print("OK  UI markup hygiene (0 native <select>, 0 native title= tooltips)")


def test_english_only_source_and_docs() -> None:
    """Enforce English-only code, docs, and tests outside locale bundles and native names."""
    cjk_re = re.compile(r"[\u3000-\u303f\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\uff00-\uffef]")
    allowed_paths = {
        "ui/i18n.js",
        "tests/visual_test.py",
    }
    scan_roots = [
        ROOT / "AGENTS.md",
        ROOT / "README.md",
        ROOT / ".github",
        ROOT / "src-tauri" / "src",
        ROOT / "src-tauri" / "README.md",
        ROOT / "ui",
        ROOT / "tests",
    ]
    checked = 0
    for target in scan_roots:
        files = [target] if target.is_file() else sorted(target.rglob("*"))
        for path in files:
            if not path.is_file():
                continue
            rel = path.relative_to(ROOT).as_posix()
            if rel.startswith("ui/locales/") or rel.startswith("tests/artifacts/") or rel in allowed_paths:
                continue
            if path.suffix not in {".rs", ".js", ".css", ".html", ".py", ".sh", ".md", ".yml", ".yaml", ".json", ".toml"}:
                continue
            checked += 1
            text = path.read_text(encoding="utf-8")
            for lineno, line in enumerate(text.splitlines(), 1):
                assert not cjk_re.search(line), (
                    f"non-English CJK character in {rel}:{lineno}; keep source/docs/tests in English"
                )
    print(f"OK  English-only source & docs ({checked} files checked)")


def main() -> int:
    test_locale_files_and_key_parity()
    test_ui_hygiene()
    test_english_only_source_and_docs()
    return 0


if __name__ == "__main__":
    sys.exit(main())
