// P3GE Phase 5 WGSL Shader — Chunked Instanced Procedural Grass with GPU Wind & Vehicle Push

struct PointLight {
    pos_radius: vec4<f32>,
    color_intensity: vec4<f32>,
};

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    view_mat: mat4x4<f32>,
    csm_vp0: mat4x4<f32>,
    csm_vp1: mat4x4<f32>,
    csm_vp2: mat4x4<f32>,
    csm_splits: vec4<f32>,
    camera_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    params: vec4<f32>,
    post_params: vec4<f32>,
    push_pos: vec4<f32>,
    point_lights: array<PointLight, 8>,
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    sun_color: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_frame: FrameUniforms;

struct GrassVertIn {
    @location(0) pos_h: vec4<f32>,
    @location(1) inst_pos_rot: vec4<f32>,
    @location(2) inst_style: vec4<f32>,
};

struct GrassOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) world_pos: vec3<f32>,
};

@vertex
fn vs_grass(v: GrassVertIn) -> GrassOut {
    let hh = v.pos_h.w;
    let co = cos(v.inst_pos_rot.w);
    let si = sin(v.inst_pos_rot.w);
    let dc = length(v.inst_pos_rot.xz - u_frame.camera_pos.xz);
    let r_max = max(u_frame.post_params.z, 18.0);
    let sc = v.inst_style.x * (1.0 - smoothstep(r_max * 0.72, r_max, dc));

    var lp = vec3<f32>(
        v.pos_h.x * co - v.pos_h.z * si,
        v.pos_h.y * sc,
        v.pos_h.x * si + v.pos_h.z * co,
    );
    var wp = v.inst_pos_rot.xyz + lp;

    // Wind wave + gusts
    let t = u_frame.camera_pos.w;
    let gust = sin(t * 0.55 + v.inst_pos_rot.x * 0.045 + v.inst_pos_rot.z * 0.03) * 0.5 + 0.5;
    let sway = sin(t * 1.9 + v.inst_pos_rot.x * 0.37 + v.inst_pos_rot.z * 0.23 + v.inst_style.z * 6.0)
        * (0.35 + gust * 0.65)
        + sin(t * 3.7 + v.inst_pos_rot.x * 0.9 - v.inst_pos_rot.z * 0.7) * 0.18;
    let wind = normalize(vec2<f32>(0.85, 0.5)) * (sway * 0.14 + gust * 0.09);

    // Vehicle / character push-aside vector
    let pd = v.inst_pos_rot.xz - u_frame.push_pos.xz;
    let pl = length(pd);
    let push_r = max(u_frame.push_pos.w, 1.4);
    let pf = (1.0 - smoothstep(push_r * 0.35, push_r, pl)) * step(abs(v.inst_pos_rot.y - u_frame.push_pos.y), 2.5);
    let push = (pd / max(pl, 0.05)) * pf * 0.65;

    let bend = hh * hh;
    wp.x += (wind.x + push.x) * bend * sc;
    wp.z += (wind.y + push.y) * bend * sc;
    wp.y -= pf * bend * sc * 0.45;

    // Color ramp: dark lush root -> sunlit tip (or dry straw / wildflower tip)
    let base = mix(vec3<f32>(0.035, 0.075, 0.02), vec3<f32>(0.10, 0.085, 0.035), v.inst_style.y);
    var tip = mix(vec3<f32>(0.13, 0.25, 0.055), vec3<f32>(0.34, 0.27, 0.11), v.inst_style.y);
    tip *= 0.75 + v.inst_style.z * 0.5;
    var col = mix(base, tip, hh);
    if (v.inst_style.w > 0.5 && hh > 0.88) {
        col = mix(vec3<f32>(0.92, 0.86, 0.74), vec3<f32>(0.96, 0.76, 0.14), step(0.5, fract(v.inst_style.z * 7.0)));
    }

    var out: GrassOut;
    out.clip_pos = u_frame.view_proj * vec4<f32>(wp, 1.0);
    out.color = col;
    out.world_pos = wp;
    return out;
}

@fragment
fn fs_grass(in: GrassOut) -> @location(0) vec4<f32> {
    let l = normalize(u_frame.sun_dir.xyz);
    let ndl = max(l.y, 0.22);
    let sun_scale = clamp(u_frame.sun_color.w / 2.85, 0.15, 1.3);
    let sun_lit = u_frame.sun_color.xyz * ndl * 1.15 * sun_scale;
    let amb = vec3<f32>(0.34, 0.42, 0.52) * 0.55 * u_frame.sky_zenith.w;
    var lit = in.color * (sun_lit + amb);

    let dist = length(u_frame.camera_pos.xyz - in.world_pos);
    let fog_density = max(u_frame.post_params.w, 0.008);
    let fog_f = 1.0 - exp(-pow(dist * fog_density, 1.75));
    let fog_col = u_frame.sky_horizon.xyz * 0.85;
    lit = mix(lit, fog_col, clamp(fog_f, 0.0, 0.88));
    return vec4<f32>(lit, 1.0);
}
