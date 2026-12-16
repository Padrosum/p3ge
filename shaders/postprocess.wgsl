// P3GE Phase 5 WGSL Shader — Half-Res Bloom + Screen-Space AO + ACESFilmic + Vignette + Speed Lines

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
    params: vec4<f32>,       // x = gamma_inv, y = shadow_texel, z = speed_kmh, w = light_count
    post_params: vec4<f32>,  // x = bloom_strength, y = ao_strength, z = grass_radius, w = fog_density
    push_pos: vec4<f32>,
    point_lights: array<PointLight, 8>,
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    sun_color: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_frame: FrameUniforms;

@group(0) @binding(1)
var u_hdr_tex: texture_2d<f32>;

@group(0) @binding(2)
var u_bloom_tex: texture_2d<f32>;

@group(0) @binding(3)
var u_linear_sampler: sampler;

struct PostOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> PostOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let p = pos[vid];
    var out: PostOut;
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn aces_tonemap(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Half-res bright pass + 4-tap Kawase downsample
@fragment
fn fs_bloom_extract(in: PostOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(u_hdr_tex));
    let px = 1.5 / max(dims, vec2<f32>(1.0));
    var col = textureSample(u_hdr_tex, u_linear_sampler, in.uv + vec2<f32>(-px.x, -px.y)).rgb;
    col += textureSample(u_hdr_tex, u_linear_sampler, in.uv + vec2<f32>( px.x, -px.y)).rgb;
    col += textureSample(u_hdr_tex, u_linear_sampler, in.uv + vec2<f32>(-px.x,  px.y)).rgb;
    col += textureSample(u_hdr_tex, u_linear_sampler, in.uv + vec2<f32>( px.x,  px.y)).rgb;
    col *= 0.25;
    let lum = luma(col);
    let threshold = 1.05;
    let knee = 0.45;
    let soft = clamp(lum - threshold + knee, 0.0, 2.0 * knee);
    let contrib = max(lum - threshold, (soft * soft) / (4.0 * knee + 1e-4)) / max(lum, 1e-4);
    return vec4<f32>(col * contrib, 1.0);
}

// 9-tap Dual-Kawase tent blur
@fragment
fn fs_bloom_blur(in: PostOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(u_bloom_tex));
    let px = 1.6 / max(dims, vec2<f32>(1.0));
    var sum = textureSample(u_bloom_tex, u_linear_sampler, in.uv).rgb * 0.25;
    sum += textureSample(u_bloom_tex, u_linear_sampler, in.uv + vec2<f32>(-px.x, 0.0)).rgb * 0.125;
    sum += textureSample(u_bloom_tex, u_linear_sampler, in.uv + vec2<f32>( px.x, 0.0)).rgb * 0.125;
    sum += textureSample(u_bloom_tex, u_linear_sampler, in.uv + vec2<f32>(0.0, -px.y)).rgb * 0.125;
    sum += textureSample(u_bloom_tex, u_linear_sampler, in.uv + vec2<f32>(0.0,  px.y)).rgb * 0.125;
    sum += textureSample(u_bloom_tex, u_linear_sampler, in.uv + vec2<f32>(-px.x, -px.y)).rgb * 0.0625;
    sum += textureSample(u_bloom_tex, u_linear_sampler, in.uv + vec2<f32>( px.x, -px.y)).rgb * 0.0625;
    sum += textureSample(u_bloom_tex, u_linear_sampler, in.uv + vec2<f32>(-px.x,  px.y)).rgb * 0.0625;
    sum += textureSample(u_bloom_tex, u_linear_sampler, in.uv + vec2<f32>( px.x,  px.y)).rgb * 0.0625;
    return vec4<f32>(sum, 1.0);
}

// Final composite: HDR + Bloom + subtle Screen-Space Cavity AO + ACESFilmic + Vignette + Speed Lines
@fragment
fn fs_composite(in: PostOut) -> @location(0) vec4<f32> {
    var hdr = textureSample(u_hdr_tex, u_linear_sampler, in.uv).rgb;

    // Sample unconditionally in uniform control flow for AO & bloom
    let dims = vec2<f32>(textureDimensions(u_hdr_tex));
    let px = 2.0 / max(dims, vec2<f32>(1.0));
    let c_lum = luma(hdr);
    let n0 = luma(textureSample(u_hdr_tex, u_linear_sampler, in.uv + vec2<f32>( px.x,  px.y)).rgb);
    let n1 = luma(textureSample(u_hdr_tex, u_linear_sampler, in.uv + vec2<f32>(-px.x,  px.y)).rgb);
    let n2 = luma(textureSample(u_hdr_tex, u_linear_sampler, in.uv + vec2<f32>( px.x, -px.y)).rgb);
    let n3 = luma(textureSample(u_hdr_tex, u_linear_sampler, in.uv + vec2<f32>(-px.x, -px.y)).rgb);
    let avg_n = (n0 + n1 + n2 + n3) * 0.25;
    let cavity = clamp((avg_n - c_lum) * 1.4, 0.0, 0.45);
    hdr *= 1.0 - cavity * u_frame.post_params.y;

    let bloom = textureSample(u_bloom_tex, u_linear_sampler, in.uv).rgb;
    hdr += bloom * u_frame.post_params.x;

    // High-speed radial wind/speed lines (> 95 km/h)
    let speed_kmh = u_frame.params.z;
    if (speed_kmh > 95.0) {
        let q = in.uv * 2.0 - 1.0;
        let rad = length(q);
        let ang = atan2(q.y, q.x);
        let streak = pow(max(sin(ang * 42.0 + u_frame.camera_pos.w * 14.0), 0.0), 12.0);
        let edge = smoothstep(0.55, 1.15, rad);
        let intensity = clamp((speed_kmh - 95.0) / 80.0, 0.0, 1.0) * 0.28;
        hdr += vec3<f32>(0.95, 0.90, 0.82) * streak * edge * intensity;
    }

    // Exposure + ACESFilmic tone mapping
    var mapped = aces_tonemap(hdr * u_frame.sun_dir.w);

    // Subtle filmic vignette
    let vq = in.uv * 2.0 - 1.0;
    let vig = 1.0 - dot(vq, vq) * 0.14;
    mapped *= clamp(vig, 0.72, 1.0);

    let out_col = pow(mapped, vec3<f32>(u_frame.params.x));
    return vec4<f32>(out_col, 1.0);
}
