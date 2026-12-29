# tests

Automated regression, architecture, i18n, visual, and Rust test suite. Run via `./tests/run.sh`.

## Checks

- **JS Syntax** (`node --check ui/*.js`) — Fast parse validation for all frontend modules.
- **Architecture & IPC** (`arch_test.py`) — Enforces Rust layered DAG (0 cycles, pure Layer 0), frontend↔backend IPC command parity, HTML asset integrity, and shared-utility reuse.
- **Performance & Rendering Guardrails** (`perf_test.py`) — Enforces frontend payload budgets, per-file line modularity caps, `ui/render-kit.js` adoption (no unthrottled raw `rAF`), zero overlay `backdrop-filter` / SVG `drop-shadow`, and release binary size cap.
- **i18n & Hygiene** (`i18n_test.py`) — 15-locale key parity across `ui/locales/*.json`, `src-tauri/src/i18n.rs`, and `ui/i18n.js`; forbids native `<select>` / `title=` tooltips and enforces English-only source & docs.
- **Visual, Latency & Behavioral DOM** (`visual_test.py`) — Headless WebKitGTK 4.1 (`xvfb-run`) renders all 15 UI states to gitignored `artifacts/visual/`, enforces load-latency budgets, and asserts layout bounds, controls, shortcuts, and IPC calls.
- **Rust Unit & Hot-Path Perf Tests** (`cargo test --offline`) — Covers `config`, `i18n`, `luminance`, `theme`, `timer`, `tray_icon`, plus tick & luminance micro-benchmarks.


## Desktop verification

- Linux: run `./tests/run.sh` with GTK3, WebKitGTK 4.1, PyGObject, Xvfb, XTest, xwininfo and D-Bus. The private session registers a StatusNotifier watcher, sends real DBusMenu events and clicks the Tauri popover via X11. It checks countdowns, cooldown, repeated actions, window visibility and exit. Failures save screenshots and thread wait channels under `tests/artifacts/desktop/`.
- Windows and macOS: CI runs `tests/desktop_smoke_test.py` on hosted `windows-latest` and `macos-latest` runners to verify real binary `--autostart`, `tauri-plugin-single-instance` handoff, and native Settings window visibility (uploading failure screenshots/window dumps as artifacts). For full tray-click coverage on an interactive desktop, use a dedicated logged-in test account, one primary display at default scale, English UI, a visible tray icon, and a running build in the work phase; install PyAutoGUI and run `python tests/interactive_test.py PID --tray X Y` with the icon center in desktop coordinates (grant screen capture and accessibility on macOS).
- CI release flow (`build.yml`): `prepare-release` creates the tag and draft release first, checks whether `GITHUB_SHA` already passed `Verify RestPulse` per OS (reusing passed checks unless `force_verify=true`), and prunes stale/orphaned caches while keeping separate `restpulse-verify-*` and `restpulse-release-*` Rust caches. Each platform (`ubuntu-24.04`, `windows-latest`, `macos-latest`, `arch`) then runs independently with `fail-fast: false`, running verification only if not already passed on that commit and uploading its own package immediately so one slow or failing OS never blocks the others. Before publishing, repeat the interactive checks on the packaged apps and verify the tray on Ubuntu GNOME with XWayland. Xvfb does not exercise GNOME Shell or the Windows/macOS tray host.
