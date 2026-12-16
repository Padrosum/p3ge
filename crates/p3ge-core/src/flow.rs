//! Genre-agnostic game lifecycle state machine, timers, cooldowns, and score tracking (Faz T7).

/// Standard high-level game loop state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameState {
    Menu,
    Playing,
    Paused,
    GameOver,
}

impl GameState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Menu => "menu",
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::GameOver => "game_over",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "menu" => Some(Self::Menu),
            "playing" | "play" => Some(Self::Playing),
            "paused" | "pause" => Some(Self::Paused),
            "game_over" | "gameover" => Some(Self::GameOver),
            _ => None,
        }
    }

    pub fn is_playing(self) -> bool {
        matches!(self, Self::Playing)
    }
}

/// Manages transitions between `Menu`, `Playing`, `Paused`, and `GameOver` along with run timers.
#[derive(Debug, Clone)]
pub struct GameFlow {
    pub state: GameState,
    pub elapsed_in_state: f64,
    pub run_time_sec: f64,
}

impl Default for GameFlow {
    fn default() -> Self {
        Self::new(GameState::Menu)
    }
}

impl GameFlow {
    pub fn new(initial: GameState) -> Self {
        Self {
            state: initial,
            elapsed_in_state: 0.0,
            run_time_sec: 0.0,
        }
    }

    pub fn start(&mut self) {
        self.state = GameState::Playing;
        self.elapsed_in_state = 0.0;
        self.run_time_sec = 0.0;
    }

    pub fn pause(&mut self) {
        if self.state == GameState::Playing {
            self.state = GameState::Paused;
            self.elapsed_in_state = 0.0;
        }
    }

    pub fn resume(&mut self) {
        if self.state == GameState::Paused {
            self.state = GameState::Playing;
            self.elapsed_in_state = 0.0;
        }
    }

    pub fn toggle_pause(&mut self) {
        match self.state {
            GameState::Playing => self.pause(),
            GameState::Paused => self.resume(),
            _ => {}
        }
    }

    pub fn game_over(&mut self) {
        if self.state != GameState::GameOver {
            self.state = GameState::GameOver;
            self.elapsed_in_state = 0.0;
        }
    }

    pub fn return_to_menu(&mut self) {
        self.state = GameState::Menu;
        self.elapsed_in_state = 0.0;
    }

    pub fn tick(&mut self, dt: f64) {
        let dt = dt.max(0.0);
        self.elapsed_in_state += dt;
        if self.state == GameState::Playing {
            self.run_time_sec += dt;
        }
    }
}

/// One-shot or repeating countdown timer.
#[derive(Debug, Clone, Copy)]
pub struct Timer {
    pub duration: f32,
    pub elapsed: f32,
    pub repeating: bool,
    finished: bool,
}

impl Timer {
    pub fn once(duration: f32) -> Self {
        Self {
            duration: duration.max(1e-4),
            elapsed: 0.0,
            repeating: false,
            finished: false,
        }
    }

    pub fn repeating(duration: f32) -> Self {
        Self {
            duration: duration.max(1e-4),
            elapsed: 0.0,
            repeating: true,
            finished: false,
        }
    }

    /// Advances the timer by `dt` seconds and returns `true` on the tick it fires.
    pub fn tick(&mut self, dt: f32) -> bool {
        let dt = dt.max(0.0);
        if self.finished && !self.repeating {
            return false;
        }
        self.elapsed += dt;
        if self.elapsed >= self.duration {
            if self.repeating {
                self.elapsed %= self.duration;
                self.finished = false;
            } else {
                self.elapsed = self.duration;
                self.finished = true;
            }
            true
        } else {
            false
        }
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    pub fn progress(&self) -> f32 {
        (self.elapsed / self.duration).clamp(0.0, 1.0)
    }

    pub fn remaining(&self) -> f32 {
        (self.duration - self.elapsed).max(0.0)
    }

    pub fn reset(&mut self) {
        self.elapsed = 0.0;
        self.finished = false;
    }
}

/// Action cooldown helper (dash, weapon fire, horn, interaction).
#[derive(Debug, Clone, Copy)]
pub struct Cooldown {
    pub duration: f32,
    remaining: f32,
}

impl Cooldown {
    pub fn new(duration: f32) -> Self {
        Self {
            duration: duration.max(1e-4),
            remaining: 0.0,
        }
    }

    pub fn tick(&mut self, dt: f32) {
        self.remaining = (self.remaining - dt.max(0.0)).max(0.0);
    }

    pub fn ready(&self) -> bool {
        self.remaining <= 0.0
    }

    pub fn try_trigger(&mut self) -> bool {
        if self.ready() {
            self.remaining = self.duration;
            true
        } else {
            false
        }
    }

    pub fn remaining_frac(&self) -> f32 {
        (self.remaining / self.duration).clamp(0.0, 1.0)
    }

    pub fn reset(&mut self) {
        self.remaining = 0.0;
    }
}

/// Tracks live run score, combo multiplier, and persisted high score.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScoreTracker {
    pub score: u64,
    pub high_score: u64,
    pub combo: u32,
}

impl ScoreTracker {
    pub fn new(high_score: u64) -> Self {
        Self {
            score: 0,
            high_score,
            combo: 0,
        }
    }

    /// Adds `points` and returns `true` if a new high score was set.
    pub fn add(&mut self, points: u64) -> bool {
        self.score = self.score.saturating_add(points);
        self.combo = self.combo.saturating_add(1);
        if self.score > self.high_score {
            self.high_score = self.score;
            true
        } else {
            false
        }
    }

    pub fn reset_combo(&mut self) {
        self.combo = 0;
    }

    pub fn reset_run(&mut self) {
        self.score = 0;
        self.combo = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_flow_timers_cooldowns_and_score_work() {
        let mut flow = GameFlow::default();
        assert_eq!(flow.state, GameState::Menu);
        flow.tick(1.0);
        assert_eq!(flow.run_time_sec, 0.0);

        flow.start();
        assert!(flow.state.is_playing());
        flow.tick(2.5);
        assert!((flow.run_time_sec - 2.5).abs() < 1e-6);

        flow.toggle_pause();
        assert_eq!(flow.state, GameState::Paused);
        flow.tick(3.0);
        assert!((flow.run_time_sec - 2.5).abs() < 1e-6);

        flow.toggle_pause();
        flow.game_over();
        assert_eq!(flow.state, GameState::GameOver);

        let mut once = Timer::once(1.0);
        assert!(!once.tick(0.4));
        assert!(once.tick(0.7));
        assert!(once.finished());
        assert!(!once.tick(0.5));

        let mut rep = Timer::repeating(0.5);
        assert!(rep.tick(0.6));
        assert!(!rep.finished());

        let mut cd = Cooldown::new(1.0);
        assert!(cd.try_trigger());
        assert!(!cd.try_trigger());
        cd.tick(1.0);
        assert!(cd.try_trigger());

        let mut sc = ScoreTracker::new(100);
        assert!(!sc.add(60));
        assert!(sc.add(60));
        assert_eq!(sc.high_score, 120);
        sc.reset_run();
        assert_eq!(sc.score, 0);
        assert_eq!(sc.high_score, 120);
    }
}
