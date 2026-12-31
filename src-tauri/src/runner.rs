use crate::state::{run_action, AppState};
use crate::timer::Phase;
use crate::{audio, tray, windows};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Manager};
use tokio::time::MissedTickBehavior;

/// Spawn the deterministic 1-second background ticker coordinating domain state,
/// sleep/suspend wall-clock recovery, native chime playback, windows, and tray.
pub fn spawn_timer_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
        // Consume initial immediate tick
        interval.tick().await;

        let mut last_wall = SystemTime::now();
        let mut upgrade_check_ticks: u8 = 0;

        loop {
            interval.tick().await;

            // Periodically check (every 15s while idle in Working phase with no open
            // windows) if a package manager upgraded the binary on disk, then hand off
            // cleanly via Tauri's official `app.restart()`.
            upgrade_check_ticks = upgrade_check_ticks.wrapping_add(1);
            if upgrade_check_ticks % 15 == 0 && !windows::has_visible_windows(&app) {
                let state = app.state::<AppState>();
                let idle_working = state.with_timer(|e| e.phase == Phase::Working && !e.paused);
                if idle_working && state.binary_upgraded_on_disk() {
                    state.set_quitting(true);
                    app.restart();
                }
            }

            let now_wall = SystemTime::now();
            let wall_gap_secs = now_wall
                .duration_since(last_wall)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            last_wall = now_wall;

            if let Err(error) = run_action(&app, move |app| tick(app, wall_gap_secs)).await {
                eprintln!("Timer update failed: {error}");
            }
        }
    });
}

fn tick(app: &AppHandle, wall_gap_secs: u64) -> Result<(), String> {
    let (slept_reset, outcome, snap, previous) = {
        let state = app.state::<AppState>();
        let previous = state.with_timer(|engine| engine.clone());
        let slept = state.with_timer_mut(|engine| engine.recover_from_sleep(wall_gap_secs));
        let outcome = if slept {
            Default::default()
        } else {
            state.with_timer_mut(|engine| engine.tick())
        };
        let completed_break = outcome.phase_changed_to == Some(Phase::Working);
        state.sync_daily_cycles(completed_break);
        let snap = state.snapshot();
        (slept, outcome, snap, previous)
    };

    if slept_reset {
        windows::close_tray_menu(app);
        windows::close_note_window(app);
        windows::close_break_overlays(app);
        windows::close_ambient_orb(app);
        windows::close_floating_pill(app);
        tray::sync_tray(app, &snap);
        windows::emit_tick_if_windows_open(app, &snap);
        return Ok(());
    }

    if outcome.trigger_end_chime {
        audio::play_chime();
    }

    if outcome.trigger_pre_break_notify.is_some() {
        windows::open_ambient_orb(app, true);
    } else if outcome.trigger_micro_break {
        windows::open_ambient_orb(app, false);
    } else if outcome.micro_break_ended && !snap.paused {
        windows::close_ambient_orb(app);
    }

    if let Some(new_phase) = outcome.phase_changed_to {
        match new_phase {
            Phase::Breaking => windows::show_break(app, previous)?,
            Phase::Working => {
                windows::close_break_overlays(app);
                if app.state::<AppState>().has_note_content() {
                    windows::open_note_window(app, false);
                }
            }
        }
    }

    let snap = app.state::<AppState>().snapshot();
    tray::sync_tray(app, &snap);
    windows::emit_tick_if_windows_open(app, &snap);
    Ok(())
}
