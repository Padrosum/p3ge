//! Internal MIT-pure WebGL2 fallback Phase 5 PBR renderer (`web-sys::WebGl2RenderingContext`).
//!
//! Mirrors the Phase 5 WebGPU pipeline with zero Apache-2.0 deps:
//! - Shadow depth pass (`DEPTH_COMPONENT24` + 4-tap PCF)
//! - Cook-Torrance GGX PBR + clearcoat + emissive + sky IBL + punctual point lights
//! - Triplanar procedural world materials + native vehicle dirt (`mud`, `foam`, `wet`)
//! - Instanced 5-blade procedural grass (`drawElementsInstanced`) with GPU wind & vehicle push
//! - Instanced billboard particles (soft alpha & additive glow)
//! - ACESFilmic tone mapping + vignette + high-speed radial speed lines

use crate::environment::{
    build_grass_clump_mesh, GrassBladeVertex, GrassInstance, ParticleInstance, MAX_PARTICLES,
    MAX_POINT_LIGHTS,
};
use crate::quality::QualitySettings;
use crate::scene_mesh::{MeshVertex, PackedBuffer};
use crate::{
    BackendInfo, DrawItem, DrawSource, DrawUniforms, FrameUniforms, RenderStats, MAX_DECAL_INDICES,
    MAX_DECAL_VERTS,
};
use wasm_bindgen::JsCast;
use web_sys::{
    HtmlCanvasElement, WebGl2RenderingContext as Gl, WebGlBuffer, WebGlFramebuffer, WebGlProgram,
    WebGlShader, WebGlTexture, WebGlUniformLocation, WebGlVertexArrayObject,
};

const MAX_GRASS_GL: usize = 16384;

const SHADOW_VS: &str = r#"#version 300 es
precision highp float;
layout(location = 0) in vec3 a_pos;
uniform mat4 u_light_vp;
uniform mat4 u_model;
void main() {
    gl_Position = u_light_vp * (u_model * vec4(a_pos, 1.0));
}
"#;

const SHADOW_FS: &str = r#"#version 300 es
precision highp float;
void main() {}
"#;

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
uniform vec4 u_sky_zenith;
uniform vec4 u_sky_horizon;
uniform vec4 u_sun_color;
out vec4 frag_color;

vec3 aces_tonemap(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

vec3 sky_color(vec3 dir, vec3 sun_dir) {
    float h = clamp(dir.y, -0.25, 1.0);
    vec3 zenith = u_sky_zenith.xyz;
    vec3 horizon = u_sky_horizon.xyz;
    vec3 ground_haze = vec3(0.22, 0.19, 0.18) * u_sky_zenith.w;
    float sky_t = pow(clamp(max(h, 0.0), 0.0, 1.0), 0.50);
    vec3 col = mix(horizon, zenith, sky_t);
    if (h < 0.0) {
        col = mix(horizon * 0.70, ground_haze, clamp(-h * 4.0, 0.0, 1.0));
    }
    float s = max(dot(dir, sun_dir), 0.0);
    vec3 sun_tint = u_sun_color.xyz / max(u_sun_color.x, 0.4);
    float sun_glow = clamp(u_sun_color.w / 2.85, 0.15, 1.3);
    col += sun_tint * (pow(s, 900.0) * 5.2 + pow(s, 10.0) * 0.38) * sun_glow;
    return col;
}

void main() {
    vec4 far_world = u_inv_view_proj * vec4(v_ndc, 1.0, 1.0);
    vec3 dir = normalize(far_world.xyz / far_world.w - u_camera_pos.xyz);
    vec3 hdr = sky_color(dir, normalize(u_sun_dir.xyz)) * u_sun_dir.w;
    vec3 mapped = aces_tonemap(hdr);
    float vig = 1.0 - dot(v_ndc, v_ndc) * 0.14;
    mapped *= clamp(vig, 0.72, 1.0);
    vec3 srgb = pow(mapped, vec3(1.0 / 2.2));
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
out vec2 v_ndc;

void main() {
    vec4 wpos = u_model * vec4(a_pos, 1.0);
    mat3 nmat = mat3(u_norm0.xyz, u_norm1.xyz, u_norm2.xyz);
    vec4 clip = u_view_proj * wpos;
    gl_Position = clip;
    v_world_pos = wpos.xyz;
    v_world_norm = normalize(nmat * a_norm);
    v_uv = a_uv;
    v_ndc = clip.xy / max(clip.w, 1e-4);
}
"#;

const PBR_FS: &str = r#"#version 300 es
precision highp float;
const float PI = 3.14159265359;

in vec3 v_world_pos;
in vec3 v_world_norm;
in vec2 v_uv;
in vec2 v_ndc;

uniform vec4 u_camera_pos;
uniform vec4 u_sun_dir;
uniform vec4 u_sky_zenith;
uniform vec4 u_sky_horizon;
uniform vec4 u_sun_color;
uniform vec4 u_params;
uniform vec4 u_post_params;
uniform mat4 u_csm_vp0;
uniform sampler2D u_shadow_tex;
uniform sampler2D u_albedo_tex;
uniform vec4 u_light_pos[8];
uniform vec4 u_light_col[8];
uniform vec4 u_base_color;
uniform vec4 u_emissive_cc;
uniform vec4 u_mat_params;
uniform vec4 u_dirt_params;

out vec4 frag_color;

float hash21(vec2 p) {
    return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453123);
}

float value_noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + vec2(1.0, 0.0));
    float c = hash21(i + vec2(0.0, 1.0));
    float d = hash21(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

float triplanar_noise(vec3 wp, vec3 wn, float scale) {
    vec3 w = abs(wn);
    vec3 blend = w / max(w.x + w.y + w.z, 1e-4);
    float nx = value_noise(wp.zy * scale);
    float ny = value_noise(wp.xz * scale);
    float nz = value_noise(wp.xy * scale);
    return nx * blend.x + ny * blend.y + nz * blend.z;
}

vec3 aces_tonemap(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

vec3 sky_color(vec3 dir, vec3 sun_dir) {
    float h = clamp(dir.y, -0.25, 1.0);
    vec3 zenith = u_sky_zenith.xyz;
    vec3 horizon = u_sky_horizon.xyz;
    vec3 ground_haze = vec3(0.22, 0.19, 0.18) * u_sky_zenith.w;
    float sky_t = pow(clamp(max(h, 0.0), 0.0, 1.0), 0.50);
    vec3 col = mix(horizon, zenith, sky_t);
    if (h < 0.0) {
        col = mix(horizon * 0.70, ground_haze, clamp(-h * 4.0, 0.0, 1.0));
    }
    float s = max(dot(dir, sun_dir), 0.0);
    vec3 sun_tint = u_sun_color.xyz / max(u_sun_color.x, 0.4);
    float sun_glow = clamp(u_sun_color.w / 2.85, 0.15, 1.3);
    col += sun_tint * (pow(s, 900.0) * 5.2 + pow(s, 10.0) * 0.38) * sun_glow;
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

float sample_shadow(vec3 wp, vec3 n, vec3 l) {
    float ndl = max(dot(n, l), 0.0);
    vec3 biased = wp + n * (0.04 + 0.06 * (1.0 - ndl));
    vec4 ls = u_csm_vp0 * vec4(biased, 1.0);
    vec3 ndc = ls.xyz / ls.w;
    vec3 uvd = ndc * 0.5 + 0.5;
    if (uvd.x < 0.01 || uvd.x > 0.99 || uvd.y < 0.01 || uvd.y > 0.99 || uvd.z < 0.0 || uvd.z > 1.0) {
        return 1.0;
    }
    float texel = u_params.y;
    float ref_d = uvd.z - 0.0025;
    float s = 0.0;
    s += ref_d <= texture(u_shadow_tex, uvd.xy + vec2(-texel, -texel)).r ? 1.0 : 0.0;
    s += ref_d <= texture(u_shadow_tex, uvd.xy + vec2( texel, -texel)).r ? 1.0 : 0.0;
    s += ref_d <= texture(u_shadow_tex, uvd.xy + vec2(-texel,  texel)).r ? 1.0 : 0.0;
    s += ref_d <= texture(u_shadow_tex, uvd.xy + vec2( texel,  texel)).r ? 1.0 : 0.0;
    return s * 0.25;
}

void main() {
    vec3 n = normalize(v_world_norm);
    if (!gl_FrontFacing) n = -n;
    vec3 v = normalize(u_camera_pos.xyz - v_world_pos);
    vec3 l = normalize(u_sun_dir.xyz);
    vec3 h = normalize(l + v);

    vec3 albedo = u_base_color.rgb;
    vec4 tex_s = texture(u_albedo_tex, v_uv);
    if (u_mat_params.w > 0.5) {
        albedo *= pow(max(tex_s.rgb, vec3(0.0)), vec3(2.2));
    }
    float roughness = clamp(u_mat_params.x, 0.045, 1.0);
    float metallic = clamp(u_mat_params.y, 0.0, 1.0);
    float clearcoat = clamp(u_emissive_cc.w, 0.0, 1.0);
    float mode = u_mat_params.z;

    if (mode > 0.5 && mode < 1.5) {
        float coarse = triplanar_noise(v_world_pos, n, 0.28);
        float fine = triplanar_noise(v_world_pos, n, 3.8);
        float puddle = smoothstep(0.68, 0.84, value_noise(v_world_pos.xz * 0.09)) * step(0.85, n.y);
        albedo = albedo * (0.86 + 0.20 * coarse + 0.10 * fine);
        albedo = mix(albedo, albedo * 0.65, puddle * 0.55);
        roughness = mix(clamp(roughness - 0.06 + 0.14 * fine, 0.35, 0.96), 0.12, puddle * 0.85);
    } else if (mode >= 1.5 && mode < 2.5) {
        float gx = abs(fract(v_world_pos.x * 0.5 + 0.5) - 0.5);
        float gz = abs(fract(v_world_pos.z * 0.5 + 0.5) - 0.5);
        float grid_line = 1.0 - smoothstep(0.015, 0.032, min(gx, gz));
        float mx = abs(fract(v_world_pos.x * 0.1 + 0.5) - 0.5);
        float mz = abs(fract(v_world_pos.z * 0.1 + 0.5) - 0.5);
        float major_line = 1.0 - smoothstep(0.008, 0.02, min(mx, mz));
        float center_dash = step(abs(v_world_pos.x), 0.11) * step(fract(v_world_pos.z * 0.25), 0.55);
        float edge_line = step(abs(abs(v_world_pos.x) - 3.6), 0.09);
        float grain = value_noise(v_world_pos.xz * 6.0);
        albedo = albedo * (0.92 + 0.16 * grain);
        albedo = mix(albedo, vec3(0.24, 0.27, 0.31), grid_line * 0.35);
        albedo = mix(albedo, vec3(0.42, 0.45, 0.49), major_line * 0.55);
        albedo = mix(albedo, vec3(0.88, 0.68, 0.18), center_dash * 0.85);
        albedo = mix(albedo, vec3(0.82, 0.82, 0.80), edge_line * 0.65);
        roughness = mix(0.86, 0.58, major_line);
    } else if (mode >= 2.5 && mode < 3.5) {
        float macro_n = value_noise(v_world_pos.xz * 0.06);
        float detail_n = triplanar_noise(v_world_pos, n, 1.4);
        vec3 dry_tint = vec3(0.30, 0.25, 0.13);
        albedo = mix(albedo * (0.82 + 0.32 * detail_n), dry_tint, smoothstep(0.55, 0.88, macro_n) * 0.45);
        roughness = clamp(0.82 + 0.14 * detail_n, 0.70, 0.98);
    } else if (mode >= 3.5) {
        float concrete = triplanar_noise(v_world_pos, n, 0.85);
        albedo = albedo * (0.86 + 0.26 * concrete);
        if (abs(n.y) < 0.4 && v_world_pos.y < 3.35 && v_world_pos.y > 0.35) {
            float win_x = fract(v_world_pos.x * 0.35 + v_world_pos.z * 0.35);
            float is_glass = step(0.18, win_x) * step(win_x, 0.82) * step(0.7, v_world_pos.y) * step(v_world_pos.y, 2.85);
            albedo = mix(albedo, vec3(0.08, 0.13, 0.18), is_glass * 0.8);
            roughness = mix(roughness, 0.12, is_glass);
            metallic = mix(metallic, 0.45, is_glass);
        }
    }

    // Vehicle dirt (mud, foam, wet)
    float mud = u_dirt_params.x;
    float foam = u_dirt_params.y;
    float wet = u_dirt_params.z;
    if (mud + foam + wet > 0.005) {
        float splat = triplanar_noise(v_world_pos, n, 3.2);
        float low_mask = clamp(1.15 - v_world_pos.y * 0.55, 0.15, 1.0);
        float mud_m = clamp(mud * low_mask * (0.55 + 0.75 * splat), 0.0, 0.92);
        albedo = mix(albedo, vec3(0.18, 0.13, 0.08), mud_m);
        roughness = mix(roughness, 0.92, mud_m);
        metallic = mix(metallic, 0.0, mud_m);
        clearcoat = mix(clearcoat, 0.0, mud_m);

        float foam_m = clamp(foam * (0.45 + 0.55 * splat), 0.0, 0.85);
        albedo = mix(albedo, vec3(0.90, 0.93, 0.97), foam_m);
        roughness = mix(roughness, 0.38, foam_m);

        float wet_m = clamp(wet * (1.0 - mud_m * 0.5), 0.0, 1.0);
        albedo = mix(albedo, albedo * 0.76, wet_m * 0.45);
        roughness = mix(roughness, 0.10, wet_m * 0.75);
        clearcoat = max(clearcoat, wet_m * 0.85);
    }

    float ndl = max(dot(n, l), 0.0);
    float ndv = max(dot(n, v), 0.001);
    float ndh = max(dot(n, h), 0.0);
    float hdv = max(dot(h, v), 0.0);
    float shadow = sample_shadow(v_world_pos, n, l);

    vec3 f0 = mix(vec3(0.04), albedo, metallic);
    vec3 f = f0 + (1.0 - f0) * pow(1.0 - hdv, 5.0);
    float a = roughness * roughness;
    vec3 spec = (d_ggx(ndh, a) * g_smith(ndv, ndl, roughness) * f) / max(4.0 * ndv * ndl, 1e-4);
    vec3 kd = (vec3(1.0) - f) * (1.0 - metallic);
    vec3 sun_radiance = u_sun_color.xyz * u_sun_color.w;
    vec3 lit = (kd * albedo / PI + spec) * sun_radiance * ndl * shadow;

    if (clearcoat > 0.01) {
        float cc_rough = 0.08;
        float cc_f = 0.04 + 0.96 * pow(1.0 - hdv, 5.0);
        float cc_spec = (d_ggx(ndh, cc_rough * cc_rough) * g_smith(ndv, ndl, cc_rough) * cc_f) / max(4.0 * ndv * ndl, 1e-4);
        lit += vec3(cc_spec * clearcoat) * sun_radiance * ndl * shadow * 0.55;
    }

    int light_count = min(int(u_params.w + 0.5), 8);
    for (int li = 0; li < 8; li++) {
        if (li >= light_count) break;
        float rad = u_light_pos[li].w;
        if (rad <= 0.01) continue;
        vec3 to_l = u_light_pos[li].xyz - v_world_pos;
        float dist = length(to_l);
        if (dist >= rad) continue;
        vec3 pl_dir = to_l / max(dist, 1e-4);
        float p_ndl = max(dot(n, pl_dir), 0.0);
        if (p_ndl <= 0.0) continue;
        float att = pow(clamp(1.0 - dist / rad, 0.0, 1.0), 2.0);
        vec3 ph = normalize(pl_dir + v);
        float p_ndh = max(dot(n, ph), 0.0);
        float p_hdv = max(dot(ph, v), 0.0);
        vec3 p_f = f0 + (1.0 - f0) * pow(1.0 - p_hdv, 5.0);
        vec3 p_spec = (d_ggx(p_ndh, a) * g_smith(ndv, p_ndl, roughness) * p_f) / max(4.0 * ndv * p_ndl, 1e-4);
        vec3 p_kd = (vec3(1.0) - p_f) * (1.0 - metallic);
        lit += (p_kd * albedo / PI + p_spec) * u_light_col[li].rgb * u_light_col[li].w * att * p_ndl;
    }

    float amb = u_sky_zenith.w;
    vec3 sky_hemi = mix(vec3(0.08, 0.12, 0.22), vec3(0.42, 0.56, 0.78), clamp(amb, 0.0, 1.2));
    vec3 hemi = mix(vec3(0.24, 0.21, 0.18) * amb, sky_hemi, n.y * 0.5 + 0.5);
    vec3 f_env = f0 + (max(vec3(1.0 - roughness), f0) - f0) * pow(1.0 - ndv, 5.0);
    vec3 r_dir = reflect(-v, n);
    vec3 sky_refl = mix(sky_color(r_dir, l), hemi * 1.15, roughness * roughness);
    lit += albedo * (1.0 - metallic) * hemi * 0.58 + sky_refl * f_env * (1.0 - 0.55 * roughness)
        + sky_color(r_dir, l) * (0.04 + 0.96 * pow(1.0 - ndv, 5.0)) * clearcoat * 0.38
        + u_emissive_cc.xyz;

    float dist = length(u_camera_pos.xyz - v_world_pos);
    float fog_density = max(u_post_params.w, 0.008);
    float fog_f = 1.0 - exp(-pow(dist * fog_density, 1.75));
    vec3 view_dir = normalize(v_world_pos - u_camera_pos.xyz);
    vec3 fog_col = sky_color(vec3(view_dir.x, max(view_dir.y, 0.03), view_dir.z), l);
    lit = mix(lit, fog_col, clamp(fog_f, 0.0, 0.90));

    if (u_params.z > 95.0) {
        float rad = length(v_ndc);
        float ang = atan(v_ndc.y, v_ndc.x);
        float streak = pow(max(sin(ang * 42.0 + u_camera_pos.w * 14.0), 0.0), 12.0);
        float edge = smoothstep(0.55, 1.15, rad);
        float intensity = clamp((u_params.z - 95.0) / 80.0, 0.0, 1.0) * 0.28;
        lit += vec3(0.95, 0.90, 0.82) * streak * edge * intensity;
    }

    vec3 mapped = aces_tonemap(lit * u_sun_dir.w);
    float vig = 1.0 - dot(v_ndc, v_ndc) * 0.14;
    mapped *= clamp(vig, 0.72, 1.0);
    frag_color = vec4(pow(mapped, vec3(1.0 / 2.2)), u_base_color.a);
}
"#;

const GRASS_VS: &str = r#"#version 300 es
precision highp float;
layout(location = 0) in vec4 a_pos_h;
layout(location = 1) in vec4 a_inst_pos_rot;
layout(location = 2) in vec4 a_inst_style;

uniform mat4 u_view_proj;
uniform vec4 u_camera_pos;
uniform vec4 u_post_params;
uniform vec4 u_push_pos;

out vec3 v_color;
out vec3 v_world_pos;

void main() {
    float hh = a_pos_h.w;
    float co = cos(a_inst_pos_rot.w);
    float si = sin(a_inst_pos_rot.w);
    float dc = length(a_inst_pos_rot.xz - u_camera_pos.xz);
    float r_max = max(u_post_params.z, 18.0);
    float sc = a_inst_style.x * (1.0 - smoothstep(r_max * 0.72, r_max, dc));

    vec3 lp = vec3(
        a_pos_h.x * co - a_pos_h.z * si,
        a_pos_h.y * sc,
        a_pos_h.x * si + a_pos_h.z * co
    );
    vec3 wp = a_inst_pos_rot.xyz + lp;

    float t = u_camera_pos.w;
    float gust = sin(t * 0.55 + a_inst_pos_rot.x * 0.045 + a_inst_pos_rot.z * 0.03) * 0.5 + 0.5;
    float sway = sin(t * 1.9 + a_inst_pos_rot.x * 0.37 + a_inst_pos_rot.z * 0.23 + a_inst_style.z * 6.0)
        * (0.35 + gust * 0.65)
        + sin(t * 3.7 + a_inst_pos_rot.x * 0.9 - a_inst_pos_rot.z * 0.7) * 0.18;
    vec2 wind = normalize(vec2(0.85, 0.5)) * (sway * 0.14 + gust * 0.09);

    vec2 pd = a_inst_pos_rot.xz - u_push_pos.xz;
    float pl = length(pd);
    float push_r = max(u_push_pos.w, 1.4);
    float pf = (1.0 - smoothstep(push_r * 0.35, push_r, pl)) * step(abs(a_inst_pos_rot.y - u_push_pos.y), 2.5);
    vec2 push = (pd / max(pl, 0.05)) * pf * 0.65;

    float bend = hh * hh;
    wp.xz += (wind + push) * bend * sc;
    wp.y -= pf * bend * sc * 0.45;

    vec3 base = mix(vec3(0.035, 0.075, 0.02), vec3(0.10, 0.085, 0.035), a_inst_style.y);
    vec3 tip = mix(vec3(0.13, 0.25, 0.055), vec3(0.34, 0.27, 0.11), a_inst_style.y);
    tip *= 0.75 + a_inst_style.z * 0.5;
    vec3 col = mix(base, tip, hh);
    if (a_inst_style.w > 0.5 && hh > 0.88) {
        col = mix(vec3(0.92, 0.86, 0.74), vec3(0.96, 0.76, 0.14), step(0.5, fract(a_inst_style.z * 7.0)));
    }

    gl_Position = u_view_proj * vec4(wp, 1.0);
    v_color = col;
    v_world_pos = wp;
}
"#;

const GRASS_FS: &str = r#"#version 300 es
precision highp float;
in vec3 v_color;
in vec3 v_world_pos;
uniform vec4 u_camera_pos;
uniform vec4 u_sun_dir;
uniform vec4 u_sky_zenith;
uniform vec4 u_sky_horizon;
uniform vec4 u_sun_color;
uniform vec4 u_post_params;
out vec4 frag_color;

vec3 aces_tonemap(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

void main() {
    vec3 l = normalize(u_sun_dir.xyz);
    float ndl = max(l.y, 0.22);
    float sun_scale = clamp(u_sun_color.w / 2.85, 0.15, 1.3);
    vec3 lit = v_color * (u_sun_color.xyz * ndl * 1.15 * sun_scale + vec3(0.34, 0.42, 0.52) * 0.55 * u_sky_zenith.w);
    float dist = length(u_camera_pos.xyz - v_world_pos);
    float fog_f = 1.0 - exp(-pow(dist * max(u_post_params.w, 0.008), 1.75));
    lit = mix(lit, u_sky_horizon.xyz * 0.85, clamp(fog_f, 0.0, 0.88));
    vec3 mapped = pow(aces_tonemap(lit * u_sun_dir.w), vec3(1.0 / 2.2));
    frag_color = vec4(mapped, 1.0);
}
"#;

const PARTICLE_VS: &str = r#"#version 300 es
precision highp float;
layout(location = 0) in vec4 a_pos_size;
layout(location = 1) in vec4 a_color_alpha;

uniform mat4 u_view_proj;
uniform mat4 u_view_mat;
uniform vec4 u_camera_pos;

out vec2 v_quad_uv;
out vec3 v_color;
out float v_alpha;

void main() {
    vec2 corners[6] = vec2[6](
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0,  1.0), vec2(-1.0, 1.0)
    );
    vec2 c = corners[gl_VertexID];
    vec3 cam_right = vec3(u_view_mat[0][0], u_view_mat[1][0], u_view_mat[2][0]);
    vec3 cam_up = vec3(u_view_mat[0][1], u_view_mat[1][1], u_view_mat[2][1]);
    vec3 wp = a_pos_size.xyz + (cam_right * c.x + cam_up * c.y) * (a_pos_size.w * 0.5);
    float dist = length(u_camera_pos.xyz - a_pos_size.xyz);
    gl_Position = u_view_proj * vec4(wp, 1.0);
    v_quad_uv = c;
    v_color = a_color_alpha.rgb;
    v_alpha = a_color_alpha.a * smoothstep(0.65, 2.8, dist);
}
"#;

const PARTICLE_FS: &str = r#"#version 300 es
precision highp float;
in vec2 v_quad_uv;
in vec3 v_color;
in float v_alpha;
uniform float u_glow;
out vec4 frag_color;

void main() {
    float r = dot(v_quad_uv, v_quad_uv);
    if (r > 1.0) discard;
    if (u_glow > 0.5) {
        float a = v_alpha * exp(-r * 3.2);
        frag_color = vec4(v_color * a, a);
    } else {
        float a = v_alpha * (1.0 - r) * (1.0 - r);
        frag_color = vec4(v_color, a);
    }
}
"#;

struct GlMeshBuf {
    vao: WebGlVertexArrayObject,
    vbo: WebGlBuffer,
    ibo: WebGlBuffer,
}

struct GlShadowTarget {
    resolution: u32,
    fbo: WebGlFramebuffer,
    depth_tex: WebGlTexture,
}

pub struct WebGl2Backend {
    gl: Gl,
    quality: QualitySettings,
    shadow_prog: WebGlProgram,
    sky_prog: WebGlProgram,
    pbr_prog: WebGlProgram,
    grass_prog: WebGlProgram,
    particle_prog: WebGlProgram,
    sky_vao: WebGlVertexArrayObject,
    shadow: GlShadowTarget,
    env_gl: GlMeshBuf,
    prim_gl: GlMeshBuf,
    decal_gl: GlMeshBuf,
    asset_gls: Vec<Option<GlMeshBuf>>,
    textures: Vec<WebGlTexture>,
    grass_vao: WebGlVertexArrayObject,
    grass_inst_vbo: WebGlBuffer,
    grass_clump_indices: i32,
    grass_inst_count: i32,
    particle_vao: WebGlVertexArrayObject,
    particle_vbo: WebGlBuffer,
    // Uniform locations
    u_sh_lvp: Option<WebGlUniformLocation>,
    u_sh_model: Option<WebGlUniformLocation>,
    u_sky_inv_vp: Option<WebGlUniformLocation>,
    u_sky_cam: Option<WebGlUniformLocation>,
    u_sky_sun: Option<WebGlUniformLocation>,
    u_sky_zenith: Option<WebGlUniformLocation>,
    u_sky_horizon: Option<WebGlUniformLocation>,
    u_sky_sun_col: Option<WebGlUniformLocation>,
    u_pbr_vp: Option<WebGlUniformLocation>,
    u_pbr_model: Option<WebGlUniformLocation>,
    u_pbr_norm0: Option<WebGlUniformLocation>,
    u_pbr_norm1: Option<WebGlUniformLocation>,
    u_pbr_norm2: Option<WebGlUniformLocation>,
    u_pbr_cam: Option<WebGlUniformLocation>,
    u_pbr_sun: Option<WebGlUniformLocation>,
    u_pbr_zenith: Option<WebGlUniformLocation>,
    u_pbr_horizon: Option<WebGlUniformLocation>,
    u_pbr_sun_col: Option<WebGlUniformLocation>,
    u_pbr_params: Option<WebGlUniformLocation>,
    u_pbr_post: Option<WebGlUniformLocation>,
    u_pbr_csm0: Option<WebGlUniformLocation>,
    u_pbr_shadow_tex: Option<WebGlUniformLocation>,
    u_pbr_albedo_tex: Option<WebGlUniformLocation>,
    u_pbr_light_pos: Option<WebGlUniformLocation>,
    u_pbr_light_col: Option<WebGlUniformLocation>,
    u_pbr_base: Option<WebGlUniformLocation>,
    u_pbr_emissive_cc: Option<WebGlUniformLocation>,
    u_pbr_mat: Option<WebGlUniformLocation>,
    u_pbr_dirt: Option<WebGlUniformLocation>,
    u_gr_vp: Option<WebGlUniformLocation>,
    u_gr_cam: Option<WebGlUniformLocation>,
    u_gr_sun: Option<WebGlUniformLocation>,
    u_gr_zenith: Option<WebGlUniformLocation>,
    u_gr_horizon: Option<WebGlUniformLocation>,
    u_gr_sun_col: Option<WebGlUniformLocation>,
    u_gr_post: Option<WebGlUniformLocation>,
    u_gr_push: Option<WebGlUniformLocation>,
    u_pt_vp: Option<WebGlUniformLocation>,
    u_pt_view: Option<WebGlUniformLocation>,
    u_pt_cam: Option<WebGlUniformLocation>,
    u_pt_glow: Option<WebGlUniformLocation>,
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
        quality: QualitySettings,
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

        let shadow_prog = link_program(&gl, SHADOW_VS, SHADOW_FS)?;
        let sky_prog = link_program(&gl, SKY_VS, SKY_FS)?;
        let pbr_prog = link_program(&gl, PBR_VS, PBR_FS)?;
        let grass_prog = link_program(&gl, GRASS_VS, GRASS_FS)?;
        let particle_prog = link_program(&gl, PARTICLE_VS, PARTICLE_FS)?;

        let sky_vao = gl
            .create_vertex_array()
            .ok_or_else(|| String::from("create sky VAO failed"))?;
        let env_gl = create_gl_mesh(&gl, env_buf, Gl::STATIC_DRAW)?;
        let prim_gl = create_gl_mesh(&gl, prim_buf, Gl::STATIC_DRAW)?;
        let decal_gl = create_gl_empty_mesh(&gl, MAX_DECAL_VERTS, MAX_DECAL_INDICES)?;
        let shadow = create_shadow_target(&gl, quality.shadow_resolution)?;
        let white_tex = create_gl_rgba_texture(&gl, 1, 1, &[255, 255, 255, 255])?;

        // Instanced grass VAO + buffers
        let (clump_verts, clump_idx) = build_grass_clump_mesh(5);
        let grass_vao = gl
            .create_vertex_array()
            .ok_or_else(|| String::from("create grass VAO failed"))?;
        let grass_clump_vbo = gl.create_buffer().ok_or_else(|| String::from("grass vbo"))?;
        let grass_clump_ibo = gl.create_buffer().ok_or_else(|| String::from("grass ibo"))?;
        let grass_inst_vbo = gl.create_buffer().ok_or_else(|| String::from("grass inst vbo"))?;

        gl.bind_vertex_array(Some(&grass_vao));
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&grass_clump_vbo));
        gl.buffer_data_with_u8_array(Gl::ARRAY_BUFFER, bytemuck::cast_slice(&clump_verts), Gl::STATIC_DRAW);
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_with_i32(0, 4, Gl::FLOAT, false, core::mem::size_of::<GrassBladeVertex>() as i32, 0);

        gl.bind_buffer(Gl::ELEMENT_ARRAY_BUFFER, Some(&grass_clump_ibo));
        gl.buffer_data_with_u8_array(Gl::ELEMENT_ARRAY_BUFFER, bytemuck::cast_slice(&clump_idx), Gl::STATIC_DRAW);

        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&grass_inst_vbo));
        gl.buffer_data_with_i32(
            Gl::ARRAY_BUFFER,
            (MAX_GRASS_GL * core::mem::size_of::<GrassInstance>()) as i32,
            Gl::DYNAMIC_DRAW,
        );
        let gstride = core::mem::size_of::<GrassInstance>() as i32;
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_with_i32(1, 4, Gl::FLOAT, false, gstride, 0);
        gl.vertex_attrib_divisor(1, 1);
        gl.enable_vertex_attrib_array(2);
        gl.vertex_attrib_pointer_with_i32(2, 4, Gl::FLOAT, false, gstride, 16);
        gl.vertex_attrib_divisor(2, 1);
        gl.bind_vertex_array(None);

        // Instanced particle VAO + buffer
        let particle_vao = gl
            .create_vertex_array()
            .ok_or_else(|| String::from("create particle VAO failed"))?;
        let particle_vbo = gl.create_buffer().ok_or_else(|| String::from("particle vbo"))?;
        gl.bind_vertex_array(Some(&particle_vao));
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&particle_vbo));
        gl.buffer_data_with_i32(
            Gl::ARRAY_BUFFER,
            (MAX_PARTICLES * core::mem::size_of::<ParticleInstance>()) as i32,
            Gl::DYNAMIC_DRAW,
        );
        let pstride = core::mem::size_of::<ParticleInstance>() as i32;
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_with_i32(0, 4, Gl::FLOAT, false, pstride, 0);
        gl.vertex_attrib_divisor(0, 1);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_with_i32(1, 4, Gl::FLOAT, false, pstride, 16);
        gl.vertex_attrib_divisor(1, 1);
        gl.bind_vertex_array(None);

        // Uniform locations
        let u_sh_lvp = gl.get_uniform_location(&shadow_prog, "u_light_vp");
        let u_sh_model = gl.get_uniform_location(&shadow_prog, "u_model");
        let u_sky_inv_vp = gl.get_uniform_location(&sky_prog, "u_inv_view_proj");
        let u_sky_cam = gl.get_uniform_location(&sky_prog, "u_camera_pos");
        let u_sky_sun = gl.get_uniform_location(&sky_prog, "u_sun_dir");
        let u_sky_zenith = gl.get_uniform_location(&sky_prog, "u_sky_zenith");
        let u_sky_horizon = gl.get_uniform_location(&sky_prog, "u_sky_horizon");
        let u_sky_sun_col = gl.get_uniform_location(&sky_prog, "u_sun_color");

        let u_pbr_vp = gl.get_uniform_location(&pbr_prog, "u_view_proj");
        let u_pbr_model = gl.get_uniform_location(&pbr_prog, "u_model");
        let u_pbr_norm0 = gl.get_uniform_location(&pbr_prog, "u_norm0");
        let u_pbr_norm1 = gl.get_uniform_location(&pbr_prog, "u_norm1");
        let u_pbr_norm2 = gl.get_uniform_location(&pbr_prog, "u_norm2");
        let u_pbr_cam = gl.get_uniform_location(&pbr_prog, "u_camera_pos");
        let u_pbr_sun = gl.get_uniform_location(&pbr_prog, "u_sun_dir");
        let u_pbr_zenith = gl.get_uniform_location(&pbr_prog, "u_sky_zenith");
        let u_pbr_horizon = gl.get_uniform_location(&pbr_prog, "u_sky_horizon");
        let u_pbr_sun_col = gl.get_uniform_location(&pbr_prog, "u_sun_color");
        let u_pbr_params = gl.get_uniform_location(&pbr_prog, "u_params");
        let u_pbr_post = gl.get_uniform_location(&pbr_prog, "u_post_params");
        let u_pbr_csm0 = gl.get_uniform_location(&pbr_prog, "u_csm_vp0");
        let u_pbr_shadow_tex = gl.get_uniform_location(&pbr_prog, "u_shadow_tex");
        let u_pbr_albedo_tex = gl.get_uniform_location(&pbr_prog, "u_albedo_tex");
        let u_pbr_light_pos = gl.get_uniform_location(&pbr_prog, "u_light_pos");
        let u_pbr_light_col = gl.get_uniform_location(&pbr_prog, "u_light_col");
        let u_pbr_base = gl.get_uniform_location(&pbr_prog, "u_base_color");
        let u_pbr_emissive_cc = gl.get_uniform_location(&pbr_prog, "u_emissive_cc");
        let u_pbr_mat = gl.get_uniform_location(&pbr_prog, "u_mat_params");
        let u_pbr_dirt = gl.get_uniform_location(&pbr_prog, "u_dirt_params");

        let u_gr_vp = gl.get_uniform_location(&grass_prog, "u_view_proj");
        let u_gr_cam = gl.get_uniform_location(&grass_prog, "u_camera_pos");
        let u_gr_sun = gl.get_uniform_location(&grass_prog, "u_sun_dir");
        let u_gr_zenith = gl.get_uniform_location(&grass_prog, "u_sky_zenith");
        let u_gr_horizon = gl.get_uniform_location(&grass_prog, "u_sky_horizon");
        let u_gr_sun_col = gl.get_uniform_location(&grass_prog, "u_sun_color");
        let u_gr_post = gl.get_uniform_location(&grass_prog, "u_post_params");
        let u_gr_push = gl.get_uniform_location(&grass_prog, "u_push_pos");

        let u_pt_vp = gl.get_uniform_location(&particle_prog, "u_view_proj");
        let u_pt_view = gl.get_uniform_location(&particle_prog, "u_view_mat");
        let u_pt_cam = gl.get_uniform_location(&particle_prog, "u_camera_pos");
        let u_pt_glow = gl.get_uniform_location(&particle_prog, "u_glow");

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
            quality,
            shadow_prog,
            sky_prog,
            pbr_prog,
            grass_prog,
            particle_prog,
            sky_vao,
            shadow,
            env_gl,
            prim_gl,
            decal_gl,
            asset_gls: vec![None],
            textures: vec![white_tex],
            grass_vao,
            grass_inst_vbo,
            grass_clump_indices: clump_idx.len() as i32,
            grass_inst_count: 0,
            particle_vao,
            particle_vbo,
            u_sh_lvp,
            u_sh_model,
            u_sky_inv_vp,
            u_sky_cam,
            u_sky_sun,
            u_sky_zenith,
            u_sky_horizon,
            u_sky_sun_col,
            u_pbr_vp,
            u_pbr_model,
            u_pbr_norm0,
            u_pbr_norm1,
            u_pbr_norm2,
            u_pbr_cam,
            u_pbr_sun,
            u_pbr_zenith,
            u_pbr_horizon,
            u_pbr_sun_col,
            u_pbr_params,
            u_pbr_post,
            u_pbr_csm0,
            u_pbr_shadow_tex,
            u_pbr_albedo_tex,
            u_pbr_light_pos,
            u_pbr_light_col,
            u_pbr_base,
            u_pbr_emissive_cc,
            u_pbr_mat,
            u_pbr_dirt,
            u_gr_vp,
            u_gr_cam,
            u_gr_sun,
            u_gr_zenith,
            u_gr_horizon,
            u_gr_sun_col,
            u_gr_post,
            u_gr_push,
            u_pt_vp,
            u_pt_view,
            u_pt_cam,
            u_pt_glow,
            width: w,
            height: h,
            info: BackendInfo {
                backend: String::from("WebGL2 (fallback)"),
                adapter,
                surface_format: String::from("RGBA8Unorm / Depth24 + CSM"),
            },
        })
    }

    pub fn info(&self) -> &BackendInfo {
        &self.info
    }

    pub fn set_quality(&mut self, quality: QualitySettings) {
        self.quality = quality;
        if self.shadow.resolution != quality.shadow_resolution {
            self.gl.delete_framebuffer(Some(&self.shadow.fbo));
            self.gl.delete_texture(Some(&self.shadow.depth_tex));
            if let Ok(sh) = create_shadow_target(&self.gl, quality.shadow_resolution) {
                self.shadow = sh;
            }
        }
    }

    pub fn upload_grass_instances(&mut self, instances: &[GrassInstance]) {
        let count = instances.len().min(MAX_GRASS_GL);
        if count > 0 {
            self.gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.grass_inst_vbo));
            self.gl.buffer_sub_data_with_i32_and_u8_array(
                Gl::ARRAY_BUFFER,
                0,
                bytemuck::cast_slice(&instances[..count]),
            );
            self.gl.bind_buffer(Gl::ARRAY_BUFFER, None);
        }
        self.grass_inst_count = count as i32;
    }

    pub fn upload_environment(&mut self, buf: &PackedBuffer) {
        self.gl.delete_vertex_array(Some(&self.env_gl.vao));
        self.gl.delete_buffer(Some(&self.env_gl.vbo));
        self.gl.delete_buffer(Some(&self.env_gl.ibo));
        if let Ok(new_buf) = create_gl_mesh(&self.gl, buf, Gl::STATIC_DRAW) {
            self.env_gl = new_buf;
        }
    }

    pub fn upload_decal_batch(&mut self, verts: &[MeshVertex], indices: &[u32]) {
        let vn = verts.len().min(MAX_DECAL_VERTS);
        let in_ = indices.len().min(MAX_DECAL_INDICES);
        if vn > 0 {
            self.gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.decal_gl.vbo));
            self.gl.buffer_sub_data_with_i32_and_u8_array(
                Gl::ARRAY_BUFFER,
                0,
                bytemuck::cast_slice(&verts[..vn]),
            );
            self.gl.bind_buffer(Gl::ARRAY_BUFFER, None);
        }
        if in_ > 0 {
            self.gl.bind_buffer(Gl::ELEMENT_ARRAY_BUFFER, Some(&self.decal_gl.ibo));
            self.gl.buffer_sub_data_with_i32_and_u8_array(
                Gl::ELEMENT_ARRAY_BUFFER,
                0,
                bytemuck::cast_slice(&indices[..in_]),
            );
            self.gl.bind_buffer(Gl::ELEMENT_ARRAY_BUFFER, None);
        }
    }

    pub fn upload_asset_slot(&mut self, slot: usize, buf: &PackedBuffer) {
        if self.asset_gls.len() <= slot {
            self.asset_gls.resize_with(slot + 1, || None);
        }
        if let Some(old) = self.asset_gls[slot].take() {
            self.gl.delete_vertex_array(Some(&old.vao));
            self.gl.delete_buffer(Some(&old.vbo));
            self.gl.delete_buffer(Some(&old.ibo));
        }
        if let Ok(new_buf) = create_gl_mesh(&self.gl, buf, Gl::DYNAMIC_DRAW) {
            self.asset_gls[slot] = Some(new_buf);
        }
    }

    pub fn upload_texture_rgba(&mut self, width: u32, height: u32, rgba: &[u8]) -> usize {
        let w = width.max(1);
        let h = height.max(1);
        let expected = (w as usize) * (h as usize) * 4;
        if rgba.len() < expected {
            return 0;
        }
        if let Ok(tex) = create_gl_rgba_texture(&self.gl, w, h, &rgba[..expected]) {
            self.textures.push(tex);
            self.textures.len() - 1
        } else {
            0
        }
    }

    pub fn remove_asset_slot(&mut self, slot: usize) {
        if let Some(entry) = self.asset_gls.get_mut(slot) {
            if let Some(old) = entry.take() {
                self.gl.delete_vertex_array(Some(&old.vao));
                self.gl.delete_buffer(Some(&old.vbo));
                self.gl.delete_buffer(Some(&old.ibo));
            }
        }
    }

    pub fn update_asset_slot_vertices(&mut self, slot: usize, byte_offset: i32, verts: &[MeshVertex]) {
        if let Some(Some(asset)) = self.asset_gls.get(slot) {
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
        soft_particles: &[ParticleInstance],
        glow_particles: &[ParticleInstance],
        culled_draws: u32,
    ) -> RenderStats {
        let gl = &self.gl;
        let mut draw_calls = 0u32;
        let mut triangles = 0u32;

        // Pass 0: Shadow depth map (cascade 0)
        gl.bind_framebuffer(Gl::FRAMEBUFFER, Some(&self.shadow.fbo));
        gl.viewport(0, 0, self.shadow.resolution as i32, self.shadow.resolution as i32);
        gl.color_mask(false, false, false, false);
        gl.enable(Gl::DEPTH_TEST);
        gl.depth_mask(true);
        gl.depth_func(Gl::LESS);
        gl.clear(Gl::DEPTH_BUFFER_BIT);
        gl.enable(Gl::POLYGON_OFFSET_FILL);
        gl.polygon_offset(2.0, 4.0);
        gl.use_program(Some(&self.shadow_prog));
        gl.uniform_matrix4fv_with_f32_array(self.u_sh_lvp.as_ref(), false, &frame.csm_vp0);

        let mut bound_src: Option<DrawSource> = None;
        for (slot, item) in draws.iter().enumerate() {
            if !item.cast_shadow {
                continue;
            }
            let Some(u) = uniform_slab.get(slot) else {
                break;
            };
            let vao = match item.source {
                DrawSource::Environment => &self.env_gl.vao,
                DrawSource::Primitives => &self.prim_gl.vao,
                DrawSource::DynamicBatch => &self.decal_gl.vao,
                DrawSource::Asset(idx) => match self.asset_gls.get(idx).and_then(|a| a.as_ref()) {
                    Some(a) => &a.vao,
                    None => continue,
                },
            };
            if bound_src != Some(item.source) {
                gl.bind_vertex_array(Some(vao));
                bound_src = Some(item.source);
            }
            gl.uniform_matrix4fv_with_f32_array(self.u_sh_model.as_ref(), false, &u.model);
            gl.draw_elements_with_i32(
                Gl::TRIANGLES,
                item.index_count as i32,
                Gl::UNSIGNED_INT,
                (item.index_offset as i32) * 4,
            );
            draw_calls += 1;
        }
        gl.disable(Gl::POLYGON_OFFSET_FILL);
        gl.color_mask(true, true, true, true);
        gl.bind_framebuffer(Gl::FRAMEBUFFER, None);

        // Pass 1: Main Scene
        gl.viewport(0, 0, self.width as i32, self.height as i32);
        gl.clear_color(0.08, 0.11, 0.17, 1.0);
        gl.clear(Gl::COLOR_BUFFER_BIT | Gl::DEPTH_BUFFER_BIT);

        // 1a. Sky
        gl.disable(Gl::DEPTH_TEST);
        gl.disable(Gl::CULL_FACE);
        gl.use_program(Some(&self.sky_prog));
        gl.uniform_matrix4fv_with_f32_array(self.u_sky_inv_vp.as_ref(), false, &frame.inv_view_proj);
        gl.uniform4fv_with_f32_array(self.u_sky_cam.as_ref(), &frame.camera_pos);
        gl.uniform4fv_with_f32_array(self.u_sky_sun.as_ref(), &frame.sun_dir);
        gl.uniform4fv_with_f32_array(self.u_sky_zenith.as_ref(), &frame.sky_zenith);
        gl.uniform4fv_with_f32_array(self.u_sky_horizon.as_ref(), &frame.sky_horizon);
        gl.uniform4fv_with_f32_array(self.u_sky_sun_col.as_ref(), &frame.sun_color);
        gl.bind_vertex_array(Some(&self.sky_vao));
        gl.draw_arrays(Gl::TRIANGLES, 0, 3);
        draw_calls += 1;
        triangles += 1;

        // 1b. PBR draws
        gl.enable(Gl::DEPTH_TEST);
        gl.depth_func(Gl::LESS);
        gl.front_face(Gl::CCW);
        gl.cull_face(Gl::BACK);

        gl.use_program(Some(&self.pbr_prog));
        gl.uniform_matrix4fv_with_f32_array(self.u_pbr_vp.as_ref(), false, &frame.view_proj);
        gl.uniform_matrix4fv_with_f32_array(self.u_pbr_csm0.as_ref(), false, &frame.csm_vp0);
        gl.uniform4fv_with_f32_array(self.u_pbr_cam.as_ref(), &frame.camera_pos);
        gl.uniform4fv_with_f32_array(self.u_pbr_sun.as_ref(), &frame.sun_dir);
        gl.uniform4fv_with_f32_array(self.u_pbr_zenith.as_ref(), &frame.sky_zenith);
        gl.uniform4fv_with_f32_array(self.u_pbr_horizon.as_ref(), &frame.sky_horizon);
        gl.uniform4fv_with_f32_array(self.u_pbr_sun_col.as_ref(), &frame.sun_color);
        gl.uniform4fv_with_f32_array(self.u_pbr_params.as_ref(), &frame.params);
        gl.uniform4fv_with_f32_array(self.u_pbr_post.as_ref(), &frame.post_params);

        let mut light_pos = [0.0f32; MAX_POINT_LIGHTS * 4];
        let mut light_col = [0.0f32; MAX_POINT_LIGHTS * 4];
        for (i, pl) in frame.point_lights.iter().enumerate() {
            light_pos[i * 4..i * 4 + 4].copy_from_slice(&pl.pos_radius);
            light_col[i * 4..i * 4 + 4].copy_from_slice(&pl.color_intensity);
        }
        gl.uniform4fv_with_f32_array(self.u_pbr_light_pos.as_ref(), &light_pos);
        gl.uniform4fv_with_f32_array(self.u_pbr_light_col.as_ref(), &light_col);

        gl.active_texture(Gl::TEXTURE0);
        gl.bind_texture(Gl::TEXTURE_2D, Some(&self.shadow.depth_tex));
        gl.uniform1i(self.u_pbr_shadow_tex.as_ref(), 0);
        gl.uniform1i(self.u_pbr_albedo_tex.as_ref(), 1);

        bound_src = None;
        let mut bound_double: Option<bool> = None;
        let mut bound_tex: Option<usize> = None;
        for (slot, item) in draws.iter().enumerate() {
            let Some(u) = uniform_slab.get(slot) else {
                break;
            };
            let vao = match item.source {
                DrawSource::Environment => &self.env_gl.vao,
                DrawSource::Primitives => &self.prim_gl.vao,
                DrawSource::DynamicBatch => &self.decal_gl.vao,
                DrawSource::Asset(idx) => match self.asset_gls.get(idx).and_then(|a| a.as_ref()) {
                    Some(a) => &a.vao,
                    None => continue,
                },
            };
            if bound_src != Some(item.source) {
                gl.bind_vertex_array(Some(vao));
                bound_src = Some(item.source);
            }
            let tex_idx = if item.texture_slot < self.textures.len() {
                item.texture_slot
            } else {
                0
            };
            if bound_tex != Some(tex_idx) {
                gl.active_texture(Gl::TEXTURE1);
                gl.bind_texture(Gl::TEXTURE_2D, Some(&self.textures[tex_idx]));
                bound_tex = Some(tex_idx);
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
            gl.uniform4fv_with_f32_array(self.u_pbr_dirt.as_ref(), &u.dirt_params);

            gl.draw_elements_with_i32(
                Gl::TRIANGLES,
                item.index_count as i32,
                Gl::UNSIGNED_INT,
                (item.index_offset as i32) * 4,
            );
            draw_calls += 1;
            triangles += item.index_count / 3;
        }

        // 1c. Instanced grass
        if self.grass_inst_count > 0 {
            gl.disable(Gl::CULL_FACE);
            gl.use_program(Some(&self.grass_prog));
            gl.uniform_matrix4fv_with_f32_array(self.u_gr_vp.as_ref(), false, &frame.view_proj);
            gl.uniform4fv_with_f32_array(self.u_gr_cam.as_ref(), &frame.camera_pos);
            gl.uniform4fv_with_f32_array(self.u_gr_sun.as_ref(), &frame.sun_dir);
            gl.uniform4fv_with_f32_array(self.u_gr_zenith.as_ref(), &frame.sky_zenith);
            gl.uniform4fv_with_f32_array(self.u_gr_horizon.as_ref(), &frame.sky_horizon);
            gl.uniform4fv_with_f32_array(self.u_gr_sun_col.as_ref(), &frame.sun_color);
            gl.uniform4fv_with_f32_array(self.u_gr_post.as_ref(), &frame.post_params);
            gl.uniform4fv_with_f32_array(self.u_gr_push.as_ref(), &frame.push_pos);
            gl.bind_vertex_array(Some(&self.grass_vao));
            gl.draw_elements_instanced_with_i32(
                Gl::TRIANGLES,
                self.grass_clump_indices,
                Gl::UNSIGNED_INT,
                0,
                self.grass_inst_count,
            );
            draw_calls += 1;
            triangles += ((self.grass_clump_indices / 3) * self.grass_inst_count) as u32;
        }

        // 1d. Instanced billboard particles (soft alpha then additive glow)
        let soft_n = soft_particles.len().min(MAX_PARTICLES);
        let glow_n = glow_particles.len().min(MAX_PARTICLES);
        if soft_n > 0 || glow_n > 0 {
            gl.disable(Gl::CULL_FACE);
            gl.depth_mask(false);
            gl.enable(Gl::BLEND);
            gl.use_program(Some(&self.particle_prog));
            gl.uniform_matrix4fv_with_f32_array(self.u_pt_vp.as_ref(), false, &frame.view_proj);
            gl.uniform_matrix4fv_with_f32_array(self.u_pt_view.as_ref(), false, &frame.view_mat);
            gl.uniform4fv_with_f32_array(self.u_pt_cam.as_ref(), &frame.camera_pos);
            gl.bind_vertex_array(Some(&self.particle_vao));
            gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.particle_vbo));

            if soft_n > 0 {
                gl.blend_func(Gl::SRC_ALPHA, Gl::ONE_MINUS_SRC_ALPHA);
                gl.uniform1f(self.u_pt_glow.as_ref(), 0.0);
                gl.buffer_sub_data_with_i32_and_u8_array(
                    Gl::ARRAY_BUFFER,
                    0,
                    bytemuck::cast_slice(&soft_particles[..soft_n]),
                );
                gl.draw_arrays_instanced(Gl::TRIANGLES, 0, 6, soft_n as i32);
                draw_calls += 1;
                triangles += (soft_n as u32) * 2;
            }
            if glow_n > 0 {
                gl.blend_func(Gl::ONE, Gl::ONE);
                gl.uniform1f(self.u_pt_glow.as_ref(), 1.0);
                gl.buffer_sub_data_with_i32_and_u8_array(
                    Gl::ARRAY_BUFFER,
                    0,
                    bytemuck::cast_slice(&glow_particles[..glow_n]),
                );
                gl.draw_arrays_instanced(Gl::TRIANGLES, 0, 6, glow_n as i32);
                draw_calls += 1;
                triangles += (glow_n as u32) * 2;
            }
            gl.disable(Gl::BLEND);
            gl.depth_mask(true);
        }

        gl.bind_vertex_array(None);
        RenderStats {
            draw_calls,
            culled_draws,
            triangles,
        }
    }
}

fn create_shadow_target(gl: &Gl, resolution: u32) -> Result<GlShadowTarget, String> {
    let res = resolution.max(256);
    let fbo = gl
        .create_framebuffer()
        .ok_or_else(|| String::from("create shadow FBO failed"))?;
    let depth_tex = gl
        .create_texture()
        .ok_or_else(|| String::from("create shadow depth tex failed"))?;

    gl.bind_texture(Gl::TEXTURE_2D, Some(&depth_tex));
    gl.tex_storage_2d(Gl::TEXTURE_2D, 1, Gl::DEPTH_COMPONENT24, res as i32, res as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MIN_FILTER, Gl::NEAREST as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MAG_FILTER, Gl::NEAREST as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_WRAP_S, Gl::CLAMP_TO_EDGE as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_WRAP_T, Gl::CLAMP_TO_EDGE as i32);

    gl.bind_framebuffer(Gl::FRAMEBUFFER, Some(&fbo));
    gl.framebuffer_texture_2d(Gl::FRAMEBUFFER, Gl::DEPTH_ATTACHMENT, Gl::TEXTURE_2D, Some(&depth_tex), 0);
    gl.draw_buffers(&js_sys::Array::new());
    gl.read_buffer(Gl::NONE);
    gl.bind_framebuffer(Gl::FRAMEBUFFER, None);
    gl.bind_texture(Gl::TEXTURE_2D, None);

    Ok(GlShadowTarget {
        resolution: res,
        fbo,
        depth_tex,
    })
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
    gl.buffer_data_with_u8_array(Gl::ARRAY_BUFFER, bytemuck::cast_slice(&buf.vertices), vbo_usage);

    gl.bind_buffer(Gl::ELEMENT_ARRAY_BUFFER, Some(&ibo));
    gl.buffer_data_with_u8_array(Gl::ELEMENT_ARRAY_BUFFER, bytemuck::cast_slice(&buf.indices), Gl::STATIC_DRAW);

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

fn create_gl_rgba_texture(gl: &Gl, width: u32, height: u32, rgba: &[u8]) -> Result<WebGlTexture, String> {
    let tex = gl
        .create_texture()
        .ok_or_else(|| String::from("create_texture failed"))?;
    gl.bind_texture(Gl::TEXTURE_2D, Some(&tex));
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_WRAP_S, Gl::REPEAT as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_WRAP_T, Gl::REPEAT as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MIN_FILTER, Gl::LINEAR as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MAG_FILTER, Gl::LINEAR as i32);
    gl.tex_image_2d_with_i32_and_i32_and_i32_and_format_and_type_and_opt_u8_array(
        Gl::TEXTURE_2D,
        0,
        Gl::RGBA as i32,
        width as i32,
        height as i32,
        0,
        Gl::RGBA,
        Gl::UNSIGNED_BYTE,
        Some(rgba),
    )
    .map_err(|e| format!("tex_image_2d failed: {e:?}"))?;
    gl.bind_texture(Gl::TEXTURE_2D, None);
    Ok(tex)
}

fn create_gl_empty_mesh(gl: &Gl, max_verts: usize, max_indices: usize) -> Result<GlMeshBuf, String> {
    let vao = gl
        .create_vertex_array()
        .ok_or_else(|| String::from("create decal VAO failed"))?;
    let vbo = gl.create_buffer().ok_or_else(|| String::from("create decal VBO failed"))?;
    let ibo = gl.create_buffer().ok_or_else(|| String::from("create decal IBO failed"))?;

    gl.bind_vertex_array(Some(&vao));
    gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&vbo));
    gl.buffer_data_with_i32(
        Gl::ARRAY_BUFFER,
        (max_verts * core::mem::size_of::<MeshVertex>()) as i32,
        Gl::DYNAMIC_DRAW,
    );
    let stride = core::mem::size_of::<MeshVertex>() as i32;
    gl.enable_vertex_attrib_array(0);
    gl.vertex_attrib_pointer_with_i32(0, 3, Gl::FLOAT, false, stride, 0);
    gl.enable_vertex_attrib_array(1);
    gl.vertex_attrib_pointer_with_i32(1, 3, Gl::FLOAT, false, stride, 12);
    gl.enable_vertex_attrib_array(2);
    gl.vertex_attrib_pointer_with_i32(2, 2, Gl::FLOAT, false, stride, 24);

    gl.bind_buffer(Gl::ELEMENT_ARRAY_BUFFER, Some(&ibo));
    gl.buffer_data_with_i32(Gl::ELEMENT_ARRAY_BUFFER, (max_indices * 4) as i32, Gl::DYNAMIC_DRAW);
    gl.bind_vertex_array(None);
    Ok(GlMeshBuf { vao, vbo, ibo })
}
