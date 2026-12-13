//! 15-joint articulated human body: procedural live pose + Verlet ragdoll + 10-capsule raycast.
//!
//! Exact Rust port of `engine/physics/body.js`.

use crate::spatial::{ray_capsule, DebugShape, PhysicsDebugDraw};
use core::f32::consts::PI;
use p3ge_math::{Mat4, Vec3};
use p3ge_world::{HitKind, World};

/// 15 anatomical joints matching `engine/physics/body.js` `J`.
#[repr(usize)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Joint {
    Head = 0,
    Neck = 1,
    Pelvis = 2,
    LShoulder = 3,
    RShoulder = 4,
    LElbow = 5,
    RElbow = 6,
    LHand = 7,
    RHand = 8,
    LHip = 9,
    RHip = 10,
    LKnee = 11,
    RKnee = 12,
    LFoot = 13,
    RFoot = 14,
}

pub const JOINT_COUNT: usize = 15;

const THIGH: f32 = 0.45;
const SHIN: f32 = 0.45;
const UPPER_ARM: f32 = 0.29;
const FORE_ARM: f32 = 0.27;

/// Structural bones + cross-bracing sticks preserving torso rigidity.
const STICKS: [(usize, usize); 22] = [
    (0, 1),
    (1, 2),
    (1, 3),
    (1, 4),
    (3, 4),
    (2, 9),
    (2, 10),
    (9, 10),
    (3, 9),
    (4, 10),
    (3, 10),
    (4, 9),
    (0, 3),
    (0, 4),
    (3, 5),
    (5, 7),
    (4, 6),
    (6, 8),
    (9, 11),
    (11, 13),
    (10, 12),
    (12, 14),
];

/// Push-only minimum distance constraints preventing joint collapse.
const MINS: [(usize, usize, f32); 7] = [
    (9, 13, 0.50),
    (10, 14, 0.50),
    (3, 7, 0.22),
    (4, 8, 0.22),
    (0, 2, 0.55),
    (13, 14, 0.12),
    (11, 12, 0.14),
];

const RADIUS: [f32; JOINT_COUNT] = [
    0.13, // Head
    0.10, // Neck
    0.12, // Pelvis
    0.07, 0.07, 0.07, 0.07, 0.07, 0.07, 0.07, 0.07, 0.07, 0.07, 0.07, 0.07,
];

/// Procedural live pose inputs (`body.js` `Body.pose(s)`).
#[derive(Debug, Clone, Copy, Default)]
pub struct BodyPoseParams {
    pub phase: f32,
    pub amp: f32,
    pub aim: f32,
    pub panic: f32,
    pub lean: f32,
    pub flinch: f32,
    pub time: f32,
}

/// Visual color palette for a procedural mannequin/pedestrian body.
#[derive(Debug, Clone, Copy)]
pub struct BodyColors {
    pub shirt: [f32; 4],
    pub pants: [f32; 4],
    pub skin: [f32; 4],
    pub hair: [f32; 4],
    pub hat: Option<[f32; 4]>,
    pub has_gun: bool,
}

impl Default for BodyColors {
    fn default() -> Self {
        Self {
            shirt: [0.94, 0.69, 0.13, 1.0], // crash dummy amber
            pants: [0.16, 0.16, 0.19, 1.0],
            skin: [0.88, 0.69, 0.56, 1.0],
            hair: [0.16, 0.11, 0.09, 1.0],
            hat: None,
            has_gun: false,
        }
    }
}

/// Hit region returned by [`Body::hit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyPart {
    Head,
    Torso,
    Limb,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyHit {
    pub t: f32,
    pub part: BodyPart,
    pub joint: Joint,
}

/// Renderable primitive transform for one limb/part of [`Body`].
#[derive(Debug, Clone, Copy)]
pub struct BodyLimbDraw {
    pub shape: DebugShape,
    pub model: Mat4,
    pub color: [f32; 4],
    pub roughness: f32,
}

/// 15-joint articulated human body (`engine/physics/body.js`).
#[derive(Debug, Clone)]
pub struct Body {
    pub p: [Vec3; JOINT_COUNT],
    pub prev: [Vec3; JOINT_COUNT],
    pub local: [Vec3; JOINT_COUNT],
    rest: [f32; 22],
    pub colors: BodyColors,
    pub ragdoll: bool,
    pub sleeping: bool,
    pub still: f32,
    pub age: f32,
}

impl Body {
    pub fn new(colors: BodyColors) -> Self {
        let mut body = Self {
            p: [Vec3::ZERO; JOINT_COUNT],
            prev: [Vec3::ZERO; JOINT_COUNT],
            local: [Vec3::ZERO; JOINT_COUNT],
            rest: [0.0; 22],
            colors,
            ragdoll: false,
            sleeping: false,
            still: 0.0,
            age: 0.0,
        };
        body.pose(&BodyPoseParams::default());
        body
    }

    pub fn joint(&self, j: Joint) -> Vec3 {
        self.p[j as usize]
    }

    /// Computes procedural local-space joint positions (`+Y` up, `-Z` forward, `+X` right).
    pub fn pose(&mut self, s: &BodyPoseParams) {
        let amp = s.amp;
        let ph = s.phase;

        let mut legs = [(0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32); 2];
        let mut reach = 0.0_f32;
        for (idx, &(side, off)) in [(-1.0_f32, 0.0_f32), (1.0_f32, PI)].iter().enumerate() {
            let p = ph + off;
            let a = p.sin() * 0.6 * amp;
            let bend = p.cos().max(0.0) * 1.1 * amp + 0.06;
            let knee_y = -THIGH * a.cos();
            let knee_z = -THIGH * a.sin();
            let foot_y = knee_y - SHIN * (a - bend).cos();
            let foot_z = knee_z - SHIN * (a - bend).sin();
            reach = reach.max(-foot_y);
            legs[idx] = (side, knee_y, knee_z, foot_y, foot_z);
        }

        let bob = ph.sin().abs() * 0.035 * amp;
        let py = reach + 0.08 - bob * 0.5;
        let lean = s.lean + amp * 0.12 - s.flinch * 0.5;
        let up = |l: f32| Vec3::new(0.0, l * lean.cos(), -l * lean.sin());

        self.local[Joint::Pelvis as usize] = Vec3::new(0.0, py, 0.0);
        let n = up(0.52);
        self.local[Joint::Neck as usize] = Vec3::new(0.0, py + n.y, n.z);
        let h = up(0.71);
        self.local[Joint::Head as usize] = Vec3::new(0.0, py + h.y, h.z);
        let sh = up(0.47);
        self.local[Joint::LShoulder as usize] = Vec3::new(-0.2, py + sh.y, sh.z);
        self.local[Joint::RShoulder as usize] = Vec3::new(0.2, py + sh.y, sh.z);

        for (side, ky, kz, fy, fz) in legs {
            let (hip, knee, foot) = if side < 0.0 {
                (Joint::LHip, Joint::LKnee, Joint::LFoot)
            } else {
                (Joint::RHip, Joint::RKnee, Joint::RFoot)
            };
            self.local[hip as usize] = Vec3::new(side * 0.1, py - 0.03, 0.0);
            self.local[knee as usize] = Vec3::new(side * 0.1, py - 0.03 + ky, kz);
            self.local[foot as usize] = Vec3::new(side * 0.1, py - 0.03 + fy, fz);
        }

        let aim = s.aim;
        let panic = s.panic;
        let t = s.time;
        for &(side, off) in &[(-1.0_f32, PI), (1.0_f32, 0.0_f32)] {
            let (sh_j, el_j, ha_j) = if side < 0.0 {
                (Joint::LShoulder, Joint::LElbow, Joint::LHand)
            } else {
                (Joint::RShoulder, Joint::RElbow, Joint::RHand)
            };
            let sv = self.local[sh_j as usize];
            let a = -(ph + off).sin() * 0.55 * amp;
            let mut e = Vec3::new(sv.x + side * 0.03, sv.y - UPPER_ARM * a.cos(), sv.z - UPPER_ARM * a.sin());
            let fa = a + 0.25 + 0.5 * amp;
            let mut h_pos = Vec3::new(e.x, e.y - FORE_ARM * fa.cos(), e.z - FORE_ARM * fa.sin());

            if aim > 0.0 {
                let target_h = Vec3::new(if side < 0.0 { 0.03 } else { 0.07 }, sv.y - 0.02, sv.z - 0.5);
                let target_e = Vec3::new(sv.x + side * 0.06, sv.y - 0.16, sv.z - 0.24);
                h_pos = h_pos.lerp(target_h, aim);
                e = e.lerp(target_e, aim);
            }
            if panic > 0.0 {
                let w = (t * 13.0 + off).sin() * 0.1;
                let target_h = Vec3::new(sv.x + side * 0.18 + w, sv.y + 0.42, sv.z - 0.05);
                let target_e = Vec3::new(sv.x + side * 0.22, sv.y + 0.12, sv.z);
                h_pos = h_pos.lerp(target_h, panic);
                e = e.lerp(target_e, panic);
            }
            self.local[el_j as usize] = e;
            self.local[ha_j as usize] = h_pos;
        }
    }

    /// Places the posed body into world space at `(x, y, z)` facing `yaw`.
    pub fn place(&mut self, x: f32, y: f32, z: f32, yaw: f32) {
        let (s, c) = yaw.sin_cos();
        for j in 0..JOINT_COUNT {
            let l = self.local[j];
            self.p[j] = Vec3::new(x + l.x * c + l.z * s, y + l.y, z - l.x * s + l.z * c);
        }
    }

    /// Transitions the body from procedural pose into Verlet ragdoll with initial velocity `vel`.
    pub fn to_ragdoll(&mut self, vel: Vec3, dt: f32) {
        self.ragdoll = true;
        self.sleeping = false;
        self.still = 0.0;
        self.age = 0.0;
        for j in 0..JOINT_COUNT {
            self.prev[j] = self.p[j] - vel * dt;
        }
        for (k, &(a, b)) in STICKS.iter().enumerate() {
            self.rest[k] = self.p[a].distance(self.p[b]);
        }
    }

    /// Applies an impact impulse centered on `joint` and decaying across the body.
    pub fn impulse(&mut self, joint: Joint, dir: Vec3, power: f32, dt: f32) {
        if !self.ragdoll {
            return;
        }
        self.sleeping = false;
        self.still = 0.0;
        let center = self.p[joint as usize];
        for k in 0..JOINT_COUNT {
            let d = self.p[k].distance(center);
            let w = if k == joint as usize {
                1.0
            } else {
                (0.75 - d * 0.6).max(0.25)
            };
            self.prev[k] -= dir * (power * w * dt);
        }
    }

    /// Advances Verlet ragdoll physics by one fixed step `dt` against `world`.
    pub fn step(&mut self, dt: f32, world: &mut World) {
        if !self.ragdoll || self.sleeping {
            return;
        }
        self.age += dt;
        let g = -9.8 * dt * dt;
        let mut motion = 0.0_f32;
        for j in 0..JOINT_COUNT {
            let vel = (self.p[j] - self.prev[j]) * 0.993;
            self.prev[j] = self.p[j];
            self.p[j] += vel + Vec3::new(0.0, g, 0.0);
            motion += vel.x.abs() + vel.y.abs() + vel.z.abs();
        }

        for _it in 0..10 {
            for (k, &(a, b)) in STICKS.iter().enumerate() {
                self.solve(a, b, self.rest[k], false);
            }
            for &(a, b, min_len) in &MINS {
                self.solve(a, b, min_len, true);
            }
            for j in 0..JOINT_COUNT {
                let r = RADIUS[j];
                let gy = world.ground_at(f64::from(self.p[j].x), f64::from(self.p[j].z)) as f32 + r;
                if self.p[j].y < gy {
                    self.p[j].y = gy;
                    self.prev[j].x += (self.p[j].x - self.prev[j].x) * 0.45;
                    self.prev[j].z += (self.p[j].z - self.prev[j].z) * 0.45;
                    if self.prev[j].y > self.p[j].y {
                        self.prev[j].y = self.p[j].y + (self.p[j].y - self.prev[j].y) * 0.2;
                    }
                }
                if self.p[j].y < 4.0 {
                    if let Some(hit) =
                        world.collide_bike(f64::from(self.p[j].x), f64::from(self.p[j].z), f64::from(r))
                    {
                        if hit.kind != HitKind::Edge {
                            self.p[j].x = hit.x as f32;
                            self.p[j].z = hit.z as f32;
                        }
                    }
                }
            }
        }

        self.still = if motion < 0.004 * (JOINT_COUNT as f32) {
            self.still + dt
        } else {
            0.0
        };
        if self.still > 0.8 && self.age > 1.0 {
            self.sleeping = true;
        }
    }

    fn solve(&mut self, a: usize, b: usize, len: f32, only_push: bool) {
        let diff = self.p[b] - self.p[a];
        let d = diff.length().max(1e-6);
        if only_push && d >= len {
            return;
        }
        let corr = diff * (((d - len) / d) * 0.5);
        self.p[a] += corr;
        self.p[b] -= corr;
    }

    /// 10-capsule ray intersection matching `body.js` `Body.hit(o, d, maxT)`.
    pub fn hit(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<BodyHit> {
        let pel = self.p[Joint::Pelvis as usize] - origin;
        let along = pel.dot(dir);
        if along < -1.5 || along > max_t + 1.5 {
            return None;
        }
        let perp = (pel - dir * along).length();
        if perp > 1.4 {
            return None;
        }

        let capsules = [
            (Joint::Head, Joint::Head, 0.15, BodyPart::Head, Joint::Head),
            (Joint::Neck, Joint::Pelvis, 0.20, BodyPart::Torso, Joint::Neck),
            (Joint::LShoulder, Joint::LElbow, 0.08, BodyPart::Limb, Joint::LElbow),
            (Joint::LElbow, Joint::LHand, 0.07, BodyPart::Limb, Joint::LHand),
            (Joint::RShoulder, Joint::RElbow, 0.08, BodyPart::Limb, Joint::RElbow),
            (Joint::RElbow, Joint::RHand, 0.07, BodyPart::Limb, Joint::RHand),
            (Joint::LHip, Joint::LKnee, 0.09, BodyPart::Limb, Joint::LKnee),
            (Joint::LKnee, Joint::LFoot, 0.08, BodyPart::Limb, Joint::LFoot),
            (Joint::RHip, Joint::RKnee, 0.09, BodyPart::Limb, Joint::RKnee),
            (Joint::RKnee, Joint::RFoot, 0.08, BodyPart::Limb, Joint::RFoot),
        ];

        let mut best: Option<BodyHit> = None;
        for (a, b, r, part, joint) in capsules {
            if let Some(t) = ray_capsule(origin, dir, max_t, self.p[a as usize], self.p[b as usize], r) {
                if best.map_or(true, |cur| t < cur.t) {
                    best = Some(BodyHit { t, part, joint });
                }
            }
        }
        best
    }

    /// Builds renderable limb/head/shoe transforms matching `body.js` `Body.render()`.
    pub fn limb_draws(&self, out: &mut Vec<BodyLimbDraw>) {
        let mut side = self.p[Joint::RShoulder as usize] - self.p[Joint::LShoulder as usize];
        if side.length_squared() < 1e-6 {
            side = Vec3::X;
        } else {
            side = side.normalize();
        }

        let parts = [
            (Joint::Pelvis, Joint::Neck, 0.40, 0.23, self.colors.shirt, 0.05),
            (Joint::LShoulder, Joint::LElbow, 0.11, 0.11, self.colors.shirt, 0.03),
            (Joint::RShoulder, Joint::RElbow, 0.11, 0.11, self.colors.shirt, 0.03),
            (Joint::LElbow, Joint::LHand, 0.09, 0.09, self.colors.skin, 0.03),
            (Joint::RElbow, Joint::RHand, 0.09, 0.09, self.colors.skin, 0.03),
            (Joint::LHip, Joint::LKnee, 0.15, 0.15, self.colors.pants, 0.03),
            (Joint::RHip, Joint::RKnee, 0.15, 0.15, self.colors.pants, 0.03),
            (Joint::LKnee, Joint::LFoot, 0.12, 0.12, self.colors.pants, 0.03),
            (Joint::RKnee, Joint::RFoot, 0.12, 0.12, self.colors.pants, 0.03),
        ];

        for (ja, jb, w, d, color, pad) in parts {
            let a = self.p[ja as usize];
            let b = self.p[jb as usize];
            let y_vec = b - a;
            let len = y_vec.length() + pad;
            let y = y_vec.normalize_or_zero();
            let mut x = side - y * side.dot(y);
            if x.length_squared() < 1e-6 {
                x = Vec3::X;
            } else {
                x = x.normalize();
            }
            let z = x.cross(y);
            let mid = (a + b) * 0.5;
            let model = Mat4::from_cols(
                (x * w).extend(0.0),
                (y * len).extend(0.0),
                (z * d).extend(0.0),
                mid.extend(1.0),
            );
            out.push(BodyLimbDraw {
                shape: DebugShape::Box,
                model,
                color,
                roughness: 0.75,
            });
        }

        // Head & hair spheres
        let head = self.p[Joint::Head as usize];
        let neck = self.p[Joint::Neck as usize];
        let y = (head - neck).normalize_or_zero();
        let x = (side - y * side.dot(y)).normalize_or_zero();
        let z = x.cross(y);
        let head_mat = Mat4::from_cols(
            (x * 0.12).extend(0.0),
            (y * 0.14).extend(0.0),
            (z * 0.13).extend(0.0),
            head.extend(1.0),
        );
        out.push(BodyLimbDraw {
            shape: DebugShape::Sphere,
            model: head_mat,
            color: self.colors.skin,
            roughness: 0.60,
        });

        let hair_pos = head + y * 0.035 + z * 0.02;
        let hair_mat = Mat4::from_cols(
            (x * 0.128).extend(0.0),
            (y * 0.12).extend(0.0),
            (z * 0.13).extend(0.0),
            hair_pos.extend(1.0),
        );
        out.push(BodyLimbDraw {
            shape: DebugShape::Sphere,
            model: hair_mat,
            color: self.colors.hair,
            roughness: 0.90,
        });

        if let Some(hat_col) = self.colors.hat {
            let hp = head + y * 0.12;
            let hat_mat = Mat4::from_cols(
                (x * 0.30).extend(0.0),
                (y * 0.08).extend(0.0),
                (z * 0.32).extend(0.0),
                hp.extend(1.0),
            );
            out.push(BodyLimbDraw {
                shape: DebugShape::Box,
                model: hat_mat,
                color: hat_col,
                roughness: 0.50,
            });
        }

        // Shoes
        let fwd = side.cross(Vec3::Y).normalize_or_zero();
        for jf in [Joint::LFoot, Joint::RFoot] {
            let mut pos = self.p[jf as usize] + fwd * 0.06;
            pos.y -= 0.02;
            let shoe_mat = Mat4::from_cols(
                (side * 0.11).extend(0.0),
                (Vec3::Y * 0.08).extend(0.0),
                (fwd * 0.26).extend(0.0),
                pos.extend(1.0),
            );
            out.push(BodyLimbDraw {
                shape: DebugShape::Box,
                model: shoe_mat,
                color: [0.08, 0.08, 0.09, 1.0],
                roughness: 0.60,
            });
        }
    }

    pub fn emit_debug(&self, dbg: &mut PhysicsDebugDraw) {
        if !dbg.enabled {
            return;
        }
        let col = if self.ragdoll {
            [0.98, 0.32, 0.18, 1.0]
        } else {
            [0.25, 0.88, 0.45, 1.0]
        };
        for &(a, b) in &STICKS {
            dbg.push_segment(self.p[a], self.p[b], 0.022, col);
        }
        for j in 0..JOINT_COUNT {
            dbg.push_sphere(self.p[j], 0.035, [0.98, 0.85, 0.20, 1.0]);
        }
    }
}
