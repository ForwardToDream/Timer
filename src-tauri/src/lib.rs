mod config;
mod timer;
mod tray;
mod windows;

use config::{AppConfig, load_or_init, save_atomic};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, RunEvent};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;
use timer::{Phase, SharedTimer, TimerEngine, TimerSnapshot};
use tray::TrayRuntime;

pub struct AppState {
    pub timer: SharedTimer,
    pub config_path: PathBuf,
    pub tray: Mutex<Option<TrayRuntime>>,
    is_preview: AtomicBool,
    allow_break_close: AtomicBool,
    quitting: AtomicBool,
}

impl AppState {
    pub fn is_preview(&self) -> bool {
        self.is_preview.load(Ordering::SeqCst)
    }

    pub fn set_preview(&self, v: bool) {
        self.is_preview.store(v, Ordering::SeqCst);
    }

    pub fn allow_break_close(&self) -> bool {
        self.allow_break_close.load(Ordering::SeqCst)
    }

    pub fn set_allow_break_close(&self, v: bool) {
        self.allow_break_close.store(v, Ordering::SeqCst);
    }

    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    pub fn set_quitting(&self, v: bool) {
        self.quitting.store(v, Ordering::SeqCst);
    }
}

fn current_snapshot(app: &AppHandle) -> TimerSnapshot {
    let state = app.state::<AppState>();
    let engine = state.timer.lock().unwrap_or_else(|p| p.into_inner());
    engine.snapshot(state.is_preview())
}

pub fn handle_toggle_pause(app: &AppHandle) -> Result<TimerSnapshot, String> {
    let (phase, paused, snap) = {
        let state = app.state::<AppState>();
        let mut engine = state.timer.lock().unwrap_or_else(|p| p.into_inner());
        let paused = engine.toggle_pause().map_err(|e| e.to_string())?;
        let phase = engine.phase;
        let snap = engine.snapshot(state.is_preview());
        (phase, paused, snap)
    };

    if phase == Phase::Breaking {
        if paused {
            windows::close_break_overlays(app);
            windows::open_pause_pill(app);
        } else {
            windows::close_pause_pill(app);
            windows::open_break_overlays(app, false);
        }
    }

    tray::sync_tray(app, &snap);
    timer::emit_tick_if_windows_open(app, &snap);
    Ok(snap)
}

pub fn handle_start_break_now(app: &AppHandle) -> TimerSnapshot {
    {
        let state = app.state::<AppState>();
        let mut engine = state.timer.lock().unwrap_or_else(|p| p.into_inner());
        engine.start_break_now();
    }
    windows::close_pause_pill(app);
    windows::open_break_overlays(app, false);
    let snap = current_snapshot(app);
    tray::sync_tray(app, &snap);
    timer::emit_tick_if_windows_open(app, &snap);
    snap
}

pub fn handle_snooze_break(
    app: &AppHandle,
    minutes: Option<u32>,
    force: bool,
) -> Result<TimerSnapshot, String> {
    {
        let state = app.state::<AppState>();
        let mut engine = state.timer.lock().unwrap_or_else(|p| p.into_inner());
        engine
            .snooze_break(minutes, force)
            .map_err(|e| e.to_string())?;
    }
    windows::close_pause_pill(app);
    windows::close_break_overlays(app);
    let snap = current_snapshot(app);
    tray::sync_tray(app, &snap);
    timer::emit_tick_if_windows_open(app, &snap);
    Ok(snap)
}

pub fn handle_pause_break(app: &AppHandle, force: bool) -> Result<TimerSnapshot, String> {
    {
        let state = app.state::<AppState>();
        let mut engine = state.timer.lock().unwrap_or_else(|p| p.into_inner());
        engine
            .pause_and_close_break(force)
            .map_err(|e| e.to_string())?;
    }
    windows::close_break_overlays(app);
    windows::open_pause_pill(app);
    let snap = current_snapshot(app);
    tray::sync_tray(app, &snap);
    timer::emit_tick_if_windows_open(app, &snap);
    Ok(snap)
}

pub fn handle_skip_phase(app: &AppHandle, force: bool) -> Result<TimerSnapshot, String> {
    let new_phase = {
        let state = app.state::<AppState>();
        let mut engine = state.timer.lock().unwrap_or_else(|p| p.into_inner());
        engine.skip_phase(force).map_err(|e| e.to_string())?
    };
    windows::close_pause_pill(app);
    match new_phase {
        Phase::Breaking => windows::open_break_overlays(app, false),
        Phase::Working => windows::close_break_overlays(app),
    }
    let snap = current_snapshot(app);
    tray::sync_tray(app, &snap);
    timer::emit_tick_if_windows_open(app, &snap);
    Ok(snap)
}

pub fn handle_reset_cycle(app: &AppHandle) -> Result<TimerSnapshot, String> {
    let was_breaking = {
        let state = app.state::<AppState>();
        let mut engine = state.timer.lock().unwrap_or_else(|p| p.into_inner());
        let prev = engine.phase == Phase::Breaking;
        engine.reset_cycle().map_err(|e| e.to_string())?;
        prev
    };
    windows::close_pause_pill(app);
    if was_breaking {
        windows::close_break_overlays(app);
    }
    let snap = current_snapshot(app);
    tray::sync_tray(app, &snap);
    timer::emit_tick_if_windows_open(app, &snap);
    Ok(snap)
}

pub fn request_quit(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.set_quitting(true);
    state.set_allow_break_close(true);
    app.exit(0);
}

#[tauri::command]
fn get_state(app: AppHandle) -> TimerSnapshot {
    current_snapshot(&app)
}

#[tauri::command]
fn get_config(app: AppHandle) -> AppConfig {
    let state = app.state::<AppState>();
    let engine = state.timer.lock().unwrap_or_else(|p| p.into_inner());
    engine.config.clone()
}

#[tauri::command]
fn update_config(app: AppHandle, config: AppConfig) -> Result<AppConfig, String> {
    let validated = config.validated();
    let (cfg_path, old_autostart) = {
        let state = app.state::<AppState>();
        let engine = state.timer.lock().unwrap_or_else(|p| p.into_inner());
        (state.config_path.clone(), engine.config.autostart)
    };

    save_atomic(&cfg_path, &validated)?;

    if validated.autostart != old_autostart {
        let autolaunch = app.autolaunch();
        if validated.autostart {
            let _ = autolaunch.enable();
        } else {
            let _ = autolaunch.disable();
        }
    }

    let snap = {
        let state = app.state::<AppState>();
        let mut engine = state.timer.lock().unwrap_or_else(|p| p.into_inner());
        engine.update_config(validated.clone());
        engine.snapshot(state.is_preview())
    };

    tray::sync_tray(&app, &snap);
    timer::emit_tick_if_windows_open(&app, &snap);
    Ok(validated)
}

#[tauri::command]
fn toggle_pause(app: AppHandle) -> Result<TimerSnapshot, String> {
    handle_toggle_pause(&app)
}

#[tauri::command]
fn start_break_now(app: AppHandle) -> Result<TimerSnapshot, String> {
    Ok(handle_start_break_now(&app))
}

#[tauri::command]
fn snooze_break(
    app: AppHandle,
    minutes: Option<u32>,
    force: Option<bool>,
) -> Result<TimerSnapshot, String> {
    handle_snooze_break(&app, minutes, force.unwrap_or(false))
}

#[tauri::command]
fn pause_break(app: AppHandle, force: Option<bool>) -> Result<TimerSnapshot, String> {
    handle_pause_break(&app, force.unwrap_or(false))
}

#[tauri::command]
fn skip_phase(app: AppHandle, force: Option<bool>) -> Result<TimerSnapshot, String> {
    handle_skip_phase(&app, force.unwrap_or(false))
}

#[tauri::command]
fn reset_cycle(app: AppHandle) -> Result<TimerSnapshot, String> {
    handle_reset_cycle(&app)
}

#[tauri::command]
fn preview_break(app: AppHandle) -> Result<(), String> {
    windows::open_break_overlays(&app, true);
    Ok(())
}

#[tauri::command]
fn close_preview(app: AppHandle) -> Result<(), String> {
    windows::close_break_overlays(&app);
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            windows::open_settings_window(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart".into()]),
        ))
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            get_state,
            get_config,
            update_config,
            toggle_pause,
            start_break_now,
            snooze_break,
            pause_break,
            skip_phase,
            reset_cycle,
            preview_break,
            close_preview,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let cfg_path = config::config_path(&handle)?;
            let (cfg, is_first_run) = load_or_init(&cfg_path);

            if is_first_run && cfg.autostart {
                let _ = handle.autolaunch().enable();
            }

            let engine = TimerEngine::new(cfg.clone());
            let initial_snap = engine.snapshot(false);

            app.manage(AppState {
                timer: Arc::new(Mutex::new(engine)),
                config_path: cfg_path,
                tray: Mutex::new(None),
                is_preview: AtomicBool::new(false),
                allow_break_close: AtomicBool::new(false),
                quitting: AtomicBool::new(false),
            });

            tray::init_tray(&handle, &initial_snap)?;
            timer::spawn_timer_loop(handle.clone());

            let launched_by_autostart = std::env::args().any(|a| a == "--autostart");
            if !launched_by_autostart {
                if is_first_run {
                    let _ = handle
                        .notification()
                        .builder()
                        .title("RestPulse")
                        .body("30m / 10m")
                        .show();
                }
                windows::open_settings_window(&handle);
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
