use crate::config::{save_atomic, AppConfig};
use crate::notes::{NoteWindowMode, NotesSnapshot};
use crate::state::AppState;
use crate::timer::{Phase, TimerSnapshot};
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
    let (phase, paused) = state.with_timer_mut(|engine| {
        let paused = engine.toggle_pause().map_err(|e| e.to_string())?;
        Ok::<_, String>((engine.phase, paused))
    })?;

    match phase {
        Phase::Breaking => {
            if paused {
                windows::close_break_overlays(app);
                windows::open_floating_pill(app);
            } else {
                windows::close_floating_pill(app);
                windows::open_break_overlays(app, false);
            }
        }
        Phase::Working => {
            if paused {
                windows::close_note_window(app);
                windows::close_ambient_orb(app);
                windows::close_floating_pill(app);
            }
        }
    }

    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(snap)
}

pub fn start_break_now(app: &AppHandle) -> TimerSnapshot {
    let state = app.state::<AppState>();
    state.with_timer_mut(|engine| engine.start_break_now());
    windows::close_ambient_orb(app);
    windows::close_floating_pill(app);
    windows::open_break_overlays(app, false);
    let snap = state.snapshot();
    broadcast(app, &snap);
    snap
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

pub fn pause_break(app: &AppHandle, force: bool) -> Result<TimerSnapshot, String> {
    let state = app.state::<AppState>();
    state.with_timer_mut(|engine| {
        engine
            .pause_and_close_break(force)
            .map_err(|e| e.to_string())
    })?;
    windows::close_break_overlays(app);
    windows::open_floating_pill(app);
    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(snap)
}

pub fn skip_phase(app: &AppHandle, force: bool) -> Result<TimerSnapshot, String> {
    let state = app.state::<AppState>();
    let new_phase =
        state.with_timer_mut(|engine| engine.skip_phase(force).map_err(|e| e.to_string()))?;
    windows::close_note_window(app);
    windows::close_ambient_orb(app);
    windows::close_floating_pill(app);
    match new_phase {
        Phase::Breaking => windows::open_break_overlays(app, false),
        Phase::Working => {
            windows::close_break_overlays(app);
            if state.has_pending_note_recall() {
                windows::open_note_window(app, NoteWindowMode::Recall);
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
    windows::close_note_window(app);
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
        windows::close_note_window(app);
        windows::close_ambient_orb(app);
        windows::close_floating_pill(app);
    }

    broadcast(app, &snap);
    Ok(validated)
}

pub fn get_notes(app: &AppHandle) -> NotesSnapshot {
    app.state::<AppState>().notes_snapshot()
}

pub fn set_note_mode(app: &AppHandle, mode_str: &str) -> Result<NotesSnapshot, String> {
    let mode = NoteWindowMode::parse(mode_str).ok_or_else(|| format!("invalid note mode: {mode_str}"))?;
    let state = app.state::<AppState>();
    let triggered_break = state.with_timer_mut(|e| e.set_break_hold(mode == NoteWindowMode::Compose));

    if triggered_break {
        windows::open_break_overlays(app, false);
    } else {
        windows::open_note_window(app, mode);
    }

    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(state.notes_snapshot())
}

pub fn save_parked_note(app: &AppHandle, text: String) -> Result<NotesSnapshot, String> {
    let state = app.state::<AppState>();
    let notes_snap = state.save_parked_note(&text)?;
    let triggered_break = state.with_timer_mut(|e| e.set_break_hold(false));

    if triggered_break {
        windows::open_break_overlays(app, false);
    } else {
        windows::close_note_window(app);
    }

    let snap = state.snapshot();
    broadcast(app, &snap);
    Ok(notes_snap)
}

pub fn close_note(app: &AppHandle) {
    let state = app.state::<AppState>();
    let mode = state.notes_snapshot().mode;
    if mode == NoteWindowMode::Recall {
        state.dismiss_note_recall();
    }
    let triggered_break = state.with_timer_mut(|e| e.set_break_hold(false));
    if triggered_break {
        windows::open_break_overlays(app, false);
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
