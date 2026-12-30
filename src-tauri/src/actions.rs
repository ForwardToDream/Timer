use crate::config::{save_atomic, AppConfig};
use crate::notes::NotesSnapshot;
use crate::state::AppState;
use crate::timer::{Phase, TimerEngine, TimerSnapshot};
use crate::{tray, windows};
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt;

fn broadcast(app: &AppHandle, snap: &TimerSnapshot) {
    tray::sync_tray(app, snap);
    windows::emit_tick_if_windows_open(app, snap);
}

pub fn current_snapshot(app: &AppHandle) -> TimerSnapshot {
    app.state::<AppState>().snapshot()
}

pub fn toggle_pause(app: &AppHandle) -> Result<TimerSnapshot, String> {
    let state = app.state::<AppState>();
    let previous = state.with_timer(|engine| engine.clone());
    let paused = state.with_timer_mut(|engine| engine.toggle_pause().map_err(str::to_owned))?;
    let phase = previous.phase;

    match phase {
        Phase::Breaking => {
            if paused {
                show_pill(app, previous)?;
            } else {
                windows::show_break(app, previous)?;
            }
        }
        Phase::Working => {
            if paused {
                state.with_timer_mut(|engine| {
                    engine.set_break_hold(false);
                });
                windows::close_ambient_orb(app);
                windows::close_floating_pill(app);
            }
        }
    }

    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(snap)
}

pub fn start_break_now(app: &AppHandle) -> Result<TimerSnapshot, String> {
    let state = app.state::<AppState>();
    let previous = state.with_timer(|engine| engine.clone());
    state.with_timer_mut(TimerEngine::request_break_now);
    windows::show_break(app, previous)?;
    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(snap)
}

pub fn snooze_break(
    app: &AppHandle,
    minutes: Option<u32>,
    force: bool,
) -> Result<TimerSnapshot, String> {
    let state = app.state::<AppState>();
    state.with_timer_mut(|engine| engine.snooze_break(minutes, force).map_err(|e| e.to_string()))?;
    windows::close_ambient_orb(app);
    windows::close_floating_pill(app);
    windows::close_break_overlays(app);
    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(snap)
}

fn show_pill(app: &AppHandle, previous: TimerEngine) -> Result<(), String> {
    windows::open_floating_pill(app).map_err(|error| {
        app.state::<AppState>().with_timer_mut(|engine| *engine = previous);
        error
    })?;
    windows::close_break_overlays(app);
    Ok(())
}

pub fn pause_break(app: &AppHandle, force: bool) -> Result<TimerSnapshot, String> {
    let state = app.state::<AppState>();
    let previous = state.with_timer(|engine| engine.clone());
    state.with_timer_mut(|engine| {
        engine
            .pause_and_close_break(force)
            .map_err(|e| e.to_string())
    })?;
    show_pill(app, previous)?;
    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(snap)
}

pub fn skip_phase(app: &AppHandle, force: bool) -> Result<TimerSnapshot, String> {
    let state = app.state::<AppState>();
    let previous = state.with_timer(|engine| engine.clone());
    let new_phase =
        state.with_timer_mut(|engine| engine.skip_phase(force).map_err(|e| e.to_string()))?;
    match new_phase {
        Phase::Breaking => windows::show_break(app, previous)?,
        Phase::Working => {
            windows::close_ambient_orb(app);
            windows::close_floating_pill(app);
            windows::close_break_overlays(app);
            if state.has_note_content() {
                windows::open_note_window(app, false);
            } else {
                windows::close_note_window(app);
            }
        }
    }
    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(snap)
}

pub fn reset_cycle(app: &AppHandle) -> Result<TimerSnapshot, String> {
    let state = app.state::<AppState>();
    let was_breaking = state.with_timer_mut(|engine| {
        let prev = engine.phase == Phase::Breaking;
        engine.reset_cycle().map_err(|e| e.to_string())?;
        Ok::<_, String>(prev)
    })?;
    windows::close_ambient_orb(app);
    windows::close_floating_pill(app);
    if was_breaking {
        windows::close_break_overlays(app);
    }
    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(snap)
}

pub fn update_config(app: &AppHandle, config: AppConfig) -> Result<AppConfig, String> {
    let mut validated = config.validated();
    let state = app.state::<AppState>();
    let cfg_path = state.config_path().clone();
    let (old_autostart, current_pill_pos) =
        state.with_timer(|e| (e.config.autostart, e.config.pill_position));
    // Settings UI does not edit pill_position; always preserve latest dragged position.
    validated.pill_position = current_pill_pos;

    save_atomic(&cfg_path, &validated)?;

    if validated.autostart != old_autostart {
        let autolaunch = app.autolaunch();
        if validated.autostart {
            let _ = autolaunch.enable();
        } else {
            let _ = autolaunch.disable();
        }
    }

    state.with_timer_mut(|engine| engine.update_config(validated.clone()));
    let snap = state.snapshot();

    if snap.phase == Phase::Working
        && snap.micro_break_remaining_secs == 0
        && (!validated.pre_break_notify_enabled
            || snap.remaining_secs > validated.pre_break_notify_secs)
    {
        if !validated.pre_break_notify_enabled {
            state.with_timer_mut(|engine| {
                engine.set_break_hold(false);
            });
        }
        windows::close_ambient_orb(app);
        windows::close_floating_pill(app);
    }

    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(validated)
}

pub fn get_notes(app: &AppHandle) -> NotesSnapshot {
    app.state::<AppState>().notes_snapshot()
}

pub fn toggle_note(app: &AppHandle, hold_break: bool) -> Result<NotesSnapshot, String> {
    let state = app.state::<AppState>();
    if state.with_timer(|e| e.phase == Phase::Breaking && !e.paused) {
        return Err("break_in_progress".to_string());
    }

    if windows::is_note_window_open(app) {
        close_note(app, None);
        return Ok(state.notes_snapshot());
    }

    let should_hold =
        hold_break || state.with_timer(|e| e.phase == Phase::Working && e.pre_break_notified);
    if should_hold {
        state.with_timer_mut(|e| {
            e.set_break_hold(true);
        });
    }
    windows::open_note_window(app, true);

    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(state.notes_snapshot())
}

pub fn update_note(app: &AppHandle, text: String) -> Result<NotesSnapshot, String> {
    let state = app.state::<AppState>();
    let (notes_snap, has_changed) = state.update_note(&text)?;
    if has_changed {
        let snap = state.snapshot();
        broadcast(app, &snap);
    }
    Ok(notes_snap)
}

pub fn clear_note(app: &AppHandle) -> Result<NotesSnapshot, String> {
    let state = app.state::<AppState>();
    let (notes_snap, changed) = state.clear_note()?;
    if changed {
        windows::emit_note_update(app, &notes_snap);
        let snap = state.snapshot();
        broadcast(app, &snap);
    }
    Ok(notes_snap)
}

pub fn restore_note_history(app: &AppHandle, index: usize) -> Result<NotesSnapshot, String> {
    let state = app.state::<AppState>();
    let (notes_snap, changed) = state.restore_note_history(index)?;
    if changed {
        windows::emit_note_update(app, &notes_snap);
        let snap = state.snapshot();
        broadcast(app, &snap);
    }
    Ok(notes_snap)
}

pub fn close_note(app: &AppHandle, final_text: Option<String>) {
    let state = app.state::<AppState>();
    if let Some(text) = final_text {
        let _ = state.update_note(&text);
    }
    let previous = state.with_timer(|engine| engine.clone());
    let triggered_break = state.with_timer_mut(|e| e.set_break_hold(false));
    if triggered_break {
        let _ = windows::show_break(app, previous);
    } else {
        windows::close_note_window(app);
    }
    let snap = state.snapshot();
    broadcast(app, &snap);
}

pub fn request_quit(app: &AppHandle) {
    app.state::<AppState>().set_quitting(true);
    app.exit(0);
}
