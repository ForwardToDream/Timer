use crate::config::{save_atomic, AppConfig};
use crate::notes::NotesSnapshot;
use crate::state::AppState;
use crate::timer::{Phase, TimerEngine, TimerSnapshot};
use crate::updater::{
    self, FetchReleaseResult, InstallOutcome, UpdateSnapshot, UpdateStage, LATEST_RELEASE_API,
    RELEASES_PAGE_URL,
};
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
            state.sync_daily_cycles(true);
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
    let (old_autostart, current_pill_pos, current_note_pos) = state.with_timer(|e| {
        (
            e.config.autostart,
            e.config.pill_position,
            e.config.note_position,
        )
    });
    // Settings UI does not edit floating window positions; always preserve latest dragged coordinates.
    validated.pill_position = current_pill_pos;
    validated.note_position = current_note_pos;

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

pub fn get_update_status(app: &AppHandle) -> UpdateSnapshot {
    app.state::<AppState>().update_snapshot()
}

struct UpdateOpGuard {
    app: AppHandle,
}

impl Drop for UpdateOpGuard {
    fn drop(&mut self) {
        self.app.state::<AppState>().finish_update_op();
    }
}

pub async fn check_for_updates(app: AppHandle, manual: bool) -> Result<UpdateSnapshot, String> {
    let state = app.state::<AppState>();
    if !state.try_begin_update_op() {
        return Ok(state.update_snapshot());
    }
    let _guard = UpdateOpGuard { app: app.clone() };

    let prev = state.update_snapshot();
    let prev_avail = state.update_available_version();
    let target = state.install_target();
    let etag = if manual { None } else { state.update_etag() };

    if manual {
        let mut checking = prev.clone();
        checking.stage = UpdateStage::Checking;
        checking.error = None;
        state.set_update_snapshot(checking.clone());
        windows::emit_update_status(&app, &checking);
    }

    match updater::fetch_latest_release(LATEST_RELEASE_API, &prev.current_version, etag.as_deref())
        .await
    {
        Ok(FetchReleaseResult::NotModified) => {
            state.record_update_check_now();
            let mut next = prev;
            if manual && next.stage != UpdateStage::Available {
                next.stage = UpdateStage::UpToDate;
                next.error = None;
            }
            state.set_update_snapshot(next.clone());
            windows::emit_update_status(&app, &next);
            Ok(next)
        }
        Ok(FetchReleaseResult::Release { release, etag }) => {
            state.record_update_check_now();
            if etag.is_some() {
                state.set_update_etag(etag);
            }
            let mut next = updater::evaluate_release(&prev.current_version, &release, &target);
            if !manual && next.stage == UpdateStage::UpToDate {
                next.stage = UpdateStage::Idle;
            }
            state.set_update_snapshot(next.clone());
            windows::emit_update_status(&app, &next);
            if state.update_available_version() != prev_avail {
                let snap = state.snapshot();
                broadcast(&app, &snap);
            }
            Ok(next)
        }
        Err(err) => {
            let mut next = prev;
            if manual {
                next.stage = UpdateStage::Error;
                next.error = Some(err.clone());
                state.set_update_snapshot(next.clone());
                windows::emit_update_status(&app, &next);
                Err(err)
            } else {
                state.set_update_snapshot(next.clone());
                Ok(next)
            }
        }
    }
}

pub async fn install_update(app: AppHandle) -> Result<UpdateSnapshot, String> {
    let state = app.state::<AppState>();
    if !state.try_begin_update_op() {
        return Ok(state.update_snapshot());
    }
    let _guard = UpdateOpGuard { app: app.clone() };

    let current = state.update_snapshot();
    if current.stage != UpdateStage::Available {
        return Err("no update available".to_string());
    }

    let (asset_url, asset_name) = match (current.asset_url.clone(), current.asset_name.clone()) {
        (Some(url), Some(name)) if current.can_auto_install => (url, name),
        _ => {
            let url = current
                .release_url
                .as_deref()
                .unwrap_or(RELEASES_PAGE_URL);
            updater::open_external_url(url)?;
            return Ok(current);
        }
    };

    let mut downloading = current.clone();
    downloading.stage = UpdateStage::Downloading;
    downloading.downloaded_bytes = 0;
    downloading.total_bytes = current.asset_size;
    downloading.error = None;
    state.set_update_snapshot(downloading.clone());
    windows::emit_update_status(&app, &downloading);

    let dest = updater::temp_download_path(&asset_name);
    let app_for_progress = app.clone();
    let dl_result = updater::download_asset_with_progress(
        &asset_url,
        &current.current_version,
        &dest,
        current.asset_sha256.as_deref(),
        |done, total| {
            let st = app_for_progress.state::<AppState>();
            let mut progress = st.update_snapshot();
            progress.stage = UpdateStage::Downloading;
            progress.downloaded_bytes = done;
            progress.total_bytes = total.max(progress.asset_size);
            st.set_update_snapshot(progress.clone());
            windows::emit_update_status(&app_for_progress, &progress);
        },
    )
    .await;

    if let Err(err) = dl_result {
        let mut failed = current;
        failed.stage = UpdateStage::Error;
        failed.error = Some(err.clone());
        state.set_update_snapshot(failed.clone());
        windows::emit_update_status(&app, &failed);
        return Err(err);
    }

    let mut installing = state.update_snapshot();
    installing.stage = UpdateStage::Installing;
    installing.error = None;
    state.set_update_snapshot(installing.clone());
    windows::emit_update_status(&app, &installing);

    let target = state.install_target();
    let current_exe = tauri::process::current_binary(&app.env()).ok();
    let pkg_for_install = dest.clone();
    let install_res = match tauri::async_runtime::spawn_blocking(move || {
        updater::install_downloaded_package(&pkg_for_install, &target, current_exe.as_deref())
    })
    .await
    {
        Ok(res) => res,
        Err(e) => Err(format!("installer task failed: {e}")),
    };

    match install_res {
        Ok(InstallOutcome::RestartNow) => {
            state.set_quitting(true);
            app.restart();
        }
        Ok(InstallOutcome::ExitForInstaller) => {
            state.set_quitting(true);
            app.exit(0);
            Ok(state.update_snapshot())
        }
        Ok(InstallOutcome::OpenedExternal) => {
            let mut reset = current;
            reset.stage = UpdateStage::Available;
            reset.error = None;
            state.set_update_snapshot(reset.clone());
            windows::emit_update_status(&app, &reset);
            Ok(reset)
        }
        Err(err) if err == "cancelled" => {
            let mut reset = current;
            reset.stage = UpdateStage::Available;
            reset.downloaded_bytes = 0;
            reset.error = None;
            state.set_update_snapshot(reset.clone());
            windows::emit_update_status(&app, &reset);
            Ok(reset)
        }
        Err(err) => {
            let mut failed = current;
            failed.stage = UpdateStage::Error;
            failed.error = Some(err.clone());
            state.set_update_snapshot(failed.clone());
            windows::emit_update_status(&app, &failed);
            Err(err)
        }
    }
}

pub fn open_release_page(app: &AppHandle) -> Result<(), String> {
    let url = app
        .state::<AppState>()
        .update_snapshot()
        .release_url
        .unwrap_or_else(|| RELEASES_PAGE_URL.to_string());
    updater::open_external_url(&url)
}
