//! P3GE rendering layer (`wgpu` WebGPU + WGSL primary, MIT-pure WebGL2 fallback).
//!
//! Phase 5 adds:
//! - HDR linear pipeline (`Rgba16Float`) + half-res bloom + screen-space cavity AO + ACESFilmic + speed lines
//! - Cascaded Shadow Maps (1/2/3 texel-snapped cascades with PCF)
//! - Triplanar procedural world materials + native vehicle dirt (`mud`, `foam`, `wet`) + punctual point lights
//! - 12m chunked instanced procedural grass with wind & vehicle push
//! - Pooled billboard particles (soft alpha & additive glow), road skid marks, and gore splats
//! - Dynamic quality tiers (`low`, `med`, `high`)

pub mod atmosphere;
pub mod csm;
pub mod environment;
pub mod quality;
pub mod scene_mesh;

pub use atmosphere::{AtmosphereConfig, WeatherKind};

#[cfg(target_arch = "wasm32")]
mod webgl2_backend;
#[cfg(target_arch = "wasm32")]
mod webgpu_backend;

use bytemuck::{Pod, Zeroable};
use csm::compute_cascades;
use environment::{GoreSplat, GpuPointLight, ParticleInstance, SkidQuad, MAX_POINT_LIGHTS};
#[cfg(target_arch = "wasm32")]
use environment::GrassInstance;
use p3ge_assets::MaterialAsset;
use p3ge_math::{look_at_rh, perspective_rh_gl, perspective_rh_webgpu, Mat3, Mat4, Vec3};
use p3ge_scene::{Frustum, SceneGraph};
use quality::QualitySettings;
#[cfg(any(target_arch = "wasm32", test))]
use quality::QualityTier;
use scene_mesh::{MeshVertex, PackedPrimitive, UnitPrimSlices};
#[cfg(target_arch = "wasm32")]
use scene_mesh::PackedBuffer;

/// Maximum number of per-draw slots in the persistent GPU uniform slab.
pub const MAX_DRAWS: usize = 1024;
/// Pre-allocated vertex capacity for batched ground decals (tire skids + gore splats).
pub const MAX_DECAL_VERTS: usize = 4096;
/// Pre-allocated index capacity for batched ground decals.
pub const MAX_DECAL_INDICES: usize = 6144;

/// Per-frame GPU uniform block (784 bytes, 16-byte aligned, matches all WGSL shaders).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct FrameUniforms {
    pub view_proj: [f32; 16],
    pub inv_view_proj: [f32; 16],
    pub view_mat: [f32; 16],
    pub csm_vp0: [f32; 16],
    pub csm_vp1: [f32; 16],
    pub csm_vp2: [f32; 16],
    pub csm_splits: [f32; 4],
    pub camera_pos: [f32; 4],
    pub sun_dir: [f32; 4],
    /// `x` = gamma_inv, `y` = shadow_texel_size, `z` = speed_kmh, `w` = point_light_count
    pub params: [f32; 4],
    /// `x` = bloom_strength, `y` = ao_strength, `z` = grass_radius, `w` = fog_density
    pub post_params: [f32; 4],
    /// `xyz` = vehicle/character world pos for grass push, `w` = push radius
    pub push_pos: [f32; 4],
    pub point_lights: [GpuPointLight; MAX_POINT_LIGHTS],
    /// `xyz` = sky zenith color, `w` = ambient scale
    pub sky_zenith: [f32; 4],
    /// `xyz` = sky horizon color, `w` = time_of_day (0..24)
    pub sky_horizon: [f32; 4],
    /// `xyz` = sun/moon light rgb, `w` = sun_intensity
    pub sun_color: [f32; 4],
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
    pub dirt_params: [f32; 4],
    pub _pad: [[f32; 4]; 5],
}

impl DrawUniforms {
    pub fn from_transform_and_material(
        model: Mat4,
        mat: &MaterialAsset,
        shader_mode: f32,
        dirt_params: [f32; 4],
    ) -> Self {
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
            dirt_params,
            _pad: [[0.0; 4]; 5],
        }
    }

    pub fn with_albedo_texture(mut self, enabled: bool) -> Self {
        self.mat_params[3] = if enabled { 1.0 } else { 0.0 };
        self
    }
}

/// Opaque handle to a GPU 2D RGBA texture inside [`SceneRenderer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureHandle(pub usize);

impl TextureHandle {
    /// Built-in 1×1 opaque white fallback texture (always slot `0`).
    pub const WHITE: Self = Self(0);
}

/// Opaque handle to a registered dynamic GLB mesh asset inside [`SceneRenderer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MeshHandle(pub usize);

/// One dynamic GLB scene instance drawn with its own [`SceneGraph`] and dirt state.
#[derive(Debug, Clone, Copy)]
pub struct SceneInstance<'a> {
    pub handle: MeshHandle,
    pub graph: &'a SceneGraph,
    pub dirt: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawSource {
    Environment,
    Asset(usize),
    Primitives,
    DynamicBatch,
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
    pub cast_shadow: bool,
    pub texture_slot: usize,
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

/// Optional Phase 5+ per-frame environment, multi-GLB instances & FX inputs.
#[derive(Debug, Clone, Copy)]
pub struct RenderFrameExtras<'a> {
    pub instances: &'a [SceneInstance<'a>],
    pub extra_draws: &'a [ExtraDraw],
    pub point_lights: &'a [GpuPointLight],
    pub soft_particles: &'a [ParticleInstance],
    pub glow_particles: &'a [ParticleInstance],
    pub skids: &'a [SkidQuad],
    pub splats: &'a [GoreSplat],
    pub vehicle_dirt: [f32; 4],
    pub grass_push: [f32; 4],
    pub speed_kmh: f32,
    pub atmosphere: Option<AtmosphereConfig>,
}

impl<'a> Default for RenderFrameExtras<'a> {
    fn default() -> Self {
        Self {
            instances: &[],
            extra_draws: &[],
            point_lights: &[],
            soft_particles: &[],
            glow_particles: &[],
            skids: &[],
            splats: &[],
            vehicle_dirt: [0.0; 4],
            grass_push: [0.0, -1000.0, 0.0, 1.6],
            speed_kmh: 0.0,
            atmosphere: None,
        }
    }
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
    pub fn build_frame_uniforms(
        &self,
        webgpu_depth: bool,
        is_srgb_surface: bool,
        quality: &QualitySettings,
        extras: &RenderFrameExtras<'_>,
    ) -> (FrameUniforms, Mat4) {
        let view = look_at_rh(self.eye, self.target, Vec3::Y);
        let proj = if webgpu_depth {
            perspective_rh_webgpu(self.fov_y_rad, self.aspect, 0.08, 450.0)
        } else {
            perspective_rh_gl(self.fov_y_rad, self.aspect, 0.08, 450.0)
        };
        let vp = proj * view;
        let inv_vp = vp.inverse();
        let atmo = extras.atmosphere.unwrap_or_default();
        let sun = atmo.sun_dir.normalize_or_zero();
        let gamma_inv = if is_srgb_surface { 1.0 } else { 1.0 / 2.2 };

        let csm = compute_cascades(
            view,
            self.fov_y_rad,
            self.aspect,
            0.08,
            sun,
            quality.shadow_cascades,
            quality.shadow_resolution,
            webgpu_depth,
        );

        let mut lights = [GpuPointLight::default(); MAX_POINT_LIGHTS];
        let light_count = extras.point_lights.len().min(MAX_POINT_LIGHTS);
        lights[..light_count].copy_from_slice(&extras.point_lights[..light_count]);

        let bloom_strength = if quality.bloom_enabled { 0.24 } else { 0.0 };
        let ao_strength = if quality.ao_enabled { 0.32 } else { 0.0 };
        let shadow_texel = 1.0 / (quality.shadow_resolution.max(128) as f32);

        let uniforms = FrameUniforms {
            view_proj: vp.to_cols_array(),
            inv_view_proj: inv_vp.to_cols_array(),
            view_mat: view.to_cols_array(),
            csm_vp0: csm.light_view_proj[0],
            csm_vp1: csm.light_view_proj[1],
            csm_vp2: csm.light_view_proj[2],
            csm_splits: csm.splits,
            camera_pos: [self.eye.x, self.eye.y, self.eye.z, self.time_sec],
            sun_dir: [sun.x, sun.y, sun.z, atmo.exposure],
            params: [gamma_inv, shadow_texel, extras.speed_kmh, light_count as f32],
            post_params: [bloom_strength, ao_strength, quality.grass_radius, atmo.fog_density],
            push_pos: extras.grass_push,
            point_lights: lights,
            sky_zenith: atmo.sky_zenith_uniform(),
            sky_horizon: atmo.sky_horizon_uniform(),
            sun_color: atmo.sun_color_uniform(),
        };
        (uniforms, vp)
    }
}

/// Packs up to 160 tire skid quads and 96 blood splat discs into one shared dynamic GPU batch,
/// collapsing up to 256 separate draw calls down to at most 2 draw calls (Faz T8).
pub fn build_decal_batch_geometry(
    skids: &[SkidQuad],
    splats: &[GoreSplat],
    verts: &mut Vec<MeshVertex>,
    indices: &mut Vec<u32>,
) -> (u32, u32) {
    verts.clear();
    indices.clear();

    // 1. Tire skid quads
    let mut skid_idx_count = 0u32;
    for skid in skids.iter().rev().take(160) {
        if verts.len() + 4 > MAX_DECAL_VERTS || indices.len() + 6 > MAX_DECAL_INDICES {
            break;
        }
        let diff = skid.p1 - skid.p0;
        let len = diff.x.hypot(diff.z).max(0.05);
        let rx = (diff.z / len) * (skid.width * 0.5);
        let rz = (-diff.x / len) * (skid.width * 0.5);
        let base = verts.len() as u32;
        let y0 = skid.p0.y + 0.018;
        let y1 = skid.p1.y + 0.018;
        let n = [0.0, 1.0, 0.0];
        verts.push(MeshVertex { position: [skid.p0.x - rx, y0, skid.p0.z - rz], normal: n, uv: [0.0, 0.0] });
        verts.push(MeshVertex { position: [skid.p0.x + rx, y0, skid.p0.z + rz], normal: n, uv: [1.0, 0.0] });
        verts.push(MeshVertex { position: [skid.p1.x + rx, y1, skid.p1.z + rz], normal: n, uv: [1.0, 1.0] });
        verts.push(MeshVertex { position: [skid.p1.x - rx, y1, skid.p1.z - rz], normal: n, uv: [0.0, 1.0] });
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        skid_idx_count += 6;
    }

    // 2. Ground blood splat 8-gon discs
    let mut splat_idx_count = 0u32;
    const SIDES: usize = 8;
    for splat in splats.iter().rev().take(96) {
        if verts.len() + SIDES + 1 > MAX_DECAL_VERTS || indices.len() + SIDES * 3 > MAX_DECAL_INDICES {
            break;
        }
        let base = verts.len() as u32;
        let y = splat.pos.y + 0.014;
        let n = [0.0, 1.0, 0.0];
        verts.push(MeshVertex { position: [splat.pos.x, y, splat.pos.z], normal: n, uv: [0.5, 0.5] });
        for s in 0..SIDES {
            let a = (s as f32 / SIDES as f32) * core::f32::consts::TAU;
            let (sa, ca) = a.sin_cos();
            verts.push(MeshVertex {
                position: [splat.pos.x + ca * splat.radius, y, splat.pos.z + sa * splat.radius],
                normal: n,
                uv: [0.5 + 0.5 * ca, 0.5 + 0.5 * sa],
            });
        }
        for s in 0..SIDES as u32 {
            let next = if s + 1 == SIDES as u32 { 0 } else { s + 1 };
            indices.extend_from_slice(&[base, base + 1 + next, base + 1 + s]);
        }
        splat_idx_count += (SIDES * 3) as u32;
    }

    (skid_idx_count, splat_idx_count)
}

/// Builds the frustum-culled draw list & packed uniform slab for environment + multi-GLB scene graphs + dynamic extras.
#[allow(clippy::too_many_arguments)]
pub fn collect_visible_draws(
    frustum: &Frustum,
    env_prims: &[PackedPrimitive],
    asset_slots: &[Option<Vec<Vec<PackedPrimitive>>>],
    asset_tex_maps: &[Vec<TextureHandle>],
    graph: Option<&SceneGraph>,
    prim_slices: Option<UnitPrimSlices>,
    extras: &RenderFrameExtras<'_>,
    decal_counts: (u32, u32),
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
        let cast_shadow = prim.shader_mode < 0.5 || prim.shader_mode >= 3.5;
        draws.push(DrawItem {
            source: DrawSource::Environment,
            index_offset: prim.index_offset,
            index_count: prim.index_count,
            double_sided: prim.material.double_sided,
            cast_shadow,
            texture_slot: 0,
        });
        slab.push(DrawUniforms::from_transform_and_material(
            Mat4::IDENTITY,
            &prim.material,
            prim.shader_mode,
            [0.0; 4],
        ));
    }

    // Helper to append one SceneGraph bound to a registered asset slot.
    let mut append_graph = |slot_idx: usize, sg: &SceneGraph, dirt: [f32; 4]| {
        let Some(Some(meshes)) = asset_slots.get(slot_idx) else {
            return;
        };
        let tex_map = asset_tex_maps.get(slot_idx).map(Vec::as_slice).unwrap_or(&[]);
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
                let tex_slot = prim
                    .material
                    .base_color_texture
                    .and_then(|ti| tex_map.get(ti).copied())
                    .map(|h| h.0)
                    .unwrap_or(0);
                draws.push(DrawItem {
                    source: DrawSource::Asset(slot_idx),
                    index_offset: prim.index_offset,
                    index_count: prim.index_count,
                    double_sided: prim.material.double_sided,
                    cast_shadow: true,
                    texture_slot: tex_slot,
                });
                slab.push(
                    DrawUniforms::from_transform_and_material(
                        node.world,
                        &prim.material,
                        prim.shader_mode,
                        dirt,
                    )
                    .with_albedo_texture(tex_slot != 0),
                );
            }
        }
    };

    // 2a. Legacy primary GLB scene graph (slot 0)
    if let Some(sg) = graph {
        append_graph(0, sg, extras.vehicle_dirt);
    }

    // 2b. Additional multi-GLB dynamic instances (Faz T3)
    for inst in extras.instances {
        append_graph(inst.handle.0, inst.graph, inst.dirt);
    }

    // 3. Dynamic procedural primitives (articulated Body mannequins, ragdolls, physics debug, skids & gore splats)
    if let Some(slices) = prim_slices {
        for ex in extras.extra_draws {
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
                cast_shadow: true,
                texture_slot: 0,
            });
            slab.push(DrawUniforms::from_transform_and_material(
                ex.model,
                &mat,
                0.0,
                [0.0; 4],
            ));
        }

        // 4. Batched ground decals (1 draw call for all skids + 1 draw call for all splats)
        let (skid_idx_count, splat_idx_count) = decal_counts;
        if skid_idx_count > 0 && draws.len() < MAX_DRAWS {
            let mat = MaterialAsset {
                base_color: [0.05, 0.045, 0.055, 0.85],
                roughness: 0.92,
                ..Default::default()
            };
            draws.push(DrawItem {
                source: DrawSource::DynamicBatch,
                index_offset: 0,
                index_count: skid_idx_count,
                double_sided: true,
                cast_shadow: false,
                texture_slot: 0,
            });
            slab.push(DrawUniforms::from_transform_and_material(
                Mat4::IDENTITY,
                &mat,
                0.0,
                [0.0; 4],
            ));
        }
        if splat_idx_count > 0 && draws.len() < MAX_DRAWS {
            let mat = MaterialAsset {
                base_color: [0.22, 0.012, 0.012, 0.95],
                roughness: 0.14,
                clearcoat: 0.85,
                ..Default::default()
            };
            draws.push(DrawItem {
                source: DrawSource::DynamicBatch,
                index_offset: skid_idx_count,
                index_count: splat_idx_count,
                double_sided: true,
                cast_shadow: false,
                texture_slot: 0,
            });
            slab.push(DrawUniforms::from_transform_and_material(
                Mat4::IDENTITY,
                &mat,
                0.0,
                [0.0; 4],
            ));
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
    asset_slots: Vec<Option<Vec<Vec<PackedPrimitive>>>>,
    asset_tex_maps: Vec<Vec<TextureHandle>>,
    draw_scratch: Vec<DrawItem>,
    slab_scratch: Vec<DrawUniforms>,
    decal_verts: Vec<MeshVertex>,
    decal_indices: Vec<u32>,
    quality: QualitySettings,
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
        let quality = QualityTier::High.settings();

        let backend = match webgpu_backend::WebGpuBackend::try_init(
            canvas.clone(),
            w,
            h,
            &env_buf,
            &prim_buf,
            quality,
        )
        .await
        {
            Ok(gpu) => ActiveBackend::WebGpu(gpu),
            Err(_) => {
                let gl = webgl2_backend::WebGl2Backend::init(&canvas, w, h, &env_buf, &prim_buf, quality)?;
                ActiveBackend::WebGl2(gl)
            }
        };

        let env_prims = env_buf.meshes.into_iter().next().unwrap_or_default();
        Ok(Self {
            backend,
            env_prims,
            prim_slices,
            asset_slots: vec![None],
            asset_tex_maps: vec![Vec::new()],
            draw_scratch: Vec::with_capacity(256),
            slab_scratch: Vec::with_capacity(256),
            decal_verts: Vec::with_capacity(512),
            decal_indices: Vec::with_capacity(1024),
            quality,
            width: w,
            height: h,
        })
    }

    pub fn quality_settings(&self) -> QualitySettings {
        self.quality
    }

    pub fn set_quality_tier(&mut self, tier: QualityTier) {
        let next = tier.settings();
        if next.tier == self.quality.tier {
            return;
        }
        self.quality = next;
        match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.set_quality(next),
            ActiveBackend::WebGl2(b) => b.set_quality(next),
        }
    }

    /// Uploads updated chunked grass instances to the GPU.
    pub fn upload_grass_instances(&mut self, instances: &[GrassInstance]) {
        match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.upload_grass_instances(instances),
            ActiveBackend::WebGl2(b) => b.upload_grass_instances(instances),
        }
    }

    /// Replaces the static environment geometry buffer on the GPU (e.g., when loading a new `world.json`).
    pub fn set_environment(&mut self, env_buf: PackedBuffer) {
        match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.upload_environment(&env_buf),
            ActiveBackend::WebGl2(b) => b.upload_environment(&env_buf),
        }
        self.env_prims = env_buf.meshes.into_iter().next().unwrap_or_default();
    }

    /// Uploads a parsed GLB asset into the legacy primary slot (`MeshHandle(0)`), replacing any previous primary asset.
    pub fn set_glb(&mut self, asset: &p3ge_assets::LoadedGlb) {
        let packed = scene_mesh::pack_glb_meshes(asset);
        match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.upload_asset_slot(0, &packed),
            ActiveBackend::WebGl2(b) => b.upload_asset_slot(0, &packed),
        }
        if self.asset_slots.is_empty() {
            self.asset_slots.push(Some(packed.meshes));
            self.asset_tex_maps.push(Vec::new());
        } else {
            self.asset_slots[0] = Some(packed.meshes);
            if self.asset_tex_maps.is_empty() {
                self.asset_tex_maps.push(Vec::new());
            } else {
                self.asset_tex_maps[0].clear();
            }
        }
    }

    /// Registers a dynamic GLB asset into the multi-asset GPU registry and returns its [`MeshHandle`].
    pub fn register_glb(&mut self, asset: &p3ge_assets::LoadedGlb) -> MeshHandle {
        let packed = scene_mesh::pack_glb_meshes(asset);
        let slot = self
            .asset_slots
            .iter()
            .enumerate()
            .skip(1)
            .find_map(|(i, s)| if s.is_none() { Some(i) } else { None })
            .unwrap_or_else(|| {
                self.asset_slots.push(None);
                self.asset_tex_maps.push(Vec::new());
                self.asset_slots.len() - 1
            });
        match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.upload_asset_slot(slot, &packed),
            ActiveBackend::WebGl2(b) => b.upload_asset_slot(slot, &packed),
        }
        self.asset_slots[slot] = Some(packed.meshes);
        if self.asset_tex_maps.len() <= slot {
            self.asset_tex_maps.resize_with(slot + 1, Vec::new);
        }
        self.asset_tex_maps[slot].clear();
        MeshHandle(slot)
    }

    /// Uploads an RGBA8 2D texture to the GPU (zero external image-crate dependencies) and returns its [`TextureHandle`].
    pub fn register_texture_rgba(&mut self, width: u32, height: u32, rgba: &[u8]) -> TextureHandle {
        let idx = match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.upload_texture_rgba(width, height, rgba),
            ActiveBackend::WebGl2(b) => b.upload_texture_rgba(width, height, rgba),
        };
        TextureHandle(idx)
    }

    /// Binds a slice of uploaded [`TextureHandle`]s matching the image indices of a registered GLB asset.
    pub fn set_asset_texture_map(&mut self, handle: MeshHandle, tex_map: Vec<TextureHandle>) {
        if self.asset_tex_maps.len() <= handle.0 {
            self.asset_tex_maps.resize_with(handle.0 + 1, Vec::new);
        }
        self.asset_tex_maps[handle.0] = tex_map;
    }

    /// Frees a previously registered GLB mesh handle from GPU memory.
    pub fn unregister_glb(&mut self, handle: MeshHandle) {
        if handle.0 == 0 || handle.0 >= self.asset_slots.len() {
            return;
        }
        self.asset_slots[handle.0] = None;
        if let Some(tm) = self.asset_tex_maps.get_mut(handle.0) {
            tm.clear();
        }
        match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.remove_asset_slot(handle.0),
            ActiveBackend::WebGl2(b) => b.remove_asset_slot(handle.0),
        }
    }

    /// Number of currently occupied dynamic GLB slots (including legacy slot 0 if loaded).
    pub fn registered_mesh_count(&self) -> usize {
        self.asset_slots.iter().filter(|s| s.is_some()).count()
    }

    /// Updates deformed vertices (e.g., CPU-skinned rider or dented car body) in the legacy primary slot (`MeshHandle(0)`).
    pub fn update_asset_primitive_vertices(
        &mut self,
        mesh_index: usize,
        prim_index: usize,
        verts: &[MeshVertex],
    ) {
        self.update_registered_primitive_vertices(MeshHandle(0), mesh_index, prim_index, verts);
    }

    /// Updates deformed vertices for any registered dynamic GLB slot directly in its GPU VBO.
    pub fn update_registered_primitive_vertices(
        &mut self,
        handle: MeshHandle,
        mesh_index: usize,
        prim_index: usize,
        verts: &[MeshVertex],
    ) {
        let Some(prim) = self
            .asset_slots
            .get(handle.0)
            .and_then(|s| s.as_ref())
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
            ActiveBackend::WebGpu(b) => b.update_asset_slot_vertices(handle.0, byte_offset as u64, verts),
            ActiveBackend::WebGl2(b) => b.update_asset_slot_vertices(handle.0, byte_offset as i32, verts),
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
        let extras = RenderFrameExtras::default();
        self.render_frame(view, graph, &extras)
    }

    pub fn render_with_extras(
        &mut self,
        view: &SceneViewState,
        graph: Option<&SceneGraph>,
        extra_draws: &[ExtraDraw],
    ) -> RenderStats {
        let extras = RenderFrameExtras {
            extra_draws,
            ..Default::default()
        };
        self.render_frame(view, graph, &extras)
    }

    pub fn render_frame(
        &mut self,
        view: &SceneViewState,
        graph: Option<&SceneGraph>,
        extras: &RenderFrameExtras<'_>,
    ) -> RenderStats {
        let (webgpu_z, is_srgb) = match &self.backend {
            ActiveBackend::WebGpu(b) => (true, b.is_srgb_surface()),
            ActiveBackend::WebGl2(_) => (false, false),
        };
        let (frame, vp) = view.build_frame_uniforms(webgpu_z, is_srgb, &self.quality, extras);
        let frustum = Frustum::from_view_proj(vp, webgpu_z);

        let decal_counts = build_decal_batch_geometry(
            extras.skids,
            extras.splats,
            &mut self.decal_verts,
            &mut self.decal_indices,
        );
        if !self.decal_verts.is_empty() && !self.decal_indices.is_empty() {
            match &mut self.backend {
                ActiveBackend::WebGpu(b) => b.upload_decal_batch(&self.decal_verts, &self.decal_indices),
                ActiveBackend::WebGl2(b) => b.upload_decal_batch(&self.decal_verts, &self.decal_indices),
            }
        }

        let culled = collect_visible_draws(
            &frustum,
            &self.env_prims,
            &self.asset_slots,
            &self.asset_tex_maps,
            graph,
            Some(self.prim_slices),
            extras,
            decal_counts,
            &mut self.draw_scratch,
            &mut self.slab_scratch,
        );

        match &mut self.backend {
            ActiveBackend::WebGpu(b) => b.render(
                &frame,
                &self.draw_scratch,
                &self.slab_scratch,
                extras.soft_particles,
                extras.glow_particles,
                culled,
            ),
            ActiveBackend::WebGl2(b) => b.render(
                &frame,
                &self.draw_scratch,
                &self.slab_scratch,
                extras.soft_particles,
                extras.glow_particles,
                culled,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_and_vertex_alignments_match_wgsl_spec() {
        assert_eq!(core::mem::size_of::<FrameUniforms>(), 784);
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
        let q = QualityTier::High.settings();
        let extras = RenderFrameExtras::default();
        let (u, vp) = view.build_frame_uniforms(true, false, &q, &extras);
        assert!(u.inv_view_proj.iter().all(|v| v.is_finite()));
        assert_eq!(u.csm_splits[3] as u32, 3);

        let fr = Frustum::from_view_proj(vp, true);
        let mut draws = Vec::new();
        let mut slab = Vec::new();
        let culled = collect_visible_draws(
            &fr,
            &env.meshes[0],
            &[],
            &[],
            None,
            None,
            &extras,
            (0, 0),
            &mut draws,
            &mut slab,
        );
        assert!(!draws.is_empty());
        assert_eq!(draws.len(), slab.len());
        assert!(culled > 0, "expected some behind-camera environment primitives to be culled");
    }

    #[test]
    fn collect_visible_draws_handles_multiple_registered_glb_instances() {
        let mut p1 = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        p1.push("../../examples/drive/assets/chopper.glb");
        let glb1 = p3ge_assets::load_glb_bytes("chopper.glb", &std::fs::read(&p1).unwrap()).unwrap();
        let mut p2 = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        p2.push("../../examples/drive/assets/atv.glb");
        let glb2 = p3ge_assets::load_glb_bytes("atv.glb", &std::fs::read(&p2).unwrap()).unwrap();

        let slots = vec![
            Some(scene_mesh::pack_glb_meshes(&glb1).meshes),
            Some(scene_mesh::pack_glb_meshes(&glb2).meshes),
        ];
        let mut g1 = SceneGraph::from_glb(&glb1);
        g1.update_world_transforms();
        let mut g2 = SceneGraph::from_glb(&glb2);
        if let Some(root) = g2.find_by_name("Body").or_else(|| if !g2.nodes().is_empty() { Some(p3ge_scene::NodeId(0)) } else { None }) {
            if let Some(n) = g2.get_mut(root) {
                n.local.translation = Vec3::new(2.5, 0.0, 0.0);
            }
        }
        g2.update_world_transforms();

        let view = SceneViewState {
            eye: Vec3::new(1.5, 2.5, 9.0),
            target: Vec3::new(1.0, 0.8, 0.0),
            fov_y_rad: 55.0_f32.to_radians(),
            aspect: 16.0 / 9.0,
            time_sec: 0.0,
        };
        let q = QualityTier::High.settings();
        let insts = [SceneInstance {
            handle: MeshHandle(1),
            graph: &g2,
            dirt: [0.2, 0.0, 0.1, 0.0],
        }];
        let extras = RenderFrameExtras {
            instances: &insts,
            ..Default::default()
        };
        let (_u, vp) = view.build_frame_uniforms(true, false, &q, &extras);
        let fr = Frustum::from_view_proj(vp, true);

        let mut draws = Vec::new();
        let mut slab = Vec::new();
        let _ = collect_visible_draws(&fr, &[], &slots, &[], Some(&g1), None, &extras, (0, 0), &mut draws, &mut slab);
        let slot0_draws = draws.iter().filter(|d| d.source == DrawSource::Asset(0)).count();
        let slot1_draws = draws.iter().filter(|d| d.source == DrawSource::Asset(1)).count();
        assert!(slot0_draws > 0, "expected primary GLB (slot 0) draws");
        assert!(slot1_draws > 0, "expected second registered GLB (slot 1) draws");
        assert_eq!(draws.len(), slab.len());

        // Verify texture slot resolution when a material has base_color_texture
        let mut tex_slots = slots;
        if let Some(Some(meshes)) = tex_slots.get_mut(0) {
            if let Some(first_prim) = meshes.iter_mut().flatten().next() {
                first_prim.material.base_color_texture = Some(0);
            }
        }
        let tex_maps = vec![vec![TextureHandle(3)], Vec::new()];
        let _ = collect_visible_draws(&fr, &[], &tex_slots, &tex_maps, Some(&g1), None, &extras, (0, 0), &mut draws, &mut slab);
        let textured_idx = draws
            .iter()
            .position(|d| d.texture_slot == 3)
            .expect("expected draw item bound to TextureHandle(3)");
        assert!((slab[textured_idx].mat_params[3] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn decal_batching_collapses_150_skids_and_splats_into_two_draw_calls() {
        let skids: Vec<SkidQuad> = (0..100)
            .map(|i| SkidQuad {
                p0: Vec3::new(0.0, 0.0, i as f32),
                p1: Vec3::new(0.0, 0.0, i as f32 + 0.8),
                width: 0.25,
                alpha: 0.8,
            })
            .collect();
        let splats: Vec<GoreSplat> = (0..50)
            .map(|i| GoreSplat {
                pos: Vec3::new(i as f32 * 0.5, 0.0, -2.0),
                radius: 0.35,
                target_radius: 0.35,
            })
            .collect();
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        let counts = build_decal_batch_geometry(&skids, &splats, &mut verts, &mut indices);
        assert_eq!(counts.0, 100 * 6);
        assert_eq!(counts.1, 50 * 24);

        let view = SceneViewState {
            eye: Vec3::new(0.0, 5.0, 10.0),
            target: Vec3::ZERO,
            fov_y_rad: 60.0_f32.to_radians(),
            aspect: 1.77,
            time_sec: 0.0,
        };
        let q = QualityTier::High.settings();
        let extras = RenderFrameExtras {
            skids: &skids,
            splats: &splats,
            ..Default::default()
        };
        let (_u, vp) = view.build_frame_uniforms(true, false, &q, &extras);
        let fr = Frustum::from_view_proj(vp, true);
        let (_pb, slices) = scene_mesh::build_unit_primitives_buffer();

        let mut draws = Vec::new();
        let mut slab = Vec::new();
        let _ = collect_visible_draws(&fr, &[], &[], &[], None, Some(slices), &extras, counts, &mut draws, &mut slab);
        assert_eq!(draws.len(), 2, "100 skids + 50 splats must collapse into 2 batched draw calls");
        assert!(draws.iter().all(|d| d.source == DrawSource::DynamicBatch));
    }
}
