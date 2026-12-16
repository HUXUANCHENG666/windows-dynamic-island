use crate::settings::TimerState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerMode {
    Stopwatch,
    Countdown,
}

/// Stopwatch & focus countdown engine with cross-restart state import/export.
#[derive(Debug, Clone)]
pub struct IslandTimer {
    pub mode: TimerMode,
    pub countdown_minutes: f64,
    pub accumulated_secs: f64,
    pub running_since_unix_ms: Option<i64>,
    pub completed: bool,
    pub pinned: bool,
    pending_completion_toast: bool,
}

impl Default for IslandTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl IslandTimer {
    pub fn new() -> Self {
        Self {
            mode: TimerMode::Stopwatch,
            countdown_minutes: 25.0,
            accumulated_secs: 0.0,
            running_since_unix_ms: None,
            completed: false,
            pinned: false,
            pending_completion_toast: false,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running_since_unix_ms.is_some()
    }

    pub fn set_mode(&mut self, mode: TimerMode, now_unix_ms: i64) {
        if self.mode == mode {
            return;
        }
        self.pause(now_unix_ms);
        self.mode = mode;
        self.accumulated_secs = 0.0;
        self.completed = false;
    }

    pub fn set_countdown_minutes(&mut self, minutes: f64) {
        self.mode = TimerMode::Countdown;
        self.countdown_minutes = minutes.clamp(1.0, 180.0);
        self.accumulated_secs = 0.0;
        self.running_since_unix_ms = None;
        self.completed = false;
    }

    pub fn add_minutes(&mut self, delta: f64) {
        self.countdown_minutes = (self.countdown_minutes + delta).clamp(1.0, 180.0);
        if self.completed {
            self.completed = false;
        }
    }

    pub fn start(&mut self, now_unix_ms: i64) {
        if self.completed {
            self.accumulated_secs = 0.0;
            self.completed = false;
        }
        if self.running_since_unix_ms.is_none() {
            self.running_since_unix_ms = Some(now_unix_ms);
        }
        self.pinned = true;
    }

    pub fn pause(&mut self, now_unix_ms: i64) {
        if let Some(since) = self.running_since_unix_ms.take() {
            let delta = ((now_unix_ms - since).max(0) as f64) / 1000.0;
            self.accumulated_secs += delta;
        }
    }

    pub fn toggle(&mut self, now_unix_ms: i64) {
        if self.is_running() {
            self.pause(now_unix_ms);
        } else {
            self.start(now_unix_ms);
        }
    }

    pub fn reset(&mut self) {
        self.accumulated_secs = 0.0;
        self.running_since_unix_ms = None;
        self.completed = false;
        self.pinned = false;
        self.pending_completion_toast = false;
    }

    pub fn elapsed_secs(&self, now_unix_ms: i64) -> f64 {
        let extra = self
            .running_since_unix_ms
            .map(|since| ((now_unix_ms - since).max(0) as f64) / 1000.0)
            .unwrap_or(0.0);
        (self.accumulated_secs + extra).max(0.0)
    }

    pub fn remaining_secs(&self, now_unix_ms: i64) -> f64 {
        (self.countdown_minutes * 60.0 - self.elapsed_secs(now_unix_ms)).max(0.0)
    }

    pub fn tick(&mut self, now_unix_ms: i64) -> bool {
        if self.mode == TimerMode::Countdown && self.is_running() && self.remaining_secs(now_unix_ms) <= 0.0 {
            self.running_since_unix_ms = None;
            self.accumulated_secs = self.countdown_minutes * 60.0;
            self.completed = true;
            self.pending_completion_toast = true;
            return true;
        }
        false
    }

    pub fn consume_completion(&mut self) -> bool {
        let fired = self.pending_completion_toast;
        self.pending_completion_toast = false;
        fired
    }

    pub fn format_display(&self, now_unix_ms: i64) -> String {
        if self.completed {
            return "00:00".to_string();
        }
        let secs = match self.mode {
            TimerMode::Countdown => self.remaining_secs(now_unix_ms).ceil() as u64,
            TimerMode::Stopwatch => self.elapsed_secs(now_unix_ms) as u64,
        };
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        if h > 0 {
            format!("{h}:{m:02}:{s:02}")
        } else {
            format!("{m:02}:{s:02}")
        }
    }

    pub fn import(&mut self, state: &TimerState, now_unix_ms: i64) -> bool {
        self.mode = if state.mode.eq_ignore_ascii_case("countdown") {
            TimerMode::Countdown
        } else {
            TimerMode::Stopwatch
        };
        self.countdown_minutes = if state.countdown_minutes > 0.0 {
            state.countdown_minutes.clamp(1.0, 180.0)
        } else {
            25.0
        };
        self.accumulated_secs = state.accumulated_seconds.max(0.0);
        self.running_since_unix_ms = state.running_since_unix_ms;
        self.completed = state.completed;
        self.pinned = state.pinned || self.is_running() || self.completed;
        self.tick(now_unix_ms)
    }

    pub fn export(&self) -> TimerState {
        TimerState {
            mode: match self.mode {
                TimerMode::Countdown => "countdown".to_string(),
                TimerMode::Stopwatch => "stopwatch".to_string(),
            },
            countdown_minutes: self.countdown_minutes,
            accumulated_seconds: self.accumulated_secs,
            running_since_unix_ms: self.running_since_unix_ms,
            completed: self.completed,
            pinned: self.pinned,
        }
    }
}
