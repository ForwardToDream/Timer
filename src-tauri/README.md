# src-tauri

Tauri v2 Rust backend structured as a strict unidirectional DAG (verified by `tests/arch_test.py`).

## Layers & Modules

| Layer | Module | Responsibility |
| :--- | :--- | :--- |
| **0 · Pure Core** | `audio.rs` | Built-in harmonic singing-bowl PCM WAV synthesizer & native player |
| (zero Tauri imports) | `config.rs` | `AppConfig` schema, validation bounds, atomic JSON persistence |
| | `display.rs` | Primary-display logical geometry, HiDPI scale normalization, window clamping |
| | `i18n.rs` | Embedded 15-locale bundles (`ui/locales/*.json`), OS locale resolution |
| | `installer.rs` | OS-native package installers (Windows `.cmd` launcher, macOS DMG/archive atomic bundle swap, Linux AppImage/`pkexec`) and URL opener |
| | `luminance.rs` | Cross-platform ambient luminance & RGB tint sampler (`AmbientSample`) |
| | `notes.rs` | Atomic `notes.json` persistent scratchpad store (active draft + 5-item cleared history) |
| | `theme.rs` | Pure theme & backing RGBA resolver (driven by Tauri native `win.theme()`) |
| | `timer.rs` | Deterministic work/break/cooldown/10m micro-break state machine (`TimerEngine`) |
| | `tray_icon.rs` | Anti-aliased 64×64 RGBA countdown tray icon rasterizer (`TrayIconKey`) |
| | `updater.rs` | Direct GitHub Releases checker, semver/asset matcher, and SHA-256 streaming downloader |
| | `upgrade.rs` | Executable replacement fingerprint & version-upgrade WebView cache marker |
| **1 · State** | `state.rs` | Encapsulated `AppState`, config paths and FIFO action dispatch |
| **2 · Adapters** | `windows.rs` | Frameless settings, fullscreen break overlay, compact orb, note, tray popover, and 196×50 pill windows |
| | `tray.rs` | Cross-platform system tray (AppIndicator/SNI on Linux, menu-less native tray on Win/macOS) emitting `TrayAction` and coalescing native updates |
| **3 · App** | `actions.rs` | Single source of truth for state transitions (shared by IPC & tray) |
| | `commands.rs` | Thin `#[tauri::command]` IPC boundary |
| | `runner.rs` | 1s background ticker driving windows and tray |
| **4 · Entry** | `lib.rs`, `main.rs` | App bootstrap, plugin setup, handler registration |


Native callbacks enqueue work and return immediately. Async IPC and timer transitions share the same worker. Only the UI thread touches GTK widgets and native tray items. No tray lock spans a native call.
