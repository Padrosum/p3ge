//! P3GE Vehicle Physics (`p3ge-vehicle`).
//!
//! Provides two selectable simulation layers sharing a single GLB scene-graph bridge:
//! - [`PhysicsModel::LegacyCompat`]: Verbatim `f64` Rust port of `engine/vehicle/vehicle.js`
//!   (motorcycle lean spring, 6-speed auto gearbox, rear-pivot wheelie + assist PD controller,
//!   ATV lateral-G cap & outward roll, reverse, crash, wall slide, deterministic denting).
//! - [`PhysicsModel::DynamicSim`]: Upgraded wheel-contact suspension, longitudinal & lateral
//!   weight transfer, Pacejka-inspired tire slip ratio/angle curves with friction ellipse,
//!   brake distribution, and ballistic airborne/landing impulses.

pub mod dent;
pub mod dynamic_sim;
pub mod spec;
pub mod state;

pub use dent::DentableBody;
pub use dynamic_sim::DynamicSimState;
pub use spec::{PhysicsModel, VehiclePhysSpec, VehicleSpec};
pub use state::{GroundSample, RiderBlendWeights, VehicleEvent, VehicleInput, VehiclePose, WheelState};

use core::f64::consts::PI;
use p3ge_core::Mulberry32;
use p3ge_math::{lerp_angle, Mat4, Quat, Vec3};
use p3ge_scene::{NodeId, SceneGraph, Transform};

pub(crate) const G: f64 = 9.81;
pub(crate) const DEG: f64 = PI / 180.0;
pub(crate) const GEAR_TOP: [f64; 6] = [0.36, 0.52, 0.66, 0.79, 0.9, 1.0];

#[inline]
pub(crate) fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub(crate) fn tq(r: f64) -> f64 {
    0.74 + 0.26 * (PI * r.clamp(0.0, 1.0) * 0.95).sin()
}

/// Cached `SceneGraph` handles for animating a loaded P3GE GLB vehicle.
#[derive(Debug, Clone, Default)]
pub struct VehicleRigHandles {
    pub steer: Option<NodeId>,
    pub knuckle_l: Option<NodeId>,
    pub knuckle_r: Option<NodeId>,
    pub wheels_f: Vec<NodeId>,
    pub wheel_r: Option<NodeId>,
}

impl VehicleRigHandles {
    pub fn bind(graph: &SceneGraph, quad: bool) -> Self {
        let steer = graph.find_by_name("Steer");
        let knuckle_l = graph.find_by_name("Knuckle_L");
        let knuckle_r = graph.find_by_name("Knuckle_R");
        let wheel_r = graph.find_by_name("Wheel_Rear");
        let mut wheels_f = Vec::new();
        if quad {
            if let Some(fl) = graph.find_by_name("Wheel_FL") {
                wheels_f.push(fl);
            }
            if let Some(fr) = graph.find_by_name("Wheel_FR") {
                wheels_f.push(fr);
            }
        } else if let Some(wf) = graph.find_by_name("Wheel_Front") {
            wheels_f.push(wf);
        }
        Self {
            steer,
            knuckle_l,
            knuckle_r,
            wheels_f,
            wheel_r,
        }
    }
}

/// Stateful P3GE vehicle simulation instance.
#[derive(Debug, Clone)]
pub struct Vehicle {
    pub spec: VehicleSpec,
    pub max_lean: f64,
    pub steer_max: f64,
    pub gear_top: [f64; 6],
    pub drag: f64,

    // World kinematics (`f64` for drift-free integration & JS parity)
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub speed: f64,
    pub yaw_rate: f64,
    pub steer: f64,
    pub lean: f64,
    pub lean_vel: f64,
    pub pitch: f64,
    pub pitch_vel: f64,
    pub susp: f64,
    pub slope_pitch: f64,
    pub foot_down: f64,

    // Powertrain
    pub gear_idx: usize,
    pub gear: u8,
    pub shift_t: f64,
    pub rpm: f64,
    pub throttle: f64,
    pub accel: f64,
    pub reverse: bool,
    pub rev_hold: f64,
    pub lat_g: f64,

    // Crash, wheelie, terrain
    pub crashed: f64,
    pub crash_reason: Option<String>,
    pub wheelie_time: f64,
    pub wheelie_dist: f64,
    pub th_b: f64,
    pub grade: f64,
    pub rough: f64,
    pub damage: f64,
    pub wrecked: bool,

    // Visual wheel spin accumulators & rider blend outputs
    pub wheel_spin_f: f64,
    pub wheel_spin_r: f64,
    pub rider_weights: RiderBlendWeights,
    pub events: Vec<VehicleEvent>,

    // Layer 2 dynamic state & deterministic PRNG
    pub dyn_sim: DynamicSimState,
    pub rng: Mulberry32,

    // Previous tick pose for smooth render interpolation
    prev_pose: VehiclePose,
    curr_pose: VehiclePose,
}

impl Vehicle {
    pub fn new(spec: VehicleSpec) -> Self {
        let max_lean = spec.phys.max_lean_deg * DEG;
        let steer_max = spec.steer_max_deg * DEG;
        let mut gear_top = [0.0; 6];
        for i in 0..6 {
            gear_top[i] = GEAR_TOP[i] * spec.phys.top;
        }
        let top_drive =
            spec.phys.accel * tq(0.97) * (gear_top[0] / gear_top[5]).powf(0.75);
        let drag = (top_drive - 0.25) / (spec.phys.top * spec.phys.top);

        let mut v = Self {
            spec,
            max_lean,
            steer_max,
            gear_top,
            drag,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            yaw: 0.0,
            speed: 0.0,
            yaw_rate: 0.0,
            steer: 0.0,
            lean: 0.0,
            lean_vel: 0.0,
            pitch: 0.0,
            pitch_vel: 0.0,
            susp: 0.0,
            slope_pitch: 0.0,
            foot_down: 1.0,
            gear_idx: 0,
            gear: 1,
            shift_t: 0.0,
            rpm: 0.0,
            throttle: 0.0,
            accel: 0.0,
            reverse: false,
            rev_hold: 0.0,
            lat_g: 0.0,
            crashed: 0.0,
            crash_reason: None,
            wheelie_time: 0.0,
            wheelie_dist: 0.0,
            th_b: 0.0,
            grade: 0.0,
            rough: 0.0,
            damage: 0.0,
            wrecked: false,
            wheel_spin_f: 0.0,
            wheel_spin_r: 0.0,
            rider_weights: RiderBlendWeights::default(),
            events: Vec::new(),
            dyn_sim: DynamicSimState::default(),
            rng: Mulberry32::new(42),
            prev_pose: VehiclePose::default(),
            curr_pose: VehiclePose::default(),
        };
        v.reset();
        v
    }

    pub fn set_physics_model(&mut self, model: PhysicsModel) {
        if self.spec.model != model {
            self.spec.model = model;
            self.dyn_sim.y = self.y;
            self.dyn_sim.vy = 0.0;
            let wf = self.speed / self.spec.r_front.max(0.1);
            let wr = self.speed / self.spec.r_rear.max(0.1);
            self.dyn_sim.wheel_omega = if self.spec.quad {
                [wf, wf, wr, wr]
            } else {
                [wf, wr, 0.0, 0.0]
            };
        }
    }

    pub fn balance_angle(&self) -> f64 {
        (self.spec.phys.cg_b / self.spec.phys.cg_h).atan()
    }

    #[inline]
    pub fn dir(&self) -> f64 {
        if self.reverse { -1.0 } else { 1.0 }
    }

    #[inline]
    pub fn kmh(&self) -> f64 {
        self.speed * 3.6
    }

    pub fn reset(&mut self) {
        self.speed = 0.0;
        self.yaw_rate = 0.0;
        self.steer = 0.0;
        self.lean = 0.0;
        self.lean_vel = 0.0;
        self.pitch = 0.0;
        self.pitch_vel = 0.0;
        self.susp = 0.0;
        self.slope_pitch = 0.0;
        self.foot_down = 1.0;
        self.gear_idx = 0;
        self.gear = 1;
        self.shift_t = 0.0;
        self.rpm = self.spec.phys.idle;
        self.throttle = 0.0;
        self.accel = 0.0;
        self.crashed = 0.0;
        self.crash_reason = None;
        self.wheelie_time = 0.0;
        self.wheelie_dist = 0.0;
        self.events.clear();
        self.th_b = self.balance_angle();
        self.grade = 0.0;
        self.rough = 0.0;
        self.reverse = false;
        self.rev_hold = 0.0;
        self.lat_g = 0.0;
        self.wheel_spin_f = 0.0;
        self.wheel_spin_r = 0.0;
        self.rider_weights = RiderBlendWeights::default();
        self.dyn_sim = DynamicSimState {
            y: self.y,
            ..Default::default()
        };
        let pose = self.capture_pose();
        self.prev_pose = pose;
        self.curr_pose = pose;
    }

    pub fn place(&mut self, x: f64, y: f64, z: f64, yaw: f64) {
        self.x = x;
        self.y = y;
        self.z = z;
        self.yaw = yaw;
        self.reset();
    }

    /// Advances the vehicle simulation by one fixed step `dt` (e.g. `1.0 / 60.0`).
    pub fn step<F>(&mut self, dt: f64, input: VehicleInput, ground_at: F)
    where
        F: Fn(f64, f64) -> GroundSample,
    {
        self.prev_pose = self.curr_pose;
        self.events.clear();

        if self.crashed > 0.0 {
            self.crash_step(dt);
            self.curr_pose = self.capture_pose();
            return;
        }
        if self.reverse {
            let g = ground_at(self.x, self.z);
            self.grade = g.grade;
            self.y = g.height;
            self.dyn_sim.y = g.height;
            self.reverse_step(dt, input);
            self.curr_pose = self.capture_pose();
            return;
        }
        if self.speed < 0.3 && input.brake > 0.5 && input.gas < 0.1 && !input.no_reverse {
            self.rev_hold += dt;
            if self.rev_hold > 0.45 {
                self.reverse = true;
                self.speed = 0.0;
                self.events.push(VehicleEvent::Reverse);
                let g = ground_at(self.x, self.z);
                self.grade = g.grade;
                self.y = g.height;
                self.dyn_sim.y = g.height;
                self.reverse_step(dt, input);
                self.curr_pose = self.capture_pose();
                return;
            }
        } else {
            self.rev_hold = 0.0;
        }

        match self.spec.model {
            PhysicsModel::LegacyCompat => {
                let sample = ground_at(self.x, self.z);
                self.y = sample.height;
                self.grade = sample.grade;
                self.rough = sample.roughness;
                self.slope_pitch = sample.grade.asin();
                self.step_legacy(dt, input);
            }
            PhysicsModel::DynamicSim => {
                dynamic_sim::step_dynamic(self, dt, input, &ground_at);
            }
        }

        self.curr_pose = self.capture_pose();
    }

    /// Verbatim `f64` port of `engine/vehicle/vehicle.js` lines 168–309.
    fn step_legacy(&mut self, dt: f64, input: VehicleInput) {
        let p = &self.spec.phys;
        let v = self.speed;
        let gas = input.gas;
        let brake = input.brake;
        let mut g = self.gear_idx;

        if self.shift_t > 0.0 {
            self.shift_t -= dt;
        }
        let mut r = v / self.gear_top[g];
        if r > 0.97 && g < 5 && gas > 0.2 && self.shift_t <= 0.0 {
            g += 1;
            self.shift_t = 0.14;
            self.events.push(VehicleEvent::Shift);
        } else if g > 0 && v < self.gear_top[g - 1] * 0.62 {
            g -= 1;
            self.events.push(VehicleEvent::Downshift);
        }
        self.gear_idx = g;
        self.gear = (g + 1) as u8;
        r = v / self.gear_top[g];

        let mut drive = 0.0;
        if self.shift_t <= 0.0 && r < 1.0 {
            drive = gas * p.accel * tq(r) * (self.gear_top[0] / self.gear_top[g]).powf(0.75);
        }
        let brake_a = brake * p.brake * if self.pitch > 0.05 { 0.5 } else { 1.0 };

        // --- Wheelie / Pitch dynamics around rear contact patch ---
        let lift = input.lift;
        let h = p.cg_h;
        let b = p.cg_b * (1.0 - 0.12 * lift);
        let th_b = (b / h).atan();
        let (sn, cs) = self.pitch.sin_cos();
        let h_t = b * sn + h * cs;
        let b_t = b * cs - h * sn;
        let a_eq = if h_t > 0.05 { (G * b_t) / h_t } else { 0.0 };
        let pop = if gas > 0.3 {
            4.2 * lift * (1.0 - self.pitch / 0.35).max(0.0)
        } else {
            0.0
        };
        let mut a_pitch = drive;
        if self.spec.assist && (lift > 0.1 || self.pitch > 0.0) {
            let hold = if lift > 0.1 {
                (th_b - 0.2) * (0.55 + 0.45 * lift)
            } else {
                0.0
            };
            a_pitch = (a_eq + 16.0 * (hold - self.pitch) - 5.0 * self.pitch_vel)
                .clamp(0.0, drive);
        } else if lift < 0.1 && self.pitch <= 0.0 {
            a_pitch = drive.min(0.9 * a_eq);
        }
        drive = a_pitch;

        let inertia = (b * b + h * h) * 1.15;
        let mut alpha = (a_pitch * h_t + pop - G * b_t - brake_a * 0.6 * h_t) / inertia;
        if self.pitch <= 0.0 && alpha < 0.0 {
            alpha = 0.0;
        }
        self.pitch_vel += alpha * dt;
        self.pitch_vel *= 1.0 - (1.2 * dt).min(1.0);
        self.pitch += self.pitch_vel * dt;
        if self.pitch <= 0.0 {
            if self.pitch_vel < -1.4 {
                self.events.push(VehicleEvent::Land);
            }
            self.pitch = 0.0;
            self.pitch_vel = self.pitch_vel.max(0.0);
        }
        self.th_b = th_b;
        if self.pitch > th_b + 0.1 {
            self.trigger_crash("loop");
            return;
        }

        let air = self.pitch > 0.06;
        if air {
            self.wheelie_time += dt;
            self.wheelie_dist += self.speed * dt;
        } else if self.wheelie_time > 0.0 {
            if self.wheelie_time > 0.4 {
                self.events.push(VehicleEvent::WheelieEnd {
                    time: self.wheelie_time,
                    dist: self.wheelie_dist,
                });
            }
            self.wheelie_time = 0.0;
            self.wheelie_dist = 0.0;
        }

        let engine_brake = if gas < 0.05 && v > 1.0 {
            0.5 + 1.4 * r.min(1.0)
        } else {
            0.0
        };
        let rough_r = self.rough
            * if self.spec.quad {
                0.25 + 0.001 * v * v
            } else {
                0.8 + 0.006 * v * v
            };
        let resist = self.drag * v * v + if v > 0.1 { 0.25 } else { 0.0 } + engine_brake + rough_r;
        self.accel = drive - resist - brake_a - G * self.grade;
        self.speed = (v + self.accel * dt).max(0.0);
        if self.speed < 0.05 && gas < 0.05 {
            self.speed = 0.0;
        }

        let mut rpm = p.idle + (p.redline - p.idle) * r.min(1.02);
        if g == 0 && r < 0.35 {
            rpm = rpm.max(p.idle + gas * (p.redline - p.idle) * 0.42);
        }
        if r >= 1.0 && gas > 0.2 {
            rpm = p.redline * (0.97 + 0.03 * f64::from(self.rng.next_f32()));
        }
        self.rpm += (rpm - self.rpm) * (12.0 * dt).min(1.0);
        self.throttle += (gas - self.throttle) * (8.0 * dt).min(1.0);

        // --- Steering & Lean ---
        let vs = self.speed;
        if self.spec.quad {
            self.quad_turn(dt, input, vs, air);
        } else {
            let lean_auth = smooth(1.5, 9.0, vs);
            let mut target = input.steer * self.max_lean * lean_auth;
            if air {
                target *= 0.35;
            }
            let w = p.agility * (1.0 - 0.25 * smooth(30.0, 80.0, vs));
            let lean_acc = w * w * (target - self.lean) - 2.0 * 0.95 * w * self.lean_vel;
            self.lean_vel += lean_acc * dt;
            self.lean += self.lean_vel * dt;

            let v1 = vs.max(0.5);
            let yaw_lean = (G * self.lean.tan()) / v1;
            let yaw_kin = (vs * (input.steer * self.steer_max).tan()) / self.spec.wheelbase;
            let blend = smooth(2.0, 7.0, vs);
            let mut yaw_rate = yaw_kin + (yaw_lean - yaw_kin) * blend;
            if air {
                yaw_rate *= 0.4;
            }
            yaw_rate = yaw_rate.clamp(-2.4, 2.4);
            self.yaw_rate = yaw_rate;
            self.yaw += yaw_rate * dt;

            let d_high = ((yaw_rate * self.spec.wheelbase) / v1).atan() - self.lean_vel * 0.05;
            let d_low = input.steer * self.steer_max;
            let d_vis = d_low + (d_high - d_low) * smooth(1.0, 6.0, vs);
            self.steer += (d_vis.clamp(-self.steer_max, self.steer_max) - self.steer)
                * (12.0 * dt).min(1.0);

            let susp_t = (self.accel * 0.0035).clamp(-0.05, 0.03);
            self.susp += (susp_t - self.susp) * (6.0 * dt).min(1.0);
        }

        self.move_step(dt);
        self.advance_visuals(dt);
    }

    fn quad_turn(&mut self, dt: f64, input: VehicleInput, vs: f64, air: bool) {
        let d_eff = (input.steer * self.steer_max) / (1.0 + vs / 16.0);
        let mut yaw_rate = (vs * d_eff.tan()) / self.spec.wheelbase;
        let lat_max = 0.78 * G;
        if vs > 0.5 {
            yaw_rate = yaw_rate.clamp(-lat_max / vs, lat_max / vs);
        }
        if air {
            yaw_rate *= 0.4;
        }
        self.yaw_rate = yaw_rate;
        self.yaw += yaw_rate * dt;
        let lat = (vs * yaw_rate) / G;
        self.lat_g += (lat - self.lat_g) * (6.0 * dt).min(1.0);
        self.lean += (-self.lat_g * 0.08 - self.lean) * (6.0 * dt).min(1.0);
        self.lean_vel = 0.0;
        let d_vis = input.steer * self.steer_max;
        self.steer += (d_vis - self.steer) * (12.0 * dt).min(1.0);
        let susp_t = (self.accel * 0.003).clamp(-0.04, 0.025);
        self.susp += (susp_t - self.susp) * (6.0 * dt).min(1.0);
    }

    fn reverse_step(&mut self, dt: f64, input: VehicleInput) {
        let p = &self.spec.phys;
        let vmax = if self.spec.quad { 4.5 } else { 2.0 };
        let push = input.brake * if self.spec.quad { 3.2 } else { 1.6 };
        let mut a = (if self.speed < vmax { push } else { 0.0 })
            - input.gas * p.brake * 0.6
            - if self.speed > 0.05 { 0.8 } else { 0.0 };
        if self.speed > 0.05 || input.brake > 0.5 {
            a += G * self.grade;
        }
        self.accel = -a;
        self.speed = (self.speed + a * dt).clamp(0.0, vmax * 1.6);
        if input.gas > 0.2 && self.speed < 0.15 {
            self.reverse = false;
            self.speed = 0.0;
            self.rev_hold = 0.0;
        }
        if self.speed < 0.05 && input.brake < 0.1 {
            self.speed = 0.0;
        }
        let steer = input.steer * self.steer_max;
        self.yaw_rate = (-self.speed * steer.tan()) / self.spec.wheelbase;
        self.yaw += self.yaw_rate * dt;
        self.steer += (steer - self.steer) * (12.0 * dt).min(1.0);
        self.lean -= self.lean * (6.0 * dt).min(1.0);
        self.lean_vel = 0.0;
        self.lat_g = 0.0;
        self.pitch = (self.pitch - dt).max(0.0);
        self.pitch_vel = 0.0;
        self.gear_idx = 0;
        self.gear = 1;
        let rpm_t = p.idle * (1.1 + input.brake * if self.spec.quad { 0.9 } else { 0.1 });
        self.rpm += (rpm_t - self.rpm) * (8.0 * dt).min(1.0);
        let th_t = if self.spec.quad { input.brake * 0.4 } else { 0.0 };
        self.throttle += (th_t - self.throttle) * (8.0 * dt).min(1.0);

        self.move_step(dt);
        self.advance_visuals(dt);
    }

    fn move_step(&mut self, dt: f64) {
        let v = self.speed * self.dir();
        self.x += -self.yaw.sin() * v * dt;
        self.z += -self.yaw.cos() * v * dt;
    }

    fn advance_visuals(&mut self, dt: f64) {
        let sv = self.speed * self.dir();
        let spin_r = sv / self.spec.r_rear + if self.pitch > 0.02 { self.throttle * 4.0 } else { 0.0 };
        self.wheel_spin_f -= (sv / self.spec.r_front) * dt;
        self.wheel_spin_r -= spin_r * dt;
        self.update_rider_weights(dt);
    }

    pub(crate) fn update_rider_weights(&mut self, dt: f64) {
        let s = self.steer / self.steer_max.max(1e-4);
        let l = if self.spec.quad {
            (self.lat_g * 1.3).clamp(-1.0, 1.0)
        } else {
            self.lean / self.max_lean.max(1e-4)
        };
        let foot_t = if self.spec.quad {
            0.0
        } else if self.reverse || self.speed < 0.8 {
            1.0
        } else {
            0.0
        };
        self.foot_down += (foot_t - self.foot_down) * (5.0 * dt).min(1.0);
        let ride = 1.0 - self.foot_down;
        let wh = (self.pitch / 0.35).min(1.0);
        self.rider_weights = RiderBlendWeights {
            steer_l: s.max(0.0) * (1.0 - l.abs()),
            steer_r: (-s).max(0.0) * (1.0 - l.abs()),
            lean_l: l.max(0.0) * ride,
            lean_r: (-l).max(0.0) * ride,
            tuck: self.throttle * (self.speed / 25.0).min(1.0) * ride * (1.0 - wh),
            foot_down_l: self.foot_down,
            wheelie: wh,
        };
    }

    /// External impact crash (wall, curb, car): bike falls over and slides to rest.
    pub fn crash(&mut self, reason: &str) {
        if self.crashed > 0.0 {
            return;
        }
        self.trigger_crash(reason);
        self.speed *= 0.35;
        self.yaw_rate = 0.0;
    }

    pub(crate) fn trigger_crash(&mut self, reason: &str) {
        self.crashed = 1e-3;
        self.reverse = false;
        self.crash_reason = Some(String::from(reason));
        self.events.push(VehicleEvent::Crash(String::from(reason)));
    }

    fn crash_step(&mut self, dt: f64) {
        self.crashed += dt;
        self.speed *= (-2.2 * dt).exp();
        if self.crash_reason.as_deref() == Some("loop") {
            self.pitch_vel += 6.0 * dt;
            self.pitch = (self.pitch + self.pitch_vel * dt).min(1.75);
        }
        let target_lean = (if self.lean >= 0.0 { 1.0 } else { -1.0 }) * 80.0 * DEG;
        self.lean += (target_lean - self.lean) * (4.0 * dt).min(1.0);
        self.move_step(dt);
    }

    /// Barrier slide contact matching `vehicle.js` lines 456–467.
    pub fn hit_wall(&mut self, tx: f64, tz: f64) {
        let track_yaw = (-tx).atan2(-tz);
        let mut d = track_yaw - self.yaw;
        d = d.sin().atan2(d.cos());
        if d.abs() > PI * 0.5 {
            d -= d.signum() * PI;
        }
        let impact = d.sin().abs();
        self.speed *= (1.0 - impact * 1.4).max(0.3);
        self.yaw += d * 0.85;
        self.yaw_rate *= 0.3;
        self.lean_vel *= 0.4;
        self.events.push(VehicleEvent::WallHit);
    }

    fn capture_pose(&self) -> VehiclePose {
        let stop = if self.spec.quad {
            0.0
        } else if self.reverse {
            1.0
        } else {
            (1.0 - self.speed / 2.5).max(0.0)
        };
        let visual_lean = if self.crashed > 0.0 {
            self.lean
        } else {
            self.lean * (1.0 - stop) + 5.0 * DEG * stop
        };
        VehiclePose {
            position: Vec3::new(self.x as f32, self.y as f32, self.z as f32),
            yaw: self.yaw as f32,
            lean: visual_lean as f32,
            pitch: self.pitch as f32,
            susp_pitch: if self.pitch > 0.02 { 0.0 } else { self.susp as f32 },
            steer_vis: self.steer as f32,
            wheel_spin_f: self.wheel_spin_f as f32,
            wheel_spin_r: self.wheel_spin_r as f32,
            slope_pitch: self.slope_pitch as f32,
        }
    }

    /// Smoothly interpolates vehicle pose for rendering between fixed simulation ticks.
    pub fn interpolate_pose(&self, alpha: f64) -> VehiclePose {
        let t = (alpha as f32).clamp(0.0, 1.0);
        let a = &self.prev_pose;
        let b = &self.curr_pose;
        VehiclePose {
            position: a.position.lerp(b.position, t),
            yaw: lerp_angle(a.yaw, b.yaw, t),
            lean: a.lean + (b.lean - a.lean) * t,
            pitch: a.pitch + (b.pitch - a.pitch) * t,
            susp_pitch: a.susp_pitch + (b.susp_pitch - a.susp_pitch) * t,
            steer_vis: a.steer_vis + (b.steer_vis - a.steer_vis) * t,
            wheel_spin_f: a.wheel_spin_f + (b.wheel_spin_f - a.wheel_spin_f) * t,
            wheel_spin_r: a.wheel_spin_r + (b.wheel_spin_r - a.wheel_spin_r) * t,
            slope_pitch: a.slope_pitch + (b.slope_pitch - a.slope_pitch) * t,
        }
    }

    /// Applies interpolated vehicle transforms (including rear-axle wheelie pivot!) to a [`SceneGraph`].
    pub fn apply_to_scene_graph(
        &self,
        graph: &mut SceneGraph,
        rig: &VehicleRigHandles,
        alpha: f64,
    ) -> VehiclePose {
        let pose = self.interpolate_pose(alpha);
        let half_wb = (self.spec.wheelbase * 0.5) as f32;

        // Exact vehicle.js hierarchy:
        // object (pos, YXZ: yaw then slope) -> leanNode (rot Z) -> pitchNode (+wb/2, rot X) -> model (-wb/2, rot X susp)
        let root_mat = Mat4::from_translation(pose.position)
            * Mat4::from_rotation_y(pose.yaw)
            * Mat4::from_rotation_x(pose.slope_pitch)
            * Mat4::from_rotation_z(pose.lean)
            * Mat4::from_translation(Vec3::new(0.0, 0.0, half_wb))
            * Mat4::from_rotation_x(pose.pitch)
            * Mat4::from_translation(Vec3::new(0.0, 0.0, -half_wb))
            * Mat4::from_rotation_x(pose.susp_pitch);

        let (scale, rotation, translation) = root_mat.to_scale_rotation_translation();
        graph.set_root_transform(Transform {
            translation,
            rotation,
            scale,
        });

        if let Some(id) = rig.steer {
            graph.set_local_rotation_offset(id, Quat::from_rotation_y(pose.steer_vis));
        }
        if self.spec.quad {
            let k_rot = Quat::from_rotation_y(pose.steer_vis * 0.9);
            if let Some(id) = rig.knuckle_l {
                graph.set_local_rotation_offset(id, k_rot);
            }
            if let Some(id) = rig.knuckle_r {
                graph.set_local_rotation_offset(id, k_rot);
            }
        }
        let wf_rot = Quat::from_rotation_x(pose.wheel_spin_f);
        for &wid in &rig.wheels_f {
            graph.set_local_rotation_offset(wid, wf_rot);
        }
        if let Some(id) = rig.wheel_r {
            graph.set_local_rotation_offset(id, Quat::from_rotation_x(pose.wheel_spin_r));
        }

        graph.update_world_transforms();
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chopper_accelerates_through_six_gears_and_approaches_top_speed() {
        let mut v = Vehicle::new(VehicleSpec::chopper());
        let dt = 1.0 / 60.0;
        let mut shifts = 0u32;
        for _ in 0..1200 {
            v.step(
                dt,
                VehicleInput { gas: 1.0, ..Default::default() },
                |_, _| GroundSample::default(),
            );
            for ev in &v.events {
                if matches!(ev, VehicleEvent::Shift) {
                    shifts += 1;
                }
            }
        }
        assert_eq!(shifts, 5, "expected 5 upshifts into gear 6");
        assert_eq!(v.gear, 6);
        assert!(v.speed > 42.0 && v.speed <= 48.0, "speed={}", v.speed);
    }

    #[test]
    fn wheelie_without_assist_loops_and_crashes() {
        let mut spec = VehicleSpec::chopper();
        spec.assist = false;
        let mut v = Vehicle::new(spec);
        let dt = 1.0 / 60.0;
        let mut looped = false;
        for _ in 0..300 {
            v.step(
                dt,
                VehicleInput { gas: 1.0, lift: 1.0, ..Default::default() },
                |_, _| GroundSample::default(),
            );
            if v.crashed > 0.0 && v.crash_reason.as_deref() == Some("loop") {
                looped = true;
                break;
            }
        }
        assert!(looped, "unassisted full-lift wheelie must loop-out crash");
    }

    #[test]
    fn dynamic_sim_handles_ramp_jump_and_landing_impulse() {
        let mut spec = VehicleSpec::atv();
        spec.model = PhysicsModel::DynamicSim;
        let mut v = Vehicle::new(spec);
        v.place(0.0, 0.0, 0.0, 0.0);
        let dt = 1.0 / 60.0;

        // Ramp rising from z = -25..-40 up to y = 2.6m, then dropping back to y = 0
        let ramp = |_x: f64, z: f64| -> GroundSample {
            let h = if (-40.0..=-25.0).contains(&z) {
                ((-25.0 - z) / 15.0) * 2.6
            } else {
                0.0
            };
            GroundSample {
                height: h,
                grade: 0.0,
                roughness: 0.0,
                grip: 1.0,
            }
        };

        let mut saw_airborne = false;
        let mut saw_landing = false;
        let mut max_y = 0.0_f64;
        for _ in 0..420 {
            v.step(dt, VehicleInput { gas: 1.0, ..Default::default() }, ramp);
            if v.dyn_sim.airborne {
                saw_airborne = true;
            }
            max_y = max_y.max(v.y);
            if v.events.iter().any(|e| matches!(e, VehicleEvent::LandingImpulse(_))) {
                saw_landing = true;
            }
        }
        assert!(saw_airborne, "expected DynamicSim vehicle to go airborne off ramp (max_y={max_y})");
        assert!(saw_landing, "expected landing impulse on touchdown");
        assert!(max_y > 2.0, "expected ramp crest height > 2m, got {max_y}");
    }

    #[test]
    fn dentable_body_deforms_deterministically_and_repairs() {
        let pos = vec![[0.0, 0.5, 0.0], [0.2, 0.5, 0.0], [2.0, 0.5, 0.0]];
        let norm = vec![[0.0, 1.0, 0.0]; 3];
        let idx = vec![0, 1, 2];
        let mut body = DentableBody::new(pos.clone(), norm, idx);
        let mut rng = Mulberry32::new(7);
        let moved = body.dent(Mat4::IDENTITY, Vec3::new(0.0, 0.5, 0.0), Vec3::NEG_X, 0.2, &mut rng);
        assert_eq!(moved, 2);
        assert!(body.positions[0][0] < 0.0);
        assert_eq!(body.positions[2], pos[2]);
        body.repair();
        assert_eq!(body.positions, pos);
    }
}
