//! Genre-agnostic universal 3D camera rig (`CameraRig`) supporting:
//! - [`CameraRigMode::Fps`]: First-person eye camera (ideal with Pointer Lock).
//! - [`CameraRigMode::Tps`]: Third-person over-the-shoulder follow camera with wall ray-clamp.
//! - [`CameraRigMode::TopDown`]: Elevated tactical / isometric follow camera.
//! - [`CameraRigMode::Orbit`]: Turntable / showcase orbit camera around an anchor.
//! - [`CameraRigMode::FreeFly`]: Unconstrained 6-DoF spectator / level-design camera.

use crate::camera::CameraFrame;
use p3ge_math::{wrap_angle, Vec3};

const PITCH_MIN_FPS: f32 = -1.42;
const PITCH_MAX_FPS: f32 = 1.42;
const PITCH_MIN_ORBIT: f32 = -0.35;
const PITCH_MAX_ORBIT: f32 = 1.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraRigMode {
    Fps,
    Tps,
    TopDown,
    Orbit,
    FreeFly,
}

impl CameraRigMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fps => "fps",
            Self::Tps => "tps",
            Self::TopDown => "top_down",
            Self::Orbit => "orbit",
            Self::FreeFly => "free_fly",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "fps" | "first_person" => Some(Self::Fps),
            "tps" | "third_person" => Some(Self::Tps),
            "top_down" | "topdown" => Some(Self::TopDown),
            "orbit" => Some(Self::Orbit),
            "free_fly" | "freefly" | "free" => Some(Self::FreeFly),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Fps => Self::Tps,
            Self::Tps => Self::TopDown,
            Self::TopDown => Self::Orbit,
            Self::Orbit => Self::FreeFly,
            Self::FreeFly => Self::Fps,
        }
    }
}

/// Genre-agnostic 5-mode 3D camera controller.
#[derive(Debug, Clone)]
pub struct CameraRig {
    pub mode: CameraRigMode,
    /// Horizontal look angle in radians (`0` looks along `-Z`, positive turns left).
    pub yaw: f32,
    /// Vertical look angle in radians (positive looks up in FPS/FreeFly, higher elevation in TPS/Orbit).
    pub pitch: f32,
    pub distance: f32,
    pub min_distance: f32,
    pub max_distance: f32,
    pub eye_height: f32,
    /// Local shoulder offset `[right, up, back]` applied in TPS mode.
    pub shoulder_offset: Vec3,
    pub top_down_height: f32,
    pub top_down_back: f32,
    pub free_pos: Vec3,
    pub free_speed: f32,
    pub fov_deg: f32,
    pub smoothness: f32,
    pos: Vec3,
    look: Vec3,
    initialized: bool,
}

impl Default for CameraRig {
    fn default() -> Self {
        Self::new(CameraRigMode::Tps)
    }
}

impl CameraRig {
    pub fn new(mode: CameraRigMode) -> Self {
        Self {
            mode,
            yaw: 0.0,
            pitch: 0.22,
            distance: 4.5,
            min_distance: 1.4,
            max_distance: 24.0,
            eye_height: 1.62,
            shoulder_offset: Vec3::new(0.45, 0.25, 0.0),
            top_down_height: 16.0,
            top_down_back: 7.5,
            free_pos: Vec3::new(0.0, 4.0, 8.0),
            free_speed: 10.0,
            fov_deg: 60.0,
            smoothness: 12.0,
            pos: Vec3::new(0.0, 2.5, 5.0),
            look: Vec3::ZERO,
            initialized: false,
        }
    }

    pub fn set_mode(&mut self, mode: CameraRigMode) {
        if self.mode == mode {
            return;
        }
        if mode == CameraRigMode::FreeFly {
            self.free_pos = self.pos;
        }
        self.mode = mode;
        self.clamp_pitch();
    }

    /// Horizontal forward unit vector on the XZ plane matching `yaw`.
    pub fn forward_xz(&self) -> Vec3 {
        Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos()).normalize_or_zero()
    }

    /// Horizontal right unit vector on the XZ plane matching `yaw`.
    pub fn right_xz(&self) -> Vec3 {
        Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin()).normalize_or_zero()
    }

    /// Full 3D look direction for FPS / FreeFly modes.
    pub fn forward_3d(&self) -> Vec3 {
        let cp = self.pitch.cos();
        Vec3::new(-self.yaw.sin() * cp, self.pitch.sin(), -self.yaw.cos() * cp).normalize_or_zero()
    }

    /// Applies mouse / touch look deltas in CSS pixels.
    pub fn on_look(&mut self, dx: f32, dy: f32, sensitivity: f32) {
        self.yaw = wrap_angle(self.yaw - dx * sensitivity);
        match self.mode {
            CameraRigMode::Fps | CameraRigMode::FreeFly => {
                self.pitch -= dy * sensitivity;
            }
            CameraRigMode::Tps | CameraRigMode::Orbit | CameraRigMode::TopDown => {
                self.pitch += dy * sensitivity;
            }
        }
        self.clamp_pitch();
    }

    /// Applies scroll wheel zoom (positive zooms out, negative zooms in).
    pub fn on_zoom(&mut self, wheel_dy: f32) {
        let clamped = wheel_dy.clamp(-180.0, 180.0);
        let factor = (clamped * 0.0012).exp();
        match self.mode {
            CameraRigMode::TopDown => {
                self.top_down_height = (self.top_down_height * factor).clamp(5.0, 50.0);
            }
            _ => {
                self.distance = (self.distance * factor).clamp(self.min_distance, self.max_distance);
            }
        }
    }

    /// Advances the unconstrained spectator position when in [`CameraRigMode::FreeFly`].
    pub fn move_free_fly(&mut self, forward: f32, right: f32, up: f32, sprint: bool, dt: f32) {
        if self.mode != CameraRigMode::FreeFly {
            return;
        }
        let spd = self.free_speed * if sprint { 2.5 } else { 1.0 };
        let fwd = self.forward_3d();
        let rgt = self.right_xz();
        let dir = fwd * forward + rgt * right + Vec3::Y * up;
        let len = dir.length();
        if len > 1e-4 {
            self.free_pos += (dir / len) * spd * dt;
        }
    }

    fn clamp_pitch(&mut self) {
        let (lo, hi) = match self.mode {
            CameraRigMode::Fps | CameraRigMode::FreeFly => (PITCH_MIN_FPS, PITCH_MAX_FPS),
            CameraRigMode::Tps | CameraRigMode::Orbit | CameraRigMode::TopDown => {
                (PITCH_MIN_ORBIT, PITCH_MAX_ORBIT)
            }
        };
        self.pitch = self.pitch.clamp(lo, hi);
    }

    /// Evaluates the camera pose for this frame around `anchor` (e.g. character feet position).
    pub fn update<G, C>(
        &mut self,
        dt: f32,
        anchor: Vec3,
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
        self.clamp_pitch();

        let (mut desired_eye, desired_look) = match self.mode {
            CameraRigMode::Fps => {
                let eye = anchor + Vec3::new(0.0, self.eye_height, 0.0);
                let look = eye + self.forward_3d() * 10.0;
                (eye, look)
            }
            CameraRigMode::Tps => {
                let fwd = self.forward_xz();
                let rgt = self.right_xz();
                let pivot = anchor
                    + Vec3::new(0.0, self.eye_height * 0.88, 0.0)
                    + rgt * self.shoulder_offset.x
                    + Vec3::Y * self.shoulder_offset.y;
                let cp = self.pitch.cos();
                let sp = self.pitch.sin();
                let mut eye = pivot - fwd * (self.distance * cp) + Vec3::Y * (self.distance * sp);
                let gy = ground_at(eye.x, eye.z);
                if eye.y < gy + 0.35 {
                    eye.y = gy + 0.35;
                }
                if let Some(ref clamp) = clamp_ray {
                    let kc = clamp(pivot.x, pivot.z, eye.x, eye.z, eye.y);
                    if kc < 1.0 {
                        let k = kc.clamp(0.15, 1.0);
                        eye.x = pivot.x + (eye.x - pivot.x) * k;
                        eye.z = pivot.z + (eye.z - pivot.z) * k;
                    }
                }
                let look = pivot + fwd * 4.0 - Vec3::Y * (self.pitch * 1.2);
                (eye, look)
            }
            CameraRigMode::TopDown => {
                let look = anchor + Vec3::new(0.0, 0.8, 0.0);
                let eye = anchor + Vec3::new(0.0, self.top_down_height, self.top_down_back);
                (eye, look)
            }
            CameraRigMode::Orbit => {
                let look = anchor + Vec3::new(0.0, self.eye_height * 0.55, 0.0);
                let cp = self.pitch.cos();
                let sp = self.pitch.sin();
                let mut eye = Vec3::new(
                    look.x + self.yaw.sin() * cp * self.distance,
                    look.y + sp * self.distance,
                    look.z + self.yaw.cos() * cp * self.distance,
                );
                let gy = ground_at(eye.x, eye.z);
                if eye.y < gy + 0.3 {
                    eye.y = gy + 0.3;
                }
                (eye, look)
            }
            CameraRigMode::FreeFly => {
                let eye = self.free_pos;
                let look = eye + self.forward_3d() * 10.0;
                (eye, look)
            }
        };

        // FPS & FreeFly are direct (zero lag); follow modes interpolate smoothly.
        let k = if snap || matches!(self.mode, CameraRigMode::Fps | CameraRigMode::FreeFly) {
            1.0
        } else {
            1.0 - (-dt * self.smoothness.max(1.0)).exp()
        };

        if matches!(self.mode, CameraRigMode::Tps) {
            // Keep snapped floor safety after lerp too
            let gy = ground_at(desired_eye.x, desired_eye.z);
            desired_eye.y = desired_eye.y.max(gy + 0.35);
        }

        self.pos = self.pos.lerp(desired_eye, k);
        self.look = self.look.lerp(desired_look, k);

        CameraFrame {
            eye: self.pos,
            target: self.look,
            fov_y_rad: self.fov_deg.to_radians(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_rig_supports_all_five_modes_and_clamping() {
        let mut rig = CameraRig::new(CameraRigMode::Fps);
        let anchor = Vec3::new(2.0, 0.0, -3.0);

        // 1. FPS sits at eye height looking along -Z when yaw=0, pitch=0
        rig.pitch = 0.0;
        let f_fps = rig.update(0.016, anchor, true, |_, _| 0.0, None::<fn(f32, f32, f32, f32, f32) -> f32>);
        assert!((f_fps.eye.y - rig.eye_height).abs() < 1e-4);
        assert!(f_fps.target.z < f_fps.eye.z - 5.0);

        // 2. TPS places camera behind anchor (+Z) and obeys wall ray-clamp
        rig.set_mode(CameraRigMode::Tps);
        let f_tps_open = rig.update(0.016, anchor, true, |_, _| 0.0, Some(|_, _, _, _, _| 1.0));
        let f_tps_clamped = rig.update(0.016, anchor, true, |_, _| 0.0, Some(|_, _, _, _, _| 0.4));
        assert!(f_tps_open.eye.z > anchor.z + 2.0);
        assert!((f_tps_clamped.eye - anchor).length() < (f_tps_open.eye - anchor).length());

        // 3. TopDown sits high above anchor
        rig.set_mode(CameraRigMode::TopDown);
        let f_top = rig.update(0.016, anchor, true, |_, _| 0.0, None::<fn(f32, f32, f32, f32, f32) -> f32>);
        assert!(f_top.eye.y >= 15.0);

        // 4. Orbit responds to look & zoom
        rig.set_mode(CameraRigMode::Orbit);
        let d0 = rig.distance;
        rig.on_zoom(120.0);
        assert!(rig.distance > d0);
        let f_orb0 = rig.update(0.016, anchor, true, |_, _| 0.0, None::<fn(f32, f32, f32, f32, f32) -> f32>);
        rig.on_look(100.0, 0.0, 0.005);
        let f_orb1 = rig.update(0.016, anchor, true, |_, _| 0.0, None::<fn(f32, f32, f32, f32, f32) -> f32>);
        assert!((f_orb0.eye - f_orb1.eye).length() > 0.5);

        // 5. FreeFly moves unconstrained in 3D
        rig.set_mode(CameraRigMode::FreeFly);
        let p0 = rig.free_pos;
        rig.move_free_fly(1.0, 0.0, 0.5, true, 0.5);
        let f_fly = rig.update(0.016, anchor, true, |_, _| 0.0, None::<fn(f32, f32, f32, f32, f32) -> f32>);
        assert!((f_fly.eye - p0).length() > 5.0);
    }
}
