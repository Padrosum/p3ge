//! Vehicle specifications, geometry dimensions, and configurable physics profiles.

use p3ge_assets::VehicleExtras;
use serde::{Deserialize, Serialize};

/// Selects between exact legacy `engine/vehicle/vehicle.js` equations and the
/// upgraded suspension + tire-slip + airborne simulation model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhysicsModel {
    #[default]
    LegacyCompat,
    DynamicSim,
}

impl PhysicsModel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LegacyCompat => "legacy",
            Self::DynamicSim => "dynamic",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "legacy" | "legacycompat" => Some(Self::LegacyCompat),
            "dynamic" | "dynamicsim" => Some(Self::DynamicSim),
            _ => None,
        }
    }
}

/// Physical parameters matching `spec.phys` in `examples/drive/main.js` plus Layer 2 suspension/tire tuning.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VehiclePhysSpec {
    /// Target top speed (m/s).
    pub top: f64,
    /// Peak low-gear drive acceleration (m/s²).
    pub accel: f64,
    /// Peak braking deceleration (m/s²).
    pub brake: f64,
    /// Motorcycle lean spring natural frequency (rad/s).
    pub agility: f64,
    /// Maximum lean angle (degrees).
    pub max_lean_deg: f64,
    /// Horizontal distance from rear contact patch to CG (m).
    pub cg_b: f64,
    /// Height of CG above ground (m).
    pub cg_h: f64,
    /// Engine redline (RPM).
    pub redline: f64,
    /// Engine idle speed (RPM).
    pub idle: f64,

    // --- Layer 2 (`DynamicSim`) physical parameters ---
    /// Vehicle + rider combined mass (kg).
    pub mass_kg: f64,
    /// Suspension rest travel length (m).
    pub susp_rest_len: f64,
    /// Per-wheel spring rate (N/m).
    pub susp_stiffness: f64,
    /// Compression damping (N·s/m).
    pub susp_damping_bump: f64,
    /// Rebound damping (N·s/m).
    pub susp_damping_rebound: f64,
    /// Fraction of brake torque applied to front wheel(s) `[0..1]`.
    pub brake_bias_front: f64,
    /// Peak tire-asphalt friction coefficient μ.
    pub tire_peak_mu: f64,
    /// Pacejka-inspired tire slip stiffness factor B.
    pub tire_stiffness: f64,
    /// Rotational inertia per wheel (kg·m²).
    pub wheel_inertia: f64,
}

/// Complete vehicle specification combining chassis geometry and physics tuning.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VehicleSpec {
    pub id: String,
    pub quad: bool,
    pub car: bool,
    pub wheelbase: f64,
    pub r_front: f64,
    pub r_rear: f64,
    pub track_front: f64,
    pub track_rear: f64,
    pub steer_max_deg: f64,
    pub collide_r: f64,
    pub assist: bool,
    pub model: PhysicsModel,
    pub phys: VehiclePhysSpec,
}

impl VehicleSpec {
    /// Preset matching `SPECS.chopper` in `examples/drive/main.js` and `chopper.glb`.
    pub fn chopper() -> Self {
        Self {
            id: String::from("chopper"),
            quad: false,
            car: false,
            wheelbase: 1.900_236_799_753_802_6,
            r_front: 0.36,
            r_rear: 0.33,
            track_front: 0.0,
            track_rear: 0.0,
            steer_max_deg: 30.0,
            collide_r: 0.45,
            assist: true,
            model: PhysicsModel::LegacyCompat,
            phys: VehiclePhysSpec {
                top: 47.0,
                accel: 6.2,
                brake: 10.0,
                agility: 4.6,
                max_lean_deg: 34.0,
                cg_b: 0.8,
                cg_h: 0.6,
                redline: 5600.0,
                idle: 850.0,
                mass_kg: 315.0,
                susp_rest_len: 0.16,
                susp_stiffness: 18_500.0,
                susp_damping_bump: 1_950.0,
                susp_damping_rebound: 2_450.0,
                brake_bias_front: 0.70,
                tire_peak_mu: 1.18,
                tire_stiffness: 9.5,
                wheel_inertia: 0.95,
            },
        }
    }

    /// Preset matching `SPECS.atv` in `examples/drive/main.js` and `atv.glb`.
    pub fn atv() -> Self {
        Self {
            id: String::from("atv"),
            quad: true,
            car: false,
            wheelbase: 1.240_161_296_308_767_8,
            r_front: 0.29,
            r_rear: 0.31,
            track_front: 0.92,
            track_rear: 0.94,
            steer_max_deg: 32.0,
            collide_r: 0.62,
            assist: true,
            model: PhysicsModel::LegacyCompat,
            phys: VehiclePhysSpec {
                top: 36.0,
                accel: 6.4,
                brake: 10.5,
                agility: 6.0,
                max_lean_deg: 38.0,
                cg_b: 0.65,
                cg_h: 0.55,
                redline: 8200.0,
                idle: 1100.0,
                mass_kg: 280.0,
                susp_rest_len: 0.22,
                susp_stiffness: 11_000.0,
                susp_damping_bump: 1_250.0,
                susp_damping_rebound: 1_550.0,
                brake_bias_front: 0.60,
                tire_peak_mu: 1.05,
                tire_stiffness: 8.2,
                wheel_inertia: 0.75,
            },
        }
    }

    /// Overrides chassis dimensions from parsed GLB `p3ge`/`pmg` root extras.
    pub fn apply_glb_extras(&mut self, extras: &VehicleExtras) {
        if let Some(id) = &extras.vehicle_id {
            self.id = id.clone();
        }
        self.quad = extras.quad;
        self.car = extras.car;
        if let Some(wb) = extras.wheelbase {
            self.wheelbase = f64::from(wb);
        }
        if let Some(rf) = extras.wheel_radius_front {
            self.r_front = f64::from(rf);
        }
        if let Some(rr) = extras.wheel_radius_rear {
            self.r_rear = f64::from(rr);
        }
        if let Some(tf) = extras.track_front {
            self.track_front = f64::from(tf);
        }
        if let Some(tr) = extras.track_rear {
            self.track_rear = f64::from(tr);
        }
        if let Some(sm) = extras.steer_max_deg {
            self.steer_max_deg = f64::from(sm);
        }
        if let Some(cr) = extras.collide_r {
            self.collide_r = f64::from(cr);
        } else {
            self.collide_r = if self.quad { 0.62 } else { 0.45 };
        }
    }
}
