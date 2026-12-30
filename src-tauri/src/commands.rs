use crate::actions;
use crate::audio;
use crate::config::AppConfig;
use crate::notes::NotesSnapshot;
use crate::state::{run_action, AppState};
use crate::timer::TimerSnapshot;
use crate::updater::UpdateSnapshot;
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
pub async fn update_config(app: AppHandle, config: AppConfig) -> Result<AppConfig, String> {
    run_action(&app, move |app| actions::update_config(app, config)).await
}

#[tauri::command]
pub async fn toggle_pause(app: AppHandle) -> Result<TimerSnapshot, String> {
    run_action(&app, move |app| actions::toggle_pause(app)).await
}

#[tauri::command]
pub async fn start_break_now(app: AppHandle) -> Result<TimerSnapshot, String> {
    run_action(&app, move |app| actions::start_break_now(app)).await
}

#[tauri::command]
pub async fn snooze_break(
    app: AppHandle,
    minutes: Option<u32>,
    force: Option<bool>,
) -> Result<TimerSnapshot, String> {
    run_action(&app, move |app| actions::snooze_break(app, minutes, force.unwrap_or(false))).await
}

#[tauri::command]
pub async fn pause_break(app: AppHandle, force: Option<bool>) -> Result<TimerSnapshot, String> {
    run_action(&app, move |app| actions::pause_break(app, force.unwrap_or(false))).await
}

#[tauri::command]
pub async fn skip_phase(app: AppHandle, force: Option<bool>) -> Result<TimerSnapshot, String> {
    run_action(&app, move |app| actions::skip_phase(app, force.unwrap_or(false))).await
}

#[tauri::command]
pub async fn reset_cycle(app: AppHandle) -> Result<TimerSnapshot, String> {
    run_action(&app, move |app| actions::reset_cycle(app)).await
}

#[tauri::command]
pub async fn preview_break(app: AppHandle) -> Result<(), String> {
    run_action(&app, |app| windows::open_break_overlays(app, true)).await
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
pub async fn close_settings(app: AppHandle) -> Result<(), String> {
    run_action(&app, |app| {
        windows::close_settings_window(app);
        Ok(())
    }).await
}

#[tauri::command]
pub async fn close_preview(app: AppHandle) -> Result<(), String> {
    run_action(&app, |app| {
        if app.state::<AppState>().is_preview() {
            windows::close_break_overlays(app);
        }
        Ok(())
    }).await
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
pub async fn toggle_note(app: AppHandle, hold_break: Option<bool>) -> Result<NotesSnapshot, String> {
    run_action(&app, move |app| {
        actions::toggle_note(app, hold_break.unwrap_or(false))
    })
    .await
}

#[tauri::command]
pub async fn update_note(app: AppHandle, text: String) -> Result<NotesSnapshot, String> {
    run_action(&app, move |app| actions::update_note(app, text)).await
}

#[tauri::command]
pub async fn clear_note(app: AppHandle) -> Result<NotesSnapshot, String> {
    run_action(&app, actions::clear_note).await
}

#[tauri::command]
pub async fn restore_note_history(app: AppHandle, index: usize) -> Result<NotesSnapshot, String> {
    run_action(&app, move |app| actions::restore_note_history(app, index)).await
}

#[tauri::command]
pub async fn close_note_window(app: AppHandle, text: Option<String>) -> Result<(), String> {
    run_action(&app, move |app| {
        actions::close_note(app, text);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn open_settings(app: AppHandle) -> Result<(), String> {
    run_action(&app, |app| windows::open_settings_window(app)).await
}

#[tauri::command]
pub async fn close_tray_menu(app: AppHandle) -> Result<(), String> {
    run_action(&app, |app| {
        windows::close_tray_menu(app);
        Ok(())
    }).await
}

#[tauri::command]
pub fn quit_app(app: AppHandle) -> Result<(), String> {
    actions::request_quit(&app);
    Ok(())
}

#[tauri::command]
pub fn get_update_status(app: AppHandle) -> UpdateSnapshot {
    actions::get_update_status(&app)
}

#[tauri::command]
pub async fn check_for_updates(app: AppHandle) -> Result<UpdateSnapshot, String> {
    actions::check_for_updates(app, true).await
}

#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<UpdateSnapshot, String> {
    actions::install_update(app).await
}

#[tauri::command]
pub async fn open_release_page(app: AppHandle) -> Result<(), String> {
    run_action(&app, actions::open_release_page).await
}
