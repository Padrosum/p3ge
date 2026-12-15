//! Dynamic rigid-body props, impulse collision solver, raycasting, and trigger volumes.

use crate::spatial::SpatialHashGrid;
use p3ge_math::{Mat4, Quat, Vec3};
use p3ge_world::World;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RigidShape {
    Box { half_extents: Vec3 },
    Sphere { radius: f32 },
}

impl RigidShape {
    pub fn bounding_radius(self) -> f32 {
        match self {
            RigidShape::Box { half_extents } => half_extents.length(),
            RigidShape::Sphere { radius } => radius,
        }
    }

    pub fn support_y_offset(self) -> f32 {
        match self {
            RigidShape::Box { half_extents } => half_extents.y,
            RigidShape::Sphere { radius } => radius,
        }
    }
}

/// Dynamic 3D rigid body for crates, barrels, balls, and knockable props.
#[derive(Debug, Clone)]
pub struct RigidBody {
    pub id: u32,
    pub shape: RigidShape,
    pub pos: Vec3,
    pub vel: Vec3,
    pub rot: Quat,
    pub ang_vel: Vec3,
    pub mass: f32,
    pub restitution: f32,
    pub friction: f32,
    pub sleeping: bool,
    pub sleep_timer: f32,
}

impl RigidBody {
    pub fn new_box(id: u32, pos: Vec3, rot: Quat, half_extents: Vec3, mass: f32) -> Self {
        Self {
            id,
            shape: RigidShape::Box { half_extents },
            pos,
            vel: Vec3::ZERO,
            rot,
            ang_vel: Vec3::ZERO,
            mass: mass.max(0.1),
            restitution: 0.32,
            friction: 0.72,
            sleeping: true,
            sleep_timer: 0.0,
        }
    }

    pub fn new_sphere(id: u32, pos: Vec3, radius: f32, mass: f32) -> Self {
        Self {
            id,
            shape: RigidShape::Sphere {
                radius: radius.max(0.1),
            },
            pos,
            vel: Vec3::ZERO,
            rot: Quat::IDENTITY,
            ang_vel: Vec3::ZERO,
            mass: mass.max(0.1),
            restitution: 0.55,
            friction: 0.55,
            sleeping: true,
            sleep_timer: 0.0,
        }
    }

    pub fn wake(&mut self) {
        self.sleeping = false;
        self.sleep_timer = 0.0;
    }

    pub fn apply_impulse(&mut self, impulse: Vec3, torque_arm: Vec3) {
        self.wake();
        let inv_m = 1.0 / self.mass;
        self.vel += impulse * inv_m;
        let r_approx = self.shape.bounding_radius().max(0.25);
        let inv_i = 2.5 * inv_m / (r_approx * r_approx);
        self.ang_vel += torque_arm.cross(impulse) * inv_i;
    }

    pub fn model_matrix(&self) -> Mat4 {
        let scale = match self.shape {
            RigidShape::Box { half_extents } => half_extents * 2.0,
            RigidShape::Sphere { radius } => Vec3::splat(radius * 2.0),
        };
        Mat4::from_scale_rotation_translation(scale, self.rot, self.pos)
    }
}

/// Result of raycasting against dynamic rigid bodies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigidHit {
    pub id: u32,
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

/// Trigger volume event emitted on enter / stay / exit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerEvent {
    Enter(u32),
    Stay(u32),
    Exit(u32),
}

/// Trigger zone (box or sphere) for checkpoints, boost pads, and finish lines.
#[derive(Debug, Clone)]
pub struct TriggerVolume {
    pub id: u32,
    pub pos: Vec3,
    pub half_extents: Vec3,
    pub is_sphere: bool,
    pub inside: bool,
}

impl TriggerVolume {
    pub fn contains_sphere(&self, p: Vec3, r: f32) -> bool {
        if self.is_sphere {
            let tr = self.half_extents.x.max(0.1);
            self.pos.distance_squared(p) <= (tr + r) * (tr + r)
        } else {
            let d = (p - self.pos).abs();
            d.x <= self.half_extents.x + r
                && d.y <= self.half_extents.y + r
                && d.z <= self.half_extents.z + r
        }
    }
}

/// Feedback returned to a vehicle colliding with dynamic rigid bodies.
#[derive(Debug, Clone, Copy, Default)]
pub struct VehicleRigidFeedback {
    pub push_x: f64,
    pub push_z: f64,
    pub speed_scale: f64,
    pub hit_count: u32,
}

/// Container managing dynamic [`RigidBody`] instances and [`TriggerVolume`] zones.
#[derive(Debug, Default, Clone)]
pub struct RigidWorld {
    pub bodies: Vec<RigidBody>,
    pub triggers: Vec<TriggerVolume>,
    grid: SpatialHashGrid,
    query_scratch: Vec<u32>,
}

impl RigidWorld {
    pub fn clear(&mut self) {
        self.bodies.clear();
        self.triggers.clear();
    }

    pub fn add_body(&mut self, body: RigidBody) {
        self.bodies.push(body);
    }

    pub fn add_trigger(&mut self, trigger: TriggerVolume) {
        self.triggers.push(trigger);
    }

    pub fn get(&self, id: u32) -> Option<&RigidBody> {
        self.bodies.iter().find(|b| b.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut RigidBody> {
        self.bodies.iter_mut().find(|b| b.id == id)
    }

    /// Advances all awake rigid bodies with gravity, ground slope, world walls, and body-body impulses.
    pub fn step(&mut self, dt: f32, world: &mut World) {
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 || self.bodies.is_empty() {
            return;
        }
        const GRAVITY: f32 = 18.0;

        for b in &mut self.bodies {
            if b.sleeping {
                continue;
            }
            b.vel.y -= GRAVITY * dt;
            b.pos += b.vel * dt;

            let ang_speed = b.ang_vel.length();
            if ang_speed > 1e-4 {
                let dq = Quat::from_axis_angle(b.ang_vel / ang_speed, ang_speed * dt);
                b.rot = (dq * b.rot).normalize();
            }

            // Ground contact + slope slide
            let sample = world.ground_sample(b.pos.x as f64, b.pos.z as f64);
            let floor_y = sample.height as f32 + b.shape.support_y_offset();
            if b.pos.y <= floor_y {
                b.pos.y = floor_y;
                if b.vel.y < 0.0 {
                    let bounce = if b.vel.y < -1.8 { -b.vel.y * b.restitution } else { 0.0 };
                    b.vel.y = bounce;
                }
                let damp = (1.0 - b.friction * 5.5 * dt).clamp(0.0, 1.0);
                b.vel.x *= damp;
                b.vel.z *= damp;
                b.ang_vel *= (1.0 - 4.0 * dt).clamp(0.0, 1.0);
                // Rolling coupling for spheres / tumbling boxes
                if matches!(b.shape, RigidShape::Sphere { .. }) {
                    let r = b.shape.support_y_offset().max(0.1);
                    b.ang_vel.x = b.vel.z / r;
                    b.ang_vel.z = -b.vel.x / r;
                }
            } else {
                b.vel *= (1.0 - 0.15 * dt).clamp(0.0, 1.0);
                b.ang_vel *= (1.0 - 0.3 * dt).clamp(0.0, 1.0);
            }

            // World static wall collision
            let r_xz = b.shape.bounding_radius() as f64 * 0.72;
            if let Some(hit) = world.collide(b.pos.x as f64, b.pos.z as f64, r_xz) {
                b.pos.x = hit.x as f32;
                b.pos.z = hit.z as f32;
                let n = Vec3::new(hit.nx as f32, 0.0, hit.nz as f32);
                let vn = b.vel.dot(n);
                if vn < 0.0 {
                    b.vel -= n * ((1.0 + b.restitution) * vn);
                }
            }

            if b.pos.y <= floor_y + 0.03 && b.vel.length_squared() < 0.04 && b.ang_vel.length_squared() < 0.08 {
                b.sleep_timer += dt;
                if b.sleep_timer >= 0.45 {
                    b.vel = Vec3::ZERO;
                    b.ang_vel = Vec3::ZERO;
                    b.sleeping = true;
                }
            } else {
                b.sleep_timer = 0.0;
            }
        }

        // Body-body collision via SpatialHashGrid
        self.grid.clear();
        for (idx, b) in self.bodies.iter().enumerate() {
            self.grid.insert(
                idx as u32,
                f64::from(b.pos.x),
                f64::from(b.pos.z),
                f64::from(b.shape.bounding_radius()),
            );
        }

        let n = self.bodies.len();
        for i in 0..n {
            let (pi, ri, sleep_i) = {
                let b = &self.bodies[i];
                (b.pos, b.shape.bounding_radius() * 0.8, b.sleeping)
            };
            self.query_scratch.clear();
            self.grid.query(
                f64::from(pi.x),
                f64::from(pi.z),
                f64::from(ri),
                &mut self.query_scratch,
            );
            for k in 0..self.query_scratch.len() {
                let j = self.query_scratch[k] as usize;
                if j <= i || j >= n {
                    continue;
                }
                if sleep_i && self.bodies[j].sleeping {
                    continue;
                }
                let (left, right) = self.bodies.split_at_mut(j);
                let a = &mut left[i];
                let b = &mut right[0];
                let delta = b.pos - a.pos;
                let dist2 = delta.length_squared();
                let min_r = (a.shape.bounding_radius() + b.shape.bounding_radius()) * 0.72;
                if dist2 < min_r * min_r && dist2 > 1e-8 {
                    let dist = dist2.sqrt();
                    let normal = delta / dist;
                    let overlap = min_r - dist;
                    let inv_ma = 1.0 / a.mass;
                    let inv_mb = 1.0 / b.mass;
                    let inv_sum = inv_ma + inv_mb;

                    a.pos -= normal * (overlap * (inv_ma / inv_sum));
                    b.pos += normal * (overlap * (inv_mb / inv_sum));

                    let rel_v = b.vel - a.vel;
                    let vn = rel_v.dot(normal);
                    if vn < 0.0 {
                        let e = a.restitution.min(b.restitution);
                        let j_imp = -(1.0 + e) * vn / inv_sum;
                        let impulse = normal * j_imp;
                        a.apply_impulse(-impulse, Vec3::new(0.0, 0.25, 0.0));
                        b.apply_impulse(impulse, Vec3::new(0.0, 0.25, 0.0));
                    }
                }
            }
        }
    }

    /// Resolves collisions between a moving vehicle and all dynamic rigid bodies.
    pub fn collide_vehicle(
        &mut self,
        vx: f64,
        vy: f64,
        vz: f64,
        v_radius: f64,
        v_vx: f64,
        v_vz: f64,
    ) -> VehicleRigidFeedback {
        let mut fb = VehicleRigidFeedback {
            push_x: 0.0,
            push_z: 0.0,
            speed_scale: 1.0,
            hit_count: 0,
        };
        let v_pos = Vec3::new(vx as f32, vy as f32 + 0.65, vz as f32);
        let v_vel = Vec3::new(v_vx as f32, 0.0, v_vz as f32);
        let vr = v_radius as f32;

        for b in &mut self.bodies {
            let br = b.shape.bounding_radius() * 0.75;
            let delta = b.pos - v_pos;
            let horiz_d2 = delta.x * delta.x + delta.z * delta.z;
            let min_r = vr + br;
            if horiz_d2 < min_r * min_r && (delta.y.abs() < br + 1.2) {
                let dist = horiz_d2.sqrt().max(1e-4);
                let nx = delta.x / dist;
                let nz = delta.z / dist;
                let n = Vec3::new(nx, 0.0, nz);
                let push = min_r - dist;
                b.pos.x += nx * push * 0.85;
                b.pos.z += nz * push * 0.85;

                let rel_speed = (v_vel - b.vel).dot(n).max(2.5);
                let impulse = n * (rel_speed * b.mass * 1.35) + Vec3::new(0.0, rel_speed * 0.28 * b.mass, 0.0);
                b.apply_impulse(impulse, Vec3::new(-nz * 0.4, 0.35, nx * 0.4));

                let mass_ratio = (b.mass / (b.mass + 180.0)).clamp(0.02, 0.35) as f64;
                fb.push_x -= f64::from(nx * push) * mass_ratio;
                fb.push_z -= f64::from(nz * push) * mass_ratio;
                fb.speed_scale *= 1.0 - mass_ratio * 0.45;
                fb.hit_count += 1;
            }
        }
        fb
    }

    /// Casts a ray against all dynamic rigid bodies and returns the closest hit.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<RigidHit> {
        let dir = dir.normalize_or_zero();
        if dir.length_squared() < 0.5 {
            return None;
        }
        let mut best: Option<RigidHit> = None;
        for b in &self.bodies {
            let r = b.shape.bounding_radius();
            let oc = origin - b.pos;
            let b_dot = oc.dot(dir);
            let c = oc.dot(oc) - r * r;
            let disc = b_dot * b_dot - c;
            if disc < 0.0 {
                continue;
            }
            let t = -b_dot - disc.sqrt();
            if t >= 0.0 && t <= max_dist {
                if best.map_or(true, |cur| t < cur.distance) {
                    let pt = origin + dir * t;
                    let n = (pt - b.pos).normalize_or_zero();
                    best = Some(RigidHit {
                        id: b.id,
                        distance: t,
                        point: pt,
                        normal: n,
                    });
                }
            }
        }
        best
    }

    /// Evaluates trigger volumes against an actor sphere and appends Enter/Stay/Exit events.
    pub fn step_triggers(&mut self, actor_pos: Vec3, actor_radius: f32, out: &mut Vec<TriggerEvent>) {
        out.clear();
        for tr in &mut self.triggers {
            let now_in = tr.contains_sphere(actor_pos, actor_radius);
            match (tr.inside, now_in) {
                (false, true) => out.push(TriggerEvent::Enter(tr.id)),
                (true, true) => out.push(TriggerEvent::Stay(tr.id)),
                (true, false) => out.push(TriggerEvent::Exit(tr.id)),
                (false, false) => {}
            }
            tr.inside = now_in;
        }
    }
}
