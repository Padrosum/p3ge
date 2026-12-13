//! P3GE rendering layer (`wgpu` WebGPU + WGSL primary, MIT-pure WebGL2 fallback).

pub mod scene_mesh;

#[cfg(target_arch = "wasm32")]
mod webgl2_backend;
#[cfg(target_arch = "wasm32")]
mod webgpu_backend;

use bytemuck::{Pod, Zeroable};
use p3ge_math::{look_at_rh, perspective_rh_gl, perspective_rh_webgpu, Mat4, Vec3};

/// GPU uniform block shared between WebGPU (WGSL) and WebGL2 (GLSL).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct FrameUniforms {
    pub view_proj: [f32; 16],
    pub inv_view_proj: [f32; 16],
    pub camera_pos: [f32; 4],
    pub sun_dir: [f32; 4],
    pub params: [f32; 4],
    pub model: [f32; 16],
}

/// Active GPU backend metadata reported by `RuntimeStatus`.
#[derive(Debug, Clone)]
pub struct BackendInfo {
    pub backend: String,
    pub adapter: String,
    pub surface_format: String,
}

/// Per-frame draw telemetry.
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderStats {
    pub draw_calls: u32,
    pub triangles: u32,
}

/// Camera and dynamic scene parameters for one rendered frame.
#[derive(Debug, Clone, Copy)]
pub struct SceneViewState {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov_y_rad: f32,
    pub aspect: f32,
    pub hero_yaw: f32,
    pub hero_bob_y: f32,
    pub time_sec: f32,
}

impl SceneViewState {
    pub fn build_uniforms(&self, webgpu_depth: bool, is_srgb_surface: bool) -> FrameUniforms {
        let view = look_at_rh(self.eye, self.target, Vec3::Y);
        let proj = if webgpu_depth {
            perspective_rh_webgpu(self.fov_y_rad, self.aspect, 0.1, 250.0)
        } else {
            perspective_rh_gl(self.fov_y_rad, self.aspect, 0.1, 250.0)
        };
        let vp = proj * view;
        let inv_vp = vp.inverse();
        let sun = Vec3::new(0.62, 0.34, -0.71).normalize();
        let model = Mat4::from_translation(Vec3::new(0.0, self.hero_bob_y, 0.0))
            * Mat4::from_rotation_y(self.hero_yaw);

        let gamma_inv = if is_srgb_surface { 1.0 } else { 1.0 / 2.2 };

        FrameUniforms {
            view_proj: vp.to_cols_array(),
            inv_view_proj: inv_vp.to_cols_array(),
            camera_pos: [self.eye.x, self.eye.y, self.eye.z, self.time_sec],
            sun_dir: [sun.x, sun.y, sun.z, 1.18],
            params: [gamma_inv, 0.0, 0.0, 0.0],
            model: model.to_cols_array(),
        }
    }
}

#[cfg(target_arch = "wasm32")]
enum ActiveBackend {
    WebGpu(webgpu_backend::WebGpuBackend),
    WebGl2(webgl2_backend::WebGl2Backend),
}

/// Unified browser 3D renderer selecting WebGPU first and falling back to WebGL2 automatically.
#[cfg(target_arch = "wasm32")]
pub struct SceneRenderer {
    backend: ActiveBackend,
    width: u32,
    height: u32,
}

#[cfg(target_arch = "wasm32")]
impl SceneRenderer {
    pub async fn init(
        canvas: web_sys::HtmlCanvasElement,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let mesh = scene_mesh::build_milestone_scene();
        let w = width.max(1);
        let h = height.max(1);

        match webgpu_backend::WebGpuBackend::try_init(canvas.clone(), w, h, &mesh).await {
            Ok(gpu) => Ok(Self {
                backend: ActiveBackend::WebGpu(gpu),
                width: w,
                height: h,
            }),
            Err(_webgpu_reason) => {
                let gl = webgl2_backend::WebGl2Backend::init(&canvas, w, h, &mesh)?;
                Ok(Self {
                    backend: ActiveBackend::WebGl2(gl),
                    width: w,
                    height: h,
                })
            }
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

    pub fn render(&mut self, view: &SceneViewState) -> RenderStats {
        match &mut self.backend {
            ActiveBackend::WebGpu(b) => {
                let uniforms = view.build_uniforms(true, b.is_srgb_surface());
                b.render(&uniforms)
            }
            ActiveBackend::WebGl2(b) => {
                let uniforms = view.build_uniforms(false, false);
                b.render(&uniforms)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_uniforms_alignment_matches_wgsl() {
        // 3 mat4x4 (192) + 3 vec4 (48) = 240 bytes, 16-byte aligned
        assert_eq!(core::mem::size_of::<FrameUniforms>(), 240);
        assert_eq!(core::mem::size_of::<scene_mesh::Vertex>(), 48);
    }

    #[test]
    fn view_uniforms_invert_cleanly() {
        let view = SceneViewState {
            eye: Vec3::new(4.0, 2.5, 5.0),
            target: Vec3::new(0.0, 0.8, 0.0),
            fov_y_rad: 50.0_f32.to_radians(),
            aspect: 16.0 / 9.0,
            hero_yaw: 0.4,
            hero_bob_y: 0.0,
            time_sec: 1.0,
        };
        let u = view.build_uniforms(true, false);
        assert!(u.inv_view_proj.iter().all(|v| v.is_finite()));
        assert!((u.params[0] - (1.0 / 2.2)).abs() < 1e-5);
    }
}
