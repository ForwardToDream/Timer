# tests

Automated regression, architecture, i18n, visual, latency, and Rust test suite. Run locally on any OS (Ubuntu/Linux, Windows, macOS) via `python3 tests/run_ci.py` (or `./tests/run.sh` on Linux CI).

## Checks

- **Cross-Platform Local CI** (`run_ci.py`) — Auto-detects the host OS and runs JS syntax, architecture, perf, i18n, Rust unit/build, and OS-native desktop verification locally (`--real-desktop` on Linux also benchmarks the live host compositor without Xvfb).
- **JS Syntax** (`node --check ui/*.js`) — Fast parse validation for all frontend modules.
- **Architecture & IPC** (`arch_test.py`) — Enforces Rust layered DAG (0 cycles, pure Layer 0), frontend↔backend IPC command parity, HTML asset integrity, shared-utility reuse, and single-source `Cargo.toml` versioning.
- **Performance & Rendering Guardrails** (`perf_test.py`) — Enforces frontend payload budgets, per-file line modularity caps, `ui/render-kit.js` adoption (no unthrottled raw `rAF`), zero overlay `backdrop-filter` / SVG `drop-shadow`, and release binary size cap.
- **i18n & Hygiene** (`i18n_test.py`) — 15-locale key parity across `ui/locales/*.json`, `src-tauri/src/i18n.rs`, and `ui/i18n.js`; forbids native `<select>` / `title=` tooltips and enforces English-only source & docs.
- **Visual, Latency & Behavioral DOM** (`visual_test.py`) — Headless WebKitGTK 4.1 (`xvfb-run`) renders all 15 UI states to gitignored `artifacts/visual/`, enforces load-latency budgets, and asserts layout bounds, tooltip positioning, controls, shortcuts, and IPC calls.
- **Rust Unit, Updater E2E & Hot-Path Perf Tests** (`cargo test --offline`) — Covers `config`, `i18n`, `installer`, `luminance`, `notes`, `theme`, `timer`, `tray_icon`, `updater`, `upgrade`, plus real-OS updater E2E tests (`src-tauri/tests/updater_e2e.rs`: Windows `.cmd` + mock `.exe` NSIS/PID/relaunch, macOS `hdiutil` `.dmg` / `.app.tar.gz` atomic `.app` swap & rollback, Linux AppImage swap) and tick/luminance micro-benchmarks.


## Desktop verification

- Linux: run `python3 tests/run_ci.py` (or `python3 tests/run_ci.py --real-desktop` to also benchmark latency and RSS on the live GNOME/XWayland desktop). `desktop_test.py` registers a StatusNotifier watcher in a private D-Bus + Xvfb session, drives real DBusMenu events, clicks the Tauri popover via X11, and asserts warm/cold latency for `tray-menu` and `note`. Failures save screenshots and thread wait channels under `tests/artifacts/desktop/`.
- Windows and macOS: run `python tests/run_ci.py` locally or in CI (`tests/desktop_smoke_test.py`). It verifies silent `--autostart` idle pre-warming, measures pre-warmed/warm `tray-menu` and cold/warm `note` show latency via test-only single-instance hooks (`RESTPULSE_TEST_IPC=1`), verifies Settings visibility via Win32 (`EnumWindows`) or macOS CoreGraphics (`CGWindowListCopyWindowInfo`), and verifies clean exit. For pointer-click tray testing on an interactive desktop, install PyAutoGUI and run `python tests/interactive_test.py PID --tray X Y`.
- CI release flow (`build.yml`): `prepare-release` creates the tag and draft release first, checks whether `GITHUB_SHA` already passed `Verify RestPulse` per OS (reusing passed checks unless `force_verify=true`), and prunes stale/orphaned caches while keeping separate `restpulse-verify-*` and `restpulse-release-*` Rust caches. Each platform (`ubuntu-24.04`, `windows-latest`, `macos-latest`, `arch`) then runs independently with `fail-fast: false`, running verification only if not already passed on that commit and uploading its own package immediately so one slow or failing OS never blocks the others. Before publishing, repeat the interactive checks on the packaged apps and verify the tray on Ubuntu GNOME with XWayland. Xvfb does not exercise GNOME Shell or the Windows/macOS tray host.
