//! Normalized driver controls, ground contact query types, telemetry, and events.

use p3ge_math::Vec3;
use serde::{Deserialize, Serialize};

/// Driver controls matching `engine/vehicle/vehicle.js` `input` object.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct VehicleInput {
    /// Throttle `[0.0, 1.0]`.
    pub gas: f64,
    /// Brake `[0.0, 1.0]`.
    pub brake: f64,
    /// Steering `[-1.0, 1.0]` (`+1` = left, `-1` = right, matching P3GE convention).
    pub steer: f64,
    /// Wheelie weight-shift / clutch lift `[0.0, 1.0]`.
    pub lift: f64,
    /// Disable automatic reverse engagement while braking at rest.
    pub no_reverse: bool,
}

/// Surface query returned at a world `(x, z)` sample point.
#[derive(Debug, Clone, Copy)]
pub struct GroundSample {
    /// Terrain height `y` in meters.
    pub height: f64,
    /// Longitudinal road grade (`+` = uphill in vehicle forward direction).
    pub grade: f64,
    /// Surface rolling roughness (`0.0` = asphalt, `1.0` = dirt/grass).
    pub roughness: f64,
    /// Surface tire grip multiplier (`1.0` = dry asphalt, `0.65` = gravel/grass).
    pub grip: f64,
}

impl Default for GroundSample {
    fn default() -> Self {
        Self {
            height: 0.0,
            grade: 0.0,
            roughness: 0.0,
            grip: 1.0,
        }
    }
}

/// Discrete gameplay/audio/FX events emitted during a vehicle step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum VehicleEvent {
    Shift,
    Downshift,
    Reverse,
    Land,
    WheelieEnd { time: f64, dist: f64 },
    Crash(String),
    WallHit,
    LandingImpulse(f64),
}

/// Per-wheel telemetry populated by Layer 2 `DynamicSim` (and approximated in `LegacyCompat`).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct WheelState {
    pub in_contact: bool,
    /// Normalized suspension compression `[0.0 = extended, 1.0 = bottomed out]`.
    pub compression: f64,
    /// Normal vertical load in Newtons.
    pub normal_load_n: f64,
    /// Wheel spin angular velocity (rad/s).
    pub angular_vel: f64,
    /// Longitudinal slip ratio κ (`0` = pure rolling).
    pub slip_ratio: f64,
    /// Lateral slip angle α (rad).
    pub slip_angle: f64,
    /// Longitudinal tire force (N).
    pub force_long_n: f64,
    /// Lateral tire force (N).
    pub force_lat_n: f64,
}

/// Additive rider animation blend weights matching `vehicle.js` lines 367–381.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct RiderBlendWeights {
    pub steer_l: f64,
    pub steer_r: f64,
    pub lean_l: f64,
    pub lean_r: f64,
    pub tuck: f64,
    pub foot_down_l: f64,
    pub wheelie: f64,
}

/// Renderable pose interpolated cleanly between fixed physics ticks.
#[derive(Debug, Clone, Copy, Default)]
pub struct VehiclePose {
    pub position: Vec3,
    pub yaw: f32,
    pub lean: f32,
    pub pitch: f32,
    pub susp_pitch: f32,
    pub steer_vis: f32,
    pub wheel_spin_f: f32,
    pub wheel_spin_r: f32,
    pub slope_pitch: f32,
}
