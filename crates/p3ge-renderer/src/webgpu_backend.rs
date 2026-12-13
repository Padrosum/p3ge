//! WebGPU (`wgpu 31.0.1` + WGSL) primary PBR rendering backend for `wasm32`.
//!
//! Renders procedural golden-hour sky + frustum-culled environment & GLB primitives
//! using a single persistent dynamic-offset uniform slab (zero per-frame allocations).

use crate::scene_mesh::{MeshVertex, PackedBuffer};
use crate::{BackendInfo, DrawItem, DrawSource, DrawUniforms, FrameUniforms, RenderStats, MAX_DRAWS};
use web_sys::HtmlCanvasElement;

const SHADER_WGSL: &str = include_str!("../../../shaders/scene_pbr.wgsl");

struct GpuMeshBuf {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
}

pub struct WebGpuBackend {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    depth_view: wgpu::TextureView,
    sky_pipeline: wgpu::RenderPipeline,
    pbr_cull_pipeline: wgpu::RenderPipeline,
    pbr_double_pipeline: wgpu::RenderPipeline,
    frame_uniform_buf: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,
    draw_uniform_buf: wgpu::Buffer,
    draw_bind_group: wgpu::BindGroup,
    env_gpu: GpuMeshBuf,
    prim_gpu: GpuMeshBuf,
    asset_gpu: Option<GpuMeshBuf>,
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

        let depth_view = create_depth_view(&device, w, h);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("p3ge-scene-pbr-wgsl"),
            source: wgpu::ShaderSource::Wgsl(SHADER_WGSL.into()),
        });

        // Bind Group 0: Per-frame uniforms
        let frame_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("p3ge-frame-uniforms"),
            size: core::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("p3ge-frame-bgl"),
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
        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("p3ge-frame-bg"),
            layout: &frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_uniform_buf.as_entire_binding(),
            }],
        });

        // Bind Group 1: Persistent dynamic-offset slab for per-draw transforms & PBR materials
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

        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("p3ge-sky-layout"),
            bind_group_layouts: &[Some(&frame_bgl)],
            immediate_size: 0,
        });
        let pbr_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("p3ge-pbr-layout"),
            bind_group_layouts: &[Some(&frame_bgl), Some(&draw_bgl)],
            immediate_size: 0,
        });

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("p3ge-sky-pipeline"),
            layout: Some(&sky_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_sky"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sky"),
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
        });

        let pbr_cull_pipeline =
            create_pbr_pipeline(&device, &pbr_layout, &shader, format, Some(wgpu::Face::Back), "p3ge-pbr-cull");
        let pbr_double_pipeline =
            create_pbr_pipeline(&device, &pbr_layout, &shader, format, None, "p3ge-pbr-double");

        let env_gpu = upload_packed(&device, &queue, env_buf, "p3ge-env");
        let prim_gpu = upload_packed(&device, &queue, prim_buf, "p3ge-prims");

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
            depth_view,
            sky_pipeline,
            pbr_cull_pipeline,
            pbr_double_pipeline,
            frame_uniform_buf,
            frame_bind_group,
            draw_uniform_buf,
            draw_bind_group,
            env_gpu,
            prim_gpu,
            asset_gpu: None,
            is_srgb_surface: is_srgb_format(format),
            info: BackendInfo {
                backend: String::from("WebGPU (wgpu)"),
                adapter: adapter_label,
                surface_format: format!("{format:?}"),
            },
        })
    }

    pub fn info(&self) -> &BackendInfo {
        &self.info
    }

    pub fn is_srgb_surface(&self) -> bool {
        self.is_srgb_surface
    }

    pub fn upload_environment(&mut self, buf: &PackedBuffer) {
        self.env_gpu = upload_packed(&self.device, &self.queue, buf, "p3ge-env");
    }

    pub fn upload_asset(&mut self, buf: &PackedBuffer) {
        self.asset_gpu = Some(upload_packed(&self.device, &self.queue, buf, "p3ge-asset"));
    }

    pub fn update_asset_vertices(&mut self, byte_offset: u64, verts: &[MeshVertex]) {
        if let Some(asset) = &self.asset_gpu {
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
        self.depth_view = create_depth_view(&self.device, w, h);
    }

    pub fn render(
        &mut self,
        frame: &FrameUniforms,
        draws: &[DrawItem],
        uniform_slab: &[DrawUniforms],
        culled_draws: u32,
    ) -> RenderStats {
        self.queue
            .write_buffer(&self.frame_uniform_buf, 0, bytemuck::bytes_of(frame));
        if !uniform_slab.is_empty() {
            self.queue.write_buffer(
                &self.draw_uniform_buf,
                0,
                bytemuck::cast_slice(uniform_slab),
            );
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

        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("p3ge-frame-encoder"),
            });

        let mut draw_calls = 1u32; // sky pass
        let mut triangles = 1u32;
        let stride = core::mem::size_of::<DrawUniforms>() as u32;

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("p3ge-main-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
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
                    view: &self.depth_view,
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

            // 1. Procedural golden-hour sky
            pass.set_pipeline(&self.sky_pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            pass.draw(0..3, 0..1);

            // 2. Frustum-culled PBR environment & GLB draws
            let mut bound_double: Option<bool> = None;
            let mut bound_src: Option<DrawSource> = None;

            for (slot, item) in draws.iter().enumerate() {
                let gpu_buf = match item.source {
                    DrawSource::Environment => &self.env_gpu,
                    DrawSource::Primitives => &self.prim_gpu,
                    DrawSource::Asset => match &self.asset_gpu {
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
                    pass.set_bind_group(0, &self.frame_bind_group, &[]);
                    bound_double = Some(item.double_sided);
                }

                if bound_src != Some(item.source) {
                    pass.set_vertex_buffer(0, gpu_buf.vertex_buffer.slice(..));
                    pass.set_index_buffer(
                        gpu_buf.index_buffer.slice(..),
                        wgpu::IndexFormat::Uint32,
                    );
                    bound_src = Some(item.source);
                }

                let dyn_offset = (slot as u32) * stride;
                pass.set_bind_group(1, &self.draw_bind_group, &[dyn_offset]);
                pass.draw_indexed(
                    item.index_offset..(item.index_offset + item.index_count),
                    0,
                    0..1,
                );
                draw_calls += 1;
                triangles += item.index_count / 3;
            }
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

fn create_pbr_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    cull_mode: Option<wgpu::Face>,
    label: &str,
) -> wgpu::RenderPipeline {
    let vertex_layout = wgpu::VertexBufferLayout {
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
    };

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_pbr"),
            buffers: &[Some(vertex_layout)],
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

fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("p3ge-depth-texture"),
        size: wgpu::Extent3d {
            width,
            height,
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
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

fn is_srgb_format(format: wgpu::TextureFormat) -> bool {
    matches!(
        format,
        wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
    )
}
