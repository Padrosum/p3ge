//! Deterministic localized mesh denting and repair matching `vehicle.js` lines 418–453.

use p3ge_core::Mulberry32;
use p3ge_math::{Mat4, Vec3};

/// Stores original rest positions/normals of a deformable vehicle `Body` mesh.
#[derive(Debug, Clone)]
pub struct DentableBody {
    pub orig_positions: Vec<[f32; 3]>,
    pub orig_normals: Vec<[f32; 3]>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

impl DentableBody {
    pub fn new(positions: Vec<[f32; 3]>, normals: Vec<[f32; 3]>, indices: Vec<u32>) -> Self {
        Self {
            orig_positions: positions.clone(),
            orig_normals: normals.clone(),
            positions,
            normals,
            indices,
        }
    }

    /// Deforms vertices within radius `R = 0.8 m` around world `hit` along inward world unit vector `normal`.
    /// Uses deterministic `Mulberry32` instead of JS `Math.random()`.
    pub fn dent(
        &mut self,
        world_matrix: Mat4,
        hit_world: Vec3,
        inward_normal_world: Vec3,
        depth: f32,
        rng: &mut Mulberry32,
    ) -> usize {
        let inv = world_matrix.inverse();
        let lh = inv.transform_point3(hit_world);
        let ln = inv.transform_vector3(inward_normal_world).normalize_or_zero();
        let r = 0.8_f32;
        let mut moved = 0usize;

        for p in &mut self.positions {
            let v = Vec3::from_array(*p);
            let d = (v - lh).length();
            if d > r {
                continue;
            }
            let falloff = 1.0 - d / r;
            let k = falloff * falloff * depth * (0.8 + rng.next_f32() * 0.4);
            let next = v + ln * k;
            *p = next.to_array();
            moved += 1;
        }

        if moved > 0 {
            self.recompute_normals();
        }
        moved
    }

    /// Restores the mesh back to its undamaged rest geometry.
    pub fn repair(&mut self) {
        self.positions.copy_from_slice(&self.orig_positions);
        self.normals.copy_from_slice(&self.orig_normals);
    }

    fn recompute_normals(&mut self) {
        let mut acc = vec![Vec3::ZERO; self.positions.len()];
        for tri in self.indices.chunks_exact(3) {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if i0 < self.positions.len() && i1 < self.positions.len() && i2 < self.positions.len() {
                let p0 = Vec3::from_array(self.positions[i0]);
                let p1 = Vec3::from_array(self.positions[i1]);
                let p2 = Vec3::from_array(self.positions[i2]);
                let n = (p1 - p0).cross(p2 - p0);
                acc[i0] += n;
                acc[i1] += n;
                acc[i2] += n;
            }
        }
        for (dst, n) in self.normals.iter_mut().zip(acc) {
            let u = n.normalize_or_zero();
            *dst = if u.length_squared() < 1e-6 {
                [0.0, 1.0, 0.0]
            } else {
                u.to_array()
            };
        }
    }
}
