//! Procedural 3D showcase scene geometry for Milestone 1 verification.
//!
//! Builds a right-handed Y-up (`+X` right, `+Y` up, `-Z` forward) test pad containing:
//! - A 120m x 120m asphalt/grid ground plane (`mode = 2.0`),
//! - Four perimeter track pylons and RGB world-axis indicators (`mode = 0.0`),
//! - A stylized rotating motorcycle/chassis centerpiece (`mode = 1.0`) referencing P3GE's identity.

use bytemuck::{Pod, Zeroable};
use core::f32::consts::TAU;
use p3ge_math::Vec3;

/// Interleaved GPU vertex shared identically by WebGPU (WGSL) and WebGL2 (GLSL).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    /// `[roughness, metallic, mode]` where `mode`: `0.0` = static, `1.0` = hero, `2.0` = ground.
    pub mat_flags: [f32; 3],
}

/// CPU-side indexed mesh ready for GPU upload.
#[derive(Debug, Clone)]
pub struct SceneMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl SceneMesh {
    pub fn triangle_count(&self) -> u32 {
        (self.indices.len() / 3) as u32
    }
}

/// Builds the complete Milestone 1 3D verification scene.
pub fn build_milestone_scene() -> SceneMesh {
    let mut b = MeshBuilder::default();

    // 1. Ground test pad (mode = 2.0 enables procedural asphalt + lane/grid shader)
    b.add_quad(
        Vec3::new(-60.0, 0.0, -60.0),
        Vec3::new(-60.0, 0.0, 60.0),
        Vec3::new(60.0, 0.0, 60.0),
        Vec3::new(60.0, 0.0, -60.0),
        Vec3::Y,
        [0.14, 0.15, 0.17],
        [0.85, 0.0, 2.0],
    );

    // 2. Elevated circular turntable plinth (static, mode = 0.0)
    b.add_cylinder_y(
        Vec3::new(0.0, 0.06, 0.0),
        2.35,
        0.12,
        40,
        [0.19, 0.21, 0.24],
        [0.52, 0.25, 0.0],
    );
    b.add_cylinder_y(
        Vec3::new(0.0, 0.135, 0.0),
        2.15,
        0.03,
        40,
        [0.85, 0.56, 0.12],
        [0.32, 0.65, 0.0],
    );

    // 3. Four industrial track pylons framing the test pad
    let pylon_coords = [
        (-5.2, -5.2),
        (5.2, -5.2),
        (-5.2, 5.2),
        (5.2, 5.2),
    ];
    for (px, pz) in pylon_coords {
        // Concrete base
        b.add_box(
            Vec3::new(px, 0.28, pz),
            Vec3::new(0.62, 0.56, 0.62),
            [0.34, 0.35, 0.37],
            [0.88, 0.0, 0.0],
        );
        // Steel post
        b.add_box(
            Vec3::new(px, 1.35, pz),
            Vec3::new(0.20, 1.65, 0.20),
            [0.18, 0.20, 0.23],
            [0.40, 0.72, 0.0],
        );
        // Amber beacon cap
        b.add_box(
            Vec3::new(px, 2.26, pz),
            Vec3::new(0.28, 0.18, 0.28),
            [0.95, 0.58, 0.14],
            [0.25, 0.15, 0.0],
        );
    }

    // 4. Right-handed Y-up coordinate triad near front-left corner of pad
    let triad = Vec3::new(-3.2, 0.12, 3.2);
    b.add_box(triad + Vec3::new(0.55, 0.0, 0.0), Vec3::new(1.1, 0.06, 0.06), [0.88, 0.22, 0.18], [0.35, 0.1, 0.0]); // +X red
    b.add_box(triad + Vec3::new(0.0, 0.55, 0.0), Vec3::new(0.06, 1.1, 0.06), [0.24, 0.78, 0.34], [0.35, 0.1, 0.0]); // +Y green
    b.add_box(triad + Vec3::new(0.0, 0.0, -0.55), Vec3::new(0.06, 0.06, 1.1), [0.20, 0.52, 0.92], [0.35, 0.1, 0.0]); // -Z blue (forward)

    // 5. Rotating stylized P3GE motorcycle chassis silhouette (hero, mode = 1.0)
    // Faces -Z (P3GE forward), wheelbase ~1.62m, sitting on plinth top (y = 0.15)
    let y0 = 0.15;
    let tire_col = [0.07, 0.075, 0.085];
    let rim_col = [0.76, 0.78, 0.82];
    let frame_col = [0.16, 0.17, 0.20];
    let paint_col = [0.84, 0.17, 0.12]; // Turkish street crimson
    let chrome_col = [0.86, 0.88, 0.90];
    let seat_col = [0.11, 0.10, 0.10];

    // Rear & front wheels (cylinders along X axis)
    b.add_cylinder_x(Vec3::new(0.0, y0 + 0.34, 0.82), 0.34, 0.22, 24, tire_col, [0.82, 0.04, 1.0]);
    b.add_cylinder_x(Vec3::new(0.0, y0 + 0.34, 0.82), 0.21, 0.24, 20, rim_col, [0.22, 0.88, 1.0]);
    b.add_cylinder_x(Vec3::new(0.0, y0 + 0.33, -0.82), 0.33, 0.16, 24, tire_col, [0.82, 0.04, 1.0]);
    b.add_cylinder_x(Vec3::new(0.0, y0 + 0.33, -0.82), 0.20, 0.18, 20, rim_col, [0.22, 0.88, 1.0]);

    // Lower engine block & swingarm
    b.add_box(Vec3::new(0.0, y0 + 0.44, 0.06), Vec3::new(0.38, 0.36, 0.76), frame_col, [0.42, 0.65, 1.0]);
    b.add_box(Vec3::new(0.0, y0 + 0.36, 0.48), Vec3::new(0.28, 0.11, 0.72), frame_col, [0.38, 0.75, 1.0]);

    // Dual chrome exhaust pipes
    b.add_box(Vec3::new(0.24, y0 + 0.30, 0.44), Vec3::new(0.09, 0.09, 0.92), chrome_col, [0.14, 0.95, 1.0]);
    b.add_box(Vec3::new(-0.24, y0 + 0.30, 0.44), Vec3::new(0.09, 0.09, 0.92), chrome_col, [0.14, 0.95, 1.0]);

    // Sculpted fuel tank & upper fairing
    b.add_box(Vec3::new(0.0, y0 + 0.82, -0.22), Vec3::new(0.42, 0.28, 0.64), paint_col, [0.20, 0.35, 1.0]);
    b.add_box(Vec3::new(0.0, y0 + 0.86, -0.64), Vec3::new(0.36, 0.34, 0.34), paint_col, [0.18, 0.38, 1.0]);
    // Windshield visor
    b.add_box(Vec3::new(0.0, y0 + 1.08, -0.68), Vec3::new(0.30, 0.22, 0.06), [0.10, 0.16, 0.22], [0.10, 0.85, 1.0]);

    // Seat & tail cowl
    b.add_box(Vec3::new(0.0, y0 + 0.74, 0.36), Vec3::new(0.32, 0.14, 0.62), seat_col, [0.76, 0.02, 1.0]);
    b.add_box(Vec3::new(0.0, y0 + 0.82, 0.76), Vec3::new(0.28, 0.16, 0.34), paint_col, [0.22, 0.35, 1.0]);

    // Front fork legs & handlebar
    b.add_box(Vec3::new(0.13, y0 + 0.66, -0.74), Vec3::new(0.06, 0.74, 0.07), chrome_col, [0.16, 0.92, 1.0]);
    b.add_box(Vec3::new(-0.13, y0 + 0.66, -0.74), Vec3::new(0.06, 0.74, 0.07), chrome_col, [0.16, 0.92, 1.0]);
    b.add_box(Vec3::new(0.0, y0 + 1.00, -0.58), Vec3::new(0.76, 0.05, 0.05), chrome_col, [0.18, 0.90, 1.0]);

    // Headlight (warm white) & Taillight (crimson)
    b.add_box(Vec3::new(0.0, y0 + 0.88, -0.83), Vec3::new(0.22, 0.14, 0.06), [1.0, 0.95, 0.80], [0.12, 0.05, 1.0]);
    b.add_box(Vec3::new(0.0, y0 + 0.83, 0.95), Vec3::new(0.20, 0.09, 0.05), [1.0, 0.16, 0.10], [0.18, 0.05, 1.0]);

    SceneMesh {
        vertices: b.vertices,
        indices: b.indices,
    }
}

#[derive(Default)]
struct MeshBuilder {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

impl MeshBuilder {
    fn push_vert(&mut self, p: Vec3, n: Vec3, color: [f32; 3], mat_flags: [f32; 3]) -> u32 {
        let idx = self.vertices.len() as u32;
        self.vertices.push(Vertex {
            position: p.to_array(),
            normal: n.normalize_or_zero().to_array(),
            color,
            mat_flags,
        });
        idx
    }

    /// Adds a counter-clockwise quad (viewed from `+normal` side).
    fn add_quad(
        &mut self,
        p0: Vec3,
        p1: Vec3,
        p2: Vec3,
        p3: Vec3,
        n: Vec3,
        color: [f32; 3],
        mat_flags: [f32; 3],
    ) {
        let i0 = self.push_vert(p0, n, color, mat_flags);
        let i1 = self.push_vert(p1, n, color, mat_flags);
        let i2 = self.push_vert(p2, n, color, mat_flags);
        let i3 = self.push_vert(p3, n, color, mat_flags);
        self.indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
    }

    fn add_box(&mut self, center: Vec3, size: Vec3, color: [f32; 3], mat_flags: [f32; 3]) {
        let h = size * 0.5;
        let x0 = center.x - h.x;
        let x1 = center.x + h.x;
        let y0 = center.y - h.y;
        let y1 = center.y + h.y;
        let z0 = center.z - h.z;
        let z1 = center.z + h.z;

        // +Y top
        self.add_quad(Vec3::new(x0, y1, z0), Vec3::new(x0, y1, z1), Vec3::new(x1, y1, z1), Vec3::new(x1, y1, z0), Vec3::Y, color, mat_flags);
        // -Y bottom
        self.add_quad(Vec3::new(x0, y0, z1), Vec3::new(x0, y0, z0), Vec3::new(x1, y0, z0), Vec3::new(x1, y0, z1), Vec3::NEG_Y, color, mat_flags);
        // +Z front
        self.add_quad(Vec3::new(x0, y0, z1), Vec3::new(x1, y0, z1), Vec3::new(x1, y1, z1), Vec3::new(x0, y1, z1), Vec3::Z, color, mat_flags);
        // -Z back
        self.add_quad(Vec3::new(x1, y0, z0), Vec3::new(x0, y0, z0), Vec3::new(x0, y1, z0), Vec3::new(x1, y1, z0), Vec3::NEG_Z, color, mat_flags);
        // +X right
        self.add_quad(Vec3::new(x1, y0, z1), Vec3::new(x1, y0, z0), Vec3::new(x1, y1, z0), Vec3::new(x1, y1, z1), Vec3::X, color, mat_flags);
        // -X left
        self.add_quad(Vec3::new(x0, y0, z0), Vec3::new(x0, y0, z1), Vec3::new(x0, y1, z1), Vec3::new(x0, y1, z0), Vec3::NEG_X, color, mat_flags);
    }

    fn add_cylinder_y(
        &mut self,
        center: Vec3,
        radius: f32,
        height: f32,
        segs: u32,
        color: [f32; 3],
        mat_flags: [f32; 3],
    ) {
        let half = height * 0.5;
        let top_c = self.push_vert(center + Vec3::new(0.0, half, 0.0), Vec3::Y, color, mat_flags);
        let bot_c = self.push_vert(center - Vec3::new(0.0, half, 0.0), Vec3::NEG_Y, color, mat_flags);

        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * TAU;
            let a1 = ((i + 1) as f32 / segs as f32) * TAU;
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let d0 = Vec3::new(c0, 0.0, s0);
            let d1 = Vec3::new(c1, 0.0, s1);

            let p_t0 = center + d0 * radius + Vec3::new(0.0, half, 0.0);
            let p_t1 = center + d1 * radius + Vec3::new(0.0, half, 0.0);
            let p_b0 = center + d0 * radius - Vec3::new(0.0, half, 0.0);
            let p_b1 = center + d1 * radius - Vec3::new(0.0, half, 0.0);

            // Side quad (CCW from outside: t0 -> t1 -> b1 -> b0? Check cross: (t1-t0) x (b0-t0) points outward)
            let st0 = self.push_vert(p_t0, d0, color, mat_flags);
            let st1 = self.push_vert(p_t1, d1, color, mat_flags);
            let sb0 = self.push_vert(p_b0, d0, color, mat_flags);
            let sb1 = self.push_vert(p_b1, d1, color, mat_flags);
            self.indices.extend_from_slice(&[st0, st1, sb1, st0, sb1, sb0]);

            // Top cap (CCW from +Y)
            let ct0 = self.push_vert(p_t0, Vec3::Y, color, mat_flags);
            let ct1 = self.push_vert(p_t1, Vec3::Y, color, mat_flags);
            self.indices.extend_from_slice(&[top_c, ct1, ct0]);

            // Bottom cap (CCW from -Y)
            let cb0 = self.push_vert(p_b0, Vec3::NEG_Y, color, mat_flags);
            let cb1 = self.push_vert(p_b1, Vec3::NEG_Y, color, mat_flags);
            self.indices.extend_from_slice(&[bot_c, cb0, cb1]);
        }
    }

    fn add_cylinder_x(
        &mut self,
        center: Vec3,
        radius: f32,
        width: f32,
        segs: u32,
        color: [f32; 3],
        mat_flags: [f32; 3],
    ) {
        let half = width * 0.5;
        let r_c = self.push_vert(center + Vec3::new(half, 0.0, 0.0), Vec3::X, color, mat_flags);
        let l_c = self.push_vert(center - Vec3::new(half, 0.0, 0.0), Vec3::NEG_X, color, mat_flags);

        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * TAU;
            let a1 = ((i + 1) as f32 / segs as f32) * TAU;
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let d0 = Vec3::new(0.0, c0, s0);
            let d1 = Vec3::new(0.0, c1, s1);

            let p_r0 = center + d0 * radius + Vec3::new(half, 0.0, 0.0);
            let p_r1 = center + d1 * radius + Vec3::new(half, 0.0, 0.0);
            let p_l0 = center + d0 * radius - Vec3::new(half, 0.0, 0.0);
            let p_l1 = center + d1 * radius - Vec3::new(half, 0.0, 0.0);

            let sr0 = self.push_vert(p_r0, d0, color, mat_flags);
            let sr1 = self.push_vert(p_r1, d1, color, mat_flags);
            let sl0 = self.push_vert(p_l0, d0, color, mat_flags);
            let sl1 = self.push_vert(p_l1, d1, color, mat_flags);
            self.indices.extend_from_slice(&[sr0, sl0, sl1, sr0, sl1, sr1]);

            let cr0 = self.push_vert(p_r0, Vec3::X, color, mat_flags);
            let cr1 = self.push_vert(p_r1, Vec3::X, color, mat_flags);
            self.indices.extend_from_slice(&[r_c, cr0, cr1]);

            let cl0 = self.push_vert(p_l0, Vec3::NEG_X, color, mat_flags);
            let cl1 = self.push_vert(p_l1, Vec3::NEG_X, color, mat_flags);
            self.indices.extend_from_slice(&[l_c, cl1, cl0]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_mesh_has_valid_indices_and_geometry() {
        let mesh = build_milestone_scene();
        assert!(mesh.vertices.len() > 200);
        assert!(mesh.triangle_count() > 200);
        assert_eq!(mesh.indices.len() % 3, 0);
        let max_v = mesh.vertices.len() as u32;
        assert!(mesh.indices.iter().all(|&i| i < max_v));
    }
}
