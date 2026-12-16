//! Core engine primitives: fixed-timestep accumulator, deterministic Mulberry32 PRNG,
//! unified input & action mapping, frame timing metrics, and runtime status snapshots.

pub mod flow;
pub mod input;
pub use flow::{Cooldown, GameFlow, GameState, ScoreTracker, Timer};
pub use input::{ActionMap, InputState};

/// Version string reported by P3GE runtime status APIs.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Result of advancing the fixed-timestep accumulator for one render frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepBatch {
    /// Number of fixed simulation ticks to execute this frame.
    pub steps: u32,
    /// Fixed step duration in seconds.
    pub fixed_dt: f64,
    /// Normalized interpolation factor `[0.0, 1.0)` between previous and current sim state.
    pub alpha: f64,
}

/// Accumulator-based fixed-timestep loop preventing refresh-rate drift.
#[derive(Debug, Clone)]
pub struct FixedTimestep {
    fixed_dt: f64,
    max_frame_dt: f64,
    max_substeps: u32,
    accumulator: f64,
    total_steps: u64,
}

impl FixedTimestep {
    /// Creates a fixed-timestep clock running at `hz` (e.g. `60.0`).
    /// `max_frame_dt` defaults to `0.05` seconds (matching legacy `engine/core/app.js`).
    pub fn new(hz: f64) -> Self {
        let clamped_hz = hz.clamp(10.0, 480.0);
        Self {
            fixed_dt: 1.0 / clamped_hz,
            max_frame_dt: 0.05,
            max_substeps: 5,
            accumulator: 0.0,
            total_steps: 0,
        }
    }

    pub fn with_limits(mut self, max_frame_dt: f64, max_substeps: u32) -> Self {
        self.max_frame_dt = max_frame_dt.max(self.fixed_dt);
        self.max_substeps = max_substeps.max(1);
        self
    }

    #[inline]
    pub fn fixed_dt(&self) -> f64 {
        self.fixed_dt
    }

    #[inline]
    pub fn fixed_hz(&self) -> f64 {
        1.0 / self.fixed_dt
    }

    #[inline]
    pub fn total_steps(&self) -> u64 {
        self.total_steps
    }

    /// Feeds elapsed wall-clock frame seconds and returns how many fixed ticks to run.
    pub fn advance(&mut self, raw_frame_dt: f64) -> StepBatch {
        let dt = raw_frame_dt.clamp(0.0, self.max_frame_dt);
        self.accumulator += dt;

        let mut steps = 0u32;
        while self.accumulator >= self.fixed_dt && steps < self.max_substeps {
            self.accumulator -= self.fixed_dt;
            steps += 1;
        }
        // If we hit the substep ceiling under extreme stall, discard backlog to avoid spiral of death.
        if steps == self.max_substeps && self.accumulator > self.fixed_dt {
            self.accumulator = self.accumulator.rem_euclid(self.fixed_dt);
        }

        self.total_steps += u64::from(steps);
        let alpha = (self.accumulator / self.fixed_dt).clamp(0.0, 1.0);
        StepBatch {
            steps,
            fixed_dt: self.fixed_dt,
            alpha,
        }
    }

    /// Explicitly advances `count` deterministic ticks (for headless/editor frame stepping).
    pub fn record_manual_steps(&mut self, count: u32) {
        self.total_steps += u64::from(count);
        self.accumulator = 0.0;
    }

    pub fn reset(&mut self) {
        self.accumulator = 0.0;
        self.total_steps = 0;
    }
}

/// Deterministic 32-bit PRNG matching Mulberry32 in legacy `engine/world/traffic.js`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mulberry32 {
    state: u32,
}

impl Mulberry32 {
    pub const fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    /// Generates the next uniform `f32` in `[0.0, 1.0)`, bit-exact with JS Mulberry32.
    pub fn next_f32(&mut self) -> f32 {
        self.state = self.state.wrapping_add(0x6D2B_79F5);
        let mut t = self.state;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        let out = t ^ (t >> 14);
        (out as f64 / 4_294_967_296.0) as f32
    }

    pub fn next_range(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.next_f32()
    }
}

/// Exponential moving-average frame telemetry tracker.
#[derive(Debug, Clone)]
pub struct FrameMetrics {
    pub fps: f32,
    pub frame_time_ms: f32,
    pub sim_time_ms: f32,
    pub frame_count: u64,
    pub uptime_sec: f64,
}

impl Default for FrameMetrics {
    fn default() -> Self {
        Self {
            fps: 0.0,
            frame_time_ms: 0.0,
            sim_time_ms: 0.0,
            frame_count: 0,
            uptime_sec: 0.0,
        }
    }
}

impl FrameMetrics {
    pub fn record(&mut self, frame_dt_sec: f64, sim_ms: f64) {
        let clamped_dt = frame_dt_sec.clamp(0.0001, 1.0);
        let ms = (clamped_dt * 1000.0) as f32;
        let inst_fps = (1.0 / clamped_dt) as f32;

        if self.frame_count == 0 {
            self.frame_time_ms = ms;
            self.fps = inst_fps;
            self.sim_time_ms = sim_ms as f32;
        } else {
            let k = 0.12_f32;
            self.frame_time_ms += (ms - self.frame_time_ms) * k;
            self.fps += (inst_fps - self.fps) * k;
            self.sim_time_ms += (sim_ms as f32 - self.sim_time_ms) * k;
        }

        self.frame_count += 1;
        self.uptime_sec += frame_dt_sec.max(0.0);
    }
}

/// Snapshot of renderer + simulation state exposed to UI and automated browser tests.
#[derive(Debug, Clone)]
pub struct RuntimeStatus {
    pub ready: bool,
    pub engine: &'static str,
    pub version: &'static str,
    pub backend: String,
    pub adapter: String,
    pub surface_format: String,
    pub width: u32,
    pub height: u32,
    pub dpr: f32,
    pub fps: f32,
    pub frame_time_ms: f32,
    pub sim_time_ms: f32,
    pub fixed_hz: f32,
    pub fixed_steps: u64,
    pub frame_count: u64,
    pub draw_calls: u32,
    pub culled_draws: u32,
    pub triangles: u32,
    pub wasm_memory_bytes: u64,
    pub paused: bool,
    pub uptime_sec: f64,
    pub camera_mode: String,
    pub asset_name: String,
    pub asset_valid: bool,
    pub node_count: u32,
    pub clip_count: u32,
    pub bone_count: u32,
}

impl Default for RuntimeStatus {
    fn default() -> Self {
        Self {
            ready: false,
            engine: "p3ge-rust",
            version: ENGINE_VERSION,
            backend: String::from("uninitialized"),
            adapter: String::from("none"),
            surface_format: String::from("none"),
            width: 0,
            height: 0,
            dpr: 1.0,
            fps: 0.0,
            frame_time_ms: 0.0,
            sim_time_ms: 0.0,
            fixed_hz: 60.0,
            fixed_steps: 0,
            frame_count: 0,
            draw_calls: 0,
            culled_draws: 0,
            triangles: 0,
            wasm_memory_bytes: 0,
            paused: false,
            uptime_sec: 0.0,
            camera_mode: String::from("orbit"),
            asset_name: String::from("none"),
            asset_valid: false,
            node_count: 0,
            clip_count: 0,
            bone_count: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_timestep_accumulates_and_interpolates() {
        let mut clock = FixedTimestep::new(60.0);
        // Half a 60 Hz frame -> 0 steps, alpha = 0.5
        let b1 = clock.advance(1.0 / 120.0);
        assert_eq!(b1.steps, 0);
        assert!((b1.alpha - 0.5).abs() < 1e-6);

        // Another half frame -> 1 step, alpha ~ 0
        let b2 = clock.advance(1.0 / 120.0);
        assert_eq!(b2.steps, 1);
        assert!(b2.alpha < 1e-6);
        assert_eq!(clock.total_steps(), 1);
    }

    #[test]
    fn fixed_timestep_clamps_stall() {
        let mut clock = FixedTimestep::new(60.0).with_limits(0.05, 3);
        let b = clock.advance(2.5);
        assert_eq!(b.steps, 3);
        assert!(b.alpha >= 0.0 && b.alpha < 1.0);
    }

    #[test]
    fn mulberry32_matches_js_seed_42() {
        let mut rng = Mulberry32::new(42);
        // Verified against Node/JS Mulberry32(42) from engine/world/traffic.js:
        // First value: 0.6011037519201636, second: 0.44829055899754167
        let v0 = rng.next_f32();
        let v1 = rng.next_f32();
        assert!((v0 - 0.60110375).abs() < 1e-6, "got {v0}");
        assert!((v1 - 0.44829056).abs() < 1e-6, "got {v1}");
    }

    #[test]
    fn frame_metrics_smooths_values() {
        let mut m = FrameMetrics::default();
        m.record(1.0 / 60.0, 0.4);
        assert_eq!(m.frame_count, 1);
        assert!((m.fps - 60.0).abs() < 0.01);
        m.record(1.0 / 60.0, 0.5);
        assert_eq!(m.frame_count, 2);
        assert!(m.uptime_sec > 0.03);
    }
}
