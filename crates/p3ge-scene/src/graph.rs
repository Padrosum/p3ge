//! Hierarchical scene graph supporting glTF/GLB node trees and local/world transforms.

use crate::frustum::BoundingBox;
use p3ge_assets::LoadedGlb;
use p3ge_math::{Mat4, Quat, Vec3};

/// Stable handle to a node inside a [`SceneGraph`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub usize);

/// Local translation / rotation / scale transform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl Transform {
    #[inline]
    pub fn to_mat4(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

/// A single scene graph node.
#[derive(Debug, Clone)]
pub struct SceneNode {
    pub id: NodeId,
    pub name: String,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub local: Transform,
    /// Original rest/authoring local transform from the source GLB (used for additive offsets).
    pub base_local: Transform,
    pub world: Mat4,
    pub mesh_index: Option<usize>,
    pub skin_index: Option<usize>,
    /// When true, world propagation ignores parent transforms (used by detached Ragdoll armature).
    pub detached: bool,
    pub visible: bool,
}

/// Arena-allocated scene hierarchy with top-down world matrix propagation.
#[derive(Debug, Clone, Default)]
pub struct SceneGraph {
    nodes: Vec<SceneNode>,
    roots: Vec<NodeId>,
    root_transform: Transform,
}

impl SceneGraph {
    /// Builds a [`SceneGraph`] preserving the exact node hierarchy and rest transforms of a GLB.
    pub fn from_glb(asset: &LoadedGlb) -> Self {
        let mut parent_of = vec![None; asset.nodes.len()];
        for n in &asset.nodes {
            for &child in &n.children {
                if child < parent_of.len() {
                    parent_of[child] = Some(NodeId(n.index));
                }
            }
        }

        let nodes = asset
            .nodes
            .iter()
            .map(|n| {
                let tr = Transform {
                    translation: n.translation,
                    rotation: n.rotation,
                    scale: n.scale,
                };
                SceneNode {
                    id: NodeId(n.index),
                    name: n.name.clone(),
                    parent: parent_of[n.index],
                    children: n.children.iter().copied().map(NodeId).collect(),
                    local: tr,
                    base_local: tr,
                    world: Mat4::IDENTITY,
                    mesh_index: n.mesh,
                    skin_index: n.skin,
                    detached: false,
                    visible: true,
                }
            })
            .collect();

        let roots = asset.roots.iter().copied().map(NodeId).collect();
        let mut graph = Self {
            nodes,
            roots,
            root_transform: Transform::default(),
        };
        graph.update_world_transforms();
        graph
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn nodes(&self) -> &[SceneNode] {
        &self.nodes
    }

    pub fn get(&self, id: NodeId) -> Option<&SceneNode> {
        self.nodes.get(id.0)
    }

    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut SceneNode> {
        self.nodes.get_mut(id.0)
    }

    pub fn find_by_name(&self, name: &str) -> Option<NodeId> {
        self.nodes.iter().find(|n| n.name == name).map(|n| n.id)
    }

    /// Sets the transform applied to the entire scene root (e.g., world placement / turntable yaw).
    pub fn set_root_transform(&mut self, transform: Transform) {
        self.root_transform = transform;
    }

    pub fn root_transform(&self) -> Transform {
        self.root_transform
    }

    /// Applies an additive local rotation relative to the node's authoring rest rotation.
    ///
    /// Preserves baked Blender axis rotations (such as the 35° fork rake on `Steer`).
    pub fn set_local_rotation_offset(&mut self, id: NodeId, delta: Quat) {
        if let Some(node) = self.nodes.get_mut(id.0) {
            node.local.rotation = (node.base_local.rotation * delta).normalize();
        }
    }

    /// Restores a node's local transform back to its authoring rest pose.
    pub fn reset_node(&mut self, id: NodeId) {
        if let Some(node) = self.nodes.get_mut(id.0) {
            node.local = node.base_local;
        }
    }

    /// Propagates local transforms top-down into `world` matrices.
    pub fn update_world_transforms(&mut self) {
        let root_mat = self.root_transform.to_mat4();
        let roots = self.roots.clone();
        for root in roots {
            self.propagate(root, root_mat);
        }
    }

    fn propagate(&mut self, id: NodeId, parent_world: Mat4) {
        let Some(node) = self.nodes.get_mut(id.0) else {
            return;
        };
        let base = if node.detached {
            Mat4::IDENTITY
        } else {
            parent_world
        };
        let world = base * node.local.to_mat4();
        node.world = world;
        let children = node.children.clone();
        for child in children {
            self.propagate(child, world);
        }
    }

    /// Computes the world-space axis-aligned bounding box of all visible mesh primitives.
    pub fn compute_world_bounds(&self, asset: &LoadedGlb) -> BoundingBox {
        let mut bounds = BoundingBox::EMPTY;
        for node in &self.nodes {
            if !node.visible {
                continue;
            }
            let Some(mi) = node.mesh_index else {
                continue;
            };
            let Some(mesh) = asset.meshes.get(mi) else {
                continue;
            };
            for prim in &mesh.primitives {
                let local_bb = BoundingBox::new(prim.bounds_min, prim.bounds_max);
                bounds.merge(&local_bb.transformed(node.world));
            }
        }
        bounds
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p3ge_assets::{load_glb_bytes};
    use std::path::PathBuf;

    #[test]
    fn hierarchy_propagates_steer_to_front_wheel() {
        let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        p.push("../../examples/drive/assets/chopper.glb");
        let bytes = std::fs::read(&p).expect("read chopper.glb");
        let glb = load_glb_bytes("chopper.glb", &bytes).expect("parse chopper.glb");
        let mut graph = SceneGraph::from_glb(&glb);

        let steer = graph.find_by_name("Steer").expect("Steer node");
        let front = graph.find_by_name("Wheel_Front").expect("Wheel_Front node");
        let pos_before = graph.get(front).unwrap().world.w_axis.truncate();

        // Rotate steer around its raked local Y axis; front wheel world matrix must update.
        graph.set_local_rotation_offset(steer, Quat::from_rotation_y(0.45));
        graph.update_world_transforms();

        let mat_after = graph.get(front).unwrap().world;
        let forward_after = mat_after.z_axis.truncate();
        assert!(forward_after.x.abs() > 0.1, "front wheel must steer with fork");
        assert!(pos_before.is_finite());

        let bb = graph.compute_world_bounds(&glb);
        assert!(bb.is_valid());
        assert!(bb.min.y > -0.05 && bb.min.y < 0.15, "bike sits near ground: {:?}", bb);
    }
}
