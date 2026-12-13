//! Internal MIT-pure WebGL2 fallback PBR renderer (`web-sys::WebGl2RenderingContext`).
//!
//! Mirrors `shaders/scene_pbr.wgsl` (Cook-Torrance GGX, clearcoat, emissive, sky IBL,
//! double-sided shading, asphalt test pad, ACESFilmic tone mapping) with zero Apache-2.0 deps.

use crate::scene_mesh::{MeshVertex, PackedBuffer};
use crate::{BackendInfo, DrawItem, DrawSource, DrawUniforms, FrameUniforms, RenderStats};
use wasm_bindgen::JsCast;
use web_sys::{
    HtmlCanvasElement, WebGl2RenderingContext as Gl, WebGlBuffer, WebGlProgram, WebGlShader,
    WebGlUniformLocation, WebGlVertexArrayObject,
};

const SKY_VS: &str = r#"#version 300 es
precision highp float;
out vec2 v_ndc;
void main() {
    vec2 pos[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    v_ndc = pos[gl_VertexID];
    gl_Position = vec4(v_ndc, 0.9999, 1.0);
}
"#;

const SKY_FS: &str = r#"#version 300 es
precision highp float;
in vec2 v_ndc;
uniform mat4 u_inv_view_proj;
uniform vec4 u_camera_pos;
uniform vec4 u_sun_dir;
out vec4 frag_color;

vec3 aces_tonemap(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

vec3 sky_color(vec3 dir, vec3 sun_dir) {
    float h = clamp(dir.y, -0.25, 1.0);
    vec3 zenith = vec3(0.11, 0.25, 0.48);
    vec3 horizon = vec3(0.88, 0.62, 0.44);
    vec3 ground_haze = vec3(0.24, 0.21, 0.20);
    float sky_t = pow(clamp(max(h, 0.0), 0.0, 1.0), 0.52);
    vec3 col = mix(horizon, zenith, sky_t);
    if (h < 0.0) {
        col = mix(horizon * 0.72, ground_haze, clamp(-h * 4.0, 0.0, 1.0));
    }
    float s = max(dot(dir, sun_dir), 0.0);
    col += vec3(1.0, 0.88, 0.66) * (pow(s, 720.0) * 3.6 + pow(s, 10.0) * 0.36);
    return col;
}

void main() {
    vec4 far_world = u_inv_view_proj * vec4(v_ndc, 1.0, 1.0);
    vec3 dir = normalize(far_world.xyz / far_world.w - u_camera_pos.xyz);
    vec3 hdr = sky_color(dir, normalize(u_sun_dir.xyz)) * u_sun_dir.w;
    vec3 srgb = pow(aces_tonemap(hdr), vec3(1.0 / 2.2));
    frag_color = vec4(srgb, 1.0);
}
"#;

const PBR_VS: &str = r#"#version 300 es
precision highp float;
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_norm;
layout(location = 2) in vec2 a_uv;

uniform mat4 u_view_proj;
uniform mat4 u_model;
uniform vec4 u_norm0;
uniform vec4 u_norm1;
uniform vec4 u_norm2;

out vec3 v_world_pos;
out vec3 v_world_norm;
out vec2 v_uv;

void main() {
    vec4 wpos = u_model * vec4(a_pos, 1.0);
    mat3 nmat = mat3(u_norm0.xyz, u_norm1.xyz, u_norm2.xyz);
    gl_Position = u_view_proj * wpos;
    v_world_pos = wpos.xyz;
    v_world_norm = normalize(nmat * a_norm);
    v_uv = a_uv;
}
"#;

const PBR_FS: &str = r#"#version 300 es
precision highp float;
const float PI = 3.14159265359;

in vec3 v_world_pos;
in vec3 v_world_norm;
in vec2 v_uv;

uniform vec4 u_camera_pos;
uniform vec4 u_sun_dir;
uniform vec4 u_base_color;
uniform vec4 u_emissive_cc;
uniform vec4 u_mat_params;

out vec4 frag_color;

vec3 aces_tonemap(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

vec3 sky_color(vec3 dir, vec3 sun_dir) {
    float h = clamp(dir.y, -0.25, 1.0);
    vec3 zenith = vec3(0.11, 0.25, 0.48);
    vec3 horizon = vec3(0.88, 0.62, 0.44);
    vec3 ground_haze = vec3(0.24, 0.21, 0.20);
    float sky_t = pow(clamp(max(h, 0.0), 0.0, 1.0), 0.52);
    vec3 col = mix(horizon, zenith, sky_t);
    if (h < 0.0) {
        col = mix(horizon * 0.72, ground_haze, clamp(-h * 4.0, 0.0, 1.0));
    }
    float s = max(dot(dir, sun_dir), 0.0);
    col += vec3(1.0, 0.88, 0.66) * (pow(s, 720.0) * 3.6 + pow(s, 10.0) * 0.36);
    return col;
}

float d_ggx(float ndh, float a) {
    float a2 = a * a;
    float d = ndh * ndh * (a2 - 1.0) + 1.0;
    return a2 / max(PI * d * d, 1e-5);
}

float g_schlick_ggx(float ndv, float k) {
    return ndv / max(ndv * (1.0 - k) + k, 1e-5);
}

float g_smith(float ndv, float ndl, float rough) {
    float r = rough + 1.0;
    float k = (r * r) * 0.125;
    return g_schlick_ggx(ndv, k) * g_schlick_ggx(ndl, k);
}

void main() {
    vec3 n = normalize(v_world_norm);
    if (!gl_FrontFacing) n = -n;
    vec3 v = normalize(u_camera_pos.xyz - v_world_pos);
    vec3 l = normalize(u_sun_dir.xyz);
    vec3 h = normalize(l + v);

    vec3 albedo = u_base_color.rgb;
    float roughness = clamp(u_mat_params.x, 0.045, 1.0);
    float metallic = clamp(u_mat_params.y, 0.0, 1.0);
    float clearcoat = clamp(u_emissive_cc.w, 0.0, 1.0);

    if (u_mat_params.z > 1.5) {
        float gx = abs(fract(v_world_pos.x * 0.5 + 0.5) - 0.5);
        float gz = abs(fract(v_world_pos.z * 0.5 + 0.5) - 0.5);
        float grid_line = 1.0 - smoothstep(0.015, 0.032, min(gx, gz));
        float mx = abs(fract(v_world_pos.x * 0.1 + 0.5) - 0.5);
        float mz = abs(fract(v_world_pos.z * 0.1 + 0.5) - 0.5);
        float major_line = 1.0 - smoothstep(0.008, 0.02, min(mx, mz));
        float center_dash = step(abs(v_world_pos.x), 0.11) * step(fract(v_world_pos.z * 0.25), 0.55);
        float edge_line = step(abs(abs(v_world_pos.x) - 3.6), 0.09);
        float grain = fract(sin(dot(floor(v_world_pos.xz * 8.0), vec2(12.9898, 78.233))) * 43758.5453);
        albedo = albedo * (0.94 + 0.12 * grain);
        albedo = mix(albedo, vec3(0.24, 0.27, 0.31), grid_line * 0.35);
        albedo = mix(albedo, vec3(0.42, 0.45, 0.49), major_line * 0.55);
        albedo = mix(albedo, vec3(0.88, 0.68, 0.18), center_dash * 0.85);
        albedo = mix(albedo, vec3(0.82, 0.82, 0.80), edge_line * 0.65);
        float ao = smoothstep(0.9, 3.2, length(v_world_pos.xz));
        albedo *= mix(0.60, 1.0, ao);
        roughness = mix(0.88, 0.62, major_line);
    }

    float ndl = max(dot(n, l), 0.0);
    float ndv = max(dot(n, v), 0.001);
    float ndh = max(dot(n, h), 0.0);
    float hdv = max(dot(h, v), 0.0);

    vec3 f0 = mix(vec3(0.04), albedo, metallic);
    vec3 f = f0 + (1.0 - f0) * pow(1.0 - hdv, 5.0);
    float a = roughness * roughness;
    float ndf = d_ggx(ndh, a);
    float g = g_smith(ndv, ndl, roughness);
    vec3 spec = (ndf * g * f) / max(4.0 * ndv * ndl, 1e-4);
    vec3 kd = (vec3(1.0) - f) * (1.0 - metallic);
    vec3 sun_radiance = vec3(1.20, 0.98, 0.80) * 2.75;
    vec3 lit = (kd * albedo / PI + spec) * sun_radiance * ndl;

    if (clearcoat > 0.01) {
        float cc_rough = 0.08;
        float cc_f = 0.04 + 0.96 * pow(1.0 - hdv, 5.0);
        float cc_d = d_ggx(ndh, cc_rough * cc_rough);
        float cc_g = g_smith(ndv, ndl, cc_rough);
        float cc_spec = (cc_d * cc_g * cc_f) / max(4.0 * ndv * ndl, 1e-4);
        lit += vec3(cc_spec * clearcoat) * sun_radiance * ndl * 0.55;
    }

    vec3 hemi = mix(vec3(0.26, 0.22, 0.19), vec3(0.42, 0.56, 0.78), n.y * 0.5 + 0.5);
    vec3 f_env = f0 + (max(vec3(1.0 - roughness), f0) - f0) * pow(1.0 - ndv, 5.0);
    vec3 r_dir = reflect(-v, n);
    vec3 sky_refl = mix(sky_color(r_dir, l), hemi * 1.15, roughness * roughness);
    vec3 spec_ibl = sky_refl * f_env * (1.0 - 0.55 * roughness);
    vec3 diff_ibl = albedo * (1.0 - metallic) * hemi * 0.62;
    vec3 cc_ibl = sky_color(r_dir, l) * (0.04 + 0.96 * pow(1.0 - ndv, 5.0)) * clearcoat * 0.40;

    lit += diff_ibl + spec_ibl + cc_ibl + u_emissive_cc.xyz;

    float dist = length(u_camera_pos.xyz - v_world_pos);
    float fog_f = 1.0 - exp(-pow(dist * 0.015, 1.8));
    vec3 view_dir = normalize(v_world_pos - u_camera_pos.xyz);
    vec3 fog_col = sky_color(vec3(view_dir.x, max(view_dir.y, 0.03), view_dir.z), l);
    lit = mix(lit, fog_col, clamp(fog_f, 0.0, 0.92));

    vec3 mapped = pow(aces_tonemap(lit * u_sun_dir.w), vec3(1.0 / 2.2));
    frag_color = vec4(mapped, u_base_color.a);
}
"#;

struct GlMeshBuf {
    vao: WebGlVertexArrayObject,
    vbo: WebGlBuffer,
    ibo: WebGlBuffer,
}

pub struct WebGl2Backend {
    gl: Gl,
    sky_prog: WebGlProgram,
    pbr_prog: WebGlProgram,
    sky_vao: WebGlVertexArrayObject,
    env_gl: GlMeshBuf,
    prim_gl: GlMeshBuf,
    asset_gl: Option<GlMeshBuf>,
    u_sky_inv_vp: Option<WebGlUniformLocation>,
    u_sky_cam: Option<WebGlUniformLocation>,
    u_sky_sun: Option<WebGlUniformLocation>,
    u_pbr_vp: Option<WebGlUniformLocation>,
    u_pbr_model: Option<WebGlUniformLocation>,
    u_pbr_norm0: Option<WebGlUniformLocation>,
    u_pbr_norm1: Option<WebGlUniformLocation>,
    u_pbr_norm2: Option<WebGlUniformLocation>,
    u_pbr_cam: Option<WebGlUniformLocation>,
    u_pbr_sun: Option<WebGlUniformLocation>,
    u_pbr_base: Option<WebGlUniformLocation>,
    u_pbr_emissive_cc: Option<WebGlUniformLocation>,
    u_pbr_mat: Option<WebGlUniformLocation>,
    width: u32,
    height: u32,
    info: BackendInfo,
}

impl WebGl2Backend {
    pub fn init(
        canvas: &HtmlCanvasElement,
        width: u32,
        height: u32,
        env_buf: &PackedBuffer,
        prim_buf: &PackedBuffer,
    ) -> Result<Self, String> {
        let opts = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&opts, &"antialias".into(), &true.into());
        let _ = js_sys::Reflect::set(&opts, &"alpha".into(), &false.into());
        let _ = js_sys::Reflect::set(&opts, &"depth".into(), &true.into());
        let _ = js_sys::Reflect::set(&opts, &"powerPreference".into(), &"high-performance".into());

        let gl = canvas
            .get_context_with_context_options("webgl2", &opts)
            .map_err(|e| format!("webgl2 getContext error: {e:?}"))?
            .ok_or_else(|| String::from("WebGL2 context unavailable"))?
            .dyn_into::<Gl>()
            .map_err(|_| String::from("failed cast to WebGl2RenderingContext"))?;

        let sky_prog = link_program(&gl, SKY_VS, SKY_FS)?;
        let pbr_prog = link_program(&gl, PBR_VS, PBR_FS)?;
        let sky_vao = gl
            .create_vertex_array()
            .ok_or_else(|| String::from("create sky VAO failed"))?;
        let env_gl = create_gl_mesh(&gl, env_buf, Gl::STATIC_DRAW)?;
        let prim_gl = create_gl_mesh(&gl, prim_buf, Gl::STATIC_DRAW)?;

        let u_sky_inv_vp = gl.get_uniform_location(&sky_prog, "u_inv_view_proj");
        let u_sky_cam = gl.get_uniform_location(&sky_prog, "u_camera_pos");
        let u_sky_sun = gl.get_uniform_location(&sky_prog, "u_sun_dir");

        let u_pbr_vp = gl.get_uniform_location(&pbr_prog, "u_view_proj");
        let u_pbr_model = gl.get_uniform_location(&pbr_prog, "u_model");
        let u_pbr_norm0 = gl.get_uniform_location(&pbr_prog, "u_norm0");
        let u_pbr_norm1 = gl.get_uniform_location(&pbr_prog, "u_norm1");
        let u_pbr_norm2 = gl.get_uniform_location(&pbr_prog, "u_norm2");
        let u_pbr_cam = gl.get_uniform_location(&pbr_prog, "u_camera_pos");
        let u_pbr_sun = gl.get_uniform_location(&pbr_prog, "u_sun_dir");
        let u_pbr_base = gl.get_uniform_location(&pbr_prog, "u_base_color");
        let u_pbr_emissive_cc = gl.get_uniform_location(&pbr_prog, "u_emissive_cc");
        let u_pbr_mat = gl.get_uniform_location(&pbr_prog, "u_mat_params");

        let mut adapter = gl
            .get_parameter(Gl::RENDERER)
            .ok()
            .and_then(|v| v.as_string())
            .unwrap_or_else(|| String::from("WebGL2"));
        if let Ok(Some(ext)) = gl.get_extension("WEBGL_debug_renderer_info") {
            if let Ok(val) = js_sys::Reflect::get(&ext, &"UNMASKED_RENDERER_WEBGL".into()) {
                if let Some(code) = val.as_f64() {
                    if let Ok(unmasked) = gl.get_parameter(code as u32) {
                        if let Some(s) = unmasked.as_string() {
                            adapter = s;
                        }
                    }
                }
            }
        }

        let w = width.max(1);
        let h = height.max(1);
        gl.viewport(0, 0, w as i32, h as i32);

        Ok(Self {
            gl,
            sky_prog,
            pbr_prog,
            sky_vao,
            env_gl,
            prim_gl,
            asset_gl: None,
            u_sky_inv_vp,
            u_sky_cam,
            u_sky_sun,
            u_pbr_vp,
            u_pbr_model,
            u_pbr_norm0,
            u_pbr_norm1,
            u_pbr_norm2,
            u_pbr_cam,
            u_pbr_sun,
            u_pbr_base,
            u_pbr_emissive_cc,
            u_pbr_mat,
            width: w,
            height: h,
            info: BackendInfo {
                backend: String::from("WebGL2 (fallback)"),
                adapter,
                surface_format: String::from("RGBA8Unorm / Depth24"),
            },
        })
    }

    pub fn info(&self) -> &BackendInfo {
        &self.info
    }

    pub fn upload_environment(&mut self, buf: &PackedBuffer) {
        self.gl.delete_vertex_array(Some(&self.env_gl.vao));
        self.gl.delete_buffer(Some(&self.env_gl.vbo));
        self.gl.delete_buffer(Some(&self.env_gl.ibo));
        if let Ok(new_buf) = create_gl_mesh(&self.gl, buf, Gl::STATIC_DRAW) {
            self.env_gl = new_buf;
        }
    }

    pub fn upload_asset(&mut self, buf: &PackedBuffer) {
        if let Some(old) = self.asset_gl.take() {
            self.gl.delete_vertex_array(Some(&old.vao));
            self.gl.delete_buffer(Some(&old.vbo));
            self.gl.delete_buffer(Some(&old.ibo));
        }
        if let Ok(new_buf) = create_gl_mesh(&self.gl, buf, Gl::DYNAMIC_DRAW) {
            self.asset_gl = Some(new_buf);
        }
    }

    pub fn update_asset_vertices(&mut self, byte_offset: i32, verts: &[MeshVertex]) {
        if let Some(asset) = &self.asset_gl {
            self.gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&asset.vbo));
            self.gl.buffer_sub_data_with_i32_and_u8_array(
                Gl::ARRAY_BUFFER,
                byte_offset,
                bytemuck::cast_slice(verts),
            );
            self.gl.bind_buffer(Gl::ARRAY_BUFFER, None);
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        self.width = w;
        self.height = h;
        self.gl.viewport(0, 0, w as i32, h as i32);
    }

    pub fn render(
        &mut self,
        frame: &FrameUniforms,
        draws: &[DrawItem],
        uniform_slab: &[DrawUniforms],
        culled_draws: u32,
    ) -> RenderStats {
        let gl = &self.gl;
        gl.viewport(0, 0, self.width as i32, self.height as i32);
        gl.clear_color(0.08, 0.11, 0.17, 1.0);
        gl.clear(Gl::COLOR_BUFFER_BIT | Gl::DEPTH_BUFFER_BIT);

        // 1. Sky
        gl.disable(Gl::DEPTH_TEST);
        gl.disable(Gl::CULL_FACE);
        gl.use_program(Some(&self.sky_prog));
        gl.uniform_matrix4fv_with_f32_array(
            self.u_sky_inv_vp.as_ref(),
            false,
            &frame.inv_view_proj,
        );
        gl.uniform4fv_with_f32_array(self.u_sky_cam.as_ref(), &frame.camera_pos);
        gl.uniform4fv_with_f32_array(self.u_sky_sun.as_ref(), &frame.sun_dir);
        gl.bind_vertex_array(Some(&self.sky_vao));
        gl.draw_arrays(Gl::TRIANGLES, 0, 3);

        // 2. Frustum-culled PBR environment & GLB draws
        gl.enable(Gl::DEPTH_TEST);
        gl.depth_func(Gl::LESS);
        gl.front_face(Gl::CCW);
        gl.cull_face(Gl::BACK);

        gl.use_program(Some(&self.pbr_prog));
        gl.uniform_matrix4fv_with_f32_array(self.u_pbr_vp.as_ref(), false, &frame.view_proj);
        gl.uniform4fv_with_f32_array(self.u_pbr_cam.as_ref(), &frame.camera_pos);
        gl.uniform4fv_with_f32_array(self.u_pbr_sun.as_ref(), &frame.sun_dir);

        let mut draw_calls = 1u32;
        let mut triangles = 1u32;
        let mut bound_src: Option<DrawSource> = None;
        let mut bound_double: Option<bool> = None;

        for (slot, item) in draws.iter().enumerate() {
            let Some(u) = uniform_slab.get(slot) else {
                break;
            };
            let vao = match item.source {
                DrawSource::Environment => &self.env_gl.vao,
                DrawSource::Primitives => &self.prim_gl.vao,
                DrawSource::Asset => match &self.asset_gl {
                    Some(a) => &a.vao,
                    None => continue,
                },
            };

            if bound_src != Some(item.source) {
                gl.bind_vertex_array(Some(vao));
                bound_src = Some(item.source);
            }
            if bound_double != Some(item.double_sided) {
                if item.double_sided {
                    gl.disable(Gl::CULL_FACE);
                } else {
                    gl.enable(Gl::CULL_FACE);
                }
                bound_double = Some(item.double_sided);
            }

            gl.uniform_matrix4fv_with_f32_array(self.u_pbr_model.as_ref(), false, &u.model);
            gl.uniform4fv_with_f32_array(self.u_pbr_norm0.as_ref(), &u.normal_col0);
            gl.uniform4fv_with_f32_array(self.u_pbr_norm1.as_ref(), &u.normal_col1);
            gl.uniform4fv_with_f32_array(self.u_pbr_norm2.as_ref(), &u.normal_col2);
            gl.uniform4fv_with_f32_array(self.u_pbr_base.as_ref(), &u.base_color);
            gl.uniform4fv_with_f32_array(self.u_pbr_emissive_cc.as_ref(), &u.emissive_clearcoat);
            gl.uniform4fv_with_f32_array(self.u_pbr_mat.as_ref(), &u.mat_params);

            gl.draw_elements_with_i32(
                Gl::TRIANGLES,
                item.index_count as i32,
                Gl::UNSIGNED_INT,
                (item.index_offset as i32) * 4,
            );
            draw_calls += 1;
            triangles += item.index_count / 3;
        }
        gl.bind_vertex_array(None);

        RenderStats {
            draw_calls,
            culled_draws,
            triangles,
        }
    }
}

fn create_gl_mesh(gl: &Gl, buf: &PackedBuffer, vbo_usage: u32) -> Result<GlMeshBuf, String> {
    let vao = gl
        .create_vertex_array()
        .ok_or_else(|| String::from("create VAO failed"))?;
    let vbo = gl
        .create_buffer()
        .ok_or_else(|| String::from("create VBO failed"))?;
    let ibo = gl
        .create_buffer()
        .ok_or_else(|| String::from("create IBO failed"))?;

    gl.bind_vertex_array(Some(&vao));
    gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&vbo));
    gl.buffer_data_with_u8_array(
        Gl::ARRAY_BUFFER,
        bytemuck::cast_slice(&buf.vertices),
        vbo_usage,
    );

    gl.bind_buffer(Gl::ELEMENT_ARRAY_BUFFER, Some(&ibo));
    gl.buffer_data_with_u8_array(
        Gl::ELEMENT_ARRAY_BUFFER,
        bytemuck::cast_slice(&buf.indices),
        Gl::STATIC_DRAW,
    );

    let stride = core::mem::size_of::<MeshVertex>() as i32;
    gl.enable_vertex_attrib_array(0);
    gl.vertex_attrib_pointer_with_i32(0, 3, Gl::FLOAT, false, stride, 0);
    gl.enable_vertex_attrib_array(1);
    gl.vertex_attrib_pointer_with_i32(1, 3, Gl::FLOAT, false, stride, 12);
    gl.enable_vertex_attrib_array(2);
    gl.vertex_attrib_pointer_with_i32(2, 2, Gl::FLOAT, false, stride, 24);
    gl.bind_vertex_array(None);

    Ok(GlMeshBuf { vao, vbo, ibo })
}

fn compile_shader(gl: &Gl, kind: u32, src: &str) -> Result<WebGlShader, String> {
    let sh = gl
        .create_shader(kind)
        .ok_or_else(|| String::from("create_shader failed"))?;
    gl.shader_source(&sh, src);
    gl.compile_shader(&sh);
    if gl
        .get_shader_parameter(&sh, Gl::COMPILE_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(sh)
    } else {
        let log = gl.get_shader_info_log(&sh).unwrap_or_default();
        Err(format!("shader compile error: {log}"))
    }
}

fn link_program(gl: &Gl, vs_src: &str, fs_src: &str) -> Result<WebGlProgram, String> {
    let vs = compile_shader(gl, Gl::VERTEX_SHADER, vs_src)?;
    let fs = compile_shader(gl, Gl::FRAGMENT_SHADER, fs_src)?;
    let prog = gl
        .create_program()
        .ok_or_else(|| String::from("create_program failed"))?;
    gl.attach_shader(&prog, &vs);
    gl.attach_shader(&prog, &fs);
    gl.link_program(&prog);
    if gl
        .get_program_parameter(&prog, Gl::LINK_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(prog)
    } else {
        let log = gl.get_program_info_log(&prog).unwrap_or_default();
        Err(format!("program link error: {log}"))
    }
}
