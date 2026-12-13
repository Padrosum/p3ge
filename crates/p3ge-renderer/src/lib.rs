//! P3GE rendering layer (`wgpu` WebGPU + WGSL primary, MIT-pure WebGL2 fallback).

pub mod scene_mesh;

#[cfg(target_arch = "wasm32")]
mod webgl2_backend;
#[cfg(target_arch = "wasm32")]
mod webgpu_backend;

use bytemuck::{Pod, Zeroable};
use p3ge_assets::MaterialAsset;
use p3ge_math::{look_at_rh, perspective_rh_gl, perspective_rh_webgpu, Mat3, Mat4, Vec3};
use p3ge_scene::{Frustum, SceneGraph};
use scene_mesh::{PackedPrimitive, UnitPrimSlices};
#[cfg(target_arch = "wasm32")]
use scene_mesh::{MeshVertex, PackedBuffer};

/// Maximum number of per-draw slots in the persistent GPU uniform slab.
pub const MAX_DRAWS: usize = 1024;

/// Per-frame GPU uniform block (176 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct FrameUniforms {
    pub view_proj: [f32; 16],
    pub inv_view_proj: [f32; 16],
    pub camera_pos: [f32; 4],
    pub sun_dir: [f32; 4],
    pub params: [f32; 4],
}

/// Per-draw GPU uniform block (exact 256 bytes for WebGPU dynamic uniform buffer alignment).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct DrawUniforms {
    pub model: [f32; 16],
    pub normal_col0: [f32; 4],
    pub normal_col1: [f32; 4],
    pub normal_col2: [f32; 4],
    pub base_color: [f32; 4],
    pub emissive_clearcoat: [f32; 4],
    pub mat_params: [f32; 4],
    pub _pad: [[f32; 4]; 6],
}

impl DrawUniforms {
    pub fn from_transform_and_material(model: Mat4, mat: &MaterialAsset, shader_mode: f32) -> Self {
        let m3 = Mat3::from_mat4(model);
        let nmat = if m3.determinant().abs() > 1e-6 {
            m3.inverse().transpose()
        } else {
            Mat3::IDENTITY
        };
        let c0 = nmat.x_axis;
        let c1 = nmat.y_axis;
        let c2 = nmat.z_axis;
        Self {
            model: model.to_cols_array(),
            normal_col0: [c0.x, c0.y, c0.z, 0.0],
            normal_col1: [c1.x, c1.y, c1.z, 0.0],
            normal_col2: [c2.x, c2.y, c2.z, 0.0],
            base_color: mat.base_color,
            emissive_clearcoat: [
                mat.emissive[0],
                mat.emissive[1],
                mat.emissive[2],
                mat.clearcoat,
            ],
            mat_params: [mat.roughness, mat.metallic, shader_mode, 0.0],
            _pad: [[0.0; 4]; 6],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawSource {
    Environment,
    Asset,
    Primitives,
}

/// Built-in procedural primitive shape for dynamic articulated bodies and debug overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtraShape {
    Box,
    Sphere,
}

/// One dynamic extra draw instance rendered via the shared unit box/sphere geometry buffer.
#[derive(Debug, Clone, Copy)]
pub struct ExtraDraw {
    pub shape: ExtraShape,
    pub model: Mat4,
    pub color: [f32; 4],
    pub roughness: f32,
    pub emissive: [f32; 3],
}

#[derive(Debug, Clone, Copy)]
pub struct DrawItem {
    pub source: DrawSource,
    pub index_offset: u32,
    pub index_count: u32,
    pub double_sided: bool,
}

/// Active GPU backend metadata reported by `RuntimeStatus`.
#[derive(Debug, Clone)]
pub struct BackendInfo {
    pub backend: String,
    pub adapter: String,
    pub surface_format: String,
}

/// Per-frame draw and culling telemetry.
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderStats {
    pub draw_calls: u32,
    pub culled_draws: u32,
    pub triangles: u32,
}

/// Camera parameters for one rendered frame.
#[derive(Debug, Clone, Copy)]
pub struct SceneViewState {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov_y_rad: f32,
    pub aspect: f32,
    pub time_sec: f32,
}

impl SceneViewState {
    pub fn build_frame_uniforms(&self, webgpu_depth: bool, is_srgb_surface: bool) -> (FrameUniforms, Mat4) {
        let view = look_at_rh(self.eye, self.target, Vec3::Y);
        let proj = if webgpu_depth {
            perspective_rh_webgpu(self.fov_y_rad, self.aspect, 0.08, 450.0)
        } else {
            perspective_rh_gl(self.fov_y_rad, self.aspect, 0.08, 450.0)
        };
        let vp = proj * view;
        let inv_vp = vp.inverse();
        let sun = Vec3::new(0.62, 0.36, -0.70).normalize();
        let gamma_inv = if is_srgb_surface { 1.0 } else { 1.0 / 2.2 };

        let uniforms = FrameUniforms {
            view_proj: vp.to_cols_array(),
            inv_view_proj: inv_vp.to_cols_array(),
            camera_pos: [self.eye.x, self.eye.y, self.eye.z, self.time_sec],
            sun_dir: [sun.x, sun.y, sun.z, 1.22],
            params: [gamma_inv, 0.0, 0.0, 0.0],
        };
        (uniforms, vp)
    }
}

/// Builds the frustum-culled draw list & packed uniform slab for environment + GLB scene graph + dynamic extras.
#[allow(clippy::too_many_arguments)]
pub fn collect_visible_draws(
    frustum: &Frustum,
    env_prims: &[PackedPrimitive],
    asset_meshes: Option<&[Vec<PackedPrimitive>]>,
    graph: Option<&SceneGraph>,
    prim_slices: Option<UnitPrimSlices>,
    extras: &[ExtraDraw],
    draws: &mut Vec<DrawItem>,
    slab: &mut Vec<DrawUniforms>,
) -> u32 {
    draws.clear();
    slab.clear();
    let mut culled = 0u32;

    // 1. Static environment draws
    for prim in env_prims {
        if draws.len() >= MAX_DRAWS {
            break;
        }
        if prim.cull_frustum && !frustum.intersects_sphere(prim.local_bounds.to_sphere()) {
            culled += 1;
            continue;
        }
        draws.push(DrawItem {
            source: DrawSource::Environment,
            index_offset: prim.index_offset,
            index_count: prim.index_count,
            double_sided: prim.material.double_sided,
        });
        slab.push(DrawUniforms::from_transform_and_material(
            Mat4::IDENTITY,
            &prim.material,
            prim.shader_mode,
        ));
    }

    // 2. Dynamic GLB scene graph draws
    if let (Some(meshes), Some(sg)) = (asset_meshes, graph) {
        for node in sg.nodes() {
            if !node.visible {
                continue;
            }
            let Some(mi) = node.mesh_index else {
                continue;
            };
            let Some(prims) = meshes.get(mi) else {
                continue;
            };
            for prim in prims {
                if draws.len() >= MAX_DRAWS {
                    break;
                }
                let world_bb = prim.local_bounds.transformed(node.world);
                if prim.cull_frustum && !frustum.intersects_sphere(world_bb.to_sphere()) {
                    culled += 1;
                    continue;
                }
                draws.push(DrawItem {
                    source: DrawSource::Asset,
                    index_offset: prim.index_offset,
                    index_count: prim.index_count,
                    double_sided: prim.material.double_sided,
                });
                slab.push(DrawUniforms::from_transform_and_material(
                    node.world,
                    &prim.material,
                    prim.shader_mode,
                ));
            }
        }
    }

    // 3. Dynamic procedural primitives (articulated Body mannequins, ragdolls, physics debug)
    if let Some(slices) = prim_slices {
        for ex in extras {
            if draws.len() >= MAX_DRAWS {
                break;
            }
            let (index_offset, index_count) = match ex.shape {
                ExtraShape::Box => (slices.box_index_offset, slices.box_index_count),
                ExtraShape::Sphere => (slices.sphere_index_offset, slices.sphere_index_count),
            };
            let mat = MaterialAsset {
                base_color: ex.color,
                roughness: ex.roughness,
                emissive: ex.emissive,
                ..Default::default()
            };
            draws.push(DrawItem {
                source: DrawSource::Primitives,
                index_offset,
                index_count,
                double_sided: false,
            });
            slab.push(DrawUniforms::from_transform_and_material(ex.model, &mat, 0.0));
        }
    }

    culled
}

#[cfg(target_arch = "wasm32")]
enum ActiveBackend {
    WebGpu(webgpu_backend::WebGpuBackend),
    WebGl2(webgl2_backend::WebGl2Backend),
}

/// Unified browser 3D PBR renderer selecting WebGPU first and falling back to WebGL2 automatically.
#[cfg(target_arch = "wasm32")]
pub struct SceneRenderer {
    backend: ActiveBackend,
    env_prims: Vec<PackedPrimitive>,
    prim_slices: UnitPrimSlices,
    asset_meshes: Option<Vec<Vec<PackedPrimitive>>>,
    draw_scratch: Vec<DrawItem>,
    slab_scratch: Vec<DrawUniforms>,
    width: u32,
    height: u32,
}

/// Selects the built-in static environment mesh for [`SceneRenderer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvironmentPreset {
    ShowcaseTurntable,
    ProvingGround,
}

#[cfg(target_arch = "wasm32")]
impl SceneRenderer {
    pub async fn init(
        canvas: web_sys::HtmlCanvasElement,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        Self::init_with_preset(canvas, width, height, EnvironmentPreset::ShowcaseTurntable).await
    }

    pub async fn init_with_preset(
        canvas: web_sys::HtmlCanvasElement,
        width: u32,
        height: u32,
        preset: EnvironmentPreset,
    ) -> Result<Self, String> {
        let env_buf = match preset {
            EnvironmentPreset::ShowcaseTurntable => scene_mesh::build_environment_buffer(),
            EnvironmentPreset::ProvingGround => scene_mesh::build_proving_ground_buffer(),
        };
        Self::init_with_environment(canvas, width, height, env_buf).await
    }

    pub async fn init_with_environment(
        canvas: web_sys::HtmlCanvasElement,
        width: u32,
        height: u32,
        env_buf: PackedBuffer,
    ) -> Result<Self, String> {
        let (prim_buf, prim_slices) = scene_mesh::build_unit_primitives_buffer();
        let w = width.max(1);
        let h = height.max(1);

        let backend = match webgpu_backend::WebGpuBackend::try_init(
            canvas.clone(),
            w,
            h,
            &env_buf,
            &prim_buf,
        )
        .await
        {
            Ok(gpu) => ActiveBackend::WebGpu(gpu),
            Err(_) => {
                let gl = webgl2_backend::WebGl2Backend::init(&canvas, w, h, &env_buf, &prim_buf)?;
                ActiveBackend::WebGl2(gl)
            }
        };

        let env_prims = env_buf.meshes.into_iter().next().unwrap_or_default();
        Ok(Self {
            backend,
            env_prims,
            prim_slices,
            asset_meshes: None,
            draw_scratch: Vec::with_capacity(256),
            slab_scratch: Vec::with_capacity(256),
            width: w,
            height: h,
        })
    }

    /// Replaces the static environment geometry buffer on the GPU (e.g., when loading a new `world.json`).
    pub fn set_environment(&mut self, env_buf: PackedBuffer) {
        match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.upload_environment(&env_buf),
            ActiveBackend::WebGl2(b) => b.upload_environment(&env_buf),
        }
        self.env_prims = env_buf.meshes.into_iter().next().unwrap_or_default();
    }

    /// Uploads a parsed GLB asset to the GPU, replacing any previously loaded asset.
    pub fn set_glb(&mut self, asset: &p3ge_assets::LoadedGlb) {
        let packed = scene_mesh::pack_glb_meshes(asset);
        match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.upload_asset(&packed),
            ActiveBackend::WebGl2(b) => b.upload_asset(&packed),
        }
        self.asset_meshes = Some(packed.meshes);
    }

    /// Updates deformed vertices (e.g., CPU-skinned rider or dented car body) directly in the GPU asset VBO.
    pub fn update_asset_primitive_vertices(
        &mut self,
        mesh_index: usize,
        prim_index: usize,
        verts: &[MeshVertex],
    ) {
        let Some(prim) = self
            .asset_meshes
            .as_ref()
            .and_then(|m| m.get(mesh_index))
            .and_then(|ps| ps.get(prim_index))
        else {
            return;
        };
        if verts.len() != prim.vertex_count as usize {
            return;
        }
        let byte_offset = (prim.vertex_offset as usize) * core::mem::size_of::<MeshVertex>();
        match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.update_asset_vertices(byte_offset as u64, verts),
            ActiveBackend::WebGl2(b) => b.update_asset_vertices(byte_offset as i32, verts),
        }
    }

    pub fn backend_info(&self) -> &BackendInfo {
        match &self.backend {
            ActiveBackend::WebGpu(b) => b.info(),
            ActiveBackend::WebGl2(b) => b.info(),
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.width == w && self.height == h {
            return;
        }
        self.width = w;
        self.height = h;
        match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.resize(w, h),
            ActiveBackend::WebGl2(b) => b.resize(w, h),
        }
    }

    pub fn render(&mut self, view: &SceneViewState, graph: Option<&SceneGraph>) -> RenderStats {
        self.render_with_extras(view, graph, &[])
    }

    pub fn render_with_extras(
        &mut self,
        view: &SceneViewState,
        graph: Option<&SceneGraph>,
        extras: &[ExtraDraw],
    ) -> RenderStats {
        let (webgpu_z, is_srgb) = match &self.backend {
            ActiveBackend::WebGpu(b) => (true, b.is_srgb_surface()),
            ActiveBackend::WebGl2(_) => (false, false),
        };
        let (frame, vp) = view.build_frame_uniforms(webgpu_z, is_srgb);
        let frustum = Frustum::from_view_proj(vp, webgpu_z);

        let culled = collect_visible_draws(
            &frustum,
            &self.env_prims,
            self.asset_meshes.as_deref(),
            graph,
            Some(self.prim_slices),
            extras,
            &mut self.draw_scratch,
            &mut self.slab_scratch,
        );

        match &mut self.backend {
            ActiveBackend::WebGpu(b) => {
                b.render(&frame, &self.draw_scratch, &self.slab_scratch, culled)
            }
            ActiveBackend::WebGl2(b) => {
                b.render(&frame, &self.draw_scratch, &self.slab_scratch, culled)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_and_vertex_alignments_match_wgsl_spec() {
        assert_eq!(core::mem::size_of::<FrameUniforms>(), 176);
        assert_eq!(core::mem::size_of::<DrawUniforms>(), 256);
        assert_eq!(core::mem::size_of::<scene_mesh::MeshVertex>(), 32);
    }

    #[test]
    fn view_uniforms_and_frustum_culling_work() {
        let env = scene_mesh::build_environment_buffer();
        let view = SceneViewState {
            eye: Vec3::new(3.5, 2.0, 4.5),
            target: Vec3::new(0.0, 0.8, 0.0),
            fov_y_rad: 48.0_f32.to_radians(),
            aspect: 16.0 / 9.0,
            time_sec: 1.0,
        };
        let (u, vp) = view.build_frame_uniforms(true, false);
        assert!(u.inv_view_proj.iter().all(|v| v.is_finite()));

        let fr = Frustum::from_view_proj(vp, true);
        let mut draws = Vec::new();
        let mut slab = Vec::new();
        let culled =
            collect_visible_draws(&fr, &env.meshes[0], None, None, None, &[], &mut draws, &mut slab);
        assert!(!draws.is_empty());
        assert_eq!(draws.len(), slab.len());
        // At least one pylon behind the camera (+5.4, +5.4) is culled from this camera angle
        assert!(culled > 0, "expected some behind-camera environment primitives to be culled");
    }
}
