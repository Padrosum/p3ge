// P3GE Phase 5 WGSL Shader — Pooled Camera-Facing Billboard Particles (Soft Alpha & Additive Glow)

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

struct ParticleIn {
    @builtin(vertex_index) vid: u32,
    @location(0) pos_size: vec4<f32>,
    @location(1) color_alpha: vec4<f32>,
};

struct ParticleOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) quad_uv: vec2<f32>,
    @location(1) color: vec3<f32>,
    @location(2) alpha: f32,
};

@vertex
fn vs_particle(v: ParticleIn) -> ParticleOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let c = corners[v.vid];
    // Extract camera right & up vectors from view matrix rows
    let cam_right = vec3<f32>(u_frame.view_mat[0][0], u_frame.view_mat[1][0], u_frame.view_mat[2][0]);
    let cam_up = vec3<f32>(u_frame.view_mat[0][1], u_frame.view_mat[1][1], u_frame.view_mat[2][1]);

    let half_sz = v.pos_size.w * 0.5;
    let wp = v.pos_size.xyz + (cam_right * c.x + cam_up * c.y) * half_sz;
    let dist = length(u_frame.camera_pos.xyz - v.pos_size.xyz);
    let near_fade = smoothstep(0.65, 2.8, dist);

    var out: ParticleOut;
    out.clip_pos = u_frame.view_proj * vec4<f32>(wp, 1.0);
    out.quad_uv = c;
    out.color = v.color_alpha.rgb;
    out.alpha = v.color_alpha.a * near_fade;
    return out;
}

@fragment
fn fs_particle_soft(in: ParticleOut) -> @location(0) vec4<f32> {
    let r = dot(in.quad_uv, in.quad_uv);
    if (r > 1.0) {
        discard;
    }
    let a = in.alpha * (1.0 - r) * (1.0 - r);
    return vec4<f32>(in.color, a);
}

@fragment
fn fs_particle_glow(in: ParticleOut) -> @location(0) vec4<f32> {
    let r = dot(in.quad_uv, in.quad_uv);
    if (r > 1.0) {
        discard;
    }
    let a = in.alpha * exp(-r * 3.2);
    return vec4<f32>(in.color * a, a);
}
