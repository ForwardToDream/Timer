# tests

Automated regression, architecture, i18n, visual, and Rust test suite. Run via `./tests/run.sh`.

## Checks

- **JS Syntax** (`node --check ui/*.js`) — Fast parse validation for all frontend modules.
- **Architecture & IPC** (`arch_test.py`) — Enforces Rust layered DAG (0 cycles, pure Layer 0), frontend↔backend IPC command parity, HTML asset integrity, and shared-utility reuse.
- **Performance & Anti-Bloat** (`perf_test.py`) — Enforces frontend asset payload budget, per-file line modularity caps, and release binary size check.
- **i18n & Hygiene** (`i18n_test.py`) — 15-locale key parity across `ui/locales/*.json`, `src-tauri/src/i18n.rs`, and `ui/i18n.js`; forbids native `<select>` / `title=` tooltips and enforces English-only source & docs.
- **Visual, Latency & Behavioral DOM** (`visual_test.py`) — Headless WebKitGTK 4.1 (`xvfb-run`) renders all 15 UI states to gitignored `artifacts/visual/`, enforces load-latency budgets, and asserts layout bounds, controls, shortcuts, and IPC calls.
- **Rust Unit & Hot-Path Perf Tests** (`cargo test --offline`) — Covers `config`, `i18n`, `luminance`, `theme`, `timer`, `tray_icon`, plus tick & luminance micro-benchmarks.
