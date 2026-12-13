//! Internal MIT-pure WebGL2 fallback renderer (`web-sys::WebGl2RenderingContext`).
//!
//! Automatically activated when browser WebGPU (`navigator.gpu`) is unavailable.
//! Mirrors `shaders/basic3d.wgsl` lighting, sky, ground markings, and ACESFilmic tone mapping
//! without introducing `naga` or `codespan-reporting` (Apache-2.0 only).

use crate::scene_mesh::{SceneMesh, Vertex};
use crate::{BackendInfo, FrameUniforms, RenderStats};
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

const MESH_VS: &str = r#"#version 300 es
precision highp float;
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_norm;
layout(location = 2) in vec3 a_col;
layout(location = 3) in vec3 a_flags;

uniform mat4 u_view_proj;
uniform mat4 u_model;

out vec3 v_world_pos;
out vec3 v_world_norm;
out vec3 v_col;
out vec3 v_flags;

void main() {
    bool is_hero = a_flags.z > 0.5 && a_flags.z < 1.5;
    vec4 wpos = is_hero ? (u_model * vec4(a_pos, 1.0)) : vec4(a_pos, 1.0);
    vec3 wnorm = is_hero ? (u_model * vec4(a_norm, 0.0)).xyz : a_norm;
    gl_Position = u_view_proj * wpos;
    v_world_pos = wpos.xyz;
    v_world_norm = normalize(wnorm);
    v_col = a_col;
    v_flags = a_flags;
}
"#;

const MESH_FS: &str = r#"#version 300 es
precision highp float;
in vec3 v_world_pos;
in vec3 v_world_norm;
in vec3 v_col;
in vec3 v_flags;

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
    vec3 n = normalize(v_world_norm);
    vec3 v = normalize(u_camera_pos.xyz - v_world_pos);
    vec3 l = normalize(u_sun_dir.xyz);
    vec3 h = normalize(l + v);

    vec3 albedo = v_col;
    float roughness = clamp(v_flags.x, 0.08, 1.0);
    float metallic = clamp(v_flags.y, 0.0, 1.0);

    if (v_flags.z > 1.5) {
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
        float ao = smoothstep(0.8, 3.2, length(v_world_pos.xz));
        albedo *= mix(0.62, 1.0, ao);
        roughness = mix(0.88, 0.65, major_line);
    }

    float ndl = max(dot(n, l), 0.0);
    float ndh = max(dot(n, h), 0.0);
    float ndv = max(dot(n, v), 0.001);

    float spec_pow = mix(140.0, 12.0, roughness * roughness);
    vec3 f0 = mix(vec3(0.04), albedo, metallic);
    vec3 fresnel = f0 + (1.0 - f0) * pow(1.0 - ndv, 5.0);
    vec3 spec = fresnel * pow(ndh, spec_pow) * (1.2 - 0.8 * roughness) * step(0.001, ndl);

    vec3 sun_col = vec3(1.18, 0.96, 0.78) * 1.95;
    vec3 hemi = mix(vec3(0.24, 0.20, 0.17), vec3(0.34, 0.48, 0.68), n.y * 0.5 + 0.5);
    vec3 env_spec = sky_color(reflect(-v, n), l) * fresnel * (1.0 - roughness) * 0.45;

    vec3 lit = albedo * (1.0 - metallic) * (ndl * sun_col + hemi * 0.65) + spec * sun_col + env_spec;

    float dist = length(u_camera_pos.xyz - v_world_pos);
    float fog_f = 1.0 - exp(-pow(dist * 0.017, 1.8));
    vec3 view_dir = normalize(v_world_pos - u_camera_pos.xyz);
    vec3 fog_col = sky_color(vec3(view_dir.x, max(view_dir.y, 0.03), view_dir.z), l);
    lit = mix(lit, fog_col, clamp(fog_f, 0.0, 0.92));

    vec3 mapped = pow(aces_tonemap(lit * u_sun_dir.w), vec3(1.0 / 2.2));
    frag_color = vec4(mapped, 1.0);
}
"#;

pub struct WebGl2Backend {
    gl: Gl,
    sky_prog: WebGlProgram,
    mesh_prog: WebGlProgram,
    sky_vao: WebGlVertexArrayObject,
    mesh_vao: WebGlVertexArrayObject,
    _vbo: WebGlBuffer,
    _ibo: WebGlBuffer,
    u_sky_inv_vp: Option<WebGlUniformLocation>,
    u_sky_cam: Option<WebGlUniformLocation>,
    u_sky_sun: Option<WebGlUniformLocation>,
    u_mesh_vp: Option<WebGlUniformLocation>,
    u_mesh_model: Option<WebGlUniformLocation>,
    u_mesh_cam: Option<WebGlUniformLocation>,
    u_mesh_sun: Option<WebGlUniformLocation>,
    index_count: i32,
    triangle_count: u32,
    width: u32,
    height: u32,
    info: BackendInfo,
}

impl WebGl2Backend {
    pub fn init(
        canvas: &HtmlCanvasElement,
        width: u32,
        height: u32,
        mesh: &SceneMesh,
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
        let mesh_prog = link_program(&gl, MESH_VS, MESH_FS)?;

        let sky_vao = gl
            .create_vertex_array()
            .ok_or_else(|| String::from("create sky VAO failed"))?;
        let mesh_vao = gl
            .create_vertex_array()
            .ok_or_else(|| String::from("create mesh VAO failed"))?;
        let vbo = gl
            .create_buffer()
            .ok_or_else(|| String::from("create VBO failed"))?;
        let ibo = gl
            .create_buffer()
            .ok_or_else(|| String::from("create IBO failed"))?;

        gl.bind_vertex_array(Some(&mesh_vao));
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&vbo));
        let vbytes = bytemuck::cast_slice(&mesh.vertices);
        gl.buffer_data_with_u8_array(Gl::ARRAY_BUFFER, vbytes, Gl::STATIC_DRAW);

        gl.bind_buffer(Gl::ELEMENT_ARRAY_BUFFER, Some(&ibo));
        let ibytes = bytemuck::cast_slice(&mesh.indices);
        gl.buffer_data_with_u8_array(Gl::ELEMENT_ARRAY_BUFFER, ibytes, Gl::STATIC_DRAW);

        let stride = core::mem::size_of::<Vertex>() as i32;
        for (loc, offset) in [(0u32, 0i32), (1, 12), (2, 24), (3, 36)] {
            gl.enable_vertex_attrib_array(loc);
            gl.vertex_attrib_pointer_with_i32(loc, 3, Gl::FLOAT, false, stride, offset);
        }
        gl.bind_vertex_array(None);

        let u_sky_inv_vp = gl.get_uniform_location(&sky_prog, "u_inv_view_proj");
        let u_sky_cam = gl.get_uniform_location(&sky_prog, "u_camera_pos");
        let u_sky_sun = gl.get_uniform_location(&sky_prog, "u_sun_dir");
        let u_mesh_vp = gl.get_uniform_location(&mesh_prog, "u_view_proj");
        let u_mesh_model = gl.get_uniform_location(&mesh_prog, "u_model");
        let u_mesh_cam = gl.get_uniform_location(&mesh_prog, "u_camera_pos");
        let u_mesh_sun = gl.get_uniform_location(&mesh_prog, "u_sun_dir");

        // Query GPU adapter string cleanly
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
            mesh_prog,
            sky_vao,
            mesh_vao,
            _vbo: vbo,
            _ibo: ibo,
            u_sky_inv_vp,
            u_sky_cam,
            u_sky_sun,
            u_mesh_vp,
            u_mesh_model,
            u_mesh_cam,
            u_mesh_sun,
            index_count: mesh.indices.len() as i32,
            triangle_count: mesh.triangle_count() + 1,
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

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        self.width = w;
        self.height = h;
        self.gl.viewport(0, 0, w as i32, h as i32);
    }

    pub fn render(&mut self, uniforms: &FrameUniforms) -> RenderStats {
        let gl = &self.gl;
        gl.viewport(0, 0, self.width as i32, self.height as i32);
        gl.clear_color(0.08, 0.11, 0.17, 1.0);
        gl.clear(Gl::COLOR_BUFFER_BIT | Gl::DEPTH_BUFFER_BIT);

        // 1. Sky pass
        gl.disable(Gl::DEPTH_TEST);
        gl.disable(Gl::CULL_FACE);
        gl.use_program(Some(&self.sky_prog));
        gl.uniform_matrix4fv_with_f32_array(
            self.u_sky_inv_vp.as_ref(),
            false,
            &uniforms.inv_view_proj,
        );
        gl.uniform4fv_with_f32_array(self.u_sky_cam.as_ref(), &uniforms.camera_pos);
        gl.uniform4fv_with_f32_array(self.u_sky_sun.as_ref(), &uniforms.sun_dir);
        gl.bind_vertex_array(Some(&self.sky_vao));
        gl.draw_arrays(Gl::TRIANGLES, 0, 3);

        // 2. Lit 3D mesh pass
        gl.enable(Gl::DEPTH_TEST);
        gl.depth_func(Gl::LESS);
        gl.enable(Gl::CULL_FACE);
        gl.cull_face(Gl::BACK);
        gl.front_face(Gl::CCW);

        gl.use_program(Some(&self.mesh_prog));
        gl.uniform_matrix4fv_with_f32_array(self.u_mesh_vp.as_ref(), false, &uniforms.view_proj);
        gl.uniform_matrix4fv_with_f32_array(self.u_mesh_model.as_ref(), false, &uniforms.model);
        gl.uniform4fv_with_f32_array(self.u_mesh_cam.as_ref(), &uniforms.camera_pos);
        gl.uniform4fv_with_f32_array(self.u_mesh_sun.as_ref(), &uniforms.sun_dir);
        gl.bind_vertex_array(Some(&self.mesh_vao));
        gl.draw_elements_with_i32(Gl::TRIANGLES, self.index_count, Gl::UNSIGNED_INT, 0);
        gl.bind_vertex_array(None);

        RenderStats {
            draw_calls: 2,
            triangles: self.triangle_count,
        }
    }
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
