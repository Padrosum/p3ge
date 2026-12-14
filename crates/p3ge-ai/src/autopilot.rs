//! Pure-pursuit track autopilot with curvature speed limiting and traffic obstacle avoidance.
//!
//! Ported from legacy `engine/vehicle/autopilot.js`.

use crate::traffic::Traffic;
use p3ge_vehicle::{Vehicle, VehicleInput};
use p3ge_world::Track;

const GRAVITY: f64 = 9.81;

/// Automated driver that follows a [`Track`] cleanly while avoiding [`Traffic`].
#[derive(Debug, Clone)]
pub struct Autopilot {
    pub enabled: bool,
    pub margin: f64,
    steer_state: f64,
}

impl Default for Autopilot {
    fn default() -> Self {
        Self {
            enabled: false,
            margin: 0.82,
            steer_state: 0.0,
        }
    }
}

impl Autopilot {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Default::default()
        }
    }

    fn curve_radius(track: &Track, idx: usize) -> f64 {
        let a = track.frame(idx);
        let b = track.frame(idx + 4);
        let cross = a.tx * b.tz - a.tz * b.tx;
        let dot = a.tx * b.tx + a.tz * b.tz;
        let ang = cross.atan2(dot).abs();
        8.0 / ang.max(1e-4)
    }

    /// Computes one fixed-step [`VehicleInput`] for `vehicle` on `track`.
    pub fn drive(
        &mut self,
        vehicle: &Vehicle,
        track: &Track,
        traffic: Option<&Traffic>,
        track_idx: usize,
        dt: f64,
    ) -> VehicleInput {
        let n = track.points.len();
        if n < 6 {
            return VehicleInput::default();
        }
        let v = vehicle.speed.max(0.0);
        let phys = &vehicle.spec.phys;

        // 1. Pure-pursuit steering
        let look_pts = (2.5 + v * 0.26).round() as usize;
        let q = track.points[(track_idx + look_pts) % n];
        let dx = q[0] - vehicle.x;
        let dz = q[1] - vehicle.z;
        let ld = dx.hypot(dz).max(3.0);
        let mut alpha = (-dx).atan2(-dz) - vehicle.yaw;
        alpha = alpha.sin().atan2(alpha.cos());
        let kappa = (2.0 * alpha.sin()) / ld;

        let max_lean = vehicle.spec.phys.max_lean_deg.to_radians();
        let lean_max = max_lean * ((v - 1.5) / 7.5).clamp(0.05, 1.0);
        let s_high = ((v * v * kappa) / GRAVITY).atan() / lean_max.max(0.05);
        let s_low = (kappa * vehicle.spec.wheelbase).atan() / vehicle.spec.steer_max_deg.to_radians().max(0.1);
        let k = ((v - 2.0) / 5.0).clamp(0.0, 1.0);
        let steer_target = (s_low * (1.0 - k) + s_high * k).clamp(-1.0, 1.0);
        self.steer_state += (steer_target - self.steer_state) * (10.0 * dt).min(1.0);

        // 2. Curvature-limited speed profile
        let lat_max = GRAVITY * (max_lean * self.margin).tan().max(0.25);
        let brk = phys.brake * 0.7;
        let mut v_allow = phys.top;
        let scan_dist = (90.0 + v * 2.2) as usize;
        for d in (0..scan_dist).step_by(2) {
            let r = Self::curve_radius(track, track_idx + d / 2);
            let vc = (lat_max * r).sqrt();
            v_allow = v_allow.min((vc * vc + 2.0 * brk * (d as f64)).sqrt());
        }

        // 3. Traffic obstacle avoidance
        if let Some(tr) = traffic {
            let ob = tr.obstacle_ahead(vehicle.x, vehicle.z, vehicle.yaw, 75.0);
            if ob.dist < 75.0 {
                let safe_v = (ob.speed * ob.speed + 2.0 * brk * (ob.dist - 7.0).max(0.0)).sqrt();
                v_allow = v_allow.min(safe_v);
                if ob.dist < 7.0 {
                    v_allow = v_allow.min(ob.speed * ((ob.dist - 3.0) / 4.0).clamp(0.0, 1.0));
                }
            }
        }

        let gas = if v < v_allow - 0.5 {
            let straight_boost = if Self::curve_radius(track, track_idx + 3) > 60.0 {
                1.0
            } else {
                0.15
            };
            ((v_allow - v) / 4.0 + straight_boost).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let brake = if v > v_allow + 1.5 {
            ((v - v_allow) / 4.0).clamp(0.0, 1.0)
        } else {
            0.0
        };

        VehicleInput {
            gas,
            brake,
            steer: self.steer_state,
            lift: 0.0,
            no_reverse: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p3ge_vehicle::{GroundSample, VehicleSpec};
    use p3ge_world::{build_drive_oval_circuit, World};

    #[test]
    fn autopilot_drives_oval_circuit_cleanly() {
        let (wd, td) = build_drive_oval_circuit(false);
        let world = World::from_data(wd);
        let mut track = Track::from_data(td);
        let spawn = track.spawn.clone().unwrap();

        let mut veh = Vehicle::new(VehicleSpec::chopper());
        veh.place(spawn.position[0], 0.0, spawn.position[2], spawn.yaw);
        track.reset(spawn.position[0], spawn.position[2]);

        let mut ap = Autopilot::new(true);
        for _ in 0..300 {
            let loc = track.locate(veh.x, veh.z);
            let inp = ap.drive(&veh, &track, None, loc.index, 1.0 / 60.0);
            veh.step(1.0 / 60.0, inp, |gx, gz| GroundSample {
                height: world.ground_at(gx, gz),
                grade: 0.0,
                roughness: 0.0,
                grip: 1.0,
            });
        }
        let loc = track.locate(veh.x, veh.z);
        assert!(veh.kmh() > 55.0, "autopilot too slow: {} km/h", veh.kmh());
        assert!(loc.lateral.abs() < track.half_width, "autopilot left track: lat={}", loc.lateral);
        assert!(veh.crashed <= 0.0);
    }
}
