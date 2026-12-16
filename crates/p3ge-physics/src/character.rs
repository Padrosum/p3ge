//! Genre-agnostic capsule [`CharacterController`] for walking, sprinting, jumping,
//! curb/slope climbing, wall-sliding, and optional [`RigidWorld`] prop pushing.

use crate::rigidbody::RigidWorld;
use p3ge_math::Vec3;
use p3ge_world::World;

/// Tunable kinematic parameters for [`CharacterController`].
#[derive(Debug, Clone, Copy)]
pub struct CharacterConfig {
    pub radius: f32,
    pub height: f32,
    pub eye_height: f32,
    pub walk_speed: f32,
    pub sprint_speed: f32,
    pub jump_speed: f32,
    pub gravity: f32,
    pub ground_accel: f32,
    pub air_accel: f32,
    pub coyote_time: f32,
    pub jump_buffer_time: f32,
    pub max_step_height: f32,
}

impl Default for CharacterConfig {
    fn default() -> Self {
        Self {
            radius: 0.36,
            height: 1.75,
            eye_height: 1.62,
            walk_speed: 4.8,
            sprint_speed: 8.2,
            jump_speed: 6.8,
            gravity: 20.0,
            ground_accel: 34.0,
            air_accel: 10.0,
            coyote_time: 0.12,
            jump_buffer_time: 0.12,
            max_step_height: 0.45,
        }
    }
}

/// Per-step character movement intent (typically derived from `ActionMap` + `CameraRig`).
#[derive(Debug, Clone, Copy, Default)]
pub struct CharacterInput {
    /// Desired horizontal world direction on the XZ plane (length clamped to `<= 1.0`).
    pub move_dir: Vec3,
    /// True on the step/frame jump was pressed (buffered automatically).
    pub jump_pressed: bool,
    pub sprint: bool,
}

/// Kinematic capsule controller decoupled from vehicles.
#[derive(Debug, Clone)]
pub struct CharacterController {
    pub cfg: CharacterConfig,
    /// Feet position in world space.
    pub pos: Vec3,
    pub vel: Vec3,
    /// Facing yaw in radians (`0` faces `-Z`).
    pub yaw: f32,
    pub grounded: bool,
    pub is_sprinting: bool,
    pub on_curb: bool,
    coyote_timer: f32,
    jump_buffer_timer: f32,
}

impl Default for CharacterController {
    fn default() -> Self {
        Self::new(Vec3::ZERO, CharacterConfig::default())
    }
}

impl CharacterController {
    pub fn new(pos: Vec3, cfg: CharacterConfig) -> Self {
        Self {
            cfg,
            pos,
            vel: Vec3::ZERO,
            yaw: 0.0,
            grounded: true,
            is_sprinting: false,
            on_curb: false,
            coyote_timer: cfg.coyote_time,
            jump_buffer_timer: 0.0,
        }
    }

    pub fn reset(&mut self, pos: Vec3, yaw: f32) {
        self.pos = pos;
        self.vel = Vec3::ZERO;
        self.yaw = yaw;
        self.grounded = true;
        self.is_sprinting = false;
        self.coyote_timer = self.cfg.coyote_time;
        self.jump_buffer_timer = 0.0;
    }

    pub fn eye_position(&self) -> Vec3 {
        self.pos + Vec3::new(0.0, self.cfg.eye_height, 0.0)
    }

    pub fn center_position(&self) -> Vec3 {
        self.pos + Vec3::new(0.0, self.cfg.height * 0.5, 0.0)
    }

    pub fn horizontal_speed(&self) -> f32 {
        self.vel.x.hypot(self.vel.z)
    }

    /// Suggested animation state label for `AnimationStateMachine` integration.
    pub fn anim_state(&self) -> &'static str {
        if !self.grounded {
            if self.vel.y > 0.3 {
                "jump"
            } else {
                "fall"
            }
        } else {
            let spd = self.horizontal_speed();
            if spd > self.cfg.walk_speed * 1.15 {
                "run"
            } else if spd > 0.25 {
                "walk"
            } else {
                "idle"
            }
        }
    }

    /// Advances character physics by `dt` seconds against `world` and optional dynamic `rigid_world`.
    pub fn step(
        &mut self,
        dt: f32,
        input: CharacterInput,
        world: &mut World,
        rigid_world: Option<&mut RigidWorld>,
    ) {
        let dt = dt.clamp(1e-4, 0.05);

        // 1. Timers for coyote time & jump buffering
        if self.grounded {
            self.coyote_timer = self.cfg.coyote_time;
        } else {
            self.coyote_timer = (self.coyote_timer - dt).max(0.0);
        }
        if input.jump_pressed {
            self.jump_buffer_timer = self.cfg.jump_buffer_time;
        } else {
            self.jump_buffer_timer = (self.jump_buffer_timer - dt).max(0.0);
        }

        // 2. Desired horizontal velocity
        let mut wish = Vec3::new(input.move_dir.x, 0.0, input.move_dir.z);
        let wish_len = wish.length();
        if wish_len > 1.0 {
            wish /= wish_len;
        }
        self.is_sprinting = input.sprint && wish_len > 0.1;
        let max_speed = if self.is_sprinting {
            self.cfg.sprint_speed
        } else {
            self.cfg.walk_speed
        };
        let target_vx = wish.x * max_speed;
        let target_vz = wish.z * max_speed;

        let accel = if self.grounded {
            self.cfg.ground_accel
        } else {
            self.cfg.air_accel
        };
        let dv_max = accel * dt;
        let dvx = target_vx - self.vel.x;
        let dvz = target_vz - self.vel.z;
        let dv_len = dvx.hypot(dvz);
        if dv_len <= dv_max || dv_len < 1e-6 {
            self.vel.x = target_vx;
            self.vel.z = target_vz;
        } else {
            let s = dv_max / dv_len;
            self.vel.x += dvx * s;
            self.vel.z += dvz * s;
        }

        if wish_len > 0.08 {
            self.yaw = (-wish.x).atan2(-wish.z);
        }

        // 3. Buffered / coyote jump execution
        if self.jump_buffer_timer > 0.0 && self.coyote_timer > 0.0 {
            self.vel.y = self.cfg.jump_speed;
            self.grounded = false;
            self.coyote_timer = 0.0;
            self.jump_buffer_timer = 0.0;
        }

        // 4. Gravity & integration
        if !self.grounded {
            self.vel.y -= self.cfg.gravity * dt;
        }

        let next_x = self.pos.x + self.vel.x * dt;
        let next_z = self.pos.z + self.vel.z * dt;
        let next_y = self.pos.y + self.vel.y * dt;

        // 5. Static world wall / prop / tree / edge collision with wall-sliding
        self.pos.x = next_x;
        self.pos.z = next_z;
        if let Some(hit) = world.collide_bike(self.pos.x as f64, self.pos.z as f64, self.cfg.radius as f64) {
            self.pos.x = hit.x as f32;
            self.pos.z = hit.z as f32;
            let nx = hit.nx as f32;
            let nz = hit.nz as f32;
            let vn = self.vel.x * nx + self.vel.z * nz;
            if vn < 0.0 {
                self.vel.x -= vn * nx;
                self.vel.z -= vn * nz;
            }
        }

        // 6. Optional dynamic rigid prop pushing
        if let Some(rw) = rigid_world {
            let fb = rw.collide_vehicle(
                self.pos.x as f64,
                self.pos.y as f64,
                self.pos.z as f64,
                (self.cfg.radius + 0.15) as f64,
                self.vel.x as f64,
                self.vel.z as f64,
            );
            if fb.hit_count > 0 {
                let s = fb.speed_scale as f32;
                self.vel.x *= s;
                self.vel.z *= s;
            }
        }

        // 7. Ground / curb / slope resolution
        let gs = world.ground_sample(self.pos.x as f64, self.pos.z as f64);
        let gy = gs.height as f32;
        self.on_curb = gs.on_curb;

        if self.vel.y <= 0.0 && next_y <= gy + if self.grounded { self.cfg.max_step_height } else { 0.04 } {
            if next_y <= gy || self.grounded {
                self.pos.y = gy;
                self.vel.y = 0.0;
                self.grounded = true;
            } else {
                self.pos.y = next_y;
                self.grounded = false;
            }
        } else {
            self.pos.y = next_y;
            if self.pos.y <= gy {
                self.pos.y = gy;
                self.vel.y = 0.0;
                self.grounded = true;
            } else {
                self.grounded = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p3ge_world::{RoundedRect, WorldData, CURB_HEIGHT};

    #[test]
    fn character_walks_sprints_jumps_and_lands() {
        let mut world = World::default();
        let mut cc = CharacterController::default();

        // Walk forward (-Z)
        for _ in 0..30 {
            cc.step(
                1.0 / 60.0,
                CharacterInput {
                    move_dir: Vec3::NEG_Z,
                    jump_pressed: false,
                    sprint: false,
                },
                &mut world,
                None,
            );
        }
        assert!(cc.pos.z < -1.5);
        assert_eq!(cc.anim_state(), "walk");

        // Jump + sprint
        cc.step(
            1.0 / 60.0,
            CharacterInput {
                move_dir: Vec3::NEG_Z,
                jump_pressed: true,
                sprint: true,
            },
            &mut world,
            None,
        );
        assert!(!cc.grounded);
        assert_eq!(cc.anim_state(), "jump");

        let mut max_y = cc.pos.y;
        for _ in 0..90 {
            cc.step(
                1.0 / 60.0,
                CharacterInput {
                    move_dir: Vec3::NEG_Z,
                    jump_pressed: false,
                    sprint: true,
                },
                &mut world,
                None,
            );
            max_y = max_y.max(cc.pos.y);
        }
        assert!(max_y > 0.9, "character did not reach jump apex: max_y={max_y}");
        assert!(cc.grounded, "character should land back on ground");
        assert_eq!(cc.anim_state(), "run");
    }

    #[test]
    fn character_climbs_curb_and_slides_along_wall() {
        let mut world = World::from_data(WorldData {
            solids: vec![RoundedRect::from_bounds(-10.0, -6.0, 10.0, -2.0)],
            solid_curb: vec![true],
            walls: vec![RoundedRect::from_bounds(-10.0, -10.0, 10.0, -6.0)],
            ..Default::default()
        });
        let mut cc = CharacterController::new(Vec3::new(0.0, 0.0, 0.0), CharacterConfig::default());

        // Walk diagonally toward curb and wall
        let diag = Vec3::new(0.6, 0.0, -1.0).normalize();
        let mut climbed_curb = false;
        for _ in 0..180 {
            cc.step(
                1.0 / 60.0,
                CharacterInput {
                    move_dir: diag,
                    jump_pressed: false,
                    sprint: false,
                },
                &mut world,
                None,
            );
            if cc.on_curb && (cc.pos.y - CURB_HEIGHT as f32).abs() < 0.02 {
                climbed_curb = true;
            }
        }
        assert!(climbed_curb, "character should smoothly step up +0.15m curb");
        assert!(cc.pos.z >= -6.0 + cc.cfg.radius - 0.05, "character tunneled into wall: z={}", cc.pos.z);
        assert!(cc.pos.x > 1.5, "character should slide along wall in +X: x={}", cc.pos.x);
    }
}
