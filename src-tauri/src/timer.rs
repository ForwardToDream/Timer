use crate::config::{AppConfig, ThemeMode};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use tokio::time::MissedTickBehavior;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Working,
    Breaking,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimerSnapshot {
    pub phase: Phase,
    pub remaining_secs: u32,
    pub total_secs: u32,
    pub paused: bool,
    pub strict_mode: bool,
    pub snooze_minutes: u32,
    pub theme: ThemeMode,
    pub custom_message: String,
    pub is_preview: bool,
    pub cycles_completed: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TickOutcome {
    pub phase_changed_to: Option<Phase>,
    pub trigger_pre_break_notify: Option<u32>,
}

/// Deterministic countdown state machine for work/break cycles.
#[derive(Debug, Clone)]
pub struct TimerEngine {
    pub phase: Phase,
    pub remaining_secs: u32,
    pub total_secs: u32,
    pub paused: bool,
    pub pre_break_notified: bool,
    pub cycles_completed: u32,
    pub config: AppConfig,
}

impl TimerEngine {
    pub fn new(config: AppConfig) -> Self {
        let cfg = config.validated();
        let work_secs = cfg.work_minutes * 60;
        Self {
            phase: Phase::Working,
            remaining_secs: work_secs,
            total_secs: work_secs,
            paused: false,
            pre_break_notified: false,
            cycles_completed: 0,
            config: cfg,
        }
    }

    pub fn snapshot(&self, is_preview: bool) -> TimerSnapshot {
        TimerSnapshot {
            phase: self.phase,
            remaining_secs: self.remaining_secs,
            total_secs: self.total_secs,
            paused: self.paused,
            strict_mode: self.config.strict_mode,
            snooze_minutes: self.config.snooze_minutes,
            theme: self.config.theme,
            custom_message: self.config.custom_message.clone(),
            is_preview,
            cycles_completed: self.cycles_completed,
        }
    }

    /// Advance the timer by 1 second.
    pub fn tick(&mut self) -> TickOutcome {
        if self.paused {
            return TickOutcome::default();
        }

        let mut outcome = TickOutcome::default();

        if self.remaining_secs > 0 {
            self.remaining_secs -= 1;
        }

        if self.phase == Phase::Working
            && self.config.pre_break_notify_enabled
            && !self.pre_break_notified
            && self.remaining_secs > 0
            && self.remaining_secs == self.config.pre_break_notify_secs
        {
            self.pre_break_notified = true;
            outcome.trigger_pre_break_notify = Some(self.remaining_secs);
        }

        if self.remaining_secs == 0 {
            match self.phase {
                Phase::Working => {
                    self.phase = Phase::Breaking;
                    let secs = self.config.break_minutes * 60;
                    self.total_secs = secs;
                    self.remaining_secs = secs;
                    self.pre_break_notified = false;
                    outcome.phase_changed_to = Some(Phase::Breaking);
                }
                Phase::Breaking => {
                    self.cycles_completed += 1;
                    self.phase = Phase::Working;
                    let secs = self.config.work_minutes * 60;
                    self.total_secs = secs;
                    self.remaining_secs = secs;
                    self.pre_break_notified = false;
                    outcome.phase_changed_to = Some(Phase::Working);
                }
            }
        }

        outcome
    }

    pub fn toggle_pause(&mut self) -> Result<bool, &'static str> {
        if self.phase == Phase::Breaking && self.config.strict_mode && !self.paused {
            return Err("strict_mode");
        }
        self.paused = !self.paused;
        Ok(self.paused)
    }

    pub fn start_break_now(&mut self) {
        self.phase = Phase::Breaking;
        let secs = self.config.break_minutes * 60;
        self.total_secs = secs;
        self.remaining_secs = secs;
        self.paused = false;
        self.pre_break_notified = false;
    }

    pub fn snooze_break(&mut self, minutes: Option<u32>, force: bool) -> Result<(), &'static str> {
        if self.config.strict_mode && !force {
            return Err("strict_mode");
        }
        let mins = minutes.unwrap_or(self.config.snooze_minutes).clamp(1, 60);
        self.phase = Phase::Working;
        let secs = mins * 60;
        self.total_secs = secs;
        self.remaining_secs = secs;
        self.paused = false;
        self.pre_break_notified = false;
        Ok(())
    }

    pub fn pause_and_close_break(&mut self, force: bool) -> Result<(), &'static str> {
        if self.config.strict_mode && !force {
            return Err("strict_mode");
        }
        self.paused = true;
        Ok(())
    }

    pub fn skip_phase(&mut self, force: bool) -> Result<Phase, &'static str> {
        if self.phase == Phase::Breaking && self.config.strict_mode && !force {
            return Err("strict_mode");
        }
        match self.phase {
            Phase::Working => {
                self.start_break_now();
                Ok(Phase::Breaking)
            }
            Phase::Breaking => {
                self.cycles_completed += 1;
                self.phase = Phase::Working;
                let secs = self.config.work_minutes * 60;
                self.total_secs = secs;
                self.remaining_secs = secs;
                self.paused = false;
                self.pre_break_notified = false;
                Ok(Phase::Working)
            }
        }
    }

    pub fn reset_cycle(&mut self) -> Result<(), &'static str> {
        if self.phase == Phase::Breaking && self.config.strict_mode {
            return Err("strict_mode");
        }
        self.phase = Phase::Working;
        let secs = self.config.work_minutes * 60;
        self.total_secs = secs;
        self.remaining_secs = secs;
        self.paused = false;
        self.pre_break_notified = false;
        Ok(())
    }

    pub fn update_config(&mut self, new_cfg: AppConfig) {
        let cfg = new_cfg.validated();
        let old_work = self.config.work_minutes;
        let old_break = self.config.break_minutes;
        self.config = cfg;

        match self.phase {
            Phase::Working if old_work != self.config.work_minutes => {
                let new_total = self.config.work_minutes * 60;
                if self.remaining_secs == self.total_secs {
                    self.remaining_secs = new_total;
                } else {
                    self.remaining_secs = self.remaining_secs.min(new_total);
                }
                self.total_secs = new_total;
                if self.remaining_secs > self.config.pre_break_notify_secs {
                    self.pre_break_notified = false;
                }
            }
            Phase::Breaking if old_break != self.config.break_minutes => {
                let new_total = self.config.break_minutes * 60;
                if self.remaining_secs == self.total_secs {
                    self.remaining_secs = new_total;
                } else {
                    self.remaining_secs = self.remaining_secs.min(new_total);
                }
                self.total_secs = new_total;
            }
            _ => {}
        }
    }
}

pub type SharedTimer = Arc<Mutex<TimerEngine>>;

pub fn emit_tick_if_windows_open(app: &AppHandle, snap: &TimerSnapshot) {
    let has_open_window = !app.webview_windows().is_empty();
    if has_open_window {
        let _ = app.emit("timer:tick", snap);
    }
}

pub fn spawn_timer_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
        // Consume initial immediate tick
        interval.tick().await;

        loop {
            interval.tick().await;

            let (outcome, snap) = {
                let state = app.state::<crate::AppState>();
                let mut engine = match state.timer.lock() {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
                let outcome = engine.tick();
                let is_preview = state.is_preview();
                let snap = engine.snapshot(is_preview);
                (outcome, snap)
            };

            if let Some(secs) = outcome.trigger_pre_break_notify {
                let _ = app
                    .notification()
                    .builder()
                    .title("休息预告")
                    .body(format!("{secs}s 后休息 · 饮水"))
                    .show();
            }

            if let Some(new_phase) = outcome.phase_changed_to {
                match new_phase {
                    Phase::Breaking => crate::windows::open_break_overlays(&app, false),
                    Phase::Working => crate::windows::close_break_overlays(&app),
                }
            }

            crate::tray::sync_tray(&app, &snap);
            emit_tick_if_windows_open(&app, &snap);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> AppConfig {
        AppConfig {
            work_minutes: 2,
            break_minutes: 1,
            snooze_minutes: 5,
            strict_mode: false,
            pre_break_notify_enabled: true,
            pre_break_notify_secs: 30,
            ..Default::default()
        }
    }

    #[test]
    fn full_cycle_pre_notify_and_transitions() {
        let mut engine = TimerEngine::new(test_config());
        assert_eq!(engine.phase, Phase::Working);
        assert_eq!(engine.remaining_secs, 120);

        let mut notify_count = 0;
        let mut break_started = false;

        for _ in 0..120 {
            let out = engine.tick();
            if let Some(s) = out.trigger_pre_break_notify {
                assert_eq!(s, 30);
                notify_count += 1;
            }
            if let Some(Phase::Breaking) = out.phase_changed_to {
                break_started = true;
            }
        }

        assert_eq!(notify_count, 1);
        assert!(break_started);
        assert_eq!(engine.phase, Phase::Breaking);
        assert_eq!(engine.remaining_secs, 60);

        // Complete break
        let mut work_resumed = false;
        for _ in 0..60 {
            let out = engine.tick();
            if let Some(Phase::Working) = out.phase_changed_to {
                work_resumed = true;
            }
        }
        assert!(work_resumed);
        assert_eq!(engine.phase, Phase::Working);
        assert_eq!(engine.cycles_completed, 1);
        assert_eq!(engine.remaining_secs, 120);
    }

    #[test]
    fn pause_and_snooze_behavior() {
        let mut engine = TimerEngine::new(test_config());
        assert!(engine.toggle_pause().unwrap());
        let out = engine.tick();
        assert_eq!(out, TickOutcome::default());
        assert_eq!(engine.remaining_secs, 120);

        engine.start_break_now();
        assert_eq!(engine.phase, Phase::Breaking);
        assert!(!engine.paused);

        engine.snooze_break(None, false).unwrap();
        assert_eq!(engine.phase, Phase::Working);
        assert_eq!(engine.remaining_secs, 300);

        engine.start_break_now();
        engine.snooze_break(Some(15), false).unwrap();
        assert_eq!(engine.phase, Phase::Working);
        assert_eq!(engine.remaining_secs, 900);

        engine.start_break_now();
        for _ in 0..5 {
            engine.tick();
        }
        assert_eq!(engine.remaining_secs, 55);
        engine.pause_and_close_break(false).unwrap();
        assert_eq!(engine.phase, Phase::Breaking);
        assert!(engine.paused);
        assert_eq!(engine.remaining_secs, 55);
        assert_eq!(engine.tick(), TickOutcome::default());
        assert_eq!(engine.remaining_secs, 55);

        // Resuming keeps remaining break seconds
        assert!(!engine.toggle_pause().unwrap());
        assert_eq!(engine.phase, Phase::Breaking);
        assert_eq!(engine.remaining_secs, 55);
    }

    #[test]
    fn strict_mode_blocks_skip_snooze_pause_until_forced() {
        let mut cfg = test_config();
        cfg.strict_mode = true;
        let mut engine = TimerEngine::new(cfg);

        // Working phase can still pause or skip
        assert!(engine.toggle_pause().is_ok());
        engine.start_break_now();
        assert_eq!(engine.phase, Phase::Breaking);

        assert_eq!(engine.toggle_pause(), Err("strict_mode"));
        assert_eq!(engine.snooze_break(Some(5), false), Err("strict_mode"));
        assert_eq!(engine.pause_and_close_break(false), Err("strict_mode"));
        assert_eq!(engine.skip_phase(false), Err("strict_mode"));
        assert_eq!(engine.reset_cycle(), Err("strict_mode"));

        // Forced snooze & pause work after hold-to-unlock
        assert!(engine.snooze_break(Some(15), true).is_ok());
        assert_eq!(engine.phase, Phase::Working);
        assert_eq!(engine.remaining_secs, 900);

        engine.start_break_now();
        for _ in 0..7 {
            engine.tick();
        }
        assert!(engine.pause_and_close_break(true).is_ok());
        assert_eq!(engine.phase, Phase::Breaking);
        assert!(engine.paused);
        assert_eq!(engine.remaining_secs, 53);

        // Resuming from forced pause is allowed in strict mode
        assert!(!engine.toggle_pause().unwrap());
        assert_eq!(engine.phase, Phase::Breaking);
        assert_eq!(engine.remaining_secs, 53);

        // Emergency force skip works
        assert_eq!(engine.skip_phase(true), Ok(Phase::Working));
        assert_eq!(engine.phase, Phase::Working);
    }
}
