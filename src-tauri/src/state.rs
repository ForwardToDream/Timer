use crate::config::AppConfig;
use crate::luminance::AmbientSample;
use crate::notes::{load_notes, now_millis, save_notes_atomic, NoteStore, NotesSnapshot};
use crate::timer::{SharedTimer, TimerEngine, TimerSnapshot};
use crate::upgrade::ExeFingerprint;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};
use tokio::sync::{mpsc, oneshot};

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
    notes: Mutex<NoteStore>,
    note_open: AtomicBool,
    exe_fingerprint: Option<ExeFingerprint>,
    ambient_sample: Mutex<Option<AmbientSample>>,
    system_dark: AtomicBool,
    needs_cache_clear: AtomicBool,
    is_preview: AtomicBool,
    quitting: AtomicBool,
}

impl AppState {
    pub fn new(
        engine: TimerEngine,
        config_path: PathBuf,
        exe_fingerprint: Option<ExeFingerprint>,
        needs_cache_clear: bool,
    ) -> Self {
        let notes_path = config_path.with_file_name("notes.json");
        let notes = load_notes(&notes_path);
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
            notes: Mutex::new(notes),
            note_open: AtomicBool::new(false),
            exe_fingerprint,
            ambient_sample: Mutex::new(None),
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

    pub fn config(&self) -> AppConfig {
        self.with_timer(|e| e.config.clone())
    }

    pub fn snapshot(&self) -> TimerSnapshot {
        let preview = self.is_preview();
        let ambient = self.ambient_sample();
        let system_dark = self.system_dark();
        let has_note = self.has_note_content();
        let note_open = self.is_note_open();
        let mut snap = self.with_timer(|e| e.snapshot_with_context(preview, ambient, system_dark));
        snap.has_note = has_note;
        snap.note_open = note_open;
        snap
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
        *self
            .ambient_sample
            .lock()
            .unwrap_or_else(|p| p.into_inner())
    }

    pub fn set_ambient_sample(&self, v: Option<AmbientSample>) {
        *self
            .ambient_sample
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = v;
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
