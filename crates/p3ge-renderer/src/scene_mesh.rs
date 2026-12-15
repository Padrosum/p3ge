//! Procedural showcase environment geometry and GLB mesh packing for `p3ge-renderer`.

use bytemuck::{Pod, Zeroable};
use core::f32::consts::{PI, TAU};
use p3ge_assets::{LoadedGlb, MaterialAsset};
use p3ge_math::{Mat4, Vec3};
use p3ge_scene::{BoundingBox, SceneGraph, Transform};
use p3ge_world::{TrackData, WorldData};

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
    pub vertex_offset: u32,
    pub vertex_count: u32,
    pub index_offset: u32,
    pub index_count: u32,
    pub material: MaterialAsset,
    pub local_bounds: BoundingBox,
    /// `0.0` = standard PBR mesh, `2.0` = procedural asphalt/grid ground pad.
    pub shader_mode: f32,
    pub cull_frustum: bool,
}

/// Index ranges for the built-in dynamic unit box & sphere primitives.
#[derive(Debug, Clone, Copy)]
pub struct UnitPrimSlices {
    pub box_index_offset: u32,
    pub box_index_count: u32,
    pub sphere_index_offset: u32,
    pub sphere_index_count: u32,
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
                vertex_offset: base_vert,
                vertex_count: prim.positions.len() as u32,
                index_offset,
                index_count: prim.indices.len() as u32,
                material: mat,
                local_bounds: BoundingBox::new(prim.bounds_min, prim.bounds_max),
                shader_mode: 0.0,
                // Skinned meshes deform outside bind-pose local bounds (especially during Ragdoll)
                cull_frustum: !prim.is_skinned(),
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

/// Builds the shared unit box (`1×1×1`) and unit sphere (`r=1`) mesh buffer for articulated
/// `Body` mannequins, ragdolls, and physics debug overlays.
pub fn build_unit_primitives_buffer() -> (PackedBuffer, UnitPrimSlices) {
    let mut b = EnvBuilder::default();

    b.begin_prim(MaterialAsset::default(), 0.0, false);
    b.add_box(Vec3::ZERO, Vec3::ONE);
    b.end_prim();
    let box_p = &b.prims[0];
    let box_index_offset = box_p.index_offset;
    let box_index_count = box_p.index_count;

    b.begin_prim(MaterialAsset::default(), 0.0, false);
    b.add_sphere(Vec3::ZERO, 1.0, 12, 9);
    b.end_prim();
    let sph_p = &b.prims[1];
    let sphere_index_offset = sph_p.index_offset;
    let sphere_index_count = sph_p.index_count;

    let slices = UnitPrimSlices {
        box_index_offset,
        box_index_count,
        sphere_index_offset,
        sphere_index_count,
    };
    let buf = PackedBuffer {
        vertices: b.vertices,
        indices: b.indices,
        meshes: vec![b.prims],
    };
    (buf, slices)
}

/// Builds the drivable `examples/drive/` oval circuit environment matching `WorldData` & `TrackData`.
pub fn build_drive_circuit_buffer(world: &WorldData, track: &TrackData) -> PackedBuffer {
    let mut b = EnvBuilder::default();

    // 1. Wide 600m x 600m grass infield & surround (y = -0.02, triplanar grass/dirt mode = 3.0)
    b.begin_prim(
        MaterialAsset {
            name: String::from("Grass"),
            base_color: [0.22, 0.36, 0.18, 1.0],
            metallic: 0.0,
            roughness: 0.92,
            ..Default::default()
        },
        3.0,
        false,
    );
    b.add_quad(
        Vec3::new(-300.0, -0.02, -300.0),
        Vec3::new(-300.0, -0.02, 300.0),
        Vec3::new(300.0, -0.02, 300.0),
        Vec3::new(300.0, -0.02, -300.0),
        Vec3::Y,
    );
    b.end_prim();

    // 2. Closed asphalt oval road strip from track.points
    let n = track.points.len();
    let hw = track.half_width as f32;
    if n >= 3 {
        b.begin_prim(
            MaterialAsset {
                name: String::from("Circuit_Asphalt"),
                base_color: [0.16, 0.17, 0.19, 1.0],
                metallic: 0.0,
                roughness: 0.85,
                ..Default::default()
            },
            1.0,
            false,
        );
        let mut ring_l = Vec::with_capacity(n);
        let mut ring_r = Vec::with_capacity(n);
        for i in 0..n {
            let a = track.points[i];
            let prev = track.points[(i + n - 1) % n];
            let next = track.points[(i + 1) % n];
            let mut tx = (next[0] - prev[0]) as f32;
            let mut tz = (next[1] - prev[1]) as f32;
            let l = tx.hypot(tz).max(1e-6);
            tx /= l;
            tz /= l;
            let nx = tz;
            let nz = -tx;
            let ax = a[0] as f32;
            let az = a[1] as f32;
            ring_l.push(Vec3::new(ax - nx * hw, 0.01, az - nz * hw));
            ring_r.push(Vec3::new(ax + nx * hw, 0.01, az + nz * hw));
        }
        for i in 0..n {
            let j = (i + 1) % n;
            b.add_quad(ring_l[i], ring_l[j], ring_r[j], ring_r[i], Vec3::Y);
        }
        b.end_prim();

        // Crisp white road edge lines
        b.begin_prim(
            MaterialAsset {
                name: String::from("Circuit_Edges"),
                base_color: [0.88, 0.88, 0.86, 1.0],
                metallic: 0.0,
                roughness: 0.65,
                ..Default::default()
            },
            0.0,
            false,
        );
        for i in 0..n {
            let j = (i + 1) % n;
            let l0 = ring_l[i] + Vec3::new(0.0, 0.008, 0.0);
            let l1 = ring_l[j] + Vec3::new(0.0, 0.008, 0.0);
            let dir_in0 = (ring_r[i] - ring_l[i]).normalize_or_zero() * 0.25;
            let dir_in1 = (ring_r[j] - ring_l[j]).normalize_or_zero() * 0.25;
            b.add_quad(l0, l1, l1 + dir_in1, l0 + dir_in0, Vec3::Y);

            let r0 = ring_r[i] + Vec3::new(0.0, 0.008, 0.0);
            let r1 = ring_r[j] + Vec3::new(0.0, 0.008, 0.0);
            b.add_quad(r0 - dir_in0, r1 - dir_in1, r1, r0, Vec3::Y);
        }
        b.end_prim();

        // Start / finish line at points[0]
        b.begin_prim(
            MaterialAsset {
                name: String::from("Start_Line"),
                base_color: [0.94, 0.94, 0.96, 1.0],
                metallic: 0.0,
                roughness: 0.55,
                ..Default::default()
            },
            0.0,
            true,
        );
        let p0 = track.points[0];
        b.add_box(Vec3::new(p0[0] as f32, 0.025, p0[1] as f32), Vec3::new(hw * 2.0, 0.025, 1.4));
        b.end_prim();
    }

    append_world_features(&mut b, world);

    PackedBuffer {
        vertices: b.vertices,
        indices: b.indices,
        meshes: vec![b.prims],
    }
}

fn append_world_features(b: &mut EnvBuilder, world: &WorldData) {
    if !world.parks.is_empty() {
        b.begin_prim(
            MaterialAsset {
                name: String::from("World_Parks"),
                base_color: [0.20, 0.42, 0.18, 1.0],
                metallic: 0.0,
                roughness: 0.90,
                ..Default::default()
            },
            3.0,
            false,
        );
        for rect in &world.parks {
            b.add_quad(
                Vec3::new(rect.x0 as f32, 0.012, rect.z0 as f32),
                Vec3::new(rect.x0 as f32, 0.012, rect.z1 as f32),
                Vec3::new(rect.x1 as f32, 0.012, rect.z1 as f32),
                Vec3::new(rect.x1 as f32, 0.012, rect.z0 as f32),
                Vec3::Y,
            );
        }
        b.end_prim();
    }

    if !world.roads.is_empty() {
        b.begin_prim(
            MaterialAsset {
                name: String::from("World_Roads"),
                base_color: [0.16, 0.17, 0.19, 1.0],
                metallic: 0.0,
                roughness: 0.85,
                ..Default::default()
            },
            1.0,
            false,
        );
        for road in &world.roads {
            let dx = (road.b[0] - road.a[0]) as f32;
            let dz = (road.b[1] - road.a[1]) as f32;
            let len = dx.hypot(dz).max(1e-5);
            let nx = (dz / len) * (road.hw as f32);
            let nz = (-dx / len) * (road.hw as f32);
            let ax = road.a[0] as f32;
            let az = road.a[1] as f32;
            let bx = road.b[0] as f32;
            let bz = road.b[1] as f32;
            b.add_quad(
                Vec3::new(ax - nx, 0.015, az - nz),
                Vec3::new(bx - nx, 0.015, bz - nz),
                Vec3::new(bx + nx, 0.015, bz + nz),
                Vec3::new(ax + nx, 0.015, az + nz),
                Vec3::Y,
            );
        }
        b.end_prim();
    }

    // All track barrier posts / trees batched into one draw call
    if !world.trees.is_empty() {
        b.begin_prim(
            MaterialAsset {
                name: String::from("Barrier_Posts"),
                base_color: [0.90, 0.49, 0.13, 1.0],
                metallic: 0.08,
                roughness: 0.50,
                ..Default::default()
            },
            0.0,
            false,
        );
        for &[tx, tz, _tr] in &world.trees {
            b.add_cylinder_y(Vec3::new(tx as f32, 0.55, tz as f32), 0.14, 1.1, 8);
        }
        b.end_prim();
    }

    // World solids: curbs (+0.15m raised concrete sidewalk) vs hard props (barrier blocks)
    for (i, rect) in world.solids.iter().enumerate() {
        let is_curb = world.solid_curb.get(i).copied().unwrap_or(false);
        let cx = ((rect.x0 + rect.x1) * 0.5) as f32;
        let cz = ((rect.z0 + rect.z1) * 0.5) as f32;
        let sx = (rect.x1 - rect.x0) as f32;
        let sz = (rect.z1 - rect.z0) as f32;
        if is_curb {
            b.begin_prim(
                MaterialAsset {
                    name: format!("Curb_{i}"),
                    base_color: [0.56, 0.56, 0.54, 1.0],
                    metallic: 0.0,
                    roughness: 0.86,
                    ..Default::default()
                },
                4.0,
                true,
            );
            b.add_box(Vec3::new(cx, 0.075, cz), Vec3::new(sx, 0.15, sz));
            b.end_prim();
        } else {
            b.begin_prim(
                MaterialAsset {
                    name: format!("HardProp_{i}"),
                    base_color: [0.78, 0.24, 0.18, 1.0],
                    metallic: 0.10,
                    roughness: 0.65,
                    ..Default::default()
                },
                0.0,
                true,
            );
            b.add_box(Vec3::new(cx, 0.60, cz), Vec3::new(sx, 1.20, sz));
            b.end_prim();
        }
    }

    // World walls (buildings / pit garages)
    for (i, wall) in world.walls.iter().enumerate() {
        let cx = ((wall.x0 + wall.x1) * 0.5) as f32;
        let cz = ((wall.z0 + wall.z1) * 0.5) as f32;
        let sx = (wall.x1 - wall.x0) as f32;
        let sz = (wall.z1 - wall.z0) as f32;
        b.begin_prim(
            MaterialAsset {
                name: format!("Wall_{i}"),
                base_color: [0.34, 0.37, 0.42, 1.0],
                metallic: 0.18,
                roughness: 0.72,
                ..Default::default()
            },
            0.0,
            true,
        );
        b.add_box(Vec3::new(cx, 2.25, cz), Vec3::new(sx, 4.5, sz));
        b.end_prim();
    }

    // Road speed bumps
    if !world.bumps.is_empty() {
        b.begin_prim(
            MaterialAsset {
                name: String::from("World_Bumps"),
                base_color: [0.90, 0.70, 0.14, 1.0],
                metallic: 0.05,
                roughness: 0.65,
                ..Default::default()
            },
            0.0,
            false,
        );
        for bump in &world.bumps {
            let sx = if bump.d[0].abs() > bump.d[1].abs() {
                0.9
            } else {
                (bump.hw * 2.0) as f32
            };
            let sz = if bump.d[0].abs() > bump.d[1].abs() {
                (bump.hw * 2.0) as f32
            } else {
                0.9
            };
            b.add_box(
                Vec3::new(bump.p[0] as f32, 0.04, bump.p[1] as f32),
                Vec3::new(sx, 0.08, sz),
            );
        }
        b.end_prim();
    }
}

/// Builds a universal GPU environment buffer directly from any `world.json` [`WorldData`].
pub fn build_world_data_buffer(world: &WorldData) -> PackedBuffer {
    let mut b = EnvBuilder::default();
    let [bx0, bz0, bx1, bz1] = world.bounds.unwrap_or([-300.0, -300.0, 300.0, 300.0]);

    // Ground plane (procedural asphalt)
    b.begin_prim(
        MaterialAsset {
            name: String::from("World_Ground"),
            base_color: [0.18, 0.19, 0.21, 1.0],
            metallic: 0.0,
            roughness: 0.88,
            ..Default::default()
        },
        2.0,
        false,
    );
    b.add_quad(
        Vec3::new(bx0 as f32, -0.01, bz0 as f32),
        Vec3::new(bx0 as f32, -0.01, bz1 as f32),
        Vec3::new(bx1 as f32, -0.01, bz1 as f32),
        Vec3::new(bx1 as f32, -0.01, bz0 as f32),
        Vec3::Y,
    );
    b.end_prim();

    // Optional terrain heightfield (`tgrid`) matching Blender diagonal (u + v < 1)
    if let Some(tg) = &world.tgrid {
        let nx = tg.x.len();
        let nz = tg.z.len();
        if nx >= 2 && nz >= 2 && tg.h.len() == nx * nz {
            b.begin_prim(
                MaterialAsset {
                    name: String::from("World_Terrain"),
                    base_color: [0.24, 0.36, 0.20, 1.0],
                    metallic: 0.0,
                    roughness: 0.92,
                    ..Default::default()
                },
                3.0,
                false,
            );
            let base = b.vertices.len() as u32;
            for iz in 0..nz {
                for ix in 0..nx {
                    let h = tg.h[iz * nx + ix] as f32;
                    let x = tg.x[ix] as f32;
                    let z = tg.z[iz] as f32;
                    b.vertices.push(MeshVertex {
                        position: [x, h, z],
                        normal: [0.0, 1.0, 0.0],
                        uv: [x * 0.08, z * 0.08],
                    });
                    let pt = Vec3::new(x, h, z);
                    b.cur_bounds.min = b.cur_bounds.min.min(pt);
                    b.cur_bounds.max = b.cur_bounds.max.max(pt);
                }
            }
            for iz in 0..(nz - 1) {
                for ix in 0..(nx - 1) {
                    let i00 = base + (iz * nx + ix) as u32;
                    let i10 = i00 + 1;
                    let i01 = base + ((iz + 1) * nx + ix) as u32;
                    let i11 = i01 + 1;
                    b.indices.extend_from_slice(&[i00, i01, i10, i10, i01, i11]);
                }
            }
            b.end_prim();
        }
    }

    append_world_features(&mut b, world);

    PackedBuffer {
        vertices: b.vertices,
        indices: b.indices,
        meshes: vec![b.prims],
    }
}

/// Bakes all node-transformed meshes of a static [`LoadedGlb`] into an existing environment [`PackedBuffer`].
pub fn append_glb_to_packed_buffer(buf: &mut PackedBuffer, asset: &LoadedGlb, root_transform: Mat4) {
    if buf.meshes.is_empty() {
        buf.meshes.push(Vec::new());
    }
    let mut graph = SceneGraph::from_glb(asset);
    let (scale, rotation, translation) = root_transform.to_scale_rotation_translation();
    graph.set_root_transform(Transform {
        translation,
        rotation,
        scale,
    });
    graph.update_world_transforms();

    for node in graph.nodes() {
        let Some(mi) = node.mesh_index else {
            continue;
        };
        let Some(mesh) = asset.meshes.get(mi) else {
            continue;
        };
        let wm = node.world;
        let nmat = wm.inverse().transpose();
        for prim in &mesh.primitives {
            let vertex_offset = buf.vertices.len() as u32;
            let index_offset = buf.indices.len() as u32;
            let mut bounds = BoundingBox::EMPTY;

            for i in 0..prim.positions.len() {
                let lp = Vec3::from_array(prim.positions[i]);
                let wp = wm.transform_point3(lp);
                let ln = Vec3::from_array(prim.normals[i]);
                let wn = nmat.transform_vector3(ln).normalize_or_zero();
                bounds.min = bounds.min.min(wp);
                bounds.max = bounds.max.max(wp);
                buf.vertices.push(MeshVertex {
                    position: wp.to_array(),
                    normal: wn.to_array(),
                    uv: prim.uvs[i],
                });
            }
            for &idx in &prim.indices {
                buf.indices.push(vertex_offset + idx);
            }
            let mat = prim
                .material_index
                .and_then(|idx| asset.materials.get(idx))
                .cloned()
                .unwrap_or_default();
            buf.meshes[0].push(PackedPrimitive {
                vertex_offset,
                vertex_count: prim.positions.len() as u32,
                index_offset,
                index_count: prim.indices.len() as u32,
                material: mat,
                local_bounds: bounds,
                shader_mode: 0.0,
                cull_frustum: true,
            });
        }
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
    cur_start_vert: u32,
    cur_start_idx: u32,
    cur_mat: MaterialAsset,
    cur_mode: f32,
    cur_cull: bool,
    cur_bounds: BoundingBox,
}

impl EnvBuilder {
    fn begin_prim(&mut self, material: MaterialAsset, shader_mode: f32, cull_frustum: bool) {
        self.cur_start_vert = self.vertices.len() as u32;
        self.cur_start_idx = self.indices.len() as u32;
        self.cur_mat = material;
        self.cur_mode = shader_mode;
        self.cur_cull = cull_frustum;
        self.cur_bounds = BoundingBox::EMPTY;
    }

    fn end_prim(&mut self) {
        let count = (self.indices.len() as u32).saturating_sub(self.cur_start_idx);
        let vcount = (self.vertices.len() as u32).saturating_sub(self.cur_start_vert);
        if count > 0 {
            self.prims.push(PackedPrimitive {
                vertex_offset: self.cur_start_vert,
                vertex_count: vcount,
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

    fn add_sphere(&mut self, center: Vec3, radius: f32, lon_segs: u32, lat_segs: u32) {
        let base = self.vertices.len() as u32;
        for lat in 0..=lat_segs {
            let v = lat as f32 / lat_segs as f32;
            let theta = v * PI;
            let (st, ct) = theta.sin_cos();
            for lon in 0..=lon_segs {
                let u = lon as f32 / lon_segs as f32;
                let phi = u * TAU;
                let (sp, cp) = phi.sin_cos();
                let n = Vec3::new(st * cp, ct, st * sp);
                self.push_vert(center + n * radius, n);
            }
        }
        let stride = lon_segs + 1;
        for lat in 0..lat_segs {
            for lon in 0..lon_segs {
                let i0 = base + lat * stride + lon;
                let i1 = i0 + 1;
                let i2 = i0 + stride;
                let i3 = i2 + 1;
                self.indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
            }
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

    #[test]
    fn world_data_buffer_and_static_glb_append_work() {
        let wd = WorldData {
            bounds: Some([-80.0, -80.0, 80.0, 80.0]),
            walls: vec![p3ge_world::RoundedRect::from_bounds(-15.0, -20.0, -10.0, -10.0)],
            solids: vec![p3ge_world::RoundedRect::from_bounds(5.0, 5.0, 12.0, 10.0)],
            solid_curb: vec![true],
            parks: vec![p3ge_world::RoundedRect::from_bounds(20.0, 20.0, 40.0, 40.0)],
            ..Default::default()
        };
        let mut buf = build_world_data_buffer(&wd);
        let base_prims = buf.meshes[0].len();
        assert!(base_prims >= 4);

        let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        p.push("../../examples/drive/assets/chopper.glb");
        let bytes = std::fs::read(&p).expect("read chopper.glb");
        let glb = load_glb_bytes("chopper.glb", &bytes).expect("parse chopper.glb");
        append_glb_to_packed_buffer(&mut buf, &glb, Mat4::from_translation(Vec3::new(10.0, 0.0, 10.0)));
        assert!(buf.meshes[0].len() > base_prims);
        let max_v = buf.vertices.len() as u32;
        assert!(buf.indices.iter().all(|&i| i < max_v));
    }
}
