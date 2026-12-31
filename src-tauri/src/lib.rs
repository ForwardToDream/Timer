// Layer 0 — Pure domain & platform primitives (zero Tauri runtime coupling)
mod audio;
mod config;
mod display;
mod i18n;
pub mod installer;
mod luminance;
mod notes;
mod theme;
mod timer;
mod tray_icon;
pub mod updater;
pub mod upgrade;

// Layer 1 — Shared encapsulated state
mod state;

// Layer 2 — Platform UI adapters
mod tray;
mod windows;

// Layer 3 — Application orchestration & IPC boundary
mod actions;
mod commands;
mod runner;

use config::load_or_init;
use state::{resolve_config_path, AppState};
use tauri::{AppHandle, Manager, RunEvent};
use tauri_plugin_autostart::ManagerExt;
use timer::TimerEngine;
use tray::TrayAction;
use upgrade::{check_version_upgraded, ExeFingerprint};

fn dispatch_tray_action(app: &AppHandle, action: TrayAction) {
    state::enqueue(app, move |app| {
        let result = match action {
            TrayAction::ToggleMenu(anchor) => {
                windows::toggle_tray_menu(app, anchor.map(|a| (a.x, a.y, a.is_physical)));
                return;
            }
            TrayAction::TogglePause => actions::toggle_pause(app).map(|_| ()),
            TrayAction::BreakNow => actions::start_break_now(app).map(|_| ()),
            TrayAction::SkipPhase => actions::skip_phase(app, false).map(|_| ()),
            TrayAction::ResetCycle => actions::reset_cycle(app).map(|_| ()),
            TrayAction::ToggleNote => actions::toggle_note(app, false).map(|_| ()),
            TrayAction::OpenSettings => windows::open_settings_window(app),
            TrayAction::Quit => return actions::request_quit(app),
        };
        if let Err(error) = result {
            tray::report_failure(app, &error);
            tray::sync_tray(app, &actions::current_snapshot(app));
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            let state = app.state::<AppState>();
            if state.binary_upgraded_on_disk() {
                state.set_quitting(true);
                app.restart();
            }
            if std::env::var_os("RESTPULSE_TEST_IPC").is_some() {
                if args.iter().any(|a| a == "--test-toggle-tray") {
                    state::enqueue(app, |app| windows::toggle_tray_menu(app, None));
                    return;
                }
                if args.iter().any(|a| a == "--test-toggle-note") {
                    state::enqueue(app, |app| {
                        let _ = actions::toggle_note(app, false);
                    });
                    return;
                }
                if args.iter().any(|a| a == "--test-quit") {
                    state::enqueue(app, actions::request_quit);
                    return;
                }
            }
            state::enqueue(app, |app| { let _ = windows::open_settings_window(app); });
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart".into()]),
        ))
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::get_config,
            commands::update_config,
            commands::toggle_pause,
            commands::start_break_now,
            commands::snooze_break,
            commands::pause_break,
            commands::skip_phase,
            commands::reset_cycle,
            commands::preview_break,
            commands::close_preview,
            commands::close_settings,
            commands::break_window_ready,
            commands::break_enter_fullscreen,
            commands::play_chime,
            commands::get_notes,
            commands::toggle_note,
            commands::update_note,
            commands::clear_note,
            commands::restore_note_history,
            commands::close_note_window,
            commands::open_settings,
            commands::close_tray_menu,
            commands::quit_app,
            commands::get_update_status,
            commands::check_for_updates,
            commands::install_update,
            commands::open_release_page,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let cfg_path = resolve_config_path(&handle)?;
            let (cfg, is_first_run) = load_or_init(&cfg_path);

            if is_first_run && cfg.autostart {
                let _ = handle.autolaunch().enable();
            }

            let engine = TimerEngine::new(cfg);
            let exe_fingerprint =
                tauri::process::current_binary(&handle.env())
                    .ok()
                    .and_then(ExeFingerprint::capture);
            let version_file = cfg_path.with_file_name("version.txt");
            let current_version = handle.package_info().version.to_string();
            let needs_cache_clear = check_version_upgraded(&version_file, &current_version);

            app.manage(AppState::new(
                engine,
                cfg_path,
                exe_fingerprint,
                needs_cache_clear,
                &current_version,
            ));

            let initial_snap = handle.state::<AppState>().snapshot();
            tray::init_tray(&handle, &initial_snap, dispatch_tray_action)?;
            runner::spawn_timer_loop(handle.clone());

            let launched_by_autostart = std::env::args().any(|a| a == "--autostart");
            if !launched_by_autostart {
                windows::open_settings_window(&handle)?;
            }

            // Quietly pre-warm the lightweight tray popover once startup settles so
            // the WebView runtime stays hot and the first tray click opens immediately.
            let prewarm_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
                state::enqueue(&prewarm_handle, windows::prewarm_tray_menu);
            });

            // Background update checks (20s post-boot, then every 24h while Working).
            // Disabled under automated test harnesses so offline runs stay hermetic.
            if std::env::var_os("RESTPULSE_TEST_IPC").is_none()
                && std::env::var_os("RESTPULSE_DISABLE_UPDATE_CHECK").is_none()
            {
                let upd_handle = handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                    loop {
                        let can_check = {
                            let st = upd_handle.state::<AppState>();
                            !st.is_quitting()
                                && st.should_auto_check_updates()
                                && st.with_timer(|e| e.phase == timer::Phase::Working)
                        };
                        if can_check {
                            let _ = actions::check_for_updates(upd_handle.clone(), false).await;
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                    }
                });
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building RestPulse");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            let state = app_handle.state::<AppState>();
            if !state.is_quitting() {
                api.prevent_exit();
            }
        }
    });
}
