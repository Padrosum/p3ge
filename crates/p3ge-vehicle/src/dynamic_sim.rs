//! Layer 2 (`PhysicsModel::DynamicSim`) — Wheel-contact suspension, tire slip curves,
//! longitudinal/lateral weight transfer, brake distribution, and airborne landing dynamics.

use crate::spec::VehicleSpec;
use crate::state::{GroundSample, VehicleEvent, VehicleInput, WheelState};
use crate::{smooth, tq, DEG, G};

/// Persistent vertical & wheel-spin dynamics used exclusively by `PhysicsModel::DynamicSim`.
#[derive(Debug, Clone)]
pub struct DynamicSimState {
    /// Chassis height above world origin (bottom of unloaded tire contact patch).
    pub y: f64,
    /// Vertical velocity (m/s).
    pub vy: f64,
    /// Wheel spin angular velocities `[FL/Front, FR, RL/Rear, RR]` (rad/s).
    pub wheel_omega: [f64; 4],
    /// Previous suspension compressions `[0..1]` for damper derivative.
    pub prev_comp: [f64; 4],
    /// True while all wheels are off the ground.
    pub airborne: bool,
    /// Airborne pitch angle offset (rad).
    pub air_pitch: f64,
    pub air_pitch_vel: f64,
    /// Longitudinal & lateral weight transfer (Newtons) for telemetry.
    pub weight_transfer_long_n: f64,
    pub weight_transfer_lat_n: f64,
    /// Most recent per-wheel telemetry.
    pub wheels: [WheelState; 4],
}

impl Default for DynamicSimState {
    fn default() -> Self {
        Self {
            y: 0.0,
            vy: 0.0,
            wheel_omega: [0.0; 4],
            prev_comp: [0.35; 4],
            airborne: false,
            air_pitch: 0.0,
            air_pitch_vel: 0.0,
            weight_transfer_long_n: 0.0,
            weight_transfer_lat_n: 0.0,
            wheels: [WheelState::default(); 4],
        }
    }
}

/// Smooth Pacejka-inspired normalized grip curve `μ_norm(s)` peaking near `1.0`.
#[inline]
fn tire_curve(slip: f64, stiffness_b: f64) -> f64 {
    let c = 1.45;
    (c * (stiffness_b * slip).atan()).sin()
}

/// Computes world `(x, z)` offsets of the active wheels (`2` for moto, `4` for quad/car).
pub fn wheel_world_positions(
    x: f64,
    z: f64,
    yaw: f64,
    spec: &VehicleSpec,
) -> ([(f64, f64); 4], usize) {
    let fx = -yaw.sin();
    let fz = -yaw.cos();
    let rx = yaw.cos();
    let rz = -yaw.sin();
    let half_l = spec.wheelbase * 0.5;

    if spec.quad || spec.car {
        let tf = if spec.track_front > 0.05 { spec.track_front * 0.5 } else { 0.46 };
        let tr = if spec.track_rear > 0.05 { spec.track_rear * 0.5 } else { 0.47 };
        (
            [
                (x + fx * half_l - rx * tf, z + fz * half_l - rz * tf), // FL
                (x + fx * half_l + rx * tf, z + fz * half_l + rz * tf), // FR
                (x - fx * half_l - rx * tr, z - fz * half_l - rz * tr), // RL
                (x - fx * half_l + rx * tr, z - fz * half_l + rz * tr), // RR
            ],
            4,
        )
    } else {
        (
            [
                (x + fx * half_l, z + fz * half_l), // Front
                (x - fx * half_l, z - fz * half_l), // Rear
                (x, z),
                (x, z),
            ],
            2,
        )
    }
}

/// Advances Layer 2 `DynamicSim` physics for one fixed step `dt`.
#[allow(clippy::too_many_arguments)]
pub fn step_dynamic<F>(
    vehicle: &mut crate::Vehicle,
    dt: f64,
    input: VehicleInput,
    ground_at: &F,
) where
    F: Fn(f64, f64) -> GroundSample,
{
    let spec = &vehicle.spec;
    let p = &spec.phys;
    let mass = p.mass_kg.max(80.0);

    // 1. Sample per-wheel terrain contacts
    let (wpos, wcount) = wheel_world_positions(vehicle.x, vehicle.z, vehicle.yaw, spec);
    let mut samples = [GroundSample::default(); 4];
    for i in 0..wcount {
        samples[i] = ground_at(wpos[i].0, wpos[i].1);
    }
    let center_sample = ground_at(vehicle.x, vehicle.z);

    // Front vs rear average terrain height gives physical terrain slope pitch
    let (h_front, h_rear) = if wcount == 4 {
        (
            0.5 * (samples[0].height + samples[1].height),
            0.5 * (samples[2].height + samples[3].height),
        )
    } else {
        (samples[0].height, samples[1].height)
    };
    let terrain_h = 0.5 * (h_front + h_rear);
    let terrain_slope = ((h_front - h_rear) / spec.wheelbase.max(0.5)).atan();
    let grade = terrain_slope.sin();
    vehicle.grade = grade;
    vehicle.rough = center_sample.roughness;

    // 2. Vertical suspension & airborne ballistic dynamics
    let was_airborne = vehicle.dyn_sim.airborne;
    let rest = p.susp_rest_len.max(0.05);
    let static_sag = (mass * G) / (p.susp_stiffness * (wcount as f64)).max(1.0);
    let ride_clearance = (rest - static_sag).max(0.02);

    // Evaluate suspension forces across all active wheels
    let mut total_fz = 0.0;
    let mut contacts = 0usize;
    let mut avg_grip = 0.0;

    // Longitudinal & lateral weight transfer from previous step accelerations
    let dfz_long = (mass * vehicle.accel * p.cg_h) / spec.wheelbase.max(0.5);
    let track = spec.track_rear.max(0.8);
    let dfz_lat = if spec.quad || spec.car {
        (mass * (vehicle.lat_g * G) * p.cg_h) / track
    } else {
        0.0
    };
    vehicle.dyn_sim.weight_transfer_long_n = dfz_long;
    vehicle.dyn_sim.weight_transfer_lat_n = dfz_lat;

    for i in 0..wcount {
        let is_front = if wcount == 4 { i < 2 } else { i == 0 };
        let is_right = wcount == 4 && (i == 1 || i == 3);
        let wheel_ground_y = samples[i].height;
        // Wheel hub bottom sits at chassis y + ride_clearance above unloaded ground target
        let wheel_y = vehicle.dyn_sim.y + ride_clearance;
        let dist = wheel_y - wheel_ground_y;

        if dist <= rest {
            let comp_m = (rest - dist).clamp(0.0, rest);
            let comp_norm = comp_m / rest;
            let comp_vel = (comp_norm - vehicle.dyn_sim.prev_comp[i]) * rest / dt.max(1e-4);
            let damp = if comp_vel >= 0.0 {
                p.susp_damping_bump
            } else {
                p.susp_damping_rebound
            };
            let mut f_spring = (p.susp_stiffness * comp_m + damp * comp_vel).max(0.0);

            // Apply longitudinal & lateral weight transfer bias
            let axle_div = if wcount == 4 { 2.0 } else { 1.0 };
            let long_delta = if is_front { -dfz_long } else { dfz_long } / axle_div;
            let lat_delta = if wcount == 4 {
                (if is_right { dfz_lat } else { -dfz_lat }) * 0.5
            } else {
                0.0
            };
            f_spring = (f_spring + long_delta * 0.75 + lat_delta * 0.55).max(0.0);

            // Bottom-out bump stop
            if comp_norm > 0.92 {
                f_spring += (comp_norm - 0.92) * p.susp_stiffness * 3.5;
            }

            vehicle.dyn_sim.wheels[i].in_contact = true;
            vehicle.dyn_sim.wheels[i].compression = comp_norm;
            vehicle.dyn_sim.wheels[i].normal_load_n = f_spring;
            vehicle.dyn_sim.prev_comp[i] = comp_norm;
            total_fz += f_spring;
            avg_grip += samples[i].grip.max(0.2);
            contacts += 1;
        } else {
            vehicle.dyn_sim.wheels[i].in_contact = false;
            vehicle.dyn_sim.wheels[i].compression = 0.0;
            vehicle.dyn_sim.wheels[i].normal_load_n = 0.0;
            vehicle.dyn_sim.prev_comp[i] = 0.0;
        }
    }

    let ay_net = total_fz / mass - G;
    vehicle.dyn_sim.vy += ay_net * dt;
    // Clamp severe penetration so chassis never falls under the terrain on big ramp landings
    vehicle.dyn_sim.y += vehicle.dyn_sim.vy * dt;
    let floor_y = terrain_h - ride_clearance;
    if vehicle.dyn_sim.y < floor_y {
        let impact_v = (-vehicle.dyn_sim.vy).max(0.0);
        if impact_v > 2.2 {
            vehicle
                .events
                .push(VehicleEvent::LandingImpulse(impact_v * mass));
        }
        vehicle.dyn_sim.y = floor_y;
        if vehicle.dyn_sim.vy < 0.0 {
            vehicle.dyn_sim.vy = 0.0;
        }
    }

    vehicle.dyn_sim.airborne = contacts == 0;
    if was_airborne && !vehicle.dyn_sim.airborne && vehicle.dyn_sim.vy.abs() > 1.8 {
        vehicle
            .events
            .push(VehicleEvent::LandingImpulse(vehicle.dyn_sim.vy.abs() * mass));
    }

    // Launch vertical velocity cleanly when cresting an upward ramp slope
    let slope_vy = vehicle.speed * vehicle.dir() * grade;
    if !vehicle.dyn_sim.airborne && slope_vy > vehicle.dyn_sim.vy {
        vehicle.dyn_sim.vy = vehicle.dyn_sim.vy * 0.65 + slope_vy * 0.35;
    }

    // 3. Gearbox & engine torque (preserving P3GE 6-speed auto feel)
    let v = vehicle.speed;
    let gas = input.gas.clamp(0.0, 1.0);
    let brake = input.brake.clamp(0.0, 1.0);
    let mut g = vehicle.gear_idx;
    if vehicle.shift_t > 0.0 {
        vehicle.shift_t -= dt;
    }
    let mut r = v / vehicle.gear_top[g];
    if r > 0.97 && g < 5 && gas > 0.2 && vehicle.shift_t <= 0.0 {
        g += 1;
        vehicle.shift_t = 0.14;
        vehicle.events.push(VehicleEvent::Shift);
    } else if g > 0 && v < vehicle.gear_top[g - 1] * 0.62 {
        g -= 1;
        vehicle.events.push(VehicleEvent::Downshift);
    }
    vehicle.gear_idx = g;
    vehicle.gear = (g + 1) as u8;
    r = v / vehicle.gear_top[g];

    let mut raw_drive_accel = 0.0;
    if vehicle.shift_t <= 0.0 && r < 1.0 {
        raw_drive_accel =
            gas * p.accel * tq(r) * (vehicle.gear_top[0] / vehicle.gear_top[g]).powf(0.75);
    }

    // Wheelie pitch dynamics (same rear-pivot mechanics when rear is grounded)
    let lift = input.lift.clamp(0.0, 1.0);
    let h = p.cg_h;
    let b = p.cg_b * (1.0 - 0.12 * lift);
    let th_b = (b / h).atan();
    let (sn, cs) = vehicle.pitch.sin_cos();
    let h_t = b * sn + h * cs;
    let b_t = b * cs - h * sn;
    let a_eq = if h_t > 0.05 { (G * b_t) / h_t } else { 0.0 };
    let pop = if !vehicle.dyn_sim.airborne && gas > 0.3 {
        4.2 * lift * (1.0 - vehicle.pitch / 0.35).max(0.0)
    } else {
        0.0
    };
    let mut a_pitch = raw_drive_accel;
    if spec.assist && (lift > 0.1 || vehicle.pitch > 0.0) {
        let hold = if lift > 0.1 {
            (th_b - 0.2) * (0.55 + 0.45 * lift)
        } else {
            0.0
        };
        a_pitch = (a_eq + 16.0 * (hold - vehicle.pitch) - 5.0 * vehicle.pitch_vel)
            .clamp(0.0, raw_drive_accel);
    } else if lift < 0.1 && vehicle.pitch <= 0.0 {
        a_pitch = raw_drive_accel.min(0.9 * a_eq);
    }
    let brake_a_cmd = brake * p.brake * if vehicle.pitch > 0.05 { 0.5 } else { 1.0 };
    let inertia = (b * b + h * h) * 1.15;
    let mut alpha = if vehicle.dyn_sim.airborne {
        // Gentle mid-air rider weight shift
        (lift * 1.8 - brake * 1.4 - 1.2 * vehicle.pitch_vel) / inertia
    } else {
        (a_pitch * h_t + pop - G * b_t - brake_a_cmd * 0.6 * h_t) / inertia
    };
    if !vehicle.dyn_sim.airborne && vehicle.pitch <= 0.0 && alpha < 0.0 {
        alpha = 0.0;
    }
    vehicle.pitch_vel += alpha * dt;
    vehicle.pitch_vel *= 1.0 - (1.2 * dt).min(1.0);
    vehicle.pitch += vehicle.pitch_vel * dt;
    if !vehicle.dyn_sim.airborne && vehicle.pitch <= 0.0 {
        if vehicle.pitch_vel < -1.4 {
            vehicle.events.push(VehicleEvent::Land);
        }
        vehicle.pitch = 0.0;
        vehicle.pitch_vel = vehicle.pitch_vel.max(0.0);
    }
    vehicle.th_b = th_b;
    if !vehicle.dyn_sim.airborne && vehicle.pitch > th_b + 0.1 {
        vehicle.trigger_crash("loop");
        return;
    }

    // 4. Wheel angular velocity, longitudinal slip ratio κ, lateral slip angle α & friction ellipse
    let mu_surface = if contacts > 0 {
        (avg_grip / (contacts as f64)) * p.tire_peak_mu
    } else {
        0.0
    };

    let drive_force_cmd = a_pitch * mass;
    let brake_force_cmd = brake * p.brake * mass;
    let rear_count = if wcount == 4 { 2.0 } else { 1.0 };
    let front_count = if wcount == 4 { 2.0 } else { 1.0 };

    let mut total_fx = 0.0;
    let mut total_fy_cap = 0.0;
    let steer_rad = input.steer.clamp(-1.0, 1.0) * vehicle.steer_max;

    for i in 0..wcount {
        let is_front = if wcount == 4 { i < 2 } else { i == 0 };
        let rw = if is_front { spec.r_front } else { spec.r_rear };
        let fz = vehicle.dyn_sim.wheels[i].normal_load_n;
        let in_contact = vehicle.dyn_sim.wheels[i].in_contact;

        // Torque budget on this wheel
        let tau_drive = if !is_front {
            (drive_force_cmd / rear_count) * rw
        } else {
            0.0
        };
        let bias = if is_front {
            p.brake_bias_front / front_count
        } else {
            (1.0 - p.brake_bias_front) / rear_count
        };
        let tau_brake = brake_force_cmd * bias * rw;

        // Sub-step the stiff 1D wheel-spin ODE (8x) so tire slip stays smooth & non-oscillatory
        let mut omega = vehicle.dyn_sim.wheel_omega[i];
        let v_denom = v.abs().max(1.5);
        let alpha_slip = if is_front {
            (steer_rad - (vehicle.yaw_rate * spec.wheelbase * 0.5) / v_denom).clamp(-0.6, 0.6)
        } else {
            ((vehicle.yaw_rate * spec.wheelbase * 0.5) / v_denom).clamp(-0.6, 0.6)
        };

        let f_max = mu_surface * fz;
        let inv_i = 1.0 / p.wheel_inertia.max(0.2);
        let sub_dt = dt / 8.0;
        let mut fx_acc = 0.0;
        let mut fy_acc = 0.0;
        let mut kappa = 0.0;

        for _ in 0..8 {
            kappa = ((omega * rw) - v) / v_denom;
            let mut fx_sub = 0.0;
            let mut fy_sub = 0.0;
            if in_contact && f_max > 1.0 {
                let fx_raw = f_max * tire_curve(kappa.clamp(-1.0, 1.0), p.tire_stiffness);
                let fy_raw = f_max * tire_curve(alpha_slip, p.tire_stiffness * 0.85);
                let norm = ((fx_raw / f_max).powi(2) + (fy_raw / f_max).powi(2)).sqrt();
                let scale = if norm > 1.0 { 1.0 / norm } else { 1.0 };
                fx_sub = fx_raw * scale;
                fy_sub = fy_raw * scale;
            }
            let brake_sign = if omega.abs() > 0.05 { omega.signum() } else { 0.0 };
            let net_tau = tau_drive - brake_sign * tau_brake - fx_sub * rw;
            omega += net_tau * inv_i * sub_dt;
            if brake > 0.2 && (omega * brake_sign) < 0.0 {
                omega = 0.0;
            }
            if !in_contact {
                omega *= 1.0 - (0.8 * sub_dt).min(1.0);
            }
            fx_acc += fx_sub;
            fy_acc += fy_sub;
        }
        let fx_tire = fx_acc / 8.0;
        let fy_tire = fy_acc / 8.0;
        if in_contact && f_max > 1.0 {
            total_fy_cap += f_max * (1.0 - (fx_tire / f_max).powi(2).min(0.85)).sqrt();
        }
        if in_contact && gas < 0.05 && brake < 0.05 {
            omega += (v / rw - omega) * (10.0 * dt).min(1.0);
        }
        vehicle.dyn_sim.wheel_omega[i] = omega.clamp(-15.0, (p.top / rw) * 1.35);

        vehicle.dyn_sim.wheels[i].angular_vel = vehicle.dyn_sim.wheel_omega[i];
        vehicle.dyn_sim.wheels[i].slip_ratio = kappa;
        vehicle.dyn_sim.wheels[i].slip_angle = alpha_slip;
        vehicle.dyn_sim.wheels[i].force_long_n = fx_tire;
        vehicle.dyn_sim.wheels[i].force_lat_n = fy_tire;
        total_fx += fx_tire;
    }

    // Blend traction-limited wheel force with clean launch force below 2 m/s so takeoff never stalls
    let launch_blend = smooth(0.0, 2.5, v);
    let net_drive_a = if vehicle.dyn_sim.airborne {
        0.0
    } else {
        let low_speed_a = a_pitch - brake_a_cmd;
        let tire_a = (total_fx / mass).clamp(-p.brake * 1.25, p.accel * 1.35);
        low_speed_a * (1.0 - launch_blend) + tire_a * launch_blend
    };

    let engine_brake = if !vehicle.dyn_sim.airborne && gas < 0.05 && v > 1.0 {
        0.5 + 1.4 * r.min(1.0)
    } else {
        0.0
    };
    let rough_r = if vehicle.dyn_sim.airborne {
        0.0
    } else {
        vehicle.rough
            * if spec.quad {
                0.25 + 0.001 * v * v
            } else {
                0.8 + 0.006 * v * v
            }
    };
    let resist = vehicle.drag * v * v
        + if !vehicle.dyn_sim.airborne && v > 0.1 { 0.25 } else { 0.0 }
        + engine_brake
        + rough_r;

    vehicle.accel = net_drive_a - resist - G * grade;
    vehicle.speed = (v + vehicle.accel * dt).max(0.0);
    if vehicle.speed < 0.05 && gas < 0.05 && !vehicle.dyn_sim.airborne {
        vehicle.speed = 0.0;
    }

    // RPM & throttle update
    let mut target_rpm = p.idle + (p.redline - p.idle) * r.min(1.02);
    if g == 0 && r < 0.35 {
        target_rpm = target_rpm.max(p.idle + gas * (p.redline - p.idle) * 0.42);
    }
    if r >= 1.0 && gas > 0.2 {
        target_rpm = p.redline * (0.97 + 0.03 * f64::from(vehicle.rng.next_f32()));
    }
    vehicle.rpm += (target_rpm - vehicle.rpm) * (12.0 * dt).min(1.0);
    vehicle.throttle += (gas - vehicle.throttle) * (8.0 * dt).min(1.0);

    // 5. Lateral & steering dynamics bounded by available tire lateral capacity
    let vs = vehicle.speed;
    let lat_a_limit = if contacts > 0 {
        (total_fy_cap / mass).clamp(0.35 * G, 1.35 * G)
    } else {
        0.0
    };
    let air = vehicle.dyn_sim.airborne || vehicle.pitch > 0.06;

    if spec.quad {
        let d_eff = (input.steer * vehicle.steer_max) / (1.0 + vs / 16.0);
        let mut yaw_rate = (vs * d_eff.tan()) / spec.wheelbase;
        if vs > 0.5 && lat_a_limit > 0.0 {
            let cap = lat_a_limit / vs;
            yaw_rate = yaw_rate.clamp(-cap, cap);
        }
        if air {
            yaw_rate *= 0.25;
        }
        vehicle.yaw_rate = yaw_rate;
        vehicle.yaw += yaw_rate * dt;
        let lat = (vs * yaw_rate) / G;
        vehicle.lat_g += (lat - vehicle.lat_g) * (6.0 * dt).min(1.0);
        vehicle.lean += (-vehicle.lat_g * 0.08 - vehicle.lean) * (6.0 * dt).min(1.0);
        vehicle.lean_vel = 0.0;
        vehicle.steer += (input.steer * vehicle.steer_max - vehicle.steer) * (12.0 * dt).min(1.0);
    } else {
        let lean_auth = smooth(1.5, 9.0, vs);
        let mut target_lean = input.steer * vehicle.max_lean * lean_auth;
        if air {
            target_lean *= 0.30;
        }
        let w = p.agility * (1.0 - 0.25 * smooth(30.0, 80.0, vs));
        let lean_acc = w * w * (target_lean - vehicle.lean) - 2.0 * 0.95 * w * vehicle.lean_vel;
        vehicle.lean_vel += lean_acc * dt;
        vehicle.lean += vehicle.lean_vel * dt;

        let v1 = vs.max(0.5);
        let yaw_lean = (G * vehicle.lean.tan()) / v1;
        let yaw_kin = (vs * (input.steer * vehicle.steer_max).tan()) / spec.wheelbase;
        let blend = smooth(2.0, 7.0, vs);
        let mut yaw_rate = yaw_kin + (yaw_lean - yaw_kin) * blend;
        if vs > 1.0 && lat_a_limit > 0.0 {
            let cap = (lat_a_limit / vs).min(2.4);
            yaw_rate = yaw_rate.clamp(-cap, cap);
        } else {
            yaw_rate = yaw_rate.clamp(-2.4, 2.4);
        }
        if air {
            yaw_rate *= 0.25;
        }
        vehicle.yaw_rate = yaw_rate;
        vehicle.yaw += yaw_rate * dt;
        vehicle.lat_g = (vs * yaw_rate) / G;

        let d_high = ((yaw_rate * spec.wheelbase) / v1).atan() - vehicle.lean_vel * 0.05;
        let d_low = input.steer * vehicle.steer_max;
        let d_vis = d_low + (d_high - d_low) * smooth(1.0, 6.0, vs);
        vehicle.steer += (d_vis.clamp(-vehicle.steer_max, vehicle.steer_max) - vehicle.steer)
            * (12.0 * dt).min(1.0);
    }

    // Suspension visual pitch derived directly from front-vs-rear compression difference
    let (c_front, c_rear) = if wcount == 4 {
        (
            0.5 * (vehicle.dyn_sim.wheels[0].compression + vehicle.dyn_sim.wheels[1].compression),
            0.5 * (vehicle.dyn_sim.wheels[2].compression + vehicle.dyn_sim.wheels[3].compression),
        )
    } else {
        (
            vehicle.dyn_sim.wheels[0].compression,
            vehicle.dyn_sim.wheels[1].compression,
        )
    };
    let susp_target = ((c_rear - c_front) * rest / spec.wheelbase.max(0.5)).clamp(-0.08, 0.08);
    vehicle.susp += (susp_target - vehicle.susp) * (10.0 * dt).min(1.0);
    vehicle.slope_pitch += (terrain_slope - vehicle.slope_pitch) * (10.0 * dt).min(1.0);

    // Move horizontally & advance visual wheel spin + rider blend weights
    vehicle.x += -vehicle.yaw.sin() * vehicle.speed * dt;
    vehicle.z += -vehicle.yaw.cos() * vehicle.speed * dt;
    vehicle.y = vehicle.dyn_sim.y;

    let wf_omega = vehicle.dyn_sim.wheels[0].angular_vel;
    let wr_omega = if wcount == 4 {
        vehicle.dyn_sim.wheels[2].angular_vel
    } else {
        vehicle.dyn_sim.wheels[1].angular_vel
    };
    vehicle.wheel_spin_f -= wf_omega * dt;
    vehicle.wheel_spin_r -= wr_omega * dt;
    vehicle.update_rider_weights(dt);
    let _ = DEG;
}
