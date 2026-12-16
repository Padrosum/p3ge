// P3GE Phase 5 WGSL Shader — Procedural Golden-Hour HDR Sky Dome
// Outputs linear HDR radiance into Rgba16Float target (tone-mapped in postprocess.wgsl).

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

struct SkyOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

fn sky_radiance(dir: vec3<f32>, sun_dir: vec3<f32>) -> vec3<f32> {
    let h = clamp(dir.y, -0.25, 1.0);
    let zenith = u_frame.sky_zenith.xyz;
    let horizon = u_frame.sky_horizon.xyz;
    let amb = u_frame.sky_zenith.w;
    let ground_haze = vec3<f32>(0.22, 0.19, 0.18) * amb;

    let sky_t = pow(clamp(max(h, 0.0), 0.0, 1.0), 0.50);
    var col = mix(horizon, zenith, sky_t);
    if (h < 0.0) {
        col = mix(horizon * 0.70, ground_haze, clamp(-h * 4.0, 0.0, 1.0));
    }

    let s = max(dot(dir, sun_dir), 0.0);
    let sun_tint = u_frame.sun_color.xyz / max(u_frame.sun_color.x, 0.4);
    let sun_glow = clamp(u_frame.sun_color.w / 2.85, 0.15, 1.3);
    col += sun_tint * (pow(s, 900.0) * 5.2 + pow(s, 10.0) * 0.38) * sun_glow;
    return col;
}

@vertex
fn vs_sky(@builtin(vertex_index) vid: u32) -> SkyOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var out: SkyOut;
    let p = pos[vid];
    out.clip_pos = vec4<f32>(p, 0.9999, 1.0);
    out.ndc = p;
    return out;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let far_world = u_frame.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(far_world.xyz / far_world.w - u_frame.camera_pos.xyz);
    let sun_dir = normalize(u_frame.sun_dir.xyz);
    let hdr = sky_radiance(dir, sun_dir);
    return vec4<f32>(hdr, 1.0);
}
