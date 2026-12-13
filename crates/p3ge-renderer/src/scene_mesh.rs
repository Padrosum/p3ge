//! Procedural showcase environment geometry and GLB mesh packing for `p3ge-renderer`.

use bytemuck::{Pod, Zeroable};
use core::f32::consts::TAU;
use p3ge_assets::{LoadedGlb, MaterialAsset};
use p3ge_math::Vec3;
use p3ge_scene::BoundingBox;

/// Lean 32-byte interleaved GPU vertex used across both WebGPU (WGSL) and WebGL2 (GLSL).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct MeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// One indexed sub-mesh inside a packed GPU buffer.
#[derive(Debug, Clone)]
pub struct PackedPrimitive {
    pub index_offset: u32,
    pub index_count: u32,
    pub material: MaterialAsset,
    pub local_bounds: BoundingBox,
    /// `0.0` = standard PBR mesh, `2.0` = procedural asphalt/grid ground pad.
    pub shader_mode: f32,
    pub cull_frustum: bool,
}

/// Packed vertex/index buffer plus primitive slices for either environment or GLB meshes.
#[derive(Debug, Clone)]
pub struct PackedBuffer {
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
    /// Per-mesh list of primitives (indexed by glTF mesh index for GLBs, or `[0]` for environment).
    pub meshes: Vec<Vec<PackedPrimitive>>,
}

impl PackedBuffer {
    pub fn total_triangles(&self) -> u32 {
        (self.indices.len() / 3) as u32
    }
}

/// Packs all meshes & primitives of a [`LoadedGlb`] into a single contiguous GPU buffer.
pub fn pack_glb_meshes(asset: &LoadedGlb) -> PackedBuffer {
    let mut vertices = Vec::with_capacity(asset.total_vertices());
    let mut indices = Vec::with_capacity(asset.total_triangles() * 3);
    let mut meshes = Vec::with_capacity(asset.meshes.len());

    for mesh in &asset.meshes {
        let mut prims = Vec::with_capacity(mesh.primitives.len());
        for prim in &mesh.primitives {
            let base_vert = vertices.len() as u32;
            let index_offset = indices.len() as u32;

            for i in 0..prim.positions.len() {
                vertices.push(MeshVertex {
                    position: prim.positions[i],
                    normal: prim.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]),
                    uv: prim.uvs.get(i).copied().unwrap_or([0.0, 0.0]),
                });
            }
            for &idx in &prim.indices {
                indices.push(base_vert + idx);
            }

            let mat = prim
                .material_index
                .and_then(|mi| asset.materials.get(mi))
                .cloned()
                .unwrap_or_default();

            prims.push(PackedPrimitive {
                index_offset,
                index_count: prim.indices.len() as u32,
                material: mat,
                local_bounds: BoundingBox::new(prim.bounds_min, prim.bounds_max),
                shader_mode: 0.0,
                cull_frustum: true,
            });
        }
        meshes.push(prims);
    }

    PackedBuffer {
        vertices,
        indices,
        meshes,
    }
}

/// Builds the static test-pad environment (asphalt road pad, turntable plinth, 4 pylons, RGB triad).
pub fn build_environment_buffer() -> PackedBuffer {
    let mut b = EnvBuilder::default();

    // 1. Ground pad (mode = 2.0 enables procedural asphalt + lane/grid shader)
    b.begin_prim(
        MaterialAsset {
            name: String::from("Asphalt_Pad"),
            base_color: [0.13, 0.14, 0.16, 1.0],
            metallic: 0.0,
            roughness: 0.85,
            ..Default::default()
        },
        2.0,
        false,
    );
    b.add_quad(
        Vec3::new(-75.0, 0.0, -75.0),
        Vec3::new(-75.0, 0.0, 75.0),
        Vec3::new(75.0, 0.0, 75.0),
        Vec3::new(75.0, 0.0, -75.0),
        Vec3::Y,
    );
    b.end_prim();

    // 2. Elevated circular turntable plinth (top surface at y = 0.14)
    b.begin_prim(
        MaterialAsset {
            name: String::from("Plinth_Concrete"),
            base_color: [0.16, 0.18, 0.21, 1.0],
            metallic: 0.25,
            roughness: 0.55,
            ..Default::default()
        },
        0.0,
        true,
    );
    b.add_cylinder_y(Vec3::new(0.0, 0.06, 0.0), 2.35, 0.12, 48);
    b.end_prim();

    b.begin_prim(
        MaterialAsset {
            name: String::from("Plinth_Brass"),
            base_color: [0.76, 0.50, 0.12, 1.0],
            metallic: 0.72,
            roughness: 0.30,
            clearcoat: 0.25,
            ..Default::default()
        },
        0.0,
        true,
    );
    b.add_cylinder_y(Vec3::new(0.0, 0.13, 0.0), 2.18, 0.02, 48);
    b.end_prim();

    // 3. Four perimeter pylons (each separate primitive so frustum culling exercises cleanly)
    for (i, (px, pz)) in [(-5.4, -5.4), (5.4, -5.4), (-5.4, 5.4), (5.4, 5.4)]
        .into_iter()
        .enumerate()
    {
        b.begin_prim(
            MaterialAsset {
                name: format!("Pylon_Base_{i}"),
                base_color: [0.30, 0.31, 0.33, 1.0],
                metallic: 0.05,
                roughness: 0.85,
                ..Default::default()
            },
            0.0,
            true,
        );
        b.add_box(Vec3::new(px, 0.28, pz), Vec3::new(0.60, 0.56, 0.60));
        b.end_prim();

        b.begin_prim(
            MaterialAsset {
                name: format!("Pylon_Post_{i}"),
                base_color: [0.16, 0.18, 0.21, 1.0],
                metallic: 0.75,
                roughness: 0.38,
                ..Default::default()
            },
            0.0,
            true,
        );
        b.add_box(Vec3::new(px, 1.35, pz), Vec3::new(0.18, 1.65, 0.18));
        b.end_prim();

        b.begin_prim(
            MaterialAsset {
                name: format!("Pylon_Beacon_{i}"),
                base_color: [0.95, 0.56, 0.12, 1.0],
                metallic: 0.1,
                roughness: 0.22,
                emissive: [0.85, 0.42, 0.06],
                ..Default::default()
            },
            0.0,
            true,
        );
        b.add_box(Vec3::new(px, 2.26, pz), Vec3::new(0.26, 0.16, 0.26));
        b.end_prim();
    }

    // 4. Right-handed Y-up coordinate triad (+X red, +Y green, -Z blue forward)
    let triad = Vec3::new(-3.2, 0.10, 3.2);
    for (name, offset, size, col) in [
        ("Axis_X", Vec3::new(0.55, 0.0, 0.0), Vec3::new(1.1, 0.06, 0.06), [0.88, 0.18, 0.15, 1.0]),
        ("Axis_Y", Vec3::new(0.0, 0.55, 0.0), Vec3::new(0.06, 1.1, 0.06), [0.18, 0.78, 0.28, 1.0]),
        ("Axis_NegZ", Vec3::new(0.0, 0.0, -0.55), Vec3::new(0.06, 0.06, 1.1), [0.16, 0.48, 0.92, 1.0]),
    ] {
        b.begin_prim(
            MaterialAsset {
                name: String::from(name),
                base_color: col,
                metallic: 0.15,
                roughness: 0.35,
                ..Default::default()
            },
            0.0,
            true,
        );
        b.add_box(triad + offset, size);
        b.end_prim();
    }

    PackedBuffer {
        vertices: b.vertices,
        indices: b.indices,
        meshes: vec![b.prims],
    }
}

/// Exact analytical height & surface query matching [`build_proving_ground_buffer`].
///
/// Features along the `-Z` test straight (`|x| <= 2.8`):
/// - Double speed-bump washboard at `z in [-26, -18]` (`h = 0.22 m`)
/// - Jump ramp at `z in [-62, -46]` rising smoothly to `2.1 m` with clean launch drop
pub fn proving_ground_height_and_surface(x: f64, z: f64) -> (f64, f64, f64, f64) {
    // 1. Speed-bump washboard (`z` in [-26, -18], `|x| <= 3.0`)
    if x.abs() <= 3.0 && (-26.0..=-18.0).contains(&z) {
        let u = (-18.0 - z) / 8.0; // [0..1]
        let wave = (u * core::f64::consts::TAU * 2.0).sin().max(0.0);
        let h = wave * 0.22;
        let dh_dz = -(core::f64::consts::TAU * 2.0 / 8.0)
            * (u * core::f64::consts::TAU * 2.0).cos()
            * 0.22;
        let grade = if wave > 0.0 { (-dh_dz).clamp(-0.35, 0.35) } else { 0.0 };
        return (h, grade, 0.0, 1.0);
    }

    // 2. Jump ramp (`z` in [-62, -46], `|x| <= 2.8`), rising from y=0 at z=-46 to y=2.1 at z=-62
    if x.abs() <= 2.8 && (-62.0..=-46.0).contains(&z) {
        let u = (-46.0 - z) / 16.0; // 0 at ramp start, 1 at crest
        let h = u * 2.1;
        let grade = (2.1_f64 / 16.0).atan().sin();
        return (h, grade, 0.0, 1.0);
    }

    // Off-road strip outside `|x| > 18m` has higher roughness & lower grip
    if x.abs() > 18.0 {
        return (0.0, 0.0, 0.85, 0.72);
    }
    (0.0, 0.0, 0.0, 1.0)
}

/// Builds the drivable Phase 3 proving ground (320m asphalt pad, jump ramp, speed bumps, slalom pylons).
pub fn build_proving_ground_buffer() -> PackedBuffer {
    let mut b = EnvBuilder::default();

    // 1. Wide 320m x 320m asphalt proving ground (mode = 2.0)
    b.begin_prim(
        MaterialAsset {
            name: String::from("Proving_Asphalt"),
            base_color: [0.13, 0.14, 0.16, 1.0],
            metallic: 0.0,
            roughness: 0.85,
            ..Default::default()
        },
        2.0,
        false,
    );
    b.add_quad(
        Vec3::new(-160.0, 0.0, -160.0),
        Vec3::new(-160.0, 0.0, 160.0),
        Vec3::new(160.0, 0.0, 160.0),
        Vec3::new(160.0, 0.0, -160.0),
        Vec3::Y,
    );
    b.end_prim();

    // 2. Jump ramp geometry matching proving_ground_height_and_surface (`z = -46..-62`, `x = -2.8..2.8`, `h = 2.1m`)
    b.begin_prim(
        MaterialAsset {
            name: String::from("Jump_Ramp_Deck"),
            base_color: [0.82, 0.48, 0.12, 1.0],
            metallic: 0.15,
            roughness: 0.55,
            ..Default::default()
        },
        0.0,
        true,
    );
    let r_n = Vec3::new(0.0, 16.0, 2.1).normalize();
    // Sloped deck (+Y/+Z normal)
    b.add_quad(
        Vec3::new(-2.8, 2.1, -62.0),
        Vec3::new(-2.8, 0.0, -46.0),
        Vec3::new(2.8, 0.0, -46.0),
        Vec3::new(2.8, 2.1, -62.0),
        r_n,
    );
    // Back vertical face at z = -62
    b.add_quad(
        Vec3::new(2.8, 0.0, -62.0),
        Vec3::new(-2.8, 0.0, -62.0),
        Vec3::new(-2.8, 2.1, -62.0),
        Vec3::new(2.8, 2.1, -62.0),
        Vec3::NEG_Z,
    );
    // Side triangular walls (split as degenerate quads)
    b.add_quad(
        Vec3::new(2.8, 0.0, -46.0),
        Vec3::new(2.8, 0.0, -62.0),
        Vec3::new(2.8, 2.1, -62.0),
        Vec3::new(2.8, 0.0, -46.0),
        Vec3::X,
    );
    b.add_quad(
        Vec3::new(-2.8, 0.0, -62.0),
        Vec3::new(-2.8, 0.0, -46.0),
        Vec3::new(-2.8, 0.0, -46.0),
        Vec3::new(-2.8, 2.1, -62.0),
        Vec3::NEG_X,
    );
    b.end_prim();

    // 3. Double speed-bump washboard (`z` in [-26, -18])
    b.begin_prim(
        MaterialAsset {
            name: String::from("Speed_Bumps"),
            base_color: [0.88, 0.68, 0.14, 1.0],
            metallic: 0.05,
            roughness: 0.68,
            ..Default::default()
        },
        0.0,
        true,
    );
    for center_z in [-19.0_f32, -23.0_f32] {
        b.add_box(Vec3::new(0.0, 0.11, center_z), Vec3::new(6.0, 0.22, 1.9));
    }
    b.end_prim();

    // 4. Test track slalom & lane distance pylons along -Z
    for i in 0..8 {
        let pz = 4.0 - (i as f32) * 14.0;
        for sx in [-5.5_f32, 5.5_f32] {
            b.begin_prim(
                MaterialAsset {
                    name: format!("Track_Pylon_{i}_{sx}"),
                    base_color: [0.24, 0.26, 0.29, 1.0],
                    metallic: 0.55,
                    roughness: 0.45,
                    ..Default::default()
                },
                0.0,
                true,
            );
            b.add_box(Vec3::new(sx, 0.9, pz), Vec3::new(0.22, 1.8, 0.22));
            b.end_prim();

            b.begin_prim(
                MaterialAsset {
                    name: format!("Track_Cap_{i}_{sx}"),
                    base_color: [0.95, 0.52, 0.10, 1.0],
                    metallic: 0.1,
                    roughness: 0.25,
                    emissive: [0.75, 0.34, 0.05],
                    ..Default::default()
                },
                0.0,
                true,
            );
            b.add_box(Vec3::new(sx, 1.9, pz), Vec3::new(0.28, 0.18, 0.28));
            b.end_prim();
        }
    }

    PackedBuffer {
        vertices: b.vertices,
        indices: b.indices,
        meshes: vec![b.prims],
    }
}

#[derive(Default)]
struct EnvBuilder {
    vertices: Vec<MeshVertex>,
    indices: Vec<u32>,
    prims: Vec<PackedPrimitive>,
    cur_start_idx: u32,
    cur_mat: MaterialAsset,
    cur_mode: f32,
    cur_cull: bool,
    cur_bounds: BoundingBox,
}

impl EnvBuilder {
    fn begin_prim(&mut self, material: MaterialAsset, shader_mode: f32, cull_frustum: bool) {
        self.cur_start_idx = self.indices.len() as u32;
        self.cur_mat = material;
        self.cur_mode = shader_mode;
        self.cur_cull = cull_frustum;
        self.cur_bounds = BoundingBox::EMPTY;
    }

    fn end_prim(&mut self) {
        let count = (self.indices.len() as u32).saturating_sub(self.cur_start_idx);
        if count > 0 {
            self.prims.push(PackedPrimitive {
                index_offset: self.cur_start_idx,
                index_count: count,
                material: core::mem::take(&mut self.cur_mat),
                local_bounds: self.cur_bounds,
                shader_mode: self.cur_mode,
                cull_frustum: self.cur_cull,
            });
        }
    }

    fn push_vert(&mut self, p: Vec3, n: Vec3) -> u32 {
        self.cur_bounds.min = self.cur_bounds.min.min(p);
        self.cur_bounds.max = self.cur_bounds.max.max(p);
        let idx = self.vertices.len() as u32;
        self.vertices.push(MeshVertex {
            position: p.to_array(),
            normal: n.normalize_or_zero().to_array(),
            uv: [0.0, 0.0],
        });
        idx
    }

    fn add_quad(&mut self, p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, n: Vec3) {
        let i0 = self.push_vert(p0, n);
        let i1 = self.push_vert(p1, n);
        let i2 = self.push_vert(p2, n);
        let i3 = self.push_vert(p3, n);
        self.indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
    }

    fn add_box(&mut self, center: Vec3, size: Vec3) {
        let h = size * 0.5;
        let (x0, x1) = (center.x - h.x, center.x + h.x);
        let (y0, y1) = (center.y - h.y, center.y + h.y);
        let (z0, z1) = (center.z - h.z, center.z + h.z);

        self.add_quad(Vec3::new(x0, y1, z0), Vec3::new(x0, y1, z1), Vec3::new(x1, y1, z1), Vec3::new(x1, y1, z0), Vec3::Y);
        self.add_quad(Vec3::new(x0, y0, z1), Vec3::new(x0, y0, z0), Vec3::new(x1, y0, z0), Vec3::new(x1, y0, z1), Vec3::NEG_Y);
        self.add_quad(Vec3::new(x0, y0, z1), Vec3::new(x1, y0, z1), Vec3::new(x1, y1, z1), Vec3::new(x0, y1, z1), Vec3::Z);
        self.add_quad(Vec3::new(x1, y0, z0), Vec3::new(x0, y0, z0), Vec3::new(x0, y1, z0), Vec3::new(x1, y1, z0), Vec3::NEG_Z);
        self.add_quad(Vec3::new(x1, y0, z1), Vec3::new(x1, y0, z0), Vec3::new(x1, y1, z0), Vec3::new(x1, y1, z1), Vec3::X);
        self.add_quad(Vec3::new(x0, y0, z0), Vec3::new(x0, y0, z1), Vec3::new(x0, y1, z1), Vec3::new(x0, y1, z0), Vec3::NEG_X);
    }

    fn add_cylinder_y(&mut self, center: Vec3, radius: f32, height: f32, segs: u32) {
        let half = height * 0.5;
        let top_c = self.push_vert(center + Vec3::new(0.0, half, 0.0), Vec3::Y);
        let bot_c = self.push_vert(center - Vec3::new(0.0, half, 0.0), Vec3::NEG_Y);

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

            let st0 = self.push_vert(p_t0, d0);
            let st1 = self.push_vert(p_t1, d1);
            let sb0 = self.push_vert(p_b0, d0);
            let sb1 = self.push_vert(p_b1, d1);
            self.indices.extend_from_slice(&[st0, st1, sb1, st0, sb1, sb0]);

            let ct0 = self.push_vert(p_t0, Vec3::Y);
            let ct1 = self.push_vert(p_t1, Vec3::Y);
            self.indices.extend_from_slice(&[top_c, ct1, ct0]);

            let cb0 = self.push_vert(p_b0, Vec3::NEG_Y);
            let cb1 = self.push_vert(p_b1, Vec3::NEG_Y);
            self.indices.extend_from_slice(&[bot_c, cb0, cb1]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p3ge_assets::load_glb_bytes;
    use std::path::PathBuf;

    #[test]
    fn environment_buffer_builds_valid_primitives() {
        let env = build_environment_buffer();
        assert_eq!(env.meshes.len(), 1);
        assert!(env.meshes[0].len() >= 15);
        let max_v = env.vertices.len() as u32;
        assert!(env.indices.iter().all(|&i| i < max_v));
    }

    #[test]
    fn pack_glb_meshes_packs_chopper_cleanly() {
        let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        p.push("../../examples/drive/assets/chopper.glb");
        let bytes = std::fs::read(&p).expect("read chopper.glb");
        let glb = load_glb_bytes("chopper.glb", &bytes).expect("parse chopper.glb");
        let packed = pack_glb_meshes(&glb);
        assert_eq!(packed.meshes.len(), glb.meshes.len());
        assert_eq!(packed.total_triangles() as usize, glb.total_triangles());
        let max_v = packed.vertices.len() as u32;
        assert!(packed.indices.iter().all(|&i| i < max_v));
    }
}
