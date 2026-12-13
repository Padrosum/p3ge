//! P3GE math layer wrapping `glam` with P3GE's right-handed Y-up conventions.
//!
//! Coordinate system (`docs/VARLIKLAR.md`):
//! - `+X` = east / right
//! - `+Y` = up
//! - `-Z` = forward (`yaw = 0`)
//! - `+Z` = south / back

pub use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};

use core::f32::consts::{PI, TAU};

/// World forward unit vector for a P3GE yaw angle in radians (`yaw = 0` faces `-Z`).
#[inline]
pub fn forward_from_yaw(yaw: f32) -> Vec3 {
    Vec3::new(-yaw.sin(), 0.0, -yaw.cos())
}

/// World right unit vector for a P3GE yaw angle in radians (`yaw = 0` has right `+X`).
#[inline]
pub fn right_from_yaw(yaw: f32) -> Vec3 {
    Vec3::new(yaw.cos(), 0.0, -yaw.sin())
}

/// Hermite smoothstep matching `smooth(a, b, x)` in legacy `engine/vehicle/vehicle.js`.
#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Wraps an angle in radians into `(-PI, PI]`.
#[inline]
pub fn wrap_angle(mut rad: f32) -> f32 {
    rad = (rad + PI).rem_euclid(TAU) - PI;
    if rad <= -PI {
        rad + TAU
    } else {
        rad
    }
}

/// Shortest-arc linear interpolation between two angles in radians.
#[inline]
pub fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let delta = wrap_angle(b - a);
    wrap_angle(a + delta * t)
}

/// Perspective projection for WebGPU / wgpu (right-handed, NDC Z in `[0, 1]`, Y-up).
#[inline]
pub fn perspective_rh_webgpu(fov_y_rad: f32, aspect: f32, z_near: f32, z_far: f32) -> Mat4 {
    glam::camera::rh::proj::directx::perspective(fov_y_rad, aspect.max(1e-4), z_near, z_far)
}

/// Perspective projection for WebGL2 / OpenGL clip space (right-handed, NDC Z in `[-1, 1]`, Y-up).
#[inline]
pub fn perspective_rh_gl(fov_y_rad: f32, aspect: f32, z_near: f32, z_far: f32) -> Mat4 {
    glam::camera::rh::proj::opengl::perspective(fov_y_rad, aspect.max(1e-4), z_near, z_far)
}

/// Right-handed Y-up view matrix.
#[inline]
pub fn look_at_rh(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
    glam::camera::rh::view::look_at_mat4(eye, target, up)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaw_zero_faces_neg_z() {
        let f = forward_from_yaw(0.0);
        let r = right_from_yaw(0.0);
        assert!((f - Vec3::NEG_Z).length() < 1e-6);
        assert!((r - Vec3::X).length() < 1e-6);
        // Right x Up = Back (+Z), Forward x Right = -Up -> Right.cross(Forward) = Up
        assert!((f.cross(r) - Vec3::NEG_Y).length() < 1e-6);
    }

    #[test]
    fn yaw_quarter_turn_left_faces_neg_x() {
        let f = forward_from_yaw(PI * 0.5);
        assert!((f - Vec3::NEG_X).length() < 1e-5);
    }

    #[test]
    fn smoothstep_bounds_and_midpoint() {
        assert_eq!(smoothstep(2.0, 7.0, 1.0), 0.0);
        assert_eq!(smoothstep(2.0, 7.0, 8.0), 1.0);
        assert!((smoothstep(2.0, 7.0, 4.5) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn lerp_angle_takes_shortest_arc() {
        let a = PI - 0.1;
        let b = -PI + 0.1;
        let mid = lerp_angle(a, b, 0.5);
        assert!(mid.abs() > PI - 1e-5);
    }
}
