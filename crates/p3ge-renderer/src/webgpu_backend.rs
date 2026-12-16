//! WebGPU (`wgpu 31.0.1` + WGSL) Phase 5 HDR PBR rendering backend for `wasm32`.
//!
//! Passes:
//! 0. Cascaded Shadow Maps (`Depth32Float` 3-layer 2D array, 1..3 active cascades per quality tier)
//! 1. HDR Scene Pass (`Rgba16Float` + `Depth24Plus`):
//!    - Procedural golden-hour sky (`shaders/sky.wgsl`)
//!    - Frustum-culled GGX PBR + CSM + Triplanar + Vehicle Dirt + Point Lights (`shaders/pbr.wgsl`)
//!    - Chunked instanced grass with wind & vehicle push (`shaders/grass.wgsl`)
//!    - Pooled soft-alpha & additive-glow billboard particles (`shaders/particles.wgsl`)
//! 2. Half-res Bloom Extract & Dual-Kawase Blur (`shaders/postprocess.wgsl`, `med`/`high`)
//! 3. Post-Process Composite (`shaders/postprocess.wgsl` -> swapchain):
//!    HDR + Bloom + Cavity AO (`high`) + ACESFilmic + Vignette + High-Speed Lines

use crate::csm::MAX_CASCADES;
use crate::environment::{
    build_grass_clump_mesh, GrassBladeVertex, GrassInstance, ParticleInstance, MAX_PARTICLES,
};
use crate::quality::QualitySettings;
use crate::scene_mesh::{MeshVertex, PackedBuffer};
use crate::{
    BackendInfo, DrawItem, DrawSource, DrawUniforms, FrameUniforms, RenderStats, MAX_DECAL_INDICES,
    MAX_DECAL_VERTS, MAX_DRAWS,
};
use web_sys::HtmlCanvasElement;

const SKY_WGSL: &str = include_str!("../../../shaders/sky.wgsl");
const PBR_WGSL: &str = include_str!("../../../shaders/pbr.wgsl");
const GRASS_WGSL: &str = include_str!("../../../shaders/grass.wgsl");
const PARTICLES_WGSL: &str = include_str!("../../../shaders/particles.wgsl");
const POST_WGSL: &str = include_str!("../../../shaders/postprocess.wgsl");

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const MAX_GRASS_GPU: usize = 16384;

struct GpuMeshBuf {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
}

struct ShadowResources {
    resolution: u32,
    layer_views: [wgpu::TextureView; MAX_CASCADES],
    array_view: wgpu::TextureView,
}

struct RenderTargets {
    depth_view: wgpu::TextureView,
    hdr_view: wgpu::TextureView,
    bloom_a_view: wgpu::TextureView,
    bloom_b_view: wgpu::TextureView,
    post_bg_extract: wgpu::BindGroup,
    post_bg_blur: wgpu::BindGroup,
    post_bg_composite: wgpu::BindGroup,
}

pub struct WebGpuBackend {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    quality: QualitySettings,

    // Frame & draw uniform buffers + bind groups
    frame_uniform_buf: wgpu::Buffer,
    basic_frame_bind_group: wgpu::BindGroup,
    pbr_frame_bgl: wgpu::BindGroupLayout,
    pbr_frame_bind_group: wgpu::BindGroup,
    draw_uniform_buf: wgpu::Buffer,
    draw_bind_group: wgpu::BindGroup,
    tex_bgl: wgpu::BindGroupLayout,
    albedo_sampler: wgpu::Sampler,
    textures: Vec<wgpu::BindGroup>,
    post_bgl: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    linear_sampler: wgpu::Sampler,

    // Render targets & shadow cascades
    shadow: ShadowResources,
    targets: RenderTargets,

    // Pipelines
    shadow_pipelines: [wgpu::RenderPipeline; MAX_CASCADES],
    sky_pipeline: wgpu::RenderPipeline,
    pbr_cull_pipeline: wgpu::RenderPipeline,
    pbr_double_pipeline: wgpu::RenderPipeline,
    grass_pipeline: wgpu::RenderPipeline,
    particle_soft_pipeline: wgpu::RenderPipeline,
    particle_glow_pipeline: wgpu::RenderPipeline,
    bloom_extract_pipeline: wgpu::RenderPipeline,
    bloom_blur_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,

    // Geometry buffers
    env_gpu: GpuMeshBuf,
    prim_gpu: GpuMeshBuf,
    decal_gpu: GpuMeshBuf,
    asset_gpus: Vec<Option<GpuMeshBuf>>,
    grass_clump_vbo: wgpu::Buffer,
    grass_clump_ibo: wgpu::Buffer,
    grass_clump_indices: u32,
    grass_inst_buf: wgpu::Buffer,
    grass_inst_count: u32,
    soft_particle_buf: wgpu::Buffer,
    glow_particle_buf: wgpu::Buffer,

    is_srgb_surface: bool,
    info: BackendInfo,
}

impl WebGpuBackend {
    pub async fn try_init(
        canvas: HtmlCanvasElement,
        width: u32,
        height: u32,
        env_buf: &PackedBuffer,
        prim_buf: &PackedBuffer,
        quality: QualitySettings,
    ) -> Result<Self, String> {
        let win = web_sys::window().ok_or_else(|| String::from("no window"))?;
        let nav = win.navigator();
        let has_gpu = js_sys::Reflect::get(&nav, &"gpu".into())
            .map(|v| !v.is_undefined() && !v.is_null())
            .unwrap_or(false);
        if !has_gpu {
            return Err(String::from("navigator.gpu unavailable"));
        }

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        // Probe adapter & device BEFORE create_surface so WebGL2 fallback stays unlocked.
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| format!("request_adapter failed: {e}"))?;

        let adapter_info = adapter.get_info();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("p3ge-webgpu-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("request_device failed: {e}"))?;

        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(|e| format!("create_surface failed: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !is_srgb_format(*f))
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| String::from("no supported surface formats"))?;

        let w = width.max(1);
        let h = height.max(1);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: w,
            height: h,
            present_mode: wgpu::PresentMode::AutoVsync,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);

        // Compile Phase 5 WGSL shader modules
        let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("p3ge-sky-wgsl"),
            source: wgpu::ShaderSource::Wgsl(SKY_WGSL.into()),
        });
        let pbr_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("p3ge-pbr-wgsl"),
            source: wgpu::ShaderSource::Wgsl(PBR_WGSL.into()),
        });
        let grass_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("p3ge-grass-wgsl"),
            source: wgpu::ShaderSource::Wgsl(GRASS_WGSL.into()),
        });
        let particles_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("p3ge-particles-wgsl"),
            source: wgpu::ShaderSource::Wgsl(PARTICLES_WGSL.into()),
        });
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("p3ge-postprocess-wgsl"),
            source: wgpu::ShaderSource::Wgsl(POST_WGSL.into()),
        });

        // Samplers
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("p3ge-shadow-cmp-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("p3ge-linear-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let albedo_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("p3ge-albedo-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        // Frame uniform buffer
        let frame_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("p3ge-frame-uniforms"),
            size: core::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Basic frame BGL (binding 0 = FrameUniforms; used by shadow, sky, grass, particles)
        let basic_frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("p3ge-basic-frame-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let basic_frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("p3ge-basic-frame-bg"),
            layout: &basic_frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_uniform_buf.as_entire_binding(),
            }],
        });

        // PBR frame BGL (binding 0 = FrameUniforms, binding 1 = CSM depth array, binding 2 = cmp sampler)
        let pbr_frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("p3ge-pbr-frame-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });

        let shadow = create_shadow_resources(&device, quality.shadow_resolution);
        let pbr_frame_bind_group =
            create_pbr_frame_bg(&device, &pbr_frame_bgl, &frame_uniform_buf, &shadow.array_view, &shadow_sampler);

        // Per-draw dynamic uniform slab (256-byte stride)
        let draw_stride = core::mem::size_of::<DrawUniforms>() as u64;
        let draw_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("p3ge-draw-uniform-slab"),
            size: draw_stride * (MAX_DRAWS as u64),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let draw_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("p3ge-draw-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(draw_stride),
                },
                count: None,
            }],
        });
        let draw_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("p3ge-draw-bg"),
            layout: &draw_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &draw_uniform_buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(draw_stride),
                }),
            }],
        });

        // Per-material albedo texture BGL (@group(2): 0 = texture_2d, 1 = sampler)
        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("p3ge-tex-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let white_tex_bg = create_rgba_texture_bg(&device, &queue, &tex_bgl, &albedo_sampler, 1, 1, &[255, 255, 255, 255]);

        // Post-process BGL (0: FrameUniforms, 1: hdr tex, 2: bloom tex, 3: linear sampler)
        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("p3ge-post-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let targets = create_render_targets(&device, w, h, &post_bgl, &frame_uniform_buf, &linear_sampler);

        // Pipeline layouts
        let basic_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("p3ge-basic-layout"),
            bind_group_layouts: &[Some(&basic_frame_bgl)],
            immediate_size: 0,
        });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("p3ge-shadow-layout"),
            bind_group_layouts: &[Some(&basic_frame_bgl), Some(&draw_bgl)],
            immediate_size: 0,
        });
        let pbr_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("p3ge-pbr-layout"),
            bind_group_layouts: &[Some(&pbr_frame_bgl), Some(&draw_bgl), Some(&tex_bgl)],
            immediate_size: 0,
        });
        let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("p3ge-post-layout"),
            bind_group_layouts: &[Some(&post_bgl)],
            immediate_size: 0,
        });

        let shadow_pipelines = [
            create_shadow_pipeline(&device, &shadow_layout, &pbr_shader, "vs_shadow_c0", "p3ge-shadow-c0"),
            create_shadow_pipeline(&device, &shadow_layout, &pbr_shader, "vs_shadow_c1", "p3ge-shadow-c1"),
            create_shadow_pipeline(&device, &shadow_layout, &pbr_shader, "vs_shadow_c2", "p3ge-shadow-c2"),
        ];

        let sky_pipeline = create_sky_pipeline(&device, &basic_layout, &sky_shader);
        let pbr_cull_pipeline =
            create_pbr_pipeline(&device, &pbr_layout, &pbr_shader, HDR_FORMAT, Some(wgpu::Face::Back), "p3ge-pbr-cull");
        let pbr_double_pipeline =
            create_pbr_pipeline(&device, &pbr_layout, &pbr_shader, HDR_FORMAT, None, "p3ge-pbr-double");
        let grass_pipeline = create_grass_pipeline(&device, &basic_layout, &grass_shader);
        let particle_soft_pipeline = create_particle_pipeline(
            &device,
            &basic_layout,
            &particles_shader,
            "fs_particle_soft",
            wgpu::BlendState::ALPHA_BLENDING,
            "p3ge-particle-soft",
        );
        let particle_glow_pipeline = create_particle_pipeline(
            &device,
            &basic_layout,
            &particles_shader,
            "fs_particle_glow",
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::OVER,
            },
            "p3ge-particle-glow",
        );
        let bloom_extract_pipeline =
            create_post_pipeline(&device, &post_layout, &post_shader, "fs_bloom_extract", HDR_FORMAT, "p3ge-bloom-extract");
        let bloom_blur_pipeline =
            create_post_pipeline(&device, &post_layout, &post_shader, "fs_bloom_blur", HDR_FORMAT, "p3ge-bloom-blur");
        let composite_pipeline =
            create_post_pipeline(&device, &post_layout, &post_shader, "fs_composite", format, "p3ge-post-composite");

        // Upload static environment, unit primitives, pre-allocated dynamic decal batch & grass clump mesh
        let env_gpu = upload_packed(&device, &queue, env_buf, "p3ge-env");
        let prim_gpu = upload_packed(&device, &queue, prim_buf, "p3ge-prims");
        let decal_gpu = GpuMeshBuf {
            vertex_buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("p3ge-decal-vbo"),
                size: (MAX_DECAL_VERTS * core::mem::size_of::<MeshVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            index_buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("p3ge-decal-ibo"),
                size: (MAX_DECAL_INDICES * 4) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        };

        let (clump_verts, clump_idx) = build_grass_clump_mesh(5);
        let grass_clump_vbo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("p3ge-grass-clump-vbo"),
            size: (clump_verts.len() * core::mem::size_of::<GrassBladeVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&grass_clump_vbo, 0, bytemuck::cast_slice(&clump_verts));
        let grass_clump_ibo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("p3ge-grass-clump-ibo"),
            size: (clump_idx.len() * 4) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&grass_clump_ibo, 0, bytemuck::cast_slice(&clump_idx));

        let grass_inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("p3ge-grass-instances"),
            size: (MAX_GRASS_GPU * core::mem::size_of::<GrassInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let soft_particle_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("p3ge-soft-particles"),
            size: (MAX_PARTICLES * core::mem::size_of::<ParticleInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let glow_particle_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("p3ge-glow-particles"),
            size: (MAX_PARTICLES * core::mem::size_of::<ParticleInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let adapter_label = if !adapter_info.name.is_empty() {
            adapter_info.name.clone()
        } else if !adapter_info.driver_info.is_empty() {
            adapter_info.driver_info.clone()
        } else {
            format!("{:?} ({:?})", adapter_info.backend, adapter_info.device_type)
        };

        Ok(Self {
            surface,
            device,
            queue,
            config,
            quality,
            frame_uniform_buf,
            basic_frame_bind_group,
            pbr_frame_bgl,
            pbr_frame_bind_group,
            draw_uniform_buf,
            draw_bind_group,
            tex_bgl,
            albedo_sampler,
            textures: vec![white_tex_bg],
            post_bgl,
            shadow_sampler,
            linear_sampler,
            shadow,
            targets,
            shadow_pipelines,
            sky_pipeline,
            pbr_cull_pipeline,
            pbr_double_pipeline,
            grass_pipeline,
            particle_soft_pipeline,
            particle_glow_pipeline,
            bloom_extract_pipeline,
            bloom_blur_pipeline,
            composite_pipeline,
            env_gpu,
            prim_gpu,
            decal_gpu,
            asset_gpus: vec![None],
            grass_clump_vbo,
            grass_clump_ibo,
            grass_clump_indices: clump_idx.len() as u32,
            grass_inst_buf,
            grass_inst_count: 0,
            soft_particle_buf,
            glow_particle_buf,
            is_srgb_surface: is_srgb_format(format),
            info: BackendInfo {
                backend: String::from("WebGPU (wgpu)"),
                adapter: adapter_label,
                surface_format: format!("{format:?} (HDR Rgba16Float)"),
            },
        })
    }

    pub fn info(&self) -> &BackendInfo {
        &self.info
    }

    pub fn is_srgb_surface(&self) -> bool {
        self.is_srgb_surface
    }

    pub fn set_quality(&mut self, quality: QualitySettings) {
        self.quality = quality;
        if self.shadow.resolution != quality.shadow_resolution {
            self.shadow = create_shadow_resources(&self.device, quality.shadow_resolution);
            self.pbr_frame_bind_group = create_pbr_frame_bg(
                &self.device,
                &self.pbr_frame_bgl,
                &self.frame_uniform_buf,
                &self.shadow.array_view,
                &self.shadow_sampler,
            );
        }
    }

    pub fn upload_grass_instances(&mut self, instances: &[GrassInstance]) {
        let count = instances.len().min(MAX_GRASS_GPU);
        if count > 0 {
            self.queue
                .write_buffer(&self.grass_inst_buf, 0, bytemuck::cast_slice(&instances[..count]));
        }
        self.grass_inst_count = count as u32;
    }

    pub fn upload_environment(&mut self, buf: &PackedBuffer) {
        self.env_gpu = upload_packed(&self.device, &self.queue, buf, "p3ge-env");
    }

    pub fn upload_decal_batch(&mut self, verts: &[MeshVertex], indices: &[u32]) {
        let vn = verts.len().min(MAX_DECAL_VERTS);
        let in_ = indices.len().min(MAX_DECAL_INDICES);
        if vn > 0 {
            self.queue.write_buffer(
                &self.decal_gpu.vertex_buffer,
                0,
                bytemuck::cast_slice(&verts[..vn]),
            );
        }
        if in_ > 0 {
            self.queue.write_buffer(
                &self.decal_gpu.index_buffer,
                0,
                bytemuck::cast_slice(&indices[..in_]),
            );
        }
    }

    pub fn upload_asset_slot(&mut self, slot: usize, buf: &PackedBuffer) {
        if self.asset_gpus.len() <= slot {
            self.asset_gpus.resize_with(slot + 1, || None);
        }
        self.asset_gpus[slot] = Some(upload_packed(&self.device, &self.queue, buf, "p3ge-asset"));
    }

    pub fn upload_texture_rgba(&mut self, width: u32, height: u32, rgba: &[u8]) -> usize {
        let w = width.max(1);
        let h = height.max(1);
        let expected = (w as usize) * (h as usize) * 4;
        if rgba.len() < expected {
            return 0;
        }
        let bg = create_rgba_texture_bg(
            &self.device,
            &self.queue,
            &self.tex_bgl,
            &self.albedo_sampler,
            w,
            h,
            &rgba[..expected],
        );
        self.textures.push(bg);
        self.textures.len() - 1
    }

    pub fn remove_asset_slot(&mut self, slot: usize) {
        if let Some(entry) = self.asset_gpus.get_mut(slot) {
            *entry = None;
        }
    }

    pub fn update_asset_slot_vertices(&mut self, slot: usize, byte_offset: u64, verts: &[MeshVertex]) {
        if let Some(Some(asset)) = self.asset_gpus.get(slot) {
            self.queue
                .write_buffer(&asset.vertex_buffer, byte_offset, bytemuck::cast_slice(verts));
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.config.width == w && self.config.height == h {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        self.targets = create_render_targets(
            &self.device,
            w,
            h,
            &self.post_bgl,
            &self.frame_uniform_buf,
            &self.linear_sampler,
        );
    }

    pub fn render(
        &mut self,
        frame: &FrameUniforms,
        draws: &[DrawItem],
        uniform_slab: &[DrawUniforms],
        soft_particles: &[ParticleInstance],
        glow_particles: &[ParticleInstance],
        culled_draws: u32,
    ) -> RenderStats {
        self.queue
            .write_buffer(&self.frame_uniform_buf, 0, bytemuck::bytes_of(frame));
        if !uniform_slab.is_empty() {
            self.queue
                .write_buffer(&self.draw_uniform_buf, 0, bytemuck::cast_slice(uniform_slab));
        }
        let soft_n = soft_particles.len().min(MAX_PARTICLES);
        if soft_n > 0 {
            self.queue
                .write_buffer(&self.soft_particle_buf, 0, bytemuck::cast_slice(&soft_particles[..soft_n]));
        }
        let glow_n = glow_particles.len().min(MAX_PARTICLES);
        if glow_n > 0 {
            self.queue
                .write_buffer(&self.glow_particle_buf, 0, bytemuck::cast_slice(&glow_particles[..glow_n]));
        }

        let output = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return RenderStats::default();
            }
            _ => return RenderStats::default(),
        };

        let swap_view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("p3ge-phase5-encoder"),
            });

        let mut draw_calls = 0u32;
        let mut triangles = 0u32;
        let stride = core::mem::size_of::<DrawUniforms>() as u32;
        let active_cascades = (self.quality.shadow_cascades as usize).clamp(1, MAX_CASCADES);

        // ====================================================================
        // Pass 0: Cascaded Shadow Map Depth Passes
        // ====================================================================
        for c in 0..active_cascades {
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("p3ge-csm-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow.layer_views[c],
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            spass.set_pipeline(&self.shadow_pipelines[c]);
            spass.set_bind_group(0, &self.basic_frame_bind_group, &[]);
            let mut bound_src: Option<DrawSource> = None;
            for (slot, item) in draws.iter().enumerate() {
                if !item.cast_shadow {
                    continue;
                }
                let gpu_buf = match item.source {
                    DrawSource::Environment => &self.env_gpu,
                    DrawSource::Primitives => &self.prim_gpu,
                    DrawSource::DynamicBatch => &self.decal_gpu,
                    DrawSource::Asset(idx) => match self.asset_gpus.get(idx).and_then(|b| b.as_ref()) {
                        Some(b) => b,
                        None => continue,
                    },
                };
                if bound_src != Some(item.source) {
                    spass.set_vertex_buffer(0, gpu_buf.vertex_buffer.slice(..));
                    spass.set_index_buffer(gpu_buf.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    bound_src = Some(item.source);
                }
                let dyn_offset = (slot as u32) * stride;
                spass.set_bind_group(1, &self.draw_bind_group, &[dyn_offset]);
                spass.draw_indexed(item.index_offset..(item.index_offset + item.index_count), 0, 0..1);
                draw_calls += 1;
            }
        }

        // ====================================================================
        // Pass 1: HDR Scene Pass (Sky + PBR + Grass + Particles)
        // ====================================================================
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("p3ge-hdr-scene-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.hdr_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.08,
                            g: 0.11,
                            b: 0.17,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // 1a. Sky dome
            pass.set_pipeline(&self.sky_pipeline);
            pass.set_bind_group(0, &self.basic_frame_bind_group, &[]);
            pass.draw(0..3, 0..1);
            draw_calls += 1;
            triangles += 1;

            // 1b. Frustum-culled PBR draws
            let mut bound_double: Option<bool> = None;
            let mut bound_src: Option<DrawSource> = None;
            let mut bound_tex: Option<usize> = None;
            for (slot, item) in draws.iter().enumerate() {
                let gpu_buf = match item.source {
                    DrawSource::Environment => &self.env_gpu,
                    DrawSource::Primitives => &self.prim_gpu,
                    DrawSource::DynamicBatch => &self.decal_gpu,
                    DrawSource::Asset(idx) => match self.asset_gpus.get(idx).and_then(|b| b.as_ref()) {
                        Some(b) => b,
                        None => continue,
                    },
                };
                if bound_double != Some(item.double_sided) {
                    pass.set_pipeline(if item.double_sided {
                        &self.pbr_double_pipeline
                    } else {
                        &self.pbr_cull_pipeline
                    });
                    pass.set_bind_group(0, &self.pbr_frame_bind_group, &[]);
                    bound_double = Some(item.double_sided);
                    bound_tex = None;
                }
                let tex_idx = if item.texture_slot < self.textures.len() {
                    item.texture_slot
                } else {
                    0
                };
                if bound_tex != Some(tex_idx) {
                    pass.set_bind_group(2, &self.textures[tex_idx], &[]);
                    bound_tex = Some(tex_idx);
                }
                if bound_src != Some(item.source) {
                    pass.set_vertex_buffer(0, gpu_buf.vertex_buffer.slice(..));
                    pass.set_index_buffer(gpu_buf.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    bound_src = Some(item.source);
                }
                let dyn_offset = (slot as u32) * stride;
                pass.set_bind_group(1, &self.draw_bind_group, &[dyn_offset]);
                pass.draw_indexed(item.index_offset..(item.index_offset + item.index_count), 0, 0..1);
                draw_calls += 1;
                triangles += item.index_count / 3;
            }

            // 1c. Chunked instanced grass
            if self.grass_inst_count > 0 {
                pass.set_pipeline(&self.grass_pipeline);
                pass.set_bind_group(0, &self.basic_frame_bind_group, &[]);
                pass.set_vertex_buffer(0, self.grass_clump_vbo.slice(..));
                pass.set_vertex_buffer(1, self.grass_inst_buf.slice(..));
                pass.set_index_buffer(self.grass_clump_ibo.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.grass_clump_indices, 0, 0..self.grass_inst_count);
                draw_calls += 1;
                triangles += (self.grass_clump_indices / 3) * self.grass_inst_count;
            }

            // 1d. Pooled billboard particles (soft alpha then additive glow)
            if soft_n > 0 {
                pass.set_pipeline(&self.particle_soft_pipeline);
                pass.set_bind_group(0, &self.basic_frame_bind_group, &[]);
                pass.set_vertex_buffer(0, self.soft_particle_buf.slice(..));
                pass.draw(0..6, 0..(soft_n as u32));
                draw_calls += 1;
                triangles += (soft_n as u32) * 2;
            }
            if glow_n > 0 {
                pass.set_pipeline(&self.particle_glow_pipeline);
                pass.set_bind_group(0, &self.basic_frame_bind_group, &[]);
                pass.set_vertex_buffer(0, self.glow_particle_buf.slice(..));
                pass.draw(0..6, 0..(glow_n as u32));
                draw_calls += 1;
                triangles += (glow_n as u32) * 2;
            }
        }

        // ====================================================================
        // Pass 2: Half-Res Bloom Extract + Kawase Blur (med & high tiers)
        // ====================================================================
        if self.quality.bloom_enabled {
            {
                let mut bpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("p3ge-bloom-extract-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.targets.bloom_a_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                bpass.set_pipeline(&self.bloom_extract_pipeline);
                bpass.set_bind_group(0, &self.targets.post_bg_extract, &[]);
                bpass.draw(0..3, 0..1);
                draw_calls += 1;
            }
            {
                let mut bpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("p3ge-bloom-blur-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.targets.bloom_b_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                bpass.set_pipeline(&self.bloom_blur_pipeline);
                bpass.set_bind_group(0, &self.targets.post_bg_blur, &[]);
                bpass.draw(0..3, 0..1);
                draw_calls += 1;
            }
        }

        // ====================================================================
        // Pass 3: Post-Process Composite -> Swapchain Surface
        // ====================================================================
        {
            let mut cpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("p3ge-post-composite-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &swap_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            cpass.set_pipeline(&self.composite_pipeline);
            cpass.set_bind_group(0, &self.targets.post_bg_composite, &[]);
            cpass.draw(0..3, 0..1);
            draw_calls += 1;
        }

        self.queue.submit(core::iter::once(encoder.finish()));
        self.queue.present(output);

        RenderStats {
            draw_calls,
            culled_draws,
            triangles,
        }
    }
}

fn mesh_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: core::mem::size_of::<MeshVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 24,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x2,
            },
        ],
    }
}

fn create_shadow_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    vs_entry: &str,
    label: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs_entry),
            buffers: &[Some(mesh_vertex_layout())],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: None,
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 2.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn create_sky_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("p3ge-sky-pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_sky"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_sky"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24Plus,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn create_pbr_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    cull_mode: Option<wgpu::Face>,
    label: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_pbr"),
            buffers: &[Some(mesh_vertex_layout())],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_pbr"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24Plus,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn create_grass_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    let vert_layout = wgpu::VertexBufferLayout {
        array_stride: core::mem::size_of::<GrassBladeVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[wgpu::VertexAttribute {
            offset: 0,
            shader_location: 0,
            format: wgpu::VertexFormat::Float32x4,
        }],
    };
    let inst_layout = wgpu::VertexBufferLayout {
        array_stride: core::mem::size_of::<GrassInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 16,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x4,
            },
        ],
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("p3ge-grass-pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_grass"),
            buffers: &[Some(vert_layout), Some(inst_layout)],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_grass"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24Plus,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn create_particle_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    fs_entry: &str,
    blend: wgpu::BlendState,
    label: &str,
) -> wgpu::RenderPipeline {
    let inst_layout = wgpu::VertexBufferLayout {
        array_stride: core::mem::size_of::<ParticleInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 16,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x4,
            },
        ],
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_particle"),
            buffers: &[Some(inst_layout)],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fs_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24Plus,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn create_post_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    fs_entry: &str,
    format: wgpu::TextureFormat,
    label: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_fullscreen"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fs_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn create_shadow_resources(device: &wgpu::Device, resolution: u32) -> ShadowResources {
    let res = resolution.max(256);
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("p3ge-csm-depth-array"),
        size: wgpu::Extent3d {
            width: res,
            height: res,
            depth_or_array_layers: MAX_CASCADES as u32,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2Array),
    });
    let layer_views = core::array::from_fn(|i| {
        tex.create_view(&wgpu::TextureViewDescriptor {
            label: Some("p3ge-csm-layer"),
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: i as u32,
            array_layer_count: Some(1),
            ..Default::default()
        })
    });
    let array_view = tex.create_view(&wgpu::TextureViewDescriptor {
        label: Some("p3ge-csm-array-view"),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        base_array_layer: 0,
        array_layer_count: Some(MAX_CASCADES as u32),
        ..Default::default()
    });
    ShadowResources {
        resolution: res,
        layer_views,
        array_view,
    }
}

fn create_pbr_frame_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    frame_buf: &wgpu::Buffer,
    shadow_view: &wgpu::TextureView,
    shadow_sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("p3ge-pbr-frame-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(shadow_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(shadow_sampler),
            },
        ],
    })
}

fn create_render_targets(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    post_bgl: &wgpu::BindGroupLayout,
    frame_buf: &wgpu::Buffer,
    linear_sampler: &wgpu::Sampler,
) -> RenderTargets {
    let w = width.max(1);
    let h = height.max(1);
    let bw = (w / 2).max(1);
    let bh = (h / 2).max(1);

    let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("p3ge-depth-texture"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth24Plus,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let make_hdr_view = |label: &str, tw: u32, th: u32| {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: tw,
                height: th,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        tex.create_view(&wgpu::TextureViewDescriptor::default())
    };

    let hdr_view = make_hdr_view("p3ge-hdr-color", w, h);
    let bloom_a_view = make_hdr_view("p3ge-bloom-a", bw, bh);
    let bloom_b_view = make_hdr_view("p3ge-bloom-b", bw, bh);

    let make_post_bg = |label: &str, t1: &wgpu::TextureView, t2: &wgpu::TextureView| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: post_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(t1),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(t2),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(linear_sampler),
                },
            ],
        })
    };

    let post_bg_extract = make_post_bg("p3ge-post-bg-extract", &hdr_view, &bloom_b_view);
    let post_bg_blur = make_post_bg("p3ge-post-bg-blur", &hdr_view, &bloom_a_view);
    let post_bg_composite = make_post_bg("p3ge-post-bg-composite", &hdr_view, &bloom_b_view);

    RenderTargets {
        depth_view,
        hdr_view,
        bloom_a_view,
        bloom_b_view,
        post_bg_extract,
        post_bg_blur,
        post_bg_composite,
    }
}

fn upload_packed(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buf: &PackedBuffer,
    label: &str,
) -> GpuMeshBuf {
    let vbytes = bytemuck::cast_slice(&buf.vertices);
    let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (vbytes.len() as u64).max(32),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    if !vbytes.is_empty() {
        queue.write_buffer(&vertex_buffer, 0, vbytes);
    }

    let ibytes = bytemuck::cast_slice(&buf.indices);
    let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (ibytes.len() as u64).max(16),
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    if !ibytes.is_empty() {
        queue.write_buffer(&index_buffer, 0, ibytes);
    }

    GpuMeshBuf {
        vertex_buffer,
        index_buffer,
    }
}

fn is_srgb_format(format: wgpu::TextureFormat) -> bool {
    matches!(
        format,
        wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
    )
}

fn create_rgba_texture_bg(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> wgpu::BindGroup {
    let size = wgpu::Extent3d {
        width: width.max(1),
        height: height.max(1),
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("p3ge-albedo-rgba"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * size.width),
            rows_per_image: Some(size.height),
        },
        size,
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("p3ge-albedo-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}
