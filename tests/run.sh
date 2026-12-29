#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

echo "==> JS syntax check"
for js in "$ROOT"/ui/*.js; do
  node --check "$js"
done
echo "OK  JS syntax"

echo "==> Architecture & IPC contract checks"
python3 "$ROOT/tests/arch_test.py"

echo "==> Performance, payload & anti-bloat guardrails"
python3 "$ROOT/tests/perf_test.py"

echo "==> i18n & UI hygiene tests"
python3 "$ROOT/tests/i18n_test.py"

echo "==> Headless WebKitGTK visual & behavioral regression tests"
python3 "$ROOT/tests/visual_test.py"

echo "==> Rust unit tests"
cargo test --offline --manifest-path "$ROOT/src-tauri/Cargo.toml"

echo "==> All tests passed (artifacts: tests/artifacts/visual/)"
