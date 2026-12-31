use crate::config::{
    load_daily_cycles, local_date_key, save_daily_cycles_atomic, AppConfig, DailyCycles,
};
use crate::luminance::{AmbientSample, SampleRegion};
use crate::notes::{load_notes, now_millis, save_notes_atomic, NoteStore, NotesSnapshot};
use crate::timer::{SharedTimer, TimerEngine, TimerSnapshot};
use crate::updater::{
    detect_install_target, InstallTarget, UpdateSnapshot, UpdateStage, AUTO_CHECK_INTERVAL_SECS,
};
use crate::upgrade::ExeFingerprint;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};
use tokio::sync::{mpsc, oneshot};

struct AmbientCache {
    sample: Option<AmbientSample>,
    region: SampleRegion,
    updated_at: Instant,
}

type Job = Box<dyn FnOnce() + Send>;

/// Native callbacks only enqueue work. A single consumer orders transitions and
/// keeps blocking WebView creation and screen sampling off the UI thread.
pub fn enqueue(app: &AppHandle, job: impl FnOnce(&AppHandle) + Send + 'static) {
    let handle = app.clone();
    let _ = app.state::<AppState>().jobs.send(Box::new(move || job(&handle)));
}

pub async fn run_action<T: Send + 'static>(
    app: &AppHandle,
    job: impl FnOnce(&AppHandle) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (reply, result) = oneshot::channel();
    enqueue(app, move |app| {
        let _ = reply.send(job(app));
    });
    result.await.map_err(|_| "Action interrupted".to_string())?
}

/// Encapsulated shared application state (Layer 1).
pub struct AppState {
    jobs: mpsc::UnboundedSender<Job>,
    timer: SharedTimer,
    config_path: PathBuf,
    notes_path: PathBuf,
    cycles_path: PathBuf,
    cycles_date: Mutex<String>,
    notes: Mutex<NoteStore>,
    note_open: AtomicBool,
    tray_menu_open: AtomicBool,
    exe_fingerprint: Option<ExeFingerprint>,
    ambient_cache: Mutex<Option<AmbientCache>>,
    ambient_sampling: AtomicBool,
    install_target: InstallTarget,
    update_status: Mutex<UpdateSnapshot>,
    update_etag: Mutex<Option<String>>,
    update_busy: AtomicBool,
    last_update_check_secs: AtomicU64,
    system_dark: AtomicBool,
    needs_cache_clear: AtomicBool,
    is_preview: AtomicBool,
    quitting: AtomicBool,
}

impl AppState {
    pub fn new(
        mut engine: TimerEngine,
        config_path: PathBuf,
        exe_fingerprint: Option<ExeFingerprint>,
        needs_cache_clear: bool,
        current_version: &str,
    ) -> Self {
        let notes_path = config_path.with_file_name("notes.json");
        let cycles_path = config_path.with_file_name("cycles.json");
        let today = local_date_key();
        let daily = load_daily_cycles(&cycles_path, &today);
        engine.cycles_completed = daily.completed;
        let notes = load_notes(&notes_path);
        let install_target = detect_install_target();
        let initial_update = UpdateSnapshot::initial(current_version, &install_target);
        let (jobs, mut receiver) = mpsc::unbounded_channel::<Job>();
        tauri::async_runtime::spawn(async move {
            while let Some(job) = receiver.recv().await {
                if let Err(error) = tauri::async_runtime::spawn_blocking(job).await {
                    eprintln!("Action failed: {error}");
                }
            }
        });
        Self {
            jobs,
            timer: Arc::new(Mutex::new(engine)),
            config_path,
            notes_path,
            cycles_path,
            cycles_date: Mutex::new(daily.date),
            notes: Mutex::new(notes),
            note_open: AtomicBool::new(false),
            tray_menu_open: AtomicBool::new(false),
            exe_fingerprint,
            ambient_cache: Mutex::new(None),
            ambient_sampling: AtomicBool::new(false),
            install_target,
            update_status: Mutex::new(initial_update),
            update_etag: Mutex::new(None),
            update_busy: AtomicBool::new(false),
            last_update_check_secs: AtomicU64::new(0),
            system_dark: AtomicBool::new(false),
            needs_cache_clear: AtomicBool::new(needs_cache_clear),
            is_preview: AtomicBool::new(false),
            quitting: AtomicBool::new(false),
        }
    }

    pub fn binary_upgraded_on_disk(&self) -> bool {
        self.exe_fingerprint
            .as_ref()
            .map(ExeFingerprint::has_binary_changed)
            .unwrap_or(false)
    }

    pub fn take_needs_cache_clear(&self) -> bool {
        self.needs_cache_clear.swap(false, Ordering::AcqRel)
    }

    pub fn config_path(&self) -> &PathBuf {
        &self.config_path
    }

    pub fn with_timer<R>(&self, f: impl FnOnce(&TimerEngine) -> R) -> R {
        let guard = self.timer.lock().unwrap_or_else(|p| p.into_inner());
        f(&guard)
    }

    pub fn with_timer_mut<R>(&self, f: impl FnOnce(&mut TimerEngine) -> R) -> R {
        let mut guard = self.timer.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut guard)
    }

    /// Roll over `cycles_completed` at local midnight and persist today's count when changed.
    pub fn sync_daily_cycles(&self, force_save: bool) {
        let today = local_date_key();
        let mut date_guard = self.cycles_date.lock().unwrap_or_else(|p| p.into_inner());
        let date_changed = *date_guard != today;
        let completed = self.with_timer_mut(|engine| {
            if date_changed {
                engine.cycles_completed = 0;
            }
            engine.cycles_completed
        });
        if date_changed {
            *date_guard = today.clone();
        }
        drop(date_guard);
        if date_changed || force_save {
            let _ = save_daily_cycles_atomic(
                &self.cycles_path,
                &DailyCycles {
                    date: today,
                    completed,
                },
            );
        }
    }

    pub fn config(&self) -> AppConfig {
        self.with_timer(|e| e.config.clone())
    }

    pub fn snapshot(&self) -> TimerSnapshot {
        let preview = self.is_preview();
        let ambient = self.ambient_sample();
        let system_dark = self.system_dark();
        let has_note = self.has_note_content();
        let note_open = self.is_note_open();
        let update_available = self.update_available_version();
        let mut snap = self.with_timer(|e| e.snapshot_with_context(preview, ambient, system_dark));
        snap.has_note = has_note;
        snap.note_open = note_open;
        snap.update_available = update_available;
        snap
    }

    pub fn install_target(&self) -> InstallTarget {
        self.install_target.clone()
    }

    pub fn update_snapshot(&self) -> UpdateSnapshot {
        self.update_status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn set_update_snapshot(&self, snap: UpdateSnapshot) {
        *self.update_status.lock().unwrap_or_else(|p| p.into_inner()) = snap;
    }

    pub fn update_available_version(&self) -> Option<String> {
        let guard = self.update_status.lock().unwrap_or_else(|p| p.into_inner());
        match guard.stage {
            UpdateStage::Available | UpdateStage::Downloading | UpdateStage::Installing => {
                guard.latest_version.clone()
            }
            _ => None,
        }
    }

    pub fn update_etag(&self) -> Option<String> {
        self.update_etag
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn set_update_etag(&self, etag: Option<String>) {
        *self.update_etag.lock().unwrap_or_else(|p| p.into_inner()) = etag;
    }

    pub fn try_begin_update_op(&self) -> bool {
        self.update_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub fn finish_update_op(&self) {
        self.update_busy.store(false, Ordering::Release);
    }

    pub fn record_update_check_now(&self) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.last_update_check_secs.store(now, Ordering::Release);
    }

    pub fn should_auto_check_updates(&self) -> bool {
        if !self.with_timer(|e| e.config.auto_check_updates) {
            return false;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let last = self.last_update_check_secs.load(Ordering::Acquire);
        last == 0 || now.saturating_sub(last) >= AUTO_CHECK_INTERVAL_SECS
    }

    pub fn notes_snapshot(&self) -> NotesSnapshot {
        let store = self.notes.lock().unwrap_or_else(|p| p.into_inner());
        store.snapshot()
    }

    pub fn has_note_content(&self) -> bool {
        let store = self.notes.lock().unwrap_or_else(|p| p.into_inner());
        store.has_content()
    }

    pub fn is_note_open(&self) -> bool {
        self.note_open.load(Ordering::SeqCst)
    }

    pub fn set_note_open(&self, v: bool) {
        self.note_open.store(v, Ordering::SeqCst);
    }

    pub fn is_tray_menu_open(&self) -> bool {
        self.tray_menu_open.load(Ordering::SeqCst)
    }

    pub fn set_tray_menu_open(&self, v: bool) {
        self.tray_menu_open.store(v, Ordering::SeqCst);
    }

    pub fn update_note(&self, text: &str) -> Result<(NotesSnapshot, bool), String> {
        let (to_save, snap, has_changed) = {
            let mut store = self.notes.lock().unwrap_or_else(|p| p.into_inner());
            let prev_has = store.has_content();
            let changed = store.set_current(text, now_millis());
            let next_has = store.has_content();
            let cloned = if changed { Some(store.clone()) } else { None };
            (cloned, store.snapshot(), prev_has != next_has)
        };
        if let Some(store) = to_save {
            save_notes_atomic(&self.notes_path, &store)?;
        }
        Ok((snap, has_changed))
    }

    pub fn clear_note(&self) -> Result<(NotesSnapshot, bool), String> {
        let (to_save, snap) = {
            let mut store = self.notes.lock().unwrap_or_else(|p| p.into_inner());
            let changed = store.clear_current(now_millis());
            let cloned = if changed { Some(store.clone()) } else { None };
            (cloned, store.snapshot())
        };
        let changed = to_save.is_some();
        if let Some(store) = to_save {
            save_notes_atomic(&self.notes_path, &store)?;
        }
        Ok((snap, changed))
    }

    pub fn restore_note_history(&self, index: usize) -> Result<(NotesSnapshot, bool), String> {
        let (to_save, snap) = {
            let mut store = self.notes.lock().unwrap_or_else(|p| p.into_inner());
            let changed = store.restore_history(index, now_millis());
            let cloned = if changed { Some(store.clone()) } else { None };
            (cloned, store.snapshot())
        };
        let changed = to_save.is_some();
        if let Some(store) = to_save {
            save_notes_atomic(&self.notes_path, &store)?;
        }
        Ok((snap, changed))
    }

    pub fn system_dark(&self) -> bool {
        self.system_dark.load(Ordering::SeqCst)
    }

    pub fn set_system_dark(&self, v: bool) {
        self.system_dark.store(v, Ordering::SeqCst);
    }

    pub fn ambient_sample(&self) -> Option<AmbientSample> {
        self.ambient_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .and_then(|c| c.sample)
    }

    pub fn set_ambient_sample(&self, v: Option<AmbientSample>) {
        let mut guard = self
            .ambient_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        *guard = v.map(|sample| AmbientCache {
            sample: Some(sample),
            region: SampleRegion::FullScreen,
            updated_at: Instant::now(),
        });
    }

    pub fn set_ambient_sample_for(&self, region: SampleRegion, v: Option<AmbientSample>) {
        let mut guard = self
            .ambient_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        *guard = Some(AmbientCache {
            sample: v,
            region,
            updated_at: Instant::now(),
        });
    }

    pub fn ambient_sample_is_fresh(&self, region: SampleRegion, max_age: Duration) -> bool {
        let guard = self
            .ambient_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        guard
            .as_ref()
            .is_some_and(|c| c.region == region && c.updated_at.elapsed() < max_age)
    }

    pub fn try_begin_ambient_sample(&self) -> bool {
        self.ambient_sampling
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub fn finish_ambient_sample(&self) {
        self.ambient_sampling.store(false, Ordering::Release);
    }

    pub fn is_preview(&self) -> bool {
        self.is_preview.load(Ordering::SeqCst)
    }

    pub fn set_preview(&self, v: bool) {
        self.is_preview.store(v, Ordering::SeqCst);
    }

    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    pub fn set_quitting(&self, v: bool) {
        self.quitting.store(v, Ordering::SeqCst);
    }
}

pub fn resolve_config_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("failed to resolve app_config_dir: {e}"))?;
    Ok(dir.join("config.json"))
}
