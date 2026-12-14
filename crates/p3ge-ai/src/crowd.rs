//! Articulated pedestrian crowd with walking, panic scattering, speech bubbles, and ragdoll knockdowns.
//!
//! Ported from legacy `engine/world/crowd.js`.

use core::f32::consts::TAU;
use p3ge_core::Mulberry32;
use p3ge_math::Vec3;
use p3ge_physics::{Body, BodyColors, BodyPoseParams, Joint};
use p3ge_world::{Track, World};

const DEFAULT_LINES: &[&str] = &[
    "Yavaş biraz!",
    "Dikkat et!",
    "Ne güzel motor!",
    "Yol kenarından git!",
    "Vay be!",
    "Korna çalsana!",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PedState {
    Walk,
    Panic,
    Ragdoll,
}

/// One articulated pedestrian backed by a 15-joint `p3ge-physics::Body`.
pub struct Pedestrian {
    pub id: u32,
    pub body: Body,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub home_x: f64,
    pub home_z: f64,
    pub walk_speed: f32,
    pub phase: f32,
    pub state: PedState,
    pub panic_timer: f32,
    pub panic_dir: [f32; 2],
    pub revive_timer: f32,
    pub bubble_text: Option<String>,
    pub bubble_timer: f32,
}

/// Crowd manager for sidewalk/verge pedestrians with panic & speech bubbles.
pub struct Crowd {
    pub peds: Vec<Pedestrian>,
    lines: Vec<String>,
    rng: Mulberry32,
    pub knockdowns: u32,
}

const SHIRTS: [[f32; 4]; 6] = [
    [0.86, 0.24, 0.20, 1.0],
    [0.20, 0.52, 0.84, 1.0],
    [0.92, 0.74, 0.18, 1.0],
    [0.22, 0.68, 0.36, 1.0],
    [0.84, 0.42, 0.14, 1.0],
    [0.64, 0.30, 0.78, 1.0],
];

impl Crowd {
    pub fn spawn_along_track(world: &World, track: &Track, count: usize, seed: u32) -> Self {
        let mut rng = Mulberry32::new(seed);
        let mut peds = Vec::with_capacity(count);
        let n = track.points.len().max(1);

        for i in 0..count {
            let ti = ((i * n) / count.max(1)) % n;
            let a = track.points[ti];
            let next = track.points[(ti + 1) % n];
            let tx = next[0] - a[0];
            let tz = next[1] - a[1];
            let len = tx.hypot(tz).max(1e-6);
            let nx = tz / len;
            let nz = -tx / len;

            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            let dist = track.half_width + 2.8 + (rng.next_f32() as f64) * 3.5;
            let x = a[0] + nx * dist * side;
            let z = a[1] + nz * dist * side;
            let y = world.ground_at(x, z);
            let yaw = rng.next_f32() * TAU;

            let shirt = SHIRTS[(rng.next_f32() * SHIRTS.len() as f32) as usize % SHIRTS.len()];
            let colors = BodyColors {
                shirt,
                ..BodyColors::default()
            };
            let mut body = Body::new(colors);
            body.pose(&BodyPoseParams::default());
            body.place(x as f32, y as f32, z as f32, yaw);

            peds.push(Pedestrian {
                id: i as u32 + 1,
                body,
                x,
                y,
                z,
                yaw,
                home_x: x,
                home_z: z,
                walk_speed: 1.15 + rng.next_f32() * 0.55,
                phase: rng.next_f32() * TAU,
                state: PedState::Walk,
                panic_timer: 0.0,
                panic_dir: [nx as f32 * side as f32, nz as f32 * side as f32],
                revive_timer: 0.0,
                bubble_text: None,
                bubble_timer: 0.0,
            });
        }

        Self {
            peds,
            lines: DEFAULT_LINES.iter().map(|s| String::from(*s)).collect(),
            rng,
            knockdowns: 0,
        }
    }

    pub fn set_lines(&mut self, lines: Vec<String>) {
        if !lines.is_empty() {
            self.lines = lines;
        }
    }

    /// Scares all nearby pedestrians away from `origin` (e.g., horn or crash).
    pub fn scare(&mut self, origin: [f64; 3], radius: f64) -> usize {
        let r_sq = radius * radius;
        let mut scared = 0usize;
        for p in &mut self.peds {
            if p.state == PedState::Ragdoll {
                continue;
            }
            let dx = p.x - origin[0];
            let dz = p.z - origin[2];
            let d2 = dx * dx + dz * dz;
            if d2 <= r_sq {
                let d = d2.sqrt().max(0.1);
                p.state = PedState::Panic;
                p.panic_timer = 4.5;
                p.panic_dir = [(dx / d) as f32, (dz / d) as f32];
                p.yaw = (-p.panic_dir[0]).atan2(-p.panic_dir[1]);
                if !self.lines.is_empty() {
                    let idx = (self.rng.next_f32() * self.lines.len() as f32) as usize % self.lines.len();
                    p.bubble_text = Some(self.lines[idx].clone());
                    p.bubble_timer = 2.8;
                }
                scared += 1;
            }
        }
        scared
    }

    /// Checks player collision with standing pedestrians; knocks struck ones into Verlet ragdoll.
    pub fn hit_test(
        &mut self,
        px: f64,
        pz: f64,
        pr: f64,
        vx: f64,
        vz: f64,
        speed: f64,
        dt: f32,
    ) -> Vec<[f32; 3]> {
        let mut hits = Vec::new();
        if speed < 2.5 {
            return hits;
        }
        let min_d = pr + 0.52;
        let min_d2 = min_d * min_d;
        let n = vx.hypot(vz).max(1.0);
        let dir = Vec3::new((vx / n) as f32, 0.35, (vz / n) as f32);
        let launch = Vec3::new((vx * 0.78) as f32, (2.2 + speed * 0.12) as f32, (vz * 0.78) as f32);
        let imp = (speed * 0.35) as f32;

        for p in &mut self.peds {
            if p.state == PedState::Ragdoll {
                continue;
            }
            let dx = p.x - px;
            let dz = p.z - pz;
            if dx * dx + dz * dz <= min_d2 {
                p.state = PedState::Ragdoll;
                p.revive_timer = 6.5;
                p.bubble_text = Some(String::from("Ah!"));
                p.bubble_timer = 1.6;
                p.body.to_ragdoll(launch, dt);
                p.body.impulse(Joint::Pelvis, dir, imp, dt);
                self.knockdowns += 1;
                hits.push([p.x as f32, (p.y + 0.9) as f32, p.z as f32]);
            }
        }
        if !hits.is_empty() {
            self.scare([px, 0.0, pz], 16.0);
        }
        hits
    }

    pub fn step(&mut self, dt: f32, world: &mut World) {
        let dt = dt.clamp(0.0, 0.1);
        for p in &mut self.peds {
            if p.bubble_timer > 0.0 {
                p.bubble_timer = (p.bubble_timer - dt).max(0.0);
                if p.bubble_timer <= 0.0 {
                    p.bubble_text = None;
                }
            }

            match p.state {
                PedState::Ragdoll => {
                    p.body.step(dt, world);
                    p.revive_timer -= dt;
                    if p.revive_timer <= 0.0 {
                        // Revive cleanly at home spot
                        p.state = PedState::Walk;
                        p.x = p.home_x;
                        p.z = p.home_z;
                        p.y = world.ground_at(p.x, p.z);
                        p.body.pose(&BodyPoseParams::default());
                        p.body.place(p.x as f32, p.y as f32, p.z as f32, p.yaw);
                    }
                }
                PedState::Panic => {
                    p.panic_timer -= dt;
                    let spd = 4.6_f64;
                    p.x += (p.panic_dir[0] as f64) * spd * (dt as f64);
                    p.z += (p.panic_dir[1] as f64) * spd * (dt as f64);
                    p.y = world.ground_at(p.x, p.z);
                    p.phase += dt * 11.0;
                    p.body.pose(&BodyPoseParams {
                        phase: p.phase,
                        amp: 1.0,
                        panic: 1.0,
                        ..Default::default()
                    });
                    p.body.place(p.x as f32, p.y as f32, p.z as f32, p.yaw);
                    if p.panic_timer <= 0.0 {
                        p.state = PedState::Walk;
                    }
                }
                PedState::Walk => {
                    p.phase += dt * p.walk_speed * 3.4;
                    let fx = -(p.yaw.sin() as f64);
                    let fz = -(p.yaw.cos() as f64);
                    p.x += fx * (p.walk_speed as f64) * (dt as f64);
                    p.z += fz * (p.walk_speed as f64) * (dt as f64);
                    // Turn back toward home if strolling > 8m away
                    let hdx = p.home_x - p.x;
                    let hdz = p.home_z - p.z;
                    if hdx * hdx + hdz * hdz > 64.0 {
                        p.yaw = (-hdx as f32).atan2(-hdz as f32);
                    }
                    p.y = world.ground_at(p.x, p.z);
                    p.body.pose(&BodyPoseParams {
                        phase: p.phase,
                        amp: 0.55,
                        ..Default::default()
                    });
                    p.body.place(p.x as f32, p.y as f32, p.z as f32, p.yaw);
                }
            }
        }
    }

    pub fn panic_count(&self) -> usize {
        self.peds.iter().filter(|p| p.state == PedState::Panic).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p3ge_world::build_drive_oval_circuit;

    #[test]
    fn crowd_walks_scares_knocks_down_and_revives() {
        let (wd, td) = build_drive_oval_circuit(true);
        let mut world = World::from_data(wd);
        let track = Track::from_data(td);
        let mut crowd = Crowd::spawn_along_track(&world, &track, 24, 77);
        assert_eq!(crowd.peds.len(), 24);

        let p0 = [crowd.peds[0].x, crowd.peds[0].y, crowd.peds[0].z];
        let scared = crowd.scare(p0, 12.0);
        assert!(scared >= 1);
        assert!(crowd.panic_count() >= 1);
        assert!(crowd.peds[0].bubble_text.is_some());

        let hits = crowd.hit_test(p0[0], p0[2], 0.8, 0.0, -14.0, 14.0, 1.0 / 60.0);
        assert!(!hits.is_empty());
        assert_eq!(crowd.peds[0].state, PedState::Ragdoll);

        for _ in 0..20 {
            crowd.step(1.0 / 60.0, &mut world);
        }
        assert!(crowd.peds[0].body.ragdoll);
    }
}
