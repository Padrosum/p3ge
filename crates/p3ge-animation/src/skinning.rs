//! Linear-blend CPU vertex skinning for glTF `SkinAsset` meshes (WebGPU & WebGL2 portable).

use p3ge_assets::{LoadedGlb, PrimitiveAsset};
use p3ge_math::{Mat3, Mat4, Vec3};
use p3ge_scene::{NodeId, SceneGraph};

/// Deformed vertex output for uploading into `p3ge-renderer`'s vertex buffer.
#[derive(Debug, Clone, Copy)]
pub struct SkinnedVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// Tracks one skinned primitive inside a [`LoadedGlb`].
#[derive(Debug, Clone)]
pub struct SkinnedPrimitiveRef {
    pub node_index: usize,
    pub mesh_index: usize,
    pub prim_index: usize,
    pub skin_index: usize,
}

/// Reusable linear-blend CPU skinner with zero per-frame heap allocations after `from_glb`.
#[derive(Debug, Clone, Default)]
pub struct CpuSkinner {
    pub targets: Vec<SkinnedPrimitiveRef>,
    joint_mats: Vec<Mat4>,
}

impl CpuSkinner {
    pub fn from_glb(asset: &LoadedGlb) -> Self {
        let mut targets = Vec::new();
        let mut max_joints = 0usize;
        for node in &asset.nodes {
            let (Some(mi), Some(si)) = (node.mesh, node.skin) else {
                continue;
            };
            let Some(mesh) = asset.meshes.get(mi) else {
                continue;
            };
            if let Some(skin) = asset.skins.get(si) {
                max_joints = max_joints.max(skin.joint_nodes.len());
            }
            for (pi, prim) in mesh.primitives.iter().enumerate() {
                if prim.is_skinned() {
                    targets.push(SkinnedPrimitiveRef {
                        node_index: node.index,
                        mesh_index: mi,
                        prim_index: pi,
                        skin_index: si,
                    });
                }
            }
        }
        Self {
            targets,
            joint_mats: vec![Mat4::IDENTITY; max_joints],
        }
    }

    pub fn has_skinned_meshes(&self) -> bool {
        !self.targets.is_empty()
    }

    /// Evaluates skinned positions & normals for target index `target_idx` into `out`.
    pub fn skin_target(
        &mut self,
        target_idx: usize,
        asset: &LoadedGlb,
        graph: &SceneGraph,
        out: &mut Vec<SkinnedVertex>,
    ) -> Option<(usize, usize)> {
        let tref = self.targets.get(target_idx)?;
        let skin = asset.skins.get(tref.skin_index)?;
        let prim = asset
            .meshes
            .get(tref.mesh_index)?
            .primitives
            .get(tref.prim_index)?;
        let mesh_node = graph.get(NodeId(tref.node_index))?;
        let inv_mesh_world = mesh_node.world.inverse();

        let jcount = skin.joint_nodes.len();
        if self.joint_mats.len() < jcount {
            self.joint_mats.resize(jcount, Mat4::IDENTITY);
        }
        for j in 0..jcount {
            let jnode = skin.joint_nodes[j];
            let jworld = graph
                .get(NodeId(jnode))
                .map(|n| n.world)
                .unwrap_or(Mat4::IDENTITY);
            let ibm = skin
                .inverse_bind_matrices
                .get(j)
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            self.joint_mats[j] = inv_mesh_world * jworld * ibm;
        }

        skin_primitive(prim, &self.joint_mats[..jcount], out);
        Some((tref.mesh_index, tref.prim_index))
    }
}

fn skin_primitive(prim: &PrimitiveAsset, joint_mats: &[Mat4], out: &mut Vec<SkinnedVertex>) {
    out.clear();
    out.reserve(prim.positions.len());

    let n_joints = joint_mats.len();
    for i in 0..prim.positions.len() {
        let p = Vec3::from_array(prim.positions[i]);
        let n = Vec3::from_array(prim.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]));
        let uv = prim.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
        let ji = prim.joints[i];
        let w = prim.weights[i];

        let mut sp = Vec3::ZERO;
        let mut sn = Vec3::ZERO;
        let mut w_sum = 0.0_f32;

        for k in 0..4 {
            let wk = w[k];
            if wk <= 1e-6 {
                continue;
            }
            let idx = ji[k] as usize;
            if idx >= n_joints {
                continue;
            }
            let m = joint_mats[idx];
            sp += m.transform_point3(p) * wk;
            sn += (Mat3::from_mat4(m) * n) * wk;
            w_sum += wk;
        }

        let (final_p, final_n) = if w_sum > 1e-5 {
            let inv = 1.0 / w_sum;
            let norm = (sn * inv).normalize_or_zero();
            (
                sp * inv,
                if norm.length_squared() < 1e-6 {
                    Vec3::Y
                } else {
                    norm
                },
            )
        } else {
            (p, n)
        };

        out.push(SkinnedVertex {
            position: final_p.to_array(),
            normal: final_n.to_array(),
            uv,
        });
    }
}
