//! IDM (Intelligent Driver Model) traffic simulation with traffic light cycles and `maganda` drivers.
//!
//! Ported from legacy `engine/world/traffic.js` with deterministic `Mulberry32(42)` spawning.

use core::f64::consts::TAU;
use p3ge_core::Mulberry32;
use p3ge_math::Vec3;
use p3ge_world::{Track, World};

pub const SIGNAL_GREEN: f64 = 8.0;
pub const SIGNAL_YELLOW: f64 = 2.5;
pub const SIGNAL_ALLRED: f64 = 1.5;
pub const SIGNAL_PHASE: f64 = SIGNAL_GREEN + SIGNAL_YELLOW + SIGNAL_ALLRED;

/// Standard IDM parameters (`engine/world/traffic.js`).
const IDM_NORMAL: IdmParams = IdmParams {
    a: 1.8,
    b: 3.0,
    s0: 2.2,
    t_headway: 1.25,
};
/// Aggressive `maganda` IDM parameters (faster launch, closer gap, higher cruise speed).
const IDM_MAGANDA: IdmParams = IdmParams {
    a: 3.0,
    b: 4.0,
    s0: 1.2,
    t_headway: 0.6,
};

#[derive(Debug, Clone, Copy)]
struct IdmParams {
    a: f64,
    b: f64,
    s0: f64,
    t_headway: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalState {
    Red,
    Yellow,
    Green,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarKind {
    Sedan,
    Hatch,
    Suv,
    Taxi,
    Van,
}

impl CarKind {
    pub fn dimensions(self) -> [f32; 3] {
        // [width, height, length]
        match self {
            CarKind::Sedan => [1.82, 1.42, 4.45],
            CarKind::Hatch => [1.74, 1.40, 3.95],
            CarKind::Suv => [1.96, 1.72, 4.65],
            CarKind::Taxi => [1.82, 1.44, 4.45],
            CarKind::Van => [2.02, 2.05, 5.10],
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            CarKind::Sedan => "sedan",
            CarKind::Hatch => "hatch",
            CarKind::Suv => "suv",
            CarKind::Taxi => "taxi",
            CarKind::Van => "van",
        }
    }
}

/// One simulated traffic vehicle.
#[derive(Debug, Clone)]
pub struct TrafficCar {
    pub id: u32,
    pub kind: CarKind,
    pub color: [f32; 4],
    pub neon_color: Option<[f32; 3]>,
    pub maganda: bool,
    /// Distance along the closed circuit loop (meters).
    pub s: f64,
    /// Current lateral lane offset from centerline (meters).
    pub lane_offset: f64,
    pub target_lane: f64,
    /// Forward speed (m/s).
    pub speed: f64,
    pub desired_speed: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub brake_light: bool,
    pub honk_timer: f64,
    pub stopped_timer: f64,
}

/// Closest traffic vehicle directly ahead of a probe ray.
#[derive(Debug, Clone, Copy)]
pub struct ObstacleAhead {
    pub dist: f64,
    pub speed: f64,
}

/// Notable traffic event emitted during `step` (for audio horns or collision SFX).
#[derive(Debug, Clone, Copy)]
pub enum TrafficEvent {
    Honk { car_id: u32, x: f64, z: f64 },
    PlayerBump { car_id: u32, impact_speed: f64 },
}

/// Intersection traffic signal controller matching `traffic.js` `light(nodeId, approach)`.
#[derive(Debug, Clone)]
pub struct SignalJunction {
    pub s_stop: f64,
    pub approaches: u32,
    pub offset: f64,
}

impl SignalJunction {
    pub fn state(&self, time_sec: f64, approach: u32) -> SignalState {
        let k = self.approaches.max(1) as f64;
        let t = (time_sec + self.offset).rem_euclid(k * SIGNAL_PHASE);
        let idx = (t / SIGNAL_PHASE).floor() as u32;
        let u = t - (idx as f64) * SIGNAL_PHASE;
        if idx != approach {
            return SignalState::Red;
        }
        if u < SIGNAL_GREEN {
            SignalState::Green
        } else if u < SIGNAL_GREEN + SIGNAL_YELLOW {
            SignalState::Yellow
        } else {
            SignalState::Red
        }
    }
}

/// Open-world & circuit IDM traffic simulation.
pub struct Traffic {
    pub cars: Vec<TrafficCar>,
    pub signals: Vec<SignalJunction>,
    pub events: Vec<TrafficEvent>,
    pub aggressive_ratio: f32,
    pub time_sec: f64,
    loop_len: f64,
    cum_s: Vec<f64>,
    pts: Vec<[f64; 2]>,
    half_width: f64,
    rng: Mulberry32,
}

const PAINTS: [[f32; 4]; 9] = [
    [0.86, 0.86, 0.84, 1.0],
    [0.68, 0.70, 0.72, 1.0],
    [0.10, 0.11, 0.12, 1.0],
    [0.24, 0.26, 0.29, 1.0],
    [0.44, 0.06, 0.08, 1.0],
    [0.08, 0.16, 0.34, 1.0],
    [0.12, 0.24, 0.18, 1.0],
    [0.74, 0.68, 0.56, 1.0],
    [0.52, 0.55, 0.58, 1.0],
];

const MAGANDA_NEONS: [[f32; 3]; 4] = [
    [0.70, 0.15, 1.0],
    [0.0, 0.90, 1.0],
    [0.22, 1.0, 0.08],
    [1.0, 0.17, 0.84],
];

impl Traffic {
    /// Spawns `count` deterministic traffic vehicles on a closed circuit [`Track`].
    pub fn from_track(track: &Track, world: &World, count: usize, aggressive_ratio: f32, seed: u32) -> Self {
        let n = track.points.len();
        let mut cum_s = Vec::with_capacity(n + 1);
        cum_s.push(0.0);
        for i in 0..n {
            let a = track.points[i];
            let b = track.points[(i + 1) % n];
            let d = (b[0] - a[0]).hypot(b[1] - a[1]);
            cum_s.push(cum_s[i] + d);
        }
        let loop_len = cum_s.last().copied().unwrap_or(1.0).max(1.0);

        // Two opposing signalized crosswalks on the straightaways
        let signals = vec![
            SignalJunction {
                s_stop: loop_len * 0.25,
                approaches: 2,
                offset: 0.0,
            },
            SignalJunction {
                s_stop: loop_len * 0.75,
                approaches: 2,
                offset: SIGNAL_PHASE * 0.5,
            },
        ];

        let mut traffic = Self {
            cars: Vec::with_capacity(count),
            signals,
            events: Vec::new(),
            aggressive_ratio: aggressive_ratio.clamp(0.0, 1.0),
            time_sec: 0.0,
            loop_len,
            cum_s,
            pts: track.points.clone(),
            half_width: track.half_width,
            rng: Mulberry32::new(seed),
        };
        traffic.spawn_all(count, world);
        traffic
    }

    fn spawn_all(&mut self, count: usize, world: &World) {
        self.cars.clear();
        if count == 0 || self.pts.len() < 3 {
            return;
        }
        let spacing = self.loop_len / (count as f64);
        let lane_w = (self.half_width * 0.48).clamp(1.8, 3.8);

        for i in 0..count {
            let r_kind = self.rng.next_f32();
            let kind = if r_kind < 0.32 {
                CarKind::Sedan
            } else if r_kind < 0.57 {
                CarKind::Hatch
            } else if r_kind < 0.75 {
                CarKind::Suv
            } else if r_kind < 0.90 {
                CarKind::Taxi
            } else {
                CarKind::Van
            };
            let maganda = self.rng.next_f32() < self.aggressive_ratio;
            let color = match kind {
                CarKind::Taxi => [0.95, 0.72, 0.04, 1.0],
                CarKind::Van => PAINTS[(self.rng.next_f32() * 2.0) as usize],
                _ => PAINTS[(self.rng.next_f32() * PAINTS.len() as f32) as usize % PAINTS.len()],
            };
            let neon_color = if maganda {
                Some(MAGANDA_NEONS[(self.rng.next_f32() * MAGANDA_NEONS.len() as f32) as usize % MAGANDA_NEONS.len()])
            } else {
                None
            };

            let lane_sign = if i % 2 == 0 { 1.0 } else { -1.0 };
            let lane_offset = lane_sign * lane_w;
            // Keep start/finish spawn area (s near 0) clear for the player
            let s = ((i as f64 + 0.65) * spacing + (self.rng.next_f32() as f64) * 4.0)
                .rem_euclid(self.loop_len);
            let desired_speed = if maganda {
                17.5 + (self.rng.next_f32() as f64) * 5.5
            } else {
                11.0 + (self.rng.next_f32() as f64) * 3.5
            };
            let (x, z, yaw) = self.sample_pose(s, lane_offset);
            let y = world.ground_at(x, z);

            self.cars.push(TrafficCar {
                id: i as u32 + 1,
                kind,
                color,
                neon_color,
                maganda,
                s,
                lane_offset,
                target_lane: lane_offset,
                speed: desired_speed * 0.65,
                desired_speed,
                x,
                y,
                z,
                yaw,
                brake_light: false,
                honk_timer: 0.0,
                stopped_timer: 0.0,
            });
        }
    }

    fn sample_pose(&self, s: f64, lateral: f64) -> (f64, f64, f64) {
        let n = self.pts.len();
        if n < 2 {
            return (0.0, 0.0, 0.0);
        }
        let s_wrap = s.rem_euclid(self.loop_len);
        let idx = match self.cum_s.binary_search_by(|v| v.total_cmp(&s_wrap)) {
            Ok(i) => i.min(n - 1),
            Err(i) => i.saturating_sub(1).min(n - 1),
        };
        let j = (idx + 1) % n;
        let seg_len = (self.cum_s[idx + 1] - self.cum_s[idx]).max(1e-6);
        let t = ((s_wrap - self.cum_s[idx]) / seg_len).clamp(0.0, 1.0);

        let a = self.pts[idx];
        let b = self.pts[j];
        let dx = b[0] - a[0];
        let dz = b[1] - a[1];
        let len = dx.hypot(dz).max(1e-6);
        let tx = dx / len;
        let tz = dz / len;
        let nx = tz;
        let nz = -tx;

        let cx = a[0] + dx * t + nx * lateral;
        let cz = a[1] + dz * t + nz * lateral;
        let yaw = (-tx).atan2(-tz);
        (cx, cz, yaw)
    }

    /// Advances all traffic vehicles by `dt` seconds using IDM + signal stops + player avoidance.
    pub fn step(
        &mut self,
        dt: f64,
        world: &World,
        player_pos: [f64; 3],
        player_speed: f64,
    ) {
        let dt = dt.clamp(0.0, 0.1);
        self.time_sec += dt;
        self.events.clear();
        let n_cars = self.cars.len();
        if n_cars == 0 {
            return;
        }

        // Snapshot current car states for lock-free IDM gap queries
        let snap: Vec<(f64, f64, f64, f64)> = self
            .cars
            .iter()
            .map(|c| (c.s, c.lane_offset, c.speed, c.kind.dimensions()[2] as f64))
            .collect();
        let lane_w = (self.half_width * 0.48).clamp(1.8, 3.8);

        for i in 0..n_cars {
            let (s_i, lane_i, v_i, len_i) = snap[i];
            let maganda = self.cars[i].maganda;
            let v0 = self.cars[i].desired_speed;
            let idm = if maganda { IDM_MAGANDA } else { IDM_NORMAL };

            // 1. Find closest leading vehicle in the same lane
            let mut best_gap = 90.0_f64;
            let mut lead_v = v0;
            for (j, &(s_j, lane_j, v_j, len_j)) in snap.iter().enumerate() {
                if j == i || (lane_j - lane_i).abs() > 1.8 {
                    continue;
                }
                let mut ds = s_j - s_i;
                if ds < 0.0 {
                    ds += self.loop_len;
                }
                let gap = ds - 0.5 * (len_i + len_j);
                if gap > 0.0 && gap < best_gap {
                    best_gap = gap;
                    lead_v = v_j;
                }
            }

            // 2. Maganda opportunistic lane weave when blocked by a slower car
            if maganda && best_gap < 14.0 && lead_v < v0 * 0.85 {
                let alt_lane = if self.cars[i].target_lane > 0.0 {
                    -lane_w
                } else {
                    lane_w
                };
                let alt_clear = snap.iter().enumerate().all(|(j, &(s_j, lane_j, _, _))| {
                    if j == i || (lane_j - alt_lane).abs() > 1.8 {
                        return true;
                    }
                    let d = (s_j - s_i).rem_euclid(self.loop_len);
                    d > 9.0 && d < self.loop_len - 9.0
                });
                if alt_clear {
                    self.cars[i].target_lane = alt_lane;
                }
            }

            // 3. Check player vehicle ahead along forward vector
            let fx = -self.cars[i].yaw.sin();
            let fz = -self.cars[i].yaw.cos();
            let pdx = player_pos[0] - self.cars[i].x;
            let pdz = player_pos[2] - self.cars[i].z;
            let fwd = pdx * fx + pdz * fz;
            let lat = (pdx * fz - pdz * fx).abs();
            if fwd > 0.5 && fwd < best_gap && lat < 2.2 {
                let p_gap = (fwd - len_i * 0.5 - 1.2).max(0.2);
                if p_gap < best_gap {
                    best_gap = p_gap;
                    lead_v = player_speed.max(0.0);
                    if p_gap < 9.0 && self.cars[i].honk_timer <= 0.0 {
                        self.cars[i].honk_timer = 3.2;
                        self.events.push(TrafficEvent::Honk {
                            car_id: self.cars[i].id,
                            x: self.cars[i].x,
                            z: self.cars[i].z,
                        });
                    }
                }
            }

            // 4. Signalized crosswalk stop lines (magandas run yellow!)
            for sig in &self.signals {
                let st = sig.state(self.time_sec, 0);
                let must_stop = st == SignalState::Red || (!maganda && st == SignalState::Yellow);
                if must_stop {
                    let mut ds = sig.s_stop - s_i;
                    if ds < 0.0 {
                        ds += self.loop_len;
                    }
                    if ds > 1.0 && ds < best_gap {
                        best_gap = ds;
                        lead_v = 0.0;
                    }
                }
            }

            // 5. IDM longitudinal acceleration
            let dv = v_i - lead_v;
            let s_star = idm.s0
                + (v_i * idm.t_headway + (v_i * dv) / (2.0 * (idm.a * idm.b).sqrt())).max(0.0);
            let free_term = 1.0 - (v_i / v0.max(1.0)).powi(4);
            let int_term = (s_star / best_gap.max(0.35)).powi(2);
            let acc = (idm.a * (free_term - int_term)).clamp(-idm.b * 2.2, idm.a);

            let car = &mut self.cars[i];
            car.honk_timer = (car.honk_timer - dt).max(0.0);
            if car.stopped_timer > 0.0 {
                car.stopped_timer = (car.stopped_timer - dt).max(0.0);
                car.speed = (car.speed - 8.0 * dt).max(0.0);
                car.brake_light = true;
            } else {
                car.speed = (car.speed + acc * dt).clamp(0.0, v0 * 1.15);
                car.brake_light = acc < -1.1 || car.speed < 0.4;
            }

            car.s = (car.s + car.speed * dt).rem_euclid(self.loop_len);
            car.lane_offset += (car.target_lane - car.lane_offset) * (3.5 * dt).min(1.0);
            let next_s = car.s;
            let next_lane = car.lane_offset;
            let (nx, nz, nyaw) = self.sample_pose(next_s, next_lane);
            let car = &mut self.cars[i];
            car.x = nx;
            car.z = nz;
            car.y = world.ground_at(nx, nz);
            car.yaw = nyaw;
        }
    }

    /// Queries the nearest traffic vehicle ahead of `(x, z, yaw)` within `max_dist` meters.
    pub fn obstacle_ahead(&self, x: f64, z: f64, yaw: f64, max_dist: f64) -> ObstacleAhead {
        let fx = -yaw.sin();
        let fz = -yaw.cos();
        let mut best_d = max_dist;
        let mut best_v = 0.0;
        for c in &self.cars {
            let dx = c.x - x;
            let dz = c.z - z;
            let fwd = dx * fx + dz * fz;
            if fwd <= 0.5 || fwd >= best_d {
                continue;
            }
            let lat = (dx * fz - dz * fx).abs();
            if lat < 2.2 {
                best_d = (fwd - (c.kind.dimensions()[2] as f64) * 0.5).max(0.0);
                best_v = c.speed;
            }
        }
        ObstacleAhead {
            dist: best_d,
            speed: best_v,
        }
    }

    /// Resolves player collision against traffic vehicles; returns push-out `(x, z, nx, nz, car_id)`.
    pub fn collide_player(&mut self, px: f64, pz: f64, pr: f64, player_speed: f64) -> Option<(f64, f64, f64, f64, u32)> {
        for c in &mut self.cars {
            let dims = c.kind.dimensions();
            let cr = (dims[0] as f64 * 0.48 + dims[2] as f64 * 0.24).max(1.4);
            let dx = px - c.x;
            let dz = pz - c.z;
            let d = dx.hypot(dz);
            let min_d = pr + cr;
            if d < min_d {
                let (nx, nz) = if d > 1e-5 {
                    (dx / d, dz / d)
                } else {
                    (1.0, 0.0)
                };
                c.stopped_timer = 1.6;
                let impact = (player_speed - c.speed).abs();
                self.events.push(TrafficEvent::PlayerBump {
                    car_id: c.id,
                    impact_speed: impact,
                });
                return Some((c.x + nx * min_d, c.z + nz * min_d, nx, nz, c.id));
            }
        }
        None
    }

    pub fn maganda_count(&self) -> usize {
        self.cars.iter().filter(|c| c.maganda).count()
    }

    /// Returns active signal world positions and states for rendering / minimap.
    pub fn signal_positions(&self) -> Vec<(Vec3, SignalState)> {
        self.signals
            .iter()
            .map(|sig| {
                let (x, z, _) = self.sample_pose(sig.s_stop, self.half_width + 1.2);
                (Vec3::new(x as f32, 0.0, z as f32), sig.state(self.time_sec, 0))
            })
            .collect()
    }

    pub fn phase_angle(&self) -> f64 {
        (self.time_sec / SIGNAL_PHASE).rem_euclid(1.0) * TAU
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p3ge_world::build_drive_oval_circuit;

    #[test]
    fn traffic_spawns_deterministically_and_runs_stress_benchmark() {
        let (wd, td) = build_drive_oval_circuit(true);
        let world = World::from_data(wd);
        let track = Track::from_data(td);

        let mut t1 = Traffic::from_track(&track, &world, 48, 0.25, 42);
        let t2 = Traffic::from_track(&track, &world, 48, 0.25, 42);
        assert_eq!(t1.cars.len(), 48);
        assert!(t1.maganda_count() > 0);
        for (a, b) in t1.cars.iter().zip(t2.cars.iter()) {
            assert_eq!(a.kind, b.kind);
            assert_eq!(a.maganda, b.maganda);
            assert!((a.s - b.s).abs() < 1e-9);
        }

        // 180 fixed ticks (3 seconds) of 48-car IDM + signals
        for _ in 0..180 {
            t1.step(1.0 / 60.0, &world, [125.0, 0.0, 0.0], 0.0);
        }
        assert!(t1.cars.iter().all(|c| c.x.is_finite() && c.z.is_finite() && c.speed >= 0.0));
    }

    #[test]
    fn signal_cycle_transitions_green_yellow_red() {
        let sig = SignalJunction {
            s_stop: 50.0,
            approaches: 2,
            offset: 0.0,
        };
        assert_eq!(sig.state(1.0, 0), SignalState::Green);
        assert_eq!(sig.state(9.0, 0), SignalState::Yellow);
        assert_eq!(sig.state(11.0, 0), SignalState::Red);
        assert_eq!(sig.state(13.0, 0), SignalState::Red);
        assert_eq!(sig.state(13.0, 1), SignalState::Green);
    }
}
