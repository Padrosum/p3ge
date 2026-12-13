//! Bounding volumes and 6-plane camera frustum culling.

use p3ge_math::{Mat4, Vec3, Vec4};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoundingSphere {
    pub center: Vec3,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoundingBox {
    pub min: Vec3,
    pub max: Vec3,
}

impl Default for BoundingBox {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl BoundingBox {
    pub const EMPTY: Self = Self {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };

    pub const fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    pub fn is_valid(&self) -> bool {
        self.min.x <= self.max.x && self.min.y <= self.max.y && self.min.z <= self.max.z
    }

    pub fn merge(&mut self, other: &Self) {
        if !other.is_valid() {
            return;
        }
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn to_sphere(&self) -> BoundingSphere {
        let c = self.center();
        let r = (self.max - c).length();
        BoundingSphere { center: c, radius: r }
    }

    /// Computes a conservative world-space AABB after transforming by `m`.
    pub fn transformed(&self, m: Mat4) -> Self {
        if !self.is_valid() {
            return Self::EMPTY;
        }
        let corners = [
            Vec3::new(self.min.x, self.min.y, self.min.z),
            Vec3::new(self.max.x, self.min.y, self.min.z),
            Vec3::new(self.min.x, self.max.y, self.min.z),
            Vec3::new(self.max.x, self.max.y, self.min.z),
            Vec3::new(self.min.x, self.min.y, self.max.z),
            Vec3::new(self.max.x, self.min.y, self.max.z),
            Vec3::new(self.min.x, self.max.y, self.max.z),
            Vec3::new(self.max.x, self.max.y, self.max.z),
        ];
        let mut out = Self::EMPTY;
        for c in corners {
            let p = m.transform_point3(c);
            out.min = out.min.min(p);
            out.max = out.max.max(p);
        }
        out
    }
}

/// Six inward-facing clip planes (`ax + by + cz + d >= 0` is inside).
#[derive(Debug, Clone, Copy)]
pub struct Frustum {
    planes: [Vec4; 6],
}

impl Frustum {
    /// Extracts 6 frustum planes from a `proj * view` matrix.
    ///
    /// Set `webgpu_z = true` for `[0, 1]` NDC depth (WebGPU) or `false` for `[-1, 1]` (WebGL2).
    pub fn from_view_proj(vp: Mat4, webgpu_z: bool) -> Self {
        let r0 = vp.row(0);
        let r1 = vp.row(1);
        let r2 = vp.row(2);
        let r3 = vp.row(3);

        let near = if webgpu_z { r2 } else { r3 + r2 };
        let raw = [
            r3 + r0, // Left
            r3 - r0, // Right
            r3 + r1, // Bottom
            r3 - r1, // Top
            near,    // Near
            r3 - r2, // Far
        ];

        let mut planes = [Vec4::ZERO; 6];
        for (dst, p) in planes.iter_mut().zip(raw) {
            let len = p.truncate().length();
            *dst = if len > 1e-6 { p / len } else { p };
        }
        Self { planes }
    }

    /// Returns `true` if `sphere` intersects or lies inside the view frustum.
    #[inline]
    pub fn intersects_sphere(&self, sphere: BoundingSphere) -> bool {
        for p in &self.planes {
            let dist = p.x * sphere.center.x + p.y * sphere.center.y + p.z * sphere.center.z + p.w;
            if dist < -sphere.radius {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p3ge_math::{look_at_rh, perspective_rh_gl, perspective_rh_webgpu};

    #[test]
    fn frustum_culls_behind_and_outside_spheres() {
        let view = look_at_rh(Vec3::new(0.0, 2.0, 6.0), Vec3::ZERO, Vec3::Y);
        for (webgpu, proj) in [
            (true, perspective_rh_webgpu(50.0_f32.to_radians(), 16.0 / 9.0, 0.1, 100.0)),
            (false, perspective_rh_gl(50.0_f32.to_radians(), 16.0 / 9.0, 0.1, 100.0)),
        ] {
            let fr = Frustum::from_view_proj(proj * view, webgpu);
            assert!(fr.intersects_sphere(BoundingSphere { center: Vec3::ZERO, radius: 0.5 }));
            assert!(!fr.intersects_sphere(BoundingSphere { center: Vec3::new(0.0, 2.0, 15.0), radius: 0.5 }));
            assert!(!fr.intersects_sphere(BoundingSphere { center: Vec3::new(60.0, 0.0, 0.0), radius: 1.0 }));
        }
    }
}
