//! glTF 2.0 / GLB loader and P3GE Blender asset contract validator.
//!
//! Preserves all existing P3GE & legacy PMG Blender conventions:
//! - Node hierarchy (`Body`, `Steer`, `Wheel_Front`, `Wheel_Rear`, `Knuckle_L/R`, `Wheel_FL/FR`, `Rider_Armature`, `Rider`)
//! - Root `extras` (`p3ge` / legacy `pmg`, `wheelbase`, `wheel_radius_front/rear`, `steer_max_deg`, `rake_deg`, `quad`, `car`, `collide_r`)
//! - PBR metallic-roughness + `KHR_materials_emissive_strength` + `KHR_materials_clearcoat`
//! - Skeleton joint metadata and animation clip metadata (`Ride`, `Steer_L/R`, `Lean_L/R`, `Tuck`, `FootDown_L`, `Wheelie`)

pub mod validator;

pub use validator::{
    validate_vehicle_asset, AssetValidationReport, MetadataConvention, VehicleKind,
};

use core::fmt;
use p3ge_math::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Errors produced when loading a GLB asset.
#[derive(Debug)]
pub enum AssetError {
    GltfParse(String),
    MissingBinaryBuffer,
    UnsupportedExtension(String),
    EmptyScene,
}

impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GltfParse(msg) => write!(f, "glTF/GLB parse error: {msg}"),
            Self::MissingBinaryBuffer => write!(f, "GLB has no embedded binary chunk"),
            Self::UnsupportedExtension(ext) => {
                write!(f, "unsupported glTF extension '{ext}' (MIT runtime policy)")
            }
            Self::EmptyScene => write!(f, "GLB contains no scene nodes or meshes"),
        }
    }
}

impl std::error::Error for AssetError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlphaMode {
    Opaque,
    Mask,
    Blend,
}

/// PBR material properties extracted from a glTF material.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialAsset {
    pub name: String,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub clearcoat: f32,
    pub double_sided: bool,
    pub alpha_mode: AlphaMode,
    pub base_color_texture: Option<usize>,
}

impl Default for MaterialAsset {
    fn default() -> Self {
        Self {
            name: String::from("Default"),
            base_color: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0, 0.0, 0.0],
            clearcoat: 0.0,
            double_sided: false,
            alpha_mode: AlphaMode::Opaque,
            base_color_texture: None,
        }
    }
}

/// Embedded texture bytes (for future GPU texture upload).
#[derive(Debug, Clone)]
pub struct TextureAsset {
    pub name: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

/// Indexed triangle primitive inside a glTF mesh.
#[derive(Debug, Clone)]
pub struct PrimitiveAsset {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub material_index: Option<usize>,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
}

impl PrimitiveAsset {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Named glTF mesh containing one or more primitives.
#[derive(Debug, Clone)]
pub struct MeshAsset {
    pub name: String,
    pub primitives: Vec<PrimitiveAsset>,
}

/// Hierarchy node extracted from a glTF scene.
#[derive(Debug, Clone)]
pub struct NodeAsset {
    pub index: usize,
    pub name: String,
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub children: Vec<usize>,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    pub extras_json: Option<String>,
}

/// Skeletal skin metadata (for validation and Phase 4 skinning/ragdoll).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkinAsset {
    pub name: String,
    pub joint_nodes: Vec<usize>,
}

/// Animation clip summary metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnimationClipMeta {
    pub name: String,
    pub channel_count: usize,
    pub duration_sec: f32,
}

/// Parsed P3GE / legacy PMG vehicle metadata from root node `extras`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VehicleExtras {
    pub convention: MetadataConvention,
    pub vehicle_id: Option<String>,
    pub wheelbase: Option<f32>,
    pub wheel_radius_front: Option<f32>,
    pub wheel_radius_rear: Option<f32>,
    pub track_front: Option<f32>,
    pub track_rear: Option<f32>,
    pub rake_deg: Option<f32>,
    pub steer_max_deg: Option<f32>,
    pub collide_r: Option<f32>,
    pub quad: bool,
    pub car: bool,
}

/// Complete parsed glTF/GLB asset ready for `p3ge-scene` and `p3ge-renderer`.
#[derive(Debug, Clone)]
pub struct LoadedGlb {
    pub name: String,
    pub meshes: Vec<MeshAsset>,
    pub materials: Vec<MaterialAsset>,
    pub textures: Vec<TextureAsset>,
    pub nodes: Vec<NodeAsset>,
    pub roots: Vec<usize>,
    pub skins: Vec<SkinAsset>,
    pub animations: Vec<AnimationClipMeta>,
    pub vehicle_extras: Option<VehicleExtras>,
}

impl LoadedGlb {
    pub fn total_vertices(&self) -> usize {
        self.meshes
            .iter()
            .flat_map(|m| &m.primitives)
            .map(|p| p.positions.len())
            .sum()
    }

    pub fn total_triangles(&self) -> usize {
        self.meshes
            .iter()
            .flat_map(|m| &m.primitives)
            .map(PrimitiveAsset::triangle_count)
            .sum()
    }

    pub fn total_primitives(&self) -> usize {
        self.meshes.iter().map(|m| m.primitives.len()).sum()
    }

    pub fn node_by_name(&self, name: &str) -> Option<&NodeAsset> {
        self.nodes.iter().find(|n| n.name == name)
    }
}

/// Loads a self-contained binary `.glb` buffer into a [`LoadedGlb`].
pub fn load_glb_bytes(name: impl Into<String>, bytes: &[u8]) -> Result<LoadedGlb, AssetError> {
    let gltf = gltf::Gltf::from_slice(bytes).map_err(|e| AssetError::GltfParse(e.to_string()))?;

    for ext in gltf.extensions_required() {
        if ext == "KHR_draco_mesh_compression" {
            return Err(AssetError::UnsupportedExtension(String::from(ext)));
        }
    }

    let blob = gltf
        .blob
        .as_deref()
        .ok_or(AssetError::MissingBinaryBuffer)?;

    let buffer_data = |buffer: gltf::Buffer<'_>| -> Option<&[u8]> {
        match buffer.source() {
            gltf::buffer::Source::Bin => Some(blob),
            gltf::buffer::Source::Uri(_) => None,
        }
    };

    // 1. Embedded textures
    let mut textures = Vec::new();
    for img in gltf.images() {
        if let gltf::image::Source::View { view, mime_type } = img.source() {
            if let Some(buf) = buffer_data(view.buffer()) {
                let start = view.offset();
                let end = start.saturating_add(view.length());
                if end <= buf.len() {
                    textures.push(TextureAsset {
                        name: img
                            .name()
                            .map(String::from)
                            .unwrap_or_else(|| format!("Image_{}", img.index())),
                        mime_type: String::from(mime_type),
                        bytes: buf[start..end].to_vec(),
                    });
                }
            }
        }
    }

    // 2. Materials (metallic-roughness + emissive strength + clearcoat extension)
    let mut materials = Vec::new();
    for mat in gltf.materials() {
        let pbr = mat.pbr_metallic_roughness();
        let emissive_strength = mat.emissive_strength().unwrap_or(1.0);
        let ef = mat.emissive_factor();
        let emissive = [
            ef[0] * emissive_strength,
            ef[1] * emissive_strength,
            ef[2] * emissive_strength,
        ];

        let clearcoat = mat
            .extension_value("KHR_materials_clearcoat")
            .and_then(|v| v.get("clearcoatFactor"))
            .and_then(|v| v.as_f64())
            .map(|v| v as f32)
            .unwrap_or(0.0);

        let alpha_mode = match mat.alpha_mode() {
            gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
            gltf::material::AlphaMode::Mask => AlphaMode::Mask,
            gltf::material::AlphaMode::Blend => AlphaMode::Blend,
        };

        materials.push(MaterialAsset {
            name: mat
                .name()
                .map(String::from)
                .unwrap_or_else(|| format!("Material_{}", mat.index().unwrap_or(0))),
            base_color: pbr.base_color_factor(),
            metallic: pbr.metallic_factor(),
            roughness: pbr.roughness_factor(),
            emissive,
            clearcoat,
            double_sided: mat.double_sided(),
            alpha_mode,
            base_color_texture: pbr.base_color_texture().map(|t| t.texture().source().index()),
        });
    }

    // 3. Meshes & primitives
    let mut meshes = Vec::new();
    for mesh in gltf.meshes() {
        let mut primitives = Vec::new();
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(buffer_data);
            let Some(pos_iter) = reader.read_positions() else {
                continue;
            };
            let positions: Vec<[f32; 3]> = pos_iter.collect();
            if positions.is_empty() {
                continue;
            }

            let indices: Vec<u32> = match reader.read_indices() {
                Some(idx) => idx.into_u32().collect(),
                None => (0..positions.len() as u32).collect(),
            };

            let normals: Vec<[f32; 3]> = match reader.read_normals() {
                Some(n_iter) => n_iter.collect(),
                None => compute_vertex_normals(&positions, &indices),
            };

            let uvs: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
                Some(uv_iter) => uv_iter.into_f32().collect(),
                None => vec![[0.0, 0.0]; positions.len()],
            };

            let (mut bmin, mut bmax) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
            for p in &positions {
                let v = Vec3::from_array(*p);
                bmin = bmin.min(v);
                bmax = bmax.max(v);
            }

            primitives.push(PrimitiveAsset {
                positions,
                normals,
                uvs,
                indices,
                material_index: prim.material().index(),
                bounds_min: bmin,
                bounds_max: bmax,
            });
        }

        meshes.push(MeshAsset {
            name: mesh
                .name()
                .map(String::from)
                .unwrap_or_else(|| format!("Mesh_{}", mesh.index())),
            primitives,
        });
    }

    // 4. Nodes & hierarchy
    let mut nodes = Vec::new();
    for node in gltf.nodes() {
        let (t, r, s) = node.transform().decomposed();
        let extras_json = node.extras().as_ref().map(|raw| raw.get().to_string());
        nodes.push(NodeAsset {
            index: node.index(),
            name: node
                .name()
                .map(String::from)
                .unwrap_or_else(|| format!("Node_{}", node.index())),
            translation: Vec3::from_array(t),
            rotation: Quat::from_xyzw(r[0], r[1], r[2], r[3]).normalize(),
            scale: Vec3::from_array(s),
            children: node.children().map(|c| c.index()).collect(),
            mesh: node.mesh().map(|m| m.index()),
            skin: node.skin().map(|sk| sk.index()),
            extras_json,
        });
    }

    let roots: Vec<usize> = gltf
        .default_scene()
        .or_else(|| gltf.scenes().next())
        .map(|scene| scene.nodes().map(|n| n.index()).collect())
        .unwrap_or_default();

    if nodes.is_empty() || meshes.is_empty() {
        return Err(AssetError::EmptyScene);
    }

    // 5. Skins
    let skins: Vec<SkinAsset> = gltf
        .skins()
        .map(|sk| SkinAsset {
            name: sk
                .name()
                .map(String::from)
                .unwrap_or_else(|| format!("Skin_{}", sk.index())),
            joint_nodes: sk.joints().map(|j| j.index()).collect(),
        })
        .collect();

    // 6. Animations metadata
    let animations: Vec<AnimationClipMeta> = gltf
        .animations()
        .map(|anim| {
            let mut max_time = 0.0_f32;
            let mut channels = 0usize;
            for ch in anim.channels() {
                channels += 1;
                let reader = ch.reader(buffer_data);
                if let Some(inputs) = reader.read_inputs() {
                    for t in inputs {
                        if t > max_time {
                            max_time = t;
                        }
                    }
                }
            }
            AnimationClipMeta {
                name: anim
                    .name()
                    .map(String::from)
                    .unwrap_or_else(|| format!("Anim_{}", anim.index())),
                channel_count: channels,
                duration_sec: max_time,
            }
        })
        .collect();

    // 7. Parse root P3GE / legacy PMG extras
    let vehicle_extras = roots
        .iter()
        .filter_map(|&idx| nodes.get(idx))
        .find_map(|root| root.extras_json.as_deref().and_then(parse_vehicle_extras));

    Ok(LoadedGlb {
        name: name.into(),
        meshes,
        materials,
        textures,
        nodes,
        roots,
        skins,
        animations,
        vehicle_extras,
    })
}

fn parse_vehicle_extras(raw_json: &str) -> Option<VehicleExtras> {
    let val: serde_json::Value = serde_json::from_str(raw_json).ok()?;
    let root_obj = val.as_object()?;

    // Support both flat Blender custom properties ({"p3ge": 1, "wheelbase": 1.9, ...})
    // and nested objects ({"p3ge": {"wheelbase": 1.9, ...}}) as well as legacy "pmg".
    let (convention, obj) = if let Some(p3) = root_obj.get("p3ge") {
        (MetadataConvention::P3ge, p3.as_object().unwrap_or(root_obj))
    } else if let Some(pm) = root_obj.get("pmg") {
        (MetadataConvention::LegacyPmg, pm.as_object().unwrap_or(root_obj))
    } else {
        return None;
    };

    let get_f32 = |k: &str| obj.get(k).and_then(|v| v.as_f64()).map(|v| v as f32);
    let get_bool = |k: &str| {
        obj.get(k)
            .map(|v| v.as_bool().unwrap_or_else(|| v.as_f64().unwrap_or(0.0) != 0.0))
            .unwrap_or(false)
    };
    let vehicle_id = obj
        .get("vehicle_id")
        .or_else(|| obj.get("bike_id"))
        .and_then(|v| v.as_str())
        .map(String::from);

    Some(VehicleExtras {
        convention,
        vehicle_id,
        wheelbase: get_f32("wheelbase"),
        wheel_radius_front: get_f32("wheel_radius_front"),
        wheel_radius_rear: get_f32("wheel_radius_rear"),
        track_front: get_f32("track_front"),
        track_rear: get_f32("track_rear"),
        rake_deg: get_f32("rake_deg"),
        steer_max_deg: get_f32("steer_max_deg"),
        collide_r: get_f32("collide_r"),
        quad: get_bool("quad"),
        car: get_bool("car"),
    })
}

fn compute_vertex_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut acc = vec![Vec3::ZERO; positions.len()];
    for tri in indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 < positions.len() && i1 < positions.len() && i2 < positions.len() {
            let p0 = Vec3::from_array(positions[i0]);
            let p1 = Vec3::from_array(positions[i1]);
            let p2 = Vec3::from_array(positions[i2]);
            let n = (p1 - p0).cross(p2 - p0);
            acc[i0] += n;
            acc[i1] += n;
            acc[i2] += n;
        }
    }
    acc.into_iter()
        .map(|n| {
            let norm = n.normalize_or_zero();
            if norm.length_squared() < 1e-6 {
                [0.0, 1.0, 0.0]
            } else {
                norm.to_array()
            }
        })
        .collect()
}
