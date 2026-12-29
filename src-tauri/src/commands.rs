use crate::actions;
use crate::audio;
use crate::config::AppConfig;
use crate::notes::NotesSnapshot;
use crate::state::AppState;
use crate::timer::TimerSnapshot;
use crate::windows;
use tauri::{AppHandle, Manager};

#[tauri::command]
pub fn get_state(app: AppHandle) -> TimerSnapshot {
    actions::current_snapshot(&app)
}

#[tauri::command]
pub fn get_config(app: AppHandle) -> AppConfig {
    app.state::<AppState>().config()
}

#[tauri::command]
pub fn update_config(app: AppHandle, config: AppConfig) -> Result<AppConfig, String> {
    actions::update_config(&app, config)
}

#[tauri::command]
pub fn toggle_pause(app: AppHandle) -> Result<TimerSnapshot, String> {
    actions::toggle_pause(&app)
}

#[tauri::command]
pub fn start_break_now(app: AppHandle) -> Result<TimerSnapshot, String> {
    Ok(actions::start_break_now(&app))
}

#[tauri::command]
pub fn snooze_break(
    app: AppHandle,
    minutes: Option<u32>,
    force: Option<bool>,
) -> Result<TimerSnapshot, String> {
    actions::snooze_break(&app, minutes, force.unwrap_or(false))
}

#[tauri::command]
pub fn pause_break(app: AppHandle, force: Option<bool>) -> Result<TimerSnapshot, String> {
    actions::pause_break(&app, force.unwrap_or(false))
}

#[tauri::command]
pub fn skip_phase(app: AppHandle, force: Option<bool>) -> Result<TimerSnapshot, String> {
    actions::skip_phase(&app, force.unwrap_or(false))
}

#[tauri::command]
pub fn reset_cycle(app: AppHandle) -> Result<TimerSnapshot, String> {
    actions::reset_cycle(&app)
}

#[tauri::command]
pub fn preview_break(app: AppHandle) -> Result<(), String> {
    windows::open_break_overlays(&app, true);
    Ok(())
}

#[tauri::command]
pub fn break_window_ready(window: tauri::WebviewWindow) -> Result<(), String> {
    let _ = window.show();
    let _ = window.set_always_on_top(true);
    if window.label() == "break-0" {
        let _ = window.set_focus();
    }
    Ok(())
}

#[tauri::command]
pub fn break_enter_fullscreen(app: AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    windows::enter_break_fullscreen(&app, &window);
    Ok(())
}

#[tauri::command]
pub fn close_settings(app: AppHandle) -> Result<(), String> {
    windows::close_settings_window(&app);
    Ok(())
}

#[tauri::command]
pub fn close_preview(app: AppHandle) -> Result<(), String> {
    windows::close_break_overlays(&app);
    Ok(())
}

#[tauri::command]
pub fn play_chime() -> Result<(), String> {
    audio::play_chime();
    Ok(())
}

#[tauri::command]
pub fn get_notes(app: AppHandle) -> NotesSnapshot {
    actions::get_notes(&app)
}

#[tauri::command]
pub fn set_note_mode(app: AppHandle, mode: String) -> Result<NotesSnapshot, String> {
    actions::set_note_mode(&app, &mode)
}

#[tauri::command]
pub fn save_parked_note(app: AppHandle, text: String) -> Result<NotesSnapshot, String> {
    actions::save_parked_note(&app, text)
}

#[tauri::command]
pub fn close_note_window(app: AppHandle) -> Result<(), String> {
    actions::close_note(&app);
    Ok(())
}

#[tauri::command]
pub fn open_settings(app: AppHandle) -> Result<(), String> {
    windows::open_settings_window(&app);
    Ok(())
}

#[tauri::command]
pub fn close_tray_menu(app: AppHandle) -> Result<(), String> {
    windows::close_tray_menu(&app);
    Ok(())
}

#[tauri::command]
pub fn quit_app(app: AppHandle) -> Result<(), String> {
    actions::request_quit(&app);
    Ok(())
}
