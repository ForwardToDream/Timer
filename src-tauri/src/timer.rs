use crate::config::{AppConfig, ThemeMode};
use crate::luminance::AmbientSample;
use serde::Serialize;
use std::sync::{Arc, Mutex};

pub const BREAK_COOLDOWN_SECS: u32 = 20;
pub const MICRO_BREAK_INTERVAL_SECS: u32 = 10 * 60;
pub const MICRO_BREAK_DURATION_SECS: u32 = 20;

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
    pub cooldown_remaining_secs: u32,
    pub break_elapsed_secs: u32,
    pub micro_break_remaining_secs: u32,
    pub micro_break_enabled: bool,
    pub pre_break_notify_secs: u32,
    pub breath_guide_enabled: bool,
    pub snooze_minutes: u32,
    pub chime_enabled: bool,
    pub adaptive_luminance: bool,
    pub theme: ThemeMode,
    pub resolved_theme: String,
    pub ambient_luminance: Option<f32>,
    pub ambient_rgb: Option<[u8; 3]>,
    pub locale: String,
    pub custom_message: String,
    pub is_preview: bool,
    pub break_hold: bool,
    pub break_waiting_on_hold: bool,
    pub has_note: bool,
    pub note_open: bool,
    pub update_available: Option<String>,
    pub cycles_completed: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TickOutcome {
    pub phase_changed_to: Option<Phase>,
    pub trigger_pre_break_notify: Option<u32>,
    pub trigger_micro_break: bool,
    pub micro_break_ended: bool,
    pub trigger_end_chime: bool,
}

/// Deterministic countdown state machine for work/break cycles.
#[derive(Debug, Clone)]
pub struct TimerEngine {
    pub phase: Phase,
    pub remaining_secs: u32,
    pub total_secs: u32,
    pub break_elapsed_secs: u32,
    pub micro_break_remaining_secs: u32,
    pub paused: bool,
    pub break_hold: bool,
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
            break_elapsed_secs: 0,
            micro_break_remaining_secs: 0,
            paused: false,
            break_hold: false,
            pre_break_notified: false,
            cycles_completed: 0,
            config: cfg,
        }
    }

    pub fn cooldown_remaining_secs(&self) -> u32 {
        if self.phase == Phase::Breaking {
            let cap = BREAK_COOLDOWN_SECS.min(self.total_secs / 2);
            cap.saturating_sub(self.break_elapsed_secs)
        } else {
            0
        }
    }

    #[cfg(test)]
    pub fn snapshot(&self, is_preview: bool) -> TimerSnapshot {
        self.snapshot_with_context(is_preview, None, false)
    }

    pub fn snapshot_with_context(
        &self,
        is_preview: bool,
        ambient: Option<AmbientSample>,
        system_dark: bool,
    ) -> TimerSnapshot {
        let effective_ambient = if self.config.adaptive_luminance {
            ambient
        } else {
            None
        };
        let effective_lum = effective_ambient.map(|s| s.luminance);
        let effective_rgb = effective_ambient.map(|s| s.rgb);
        let resolved_theme = if effective_lum.is_some() {
            crate::theme::resolve_break_theme_name(self.config.theme, effective_lum, system_dark)
        } else {
            crate::theme::resolve_theme_name(self.config.theme, system_dark)
        };
        TimerSnapshot {
            phase: self.phase,
            remaining_secs: self.remaining_secs,
            total_secs: self.total_secs,
            paused: self.paused,
            strict_mode: self.config.strict_mode,
            cooldown_remaining_secs: self.cooldown_remaining_secs(),
            break_elapsed_secs: self.break_elapsed_secs,
            micro_break_remaining_secs: self.micro_break_remaining_secs,
            micro_break_enabled: self.config.micro_break_enabled,
            pre_break_notify_secs: self.config.pre_break_notify_secs,
            breath_guide_enabled: self.config.breath_guide_enabled,
            snooze_minutes: self.config.snooze_minutes,
            chime_enabled: self.config.chime_enabled,
            adaptive_luminance: self.config.adaptive_luminance,
            theme: self.config.theme,
            resolved_theme: resolved_theme.to_string(),
            ambient_luminance: effective_lum,
            ambient_rgb: effective_rgb,
            locale: crate::i18n::resolve_locale(&self.config.locale).to_string(),
            custom_message: self.config.custom_message.clone(),
            is_preview,
            break_hold: self.break_hold,
            break_waiting_on_hold: self.phase == Phase::Working
                && self.break_hold
                && self.remaining_secs == 0,
            has_note: false,
            note_open: false,
            update_available: None,
            cycles_completed: self.cycles_completed,
        }
    }

    /// Hold or release the pending work->break transition while the user is parking a thought.
    /// Returns `true` if releasing the hold immediately started a deferred break.
    pub fn set_break_hold(&mut self, hold: bool) -> bool {
        self.break_hold = hold;
        if !hold && self.phase == Phase::Working && self.remaining_secs == 0 && !self.paused {
            self.start_break_now();
            return true;
        }
        false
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
        if self.phase == Phase::Breaking {
            self.break_elapsed_secs = self.break_elapsed_secs.saturating_add(1);
        }

        if self.phase == Phase::Working {
            if self.micro_break_remaining_secs > 0 {
                self.micro_break_remaining_secs -= 1;
                if self.micro_break_remaining_secs == 0 {
                    outcome.micro_break_ended = true;
                }
            } else if self.config.micro_break_enabled && self.remaining_secs > 0 {
                let elapsed = self.total_secs.saturating_sub(self.remaining_secs);
                let pre_guard = if self.config.pre_break_notify_enabled {
                    self.config.pre_break_notify_secs + MICRO_BREAK_DURATION_SECS + 5
                } else {
                    MICRO_BREAK_DURATION_SECS + 5
                };
                if elapsed > 0
                    && elapsed % MICRO_BREAK_INTERVAL_SECS == 0
                    && self.remaining_secs > pre_guard
                {
                    self.micro_break_remaining_secs = MICRO_BREAK_DURATION_SECS;
                    outcome.trigger_micro_break = true;
                }
            }
        }

        if self.phase == Phase::Working
            && self.config.pre_break_notify_enabled
            && !self.pre_break_notified
            && self.remaining_secs > 0
            && self.remaining_secs == self.config.pre_break_notify_secs
        {
            self.pre_break_notified = true;
            self.micro_break_remaining_secs = 0;
            outcome.trigger_pre_break_notify = Some(self.remaining_secs);
        }

        if self.phase == Phase::Breaking
            && self.config.chime_enabled
            && self.remaining_secs == 2
        {
            outcome.trigger_end_chime = true;
        }

        if self.remaining_secs == 0 {
            match self.phase {
                Phase::Working => {
                    if self.break_hold {
                        return outcome;
                    }
                    self.phase = Phase::Breaking;
                    let secs = self.config.break_minutes * 60;
                    self.total_secs = secs;
                    self.remaining_secs = secs;
                    self.break_elapsed_secs = 0;
                    self.micro_break_remaining_secs = 0;
                    self.pre_break_notified = false;
                    outcome.phase_changed_to = Some(Phase::Breaking);
                }
                Phase::Breaking => {
                    self.cycles_completed += 1;
                    self.phase = Phase::Working;
                    let secs = self.config.work_minutes * 60;
                    self.total_secs = secs;
                    self.remaining_secs = secs;
                    self.break_elapsed_secs = 0;
                    self.micro_break_remaining_secs = 0;
                    self.pre_break_notified = false;
                    outcome.phase_changed_to = Some(Phase::Working);
                }
            }
        }

        outcome
    }

    pub fn toggle_pause(&mut self) -> Result<bool, &'static str> {
        if self.phase == Phase::Breaking && !self.paused {
            if self.cooldown_remaining_secs() > 0 {
                return Err("cooldown");
            }
            if self.config.strict_mode {
                return Err("strict_mode");
            }
        }
        self.paused = !self.paused;
        Ok(self.paused)
    }

    /// A repeated command brings the current break forward without restarting its cooldown.
    pub fn request_break_now(&mut self) {
        if self.phase == Phase::Working {
            self.start_break_now();
        } else {
            self.paused = false;
        }
    }

    pub fn start_break_now(&mut self) {
        self.phase = Phase::Breaking;
        let secs = self.config.break_minutes * 60;
        self.total_secs = secs;
        self.remaining_secs = secs;
        self.break_elapsed_secs = 0;
        self.micro_break_remaining_secs = 0;
        self.paused = false;
        self.break_hold = false;
        self.pre_break_notified = false;
    }

    pub fn snooze_break(&mut self, minutes: Option<u32>, force: bool) -> Result<(), &'static str> {
        if !force {
            if self.cooldown_remaining_secs() > 0 {
                return Err("cooldown");
            }
            if self.config.strict_mode {
                return Err("strict_mode");
            }
        }
        let mins = minutes.unwrap_or(self.config.snooze_minutes).clamp(1, 60);
        self.phase = Phase::Working;
        let secs = mins * 60;
        self.total_secs = secs;
        self.remaining_secs = secs;
        self.break_elapsed_secs = 0;
        self.micro_break_remaining_secs = 0;
        self.paused = false;
        self.pre_break_notified = false;
        Ok(())
    }

    pub fn pause_and_close_break(&mut self, force: bool) -> Result<(), &'static str> {
        if !force {
            if self.cooldown_remaining_secs() > 0 {
                return Err("cooldown");
            }
            if self.config.strict_mode {
                return Err("strict_mode");
            }
        }
        self.paused = true;
        Ok(())
    }

    pub fn skip_phase(&mut self, force: bool) -> Result<Phase, &'static str> {
        if self.phase == Phase::Breaking && !force {
            if self.cooldown_remaining_secs() > 0 {
                return Err("cooldown");
            }
            if self.config.strict_mode {
                return Err("strict_mode");
            }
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
                self.break_elapsed_secs = 0;
                self.micro_break_remaining_secs = 0;
                self.paused = false;
                self.pre_break_notified = false;
                Ok(Phase::Working)
            }
        }
    }

    pub fn reset_cycle(&mut self) -> Result<(), &'static str> {
        if self.phase == Phase::Breaking {
            if self.cooldown_remaining_secs() > 0 {
                return Err("cooldown");
            }
            if self.config.strict_mode {
                return Err("strict_mode");
            }
        }
        self.phase = Phase::Working;
        let secs = self.config.work_minutes * 60;
        self.total_secs = secs;
        self.remaining_secs = secs;
        self.break_elapsed_secs = 0;
        self.micro_break_remaining_secs = 0;
        self.paused = false;
        self.break_hold = false;
        self.pre_break_notified = false;
        Ok(())
    }

    /// Reset to a fresh work cycle when the system slept/suspended longer than a break.
    pub fn recover_from_sleep(&mut self, wall_gap_secs: u64) -> bool {
        let threshold = (self.config.break_minutes as u64).max(1) * 60;
        if self.paused || wall_gap_secs < threshold {
            return false;
        }
        self.phase = Phase::Working;
        let secs = self.config.work_minutes * 60;
        self.total_secs = secs;
        self.remaining_secs = secs;
        self.break_elapsed_secs = 0;
        self.micro_break_remaining_secs = 0;
        self.break_hold = false;
        self.pre_break_notified = false;
        true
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

    fn advance_cooldown(engine: &mut TimerEngine) {
        for _ in 0..BREAK_COOLDOWN_SECS {
            engine.tick();
        }
        assert_eq!(engine.cooldown_remaining_secs(), 0);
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
        assert_eq!(engine.cooldown_remaining_secs(), BREAK_COOLDOWN_SECS);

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
        assert_eq!(engine.cooldown_remaining_secs(), 0);
    }

    #[test]
    fn repeated_break_requests_preserve_elapsed_time_and_resume_paused_breaks() {
        let mut engine = TimerEngine::new(test_config());
        engine.request_break_now();
        engine.tick();
        engine.request_break_now();
        assert_eq!(engine.break_elapsed_secs, 1);
        assert_eq!(engine.cooldown_remaining_secs(), BREAK_COOLDOWN_SECS - 1);
        advance_cooldown(&mut engine);
        engine.toggle_pause().unwrap();
        let remaining = engine.remaining_secs;
        engine.request_break_now();
        assert!(!engine.paused);
        assert_eq!(engine.remaining_secs, remaining);
        assert_eq!(engine.cooldown_remaining_secs(), 0);
    }

    #[test]
    fn cooldown_blocks_actions_until_elapsed() {
        let mut engine = TimerEngine::new(test_config());
        engine.start_break_now();
        assert_eq!(engine.cooldown_remaining_secs(), BREAK_COOLDOWN_SECS);

        // All non-forced exit actions blocked during cooldown
        assert_eq!(engine.toggle_pause(), Err("cooldown"));
        assert_eq!(engine.snooze_break(None, false), Err("cooldown"));
        assert_eq!(engine.pause_and_close_break(false), Err("cooldown"));
        assert_eq!(engine.skip_phase(false), Err("cooldown"));
        assert_eq!(engine.reset_cycle(), Err("cooldown"));

        // Still blocked after 19s
        for _ in 0..(BREAK_COOLDOWN_SECS - 1) {
            engine.tick();
        }
        assert_eq!(engine.cooldown_remaining_secs(), 1);
        assert_eq!(engine.skip_phase(false), Err("cooldown"));

        // Emergency force skip works even during cooldown
        assert_eq!(engine.skip_phase(true), Ok(Phase::Working));
        assert_eq!(engine.phase, Phase::Working);
        assert_eq!(engine.cooldown_remaining_secs(), 0);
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
        advance_cooldown(&mut engine);

        engine.snooze_break(None, false).unwrap();
        assert_eq!(engine.phase, Phase::Working);
        assert_eq!(engine.remaining_secs, 300);

        engine.start_break_now();
        advance_cooldown(&mut engine);
        engine.snooze_break(Some(15), false).unwrap();
        assert_eq!(engine.phase, Phase::Working);
        assert_eq!(engine.remaining_secs, 900);

        engine.start_break_now();
        advance_cooldown(&mut engine);
        for _ in 0..5 {
            engine.tick();
        }
        assert_eq!(engine.remaining_secs, 35);
        engine.pause_and_close_break(false).unwrap();
        assert_eq!(engine.phase, Phase::Breaking);
        assert!(engine.paused);
        assert_eq!(engine.remaining_secs, 35);
        assert_eq!(engine.tick(), TickOutcome::default());
        assert_eq!(engine.remaining_secs, 35);

        // Resuming keeps remaining break seconds without re-triggering cooldown
        assert!(!engine.toggle_pause().unwrap());
        assert_eq!(engine.phase, Phase::Breaking);
        assert_eq!(engine.remaining_secs, 35);
        assert_eq!(engine.cooldown_remaining_secs(), 0);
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
        advance_cooldown(&mut engine);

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
        advance_cooldown(&mut engine);
        for _ in 0..7 {
            engine.tick();
        }
        assert!(engine.pause_and_close_break(true).is_ok());
        assert_eq!(engine.phase, Phase::Breaking);
        assert!(engine.paused);
        assert_eq!(engine.remaining_secs, 33);

        // Resuming from forced pause is allowed in strict mode
        assert!(!engine.toggle_pause().unwrap());
        assert_eq!(engine.phase, Phase::Breaking);
        assert_eq!(engine.remaining_secs, 33);

        // Emergency force skip works
        assert_eq!(engine.skip_phase(true), Ok(Phase::Working));
        assert_eq!(engine.phase, Phase::Working);
    }

    #[test]
    fn micro_break_triggers_every_10_minutes_and_auto_ends() {
        let mut cfg = AppConfig::default();
        cfg.work_minutes = 30;
        cfg.pre_break_notify_secs = 30;
        cfg.micro_break_enabled = true;
        let mut engine = TimerEngine::new(cfg);

        // Advance 600s (10 minutes) -> triggers 20s micro-break
        let mut triggered = false;
        for _ in 0..MICRO_BREAK_INTERVAL_SECS {
            let out = engine.tick();
            if out.trigger_micro_break {
                triggered = true;
            }
        }
        assert!(triggered);
        assert_eq!(engine.micro_break_remaining_secs, MICRO_BREAK_DURATION_SECS);

        // Advance 20s -> auto-ends cleanly
        let mut ended = false;
        for _ in 0..MICRO_BREAK_DURATION_SECS {
            let out = engine.tick();
            if out.micro_break_ended {
                ended = true;
            }
        }
        assert!(ended);
        assert_eq!(engine.micro_break_remaining_secs, 0);
    }

    #[test]
    fn micro_break_skips_when_colliding_with_pre_break_window_and_config_update_clamps() {
        let mut cfg = AppConfig::default();
        cfg.work_minutes = 10; // 600s total: at 10m elapsed, remaining == 0 (full break, no micro-break)
        cfg.pre_break_notify_secs = 30;
        cfg.micro_break_enabled = true;
        let mut engine = TimerEngine::new(cfg);

        let mut micro_fired = false;
        for _ in 0..599 {
            if engine.tick().trigger_micro_break {
                micro_fired = true;
            }
        }
        assert!(!micro_fired, "micro-break must not collide with pre-break alert");

        // Live config shrink clamps remaining_secs to new total
        let mut shrunk = engine.config.clone();
        shrunk.work_minutes = 5;
        engine.update_config(shrunk);
        assert_eq!(engine.total_secs, 300);
        assert!(engine.remaining_secs <= 300);
    }

    #[test]
    fn break_hold_defers_break_until_released() {
        let mut engine = TimerEngine::new(test_config());
        engine.remaining_secs = 2;
        assert!(!engine.set_break_hold(true));

        let o1 = engine.tick();
        assert_eq!(o1.phase_changed_to, None);
        assert_eq!(engine.remaining_secs, 1);

        // Hits 0 while held: stays in Working and flags break_waiting_on_hold
        let o2 = engine.tick();
        assert_eq!(o2.phase_changed_to, None);
        assert_eq!(engine.phase, Phase::Working);
        assert_eq!(engine.remaining_secs, 0);
        assert!(engine.snapshot(false).break_waiting_on_hold);

        // Extra ticks keep waiting cleanly
        assert_eq!(engine.tick().phase_changed_to, None);
        assert_eq!(engine.phase, Phase::Working);

        // Releasing hold triggers break immediately
        assert!(engine.set_break_hold(false));
        assert_eq!(engine.phase, Phase::Breaking);
        assert!(!engine.break_hold);
    }

    #[test]
    fn end_chime_and_sleep_recovery() {
        let mut engine = TimerEngine::new(test_config());
        engine.start_break_now();
        let mut chime_count = 0;
        for _ in 0..60 {
            if engine.tick().trigger_end_chime {
                chime_count += 1;
            }
        }
        assert_eq!(chime_count, 1);

        // Short gap does not reset; sleep >= break_minutes resets to fresh work cycle
        engine.start_break_now();
        assert!(!engine.recover_from_sleep(30));
        assert_eq!(engine.phase, Phase::Breaking);
        assert!(engine.recover_from_sleep(60));
        assert_eq!(engine.phase, Phase::Working);
        assert_eq!(engine.remaining_secs, 120);

        // Paused timer stays paused across sleep
        engine.toggle_pause().unwrap();
        assert!(!engine.recover_from_sleep(3600));
        assert!(engine.paused);
    }

    #[test]
    fn perf_budget_10k_ticks_under_50ms() {
        let mut engine = TimerEngine::new(AppConfig::default());
        let start = std::time::Instant::now();
        for _ in 0..10_000 {
            let _ = engine.tick();
        }
        let elapsed = start.elapsed();
        assert!(
            elapsed.as_millis() < 50,
            "10k timer ticks took {}ms (budget < 50ms)",
            elapsed.as_millis()
        );
    }
}
