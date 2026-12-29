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
cargo test --offline --locked --manifest-path "$ROOT/src-tauri/Cargo.toml"

echo "==> Native Linux tray and application windows"
cargo build --offline --locked --manifest-path "$ROOT/src-tauri/Cargo.toml"
bus_args=()
if [[ -n "${RESTPULSE_TEST_BUS_CONFIG:-}" ]]; then
  bus_args+=(--config-file="$RESTPULSE_TEST_BUS_CONFIG")
fi
dbus-run-session "${bus_args[@]}" -- xvfb-run -a -s '-screen 0 1280x960x24 -extension GLX' \
  python3 "$ROOT/tests/desktop_test.py"

echo "==> All tests passed (artifacts: tests/artifacts/visual/)"
