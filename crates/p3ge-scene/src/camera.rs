//! Rust port of P3GE's `ChaseCamera` (`engine/camera/chase-camera.js`).
//!
//! Supports all three P3GE camera modes:
//! - [`CameraMode::Orbit`]: Garage / showcase orbit with user drag override and zoom.
//! - [`CameraMode::Chase`]: Speed-reactive follow camera with free-look, 2.5s auto-recenter,
//!   wheelie side offset, ground height floor, and optional world ray-clamp.
//! - [`CameraMode::Target`]: Slow orbit around a fixed/ragdoll world point.

use p3ge_math::{wrap_angle, Vec3};

const FREE_PITCH_MIN: f32 = -0.28;
const FREE_PITCH_MAX: f32 = 0.95;
const FREE_ZOOM_MIN: f32 = 0.55;
const FREE_ZOOM_MAX: f32 = 2.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraMode {
    Orbit,
    Chase,
    Target,
}

impl CameraMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Orbit => "orbit",
            Self::Chase => "chase",
            Self::Target => "target",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "orbit" => Some(Self::Orbit),
            "chase" => Some(Self::Chase),
            "target" => Some(Self::Target),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Orbit => Self::Chase,
            Self::Chase => Self::Target,
            Self::Target => Self::Orbit,
        }
    }
}

/// Target kinematic state tracked by [`ChaseCamera`].
#[derive(Debug, Clone, Copy)]
pub struct CameraTarget {
    pub position: Vec3,
    pub yaw: f32,
    pub speed: f32,
    pub pitch: f32,
    pub is_car: bool,
}

impl Default for CameraTarget {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            yaw: 0.0,
            speed: 0.0,
            pitch: 0.0,
            is_car: false,
        }
    }
}

/// Evaluated camera pose and vertical FOV for rendering.
#[derive(Debug, Clone, Copy)]
pub struct CameraFrame {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov_y_rad: f32,
}

/// Stateful P3GE chase / orbit / target camera.
#[derive(Debug, Clone)]
pub struct ChaseCamera {
    pub mode: CameraMode,
    pub mobile: bool,
    pub base_fov_deg: f32,
    pub portrait_fov_deg: f32,
    pub pos: Vec3,
    pub look: Vec3,
    pub yaw: f32,
    pub orbit_angle: f32,
    pub orbit_pitch: f32,
    pub free_yaw: f32,
    pub free_pitch: f32,
    pub free_zoom: f32,
    pub free_idle_sec: f32,
    pub dragging: bool,
    pub shake_phase: f32,
    pub kick_amount: f32,
    pub wheelie_cam: f32,
    pub fov_deg: f32,
    initialized: bool,
}

impl Default for ChaseCamera {
    fn default() -> Self {
        Self::new(CameraMode::Orbit, false)
    }
}

impl ChaseCamera {
    pub fn new(mode: CameraMode, mobile: bool) -> Self {
        Self {
            mode,
            mobile,
            base_fov_deg: 56.0,
            portrait_fov_deg: 74.0,
            pos: Vec3::new(3.0, 1.8, 3.6),
            look: Vec3::new(0.0, 0.85, 0.0),
            yaw: 0.0,
            orbit_angle: 0.65,
            orbit_pitch: 0.20,
            free_yaw: 0.0,
            free_pitch: 0.0,
            free_zoom: 1.0,
            free_idle_sec: 99.0,
            dragging: false,
            shake_phase: 0.0,
            kick_amount: 0.0,
            wheelie_cam: 0.0,
            fov_deg: 48.0,
            initialized: false,
        }
    }

    pub fn set_mode(&mut self, mode: CameraMode) {
        if self.mode != mode {
            self.mode = mode;
            self.free_idle_sec = 0.0;
        }
    }

    pub fn kick(&mut self, amount: f32) {
        self.kick_amount = self.kick_amount.max(amount);
    }

    pub fn reset(&mut self) {
        self.orbit_angle = 0.65;
        self.orbit_pitch = 0.20;
        self.free_yaw = 0.0;
        self.free_pitch = 0.0;
        self.free_zoom = 1.0;
        self.free_idle_sec = 99.0;
    }

    pub fn set_dragging(&mut self, dragging: bool) {
        self.dragging = dragging;
        if dragging {
            self.free_idle_sec = 0.0;
        }
    }

    /// Feeds pointer drag delta in CSS pixels (matching `chase-camera.js`).
    pub fn on_drag(&mut self, dx: f32, dy: f32, viewport_min_dim: f32) {
        self.free_idle_sec = 0.0;
        let k = 2.6 / viewport_min_dim.max(240.0);
        match self.mode {
            CameraMode::Orbit => {
                self.orbit_angle -= dx * 0.008;
                self.orbit_pitch = (self.orbit_pitch + dy * 0.005).clamp(-0.08, 0.95);
            }
            CameraMode::Chase | CameraMode::Target => {
                self.free_yaw = wrap_angle(self.free_yaw - dx * k);
                self.free_pitch = (self.free_pitch + dy * k * 0.8).clamp(FREE_PITCH_MIN, FREE_PITCH_MAX);
            }
        }
    }

    /// Feeds wheel delta (positive zooms out, negative zooms in).
    pub fn on_zoom_wheel(&mut self, delta_y: f32) {
        let clamped = delta_y.clamp(-140.0, 140.0);
        self.free_zoom = (self.free_zoom * (clamped * 0.0012).exp()).clamp(FREE_ZOOM_MIN, FREE_ZOOM_MAX);
        self.free_idle_sec = 0.0;
    }

    /// Updates camera state over `dt` seconds and returns the evaluated [`CameraFrame`].
    pub fn update<G, C>(
        &mut self,
        dt: f32,
        target: CameraTarget,
        viewport_aspect: f32,
        snap: bool,
        ground_at: G,
        clamp_ray: Option<C>,
    ) -> CameraFrame
    where
        G: Fn(f32, f32) -> f32,
        C: Fn(f32, f32, f32, f32, f32) -> f32,
    {
        let snap = snap || !self.initialized;
        self.initialized = true;

        let base_fov = if viewport_aspect < 1.0 {
            self.portrait_fov_deg
        } else {
            self.base_fov_deg
        };

        let p = target.position;
        let gy = ground_at(p.x, p.z);

        match self.mode {
            CameraMode::Target => {
                if !self.dragging {
                    self.yaw = wrap_angle(self.yaw + dt * 0.25);
                }
                let ang = self.yaw + self.free_yaw;
                let r = 5.5 * self.free_zoom;
                let mut desired = Vec3::new(
                    p.x + ang.sin() * r,
                    (gy + 1.4).max(p.y + 2.2 + self.free_pitch * 2.5),
                    p.z + ang.cos() * r,
                );
                if let Some(ref clamp) = clamp_ray {
                    let kc = clamp(p.x, p.z, desired.x, desired.z, desired.y);
                    if kc < 1.0 {
                        desired.x = p.x + (desired.x - p.x) * kc;
                        desired.z = p.z + (desired.z - p.z) * kc;
                    }
                }
                let kp = if snap { 1.0 } else { 1.0 - (-dt * 3.0).exp() };
                let kl = if snap { 1.0 } else { 1.0 - (-dt * 6.0).exp() };
                self.pos = self.pos.lerp(desired, kp);
                self.look = self.look.lerp(Vec3::new(p.x, p.y + 0.55, p.z), kl);
                self.kick_amount *= (-dt * 6.0).exp();
                self.shake_phase += dt * 30.0;
                self.fov_deg += (base_fov - self.fov_deg) * if snap { 1.0 } else { (dt * 3.0).min(1.0) };
                let mut eye = self.pos;
                eye.y += (self.shake_phase * 1.3).sin() * self.kick_amount * 0.08;
                CameraFrame {
                    eye,
                    target: self.look,
                    fov_y_rad: self.fov_deg.to_radians(),
                }
            }
            CameraMode::Orbit => {
                if !self.dragging {
                    self.orbit_angle = wrap_angle(self.orbit_angle + dt * 0.22);
                }
                let r = (if self.mobile { 3.9 } else { 4.2 })
                    * (if target.is_car { 1.75 } else { 1.0 })
                    * self.free_zoom;
                let ang = self.orbit_angle + target.yaw;
                let cp = self.orbit_pitch.cos();
                let sp = self.orbit_pitch.sin();
                let desired = Vec3::new(
                    p.x + ang.sin() * cp * r,
                    (gy + 0.35).max(p.y + 0.85 + sp * r + if target.is_car { 0.5 } else { 0.0 }),
                    p.z + ang.cos() * cp * r,
                );
                let kp = if snap { 1.0 } else { 1.0 - (-dt * 6.0).exp() };
                self.pos = self.pos.lerp(desired, kp);
                let look_pt = Vec3::new(p.x, p.y + 0.82, p.z);
                self.look = self.look.lerp(look_pt, kp);
                self.fov_deg = base_fov - 8.0;
                CameraFrame {
                    eye: self.pos,
                    target: self.look,
                    fov_y_rad: self.fov_deg.to_radians(),
                }
            }
            CameraMode::Chase => {
                let dyaw = wrap_angle(target.yaw - self.yaw);
                self.yaw = if snap {
                    target.yaw
                } else {
                    wrap_angle(self.yaw + dyaw * (1.0 - (-dt * 5.5).exp()))
                };
                let s01 = (target.speed / 45.0).clamp(0.0, 1.0);

                self.free_idle_sec += dt;
                if !self.dragging && self.free_idle_sec > 2.5 && target.speed > 2.0 {
                    let k = 1.0 - (-dt * 1.8).exp();
                    self.free_yaw -= self.free_yaw * k;
                    self.free_pitch -= self.free_pitch * k;
                }

                let fcw = ((self.free_yaw.abs() + self.free_pitch.abs()) * 2.5).min(1.0);
                let oy = self.yaw + self.free_yaw;
                let ofx = -oy.sin();
                let ofz = -oy.cos();
                let cpi = self.free_pitch.cos();
                let spi = self.free_pitch.sin();

                let back = (4.6 + s01 * 1.6) * self.free_zoom * (if target.is_car { 1.55 } else { 1.0 });
                let lift = target.pitch * 0.9;
                let wheelie_goal = if target.pitch > 0.08 { 1.0 } else { 0.0 };
                self.wheelie_cam += (wheelie_goal - self.wheelie_cam)
                    * if snap { 1.0 } else { 1.0 - (-dt * 2.5).exp() };
                let side = self.wheelie_cam * 1.6;
                let hb = back * cpi * (1.0 - self.wheelie_cam * 0.2);

                let cx = p.x - ofx * hb - ofz * side;
                let cz = p.z - ofz * hb + ofx * side;
                let cgc = ground_at(cx, cz);
                let cg = gy.max(cgc);
                let cy = (cg + 1.7 + (if target.is_car { 0.7 } else { 0.0 }) + s01 * 0.35
                    - self.wheelie_cam * 0.55
                    + spi * back)
                    .max(cgc + 0.45);

                let mut desired = Vec3::new(cx, cy, cz);
                if let Some(ref clamp) = clamp_ray {
                    let kc = clamp(p.x, p.z, desired.x, desired.z, desired.y);
                    if kc < 1.0 {
                        desired.x = p.x + (desired.x - p.x) * kc;
                        desired.z = p.z + (desired.z - p.z) * kc;
                    }
                }

                let kp = if snap {
                    1.0
                } else {
                    1.0 - (-dt * if self.dragging { 14.0 } else { 8.0 }).exp()
                };
                self.pos = self.pos.lerp(desired, kp);

                let ahead = (2.6 + s01 * 2.0) * (1.0 - fcw * 0.85);
                let look_desired = Vec3::new(
                    p.x + ofx * ahead,
                    gy + 1.05 + (if target.is_car { 0.3 } else { 0.0 }) + lift * 0.5,
                    p.z + ofz * ahead,
                );
                let kl = if snap { 1.0 } else { 1.0 - (-dt * 12.0).exp() };
                self.look = self.look.lerp(look_desired, kl);

                self.kick_amount *= (-dt * 8.0).exp();
                self.shake_phase += dt * 38.0;
                let mut eye = self.pos;
                eye.y += (self.shake_phase * 1.3).sin() * self.kick_amount * 0.08;

                let target_fov = base_fov + s01 * 13.0;
                self.fov_deg += (target_fov - self.fov_deg) * if snap { 1.0 } else { (dt * 6.0).min(1.0) };

                CameraFrame {
                    eye,
                    target: self.look,
                    fov_y_rad: self.fov_deg.to_radians(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chase_camera_sits_behind_neg_z_forward_vehicle() {
        let mut cam = ChaseCamera::new(CameraMode::Chase, false);
        let target = CameraTarget {
            position: Vec3::new(0.0, 0.0, 0.0),
            yaw: 0.0,
            speed: 0.0,
            pitch: 0.0,
            is_car: false,
        };
        let frame = cam.update(
            1.0 / 60.0,
            target,
            16.0 / 9.0,
            true,
            |_, _| 0.0,
            None::<fn(f32, f32, f32, f32, f32) -> f32>,
        );
        // Facing -Z means camera behind vehicle sits at +Z (~4.6m)
        assert!(frame.eye.z > 4.0, "expected behind +Z, got {:?}", frame.eye);
        assert!(frame.target.z < -2.0, "expected look-ahead -Z, got {:?}", frame.target);
    }

    #[test]
    fn chase_camera_recenters_free_look_while_moving() {
        let mut cam = ChaseCamera::new(CameraMode::Chase, false);
        cam.on_drag(120.0, 40.0, 720.0);
        assert!(cam.free_yaw.abs() > 0.1);
        let target = CameraTarget {
            speed: 15.0,
            ..Default::default()
        };
        for _ in 0..300 {
            cam.update(
                1.0 / 60.0,
                target,
                16.0 / 9.0,
                false,
                |_, _| 0.0,
                None::<fn(f32, f32, f32, f32, f32) -> f32>,
            );
        }
        assert!(cam.free_yaw.abs() < 0.05, "free_yaw did not recenter: {}", cam.free_yaw);
    }

    #[test]
    fn orbit_and_target_modes_advance_cleanly() {
        let mut cam = ChaseCamera::new(CameraMode::Orbit, false);
        let f0 = cam.update(0.016, CameraTarget::default(), 1.77, true, |_, _| 0.0, None::<fn(f32, f32, f32, f32, f32) -> f32>);
        let f1 = cam.update(0.5, CameraTarget::default(), 1.77, false, |_, _| 0.0, None::<fn(f32, f32, f32, f32, f32) -> f32>);
        assert!((f0.eye - f1.eye).length() > 0.05);

        cam.set_mode(CameraMode::Target);
        let f2 = cam.update(0.5, CameraTarget::default(), 1.77, true, |_, _| 0.0, None::<fn(f32, f32, f32, f32, f32) -> f32>);
        assert!(f2.eye.y >= 1.4);
    }
}
