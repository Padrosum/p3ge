// P3GE Phase 2 WGSL Shader — Procedural Golden-Hour Sky + Metallic-Roughness PBR GLB Pipeline
// Coordinate system: Right-handed Y-up (+X right, +Y up, -Z forward).

const PI: f32 = 3.14159265359;

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,   // xyz = eye, w = time_sec
    sun_dir: vec4<f32>,      // xyz = normalized sun direction, w = exposure
    params: vec4<f32>,       // x = gamma_inv (1.0 if sRGB surface, 1/2.2 if unorm), yzw = reserved
};

// 256-byte aligned per-draw uniform block (WebGPU minUniformBufferOffsetAlignment = 256).
struct DrawUniforms {
    model: mat4x4<f32>,
    normal_col0: vec4<f32>,
    normal_col1: vec4<f32>,
    normal_col2: vec4<f32>,
    base_color: vec4<f32>,          // linear RGBA
    emissive_clearcoat: vec4<f32>,  // xyz = emissive HDR, w = clearcoat factor [0..1]
    mat_params: vec4<f32>,          // x = roughness, y = metallic, z = mode (0=pbr, 2=ground), w = pad
    _pad0: vec4<f32>,
    _pad1: vec4<f32>,
    _pad2: vec4<f32>,
    _pad3: vec4<f32>,
    _pad4: vec4<f32>,
    _pad5: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_frame: FrameUniforms;

@group(1) @binding(0)
var<uniform> u_draw: DrawUniforms;

fn aces_tonemap(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn sky_color(dir: vec3<f32>, sun_dir: vec3<f32>) -> vec3<f32> {
    let h = clamp(dir.y, -0.25, 1.0);
    let zenith = vec3<f32>(0.11, 0.25, 0.48);
    let horizon = vec3<f32>(0.88, 0.62, 0.44);
    let ground_haze = vec3<f32>(0.24, 0.21, 0.20);

    let sky_t = pow(clamp(max(h, 0.0), 0.0, 1.0), 0.52);
    var col = mix(horizon, zenith, sky_t);
    if (h < 0.0) {
        col = mix(horizon * 0.72, ground_haze, clamp(-h * 4.0, 0.0, 1.0));
    }

    let s = max(dot(dir, sun_dir), 0.0);
    col += vec3<f32>(1.0, 0.88, 0.66) * (pow(s, 720.0) * 3.6 + pow(s, 10.0) * 0.36);
    return col;
}

// ============================================================================
// Pass 1: Procedural Sky
// ============================================================================

struct SkyOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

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
    let hdr = sky_color(dir, sun_dir) * u_frame.sun_dir.w;
    let out_col = pow(aces_tonemap(hdr), vec3<f32>(u_frame.params.x));
    return vec4<f32>(out_col, 1.0);
}

// ============================================================================
// Pass 2: Cook-Torrance GGX Metallic-Roughness PBR + Clearcoat + Emissive
// ============================================================================

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_pbr(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    let wpos = u_draw.model * vec4<f32>(v.position, 1.0);
    let nmat = mat3x3<f32>(
        u_draw.normal_col0.xyz,
        u_draw.normal_col1.xyz,
        u_draw.normal_col2.xyz,
    );
    out.clip_pos = u_frame.view_proj * wpos;
    out.world_pos = wpos.xyz;
    out.world_normal = normalize(nmat * v.normal);
    out.uv = v.uv;
    return out;
}

fn d_ggx(ndh: f32, a: f32) -> f32 {
    let a2 = a * a;
    let d = ndh * ndh * (a2 - 1.0) + 1.0;
    return a2 / max(PI * d * d, 1e-5);
}

fn g_schlick_ggx(ndv: f32, k: f32) -> f32 {
    return ndv / max(ndv * (1.0 - k) + k, 1e-5);
}

fn g_smith(ndv: f32, ndl: f32, rough: f32) -> f32 {
    let r = rough + 1.0;
    let k = (r * r) * 0.125;
    return g_schlick_ggx(ndv, k) * g_schlick_ggx(ndl, k);
}

@fragment
fn fs_pbr(in: VertexOut, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    var n = normalize(in.world_normal);
    if (!is_front) {
        n = -n;
    }
    let v = normalize(u_frame.camera_pos.xyz - in.world_pos);
    let l = normalize(u_frame.sun_dir.xyz);
    let h = normalize(l + v);

    var albedo = u_draw.base_color.rgb;
    var roughness = clamp(u_draw.mat_params.x, 0.045, 1.0);
    let metallic = clamp(u_draw.mat_params.y, 0.0, 1.0);
    let clearcoat = clamp(u_draw.emissive_clearcoat.w, 0.0, 1.0);

    // Procedural asphalt test pad + lane markings (mode == 2.0)
    if (u_draw.mat_params.z > 1.5) {
        let gx = abs(fract(in.world_pos.x * 0.5 + 0.5) - 0.5);
        let gz = abs(fract(in.world_pos.z * 0.5 + 0.5) - 0.5);
        let grid_line = 1.0 - smoothstep(0.015, 0.032, min(gx, gz));
        let mx = abs(fract(in.world_pos.x * 0.1 + 0.5) - 0.5);
        let mz = abs(fract(in.world_pos.z * 0.1 + 0.5) - 0.5);
        let major_line = 1.0 - smoothstep(0.008, 0.02, min(mx, mz));
        let center_dash = step(abs(in.world_pos.x), 0.11) * step(fract(in.world_pos.z * 0.25), 0.55);
        let edge_line = step(abs(abs(in.world_pos.x) - 3.6), 0.09);
        let grain = fract(sin(dot(floor(in.world_pos.xz * 8.0), vec2<f32>(12.9898, 78.233))) * 43758.5453);
        albedo = albedo * (0.94 + 0.12 * grain);
        albedo = mix(albedo, vec3<f32>(0.24, 0.27, 0.31), grid_line * 0.35);
        albedo = mix(albedo, vec3<f32>(0.42, 0.45, 0.49), major_line * 0.55);
        albedo = mix(albedo, vec3<f32>(0.88, 0.68, 0.18), center_dash * 0.85);
        albedo = mix(albedo, vec3<f32>(0.82, 0.82, 0.80), edge_line * 0.65);
        let ao = smoothstep(0.9, 3.2, length(in.world_pos.xz));
        albedo *= mix(0.60, 1.0, ao);
        roughness = mix(0.88, 0.62, major_line);
    }

    let ndl = max(dot(n, l), 0.0);
    let ndv = max(dot(n, v), 0.001);
    let ndh = max(dot(n, h), 0.0);
    let hdv = max(dot(h, v), 0.0);

    // Direct sun GGX PBR
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let f = f0 + (1.0 - f0) * pow(1.0 - hdv, 5.0);
    let a = roughness * roughness;
    let ndf = d_ggx(ndh, a);
    let g = g_smith(ndv, ndl, roughness);
    let spec = (ndf * g * f) / max(4.0 * ndv * ndl, 1e-4);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    let sun_radiance = vec3<f32>(1.20, 0.98, 0.80) * 2.75;
    var lit = (kd * albedo / PI + spec) * sun_radiance * ndl;

    // Clearcoat layer (vehicle lacquer & helmet visor)
    if (clearcoat > 0.01) {
        let cc_rough = 0.08;
        let cc_f = 0.04 + 0.96 * pow(1.0 - hdv, 5.0);
        let cc_d = d_ggx(ndh, cc_rough * cc_rough);
        let cc_g = g_smith(ndv, ndl, cc_rough);
        let cc_spec = (cc_d * cc_g * cc_f) / max(4.0 * ndv * ndl, 1e-4);
        lit += vec3<f32>(cc_spec * clearcoat) * sun_radiance * ndl * 0.55;
    }

    // Hemisphere diffuse + analytic sky-reflection IBL (gives chrome & dark metals strong readability)
    let sky_hemi = vec3<f32>(0.42, 0.56, 0.78);
    let ground_hemi = vec3<f32>(0.26, 0.22, 0.19);
    let hemi = mix(ground_hemi, sky_hemi, n.y * 0.5 + 0.5);
    let f_env = f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(1.0 - ndv, 5.0);
    let r_dir = reflect(-v, n);
    let sky_refl = mix(sky_color(r_dir, l), hemi * 1.15, roughness * roughness);
    let spec_ibl = sky_refl * f_env * (1.0 - 0.55 * roughness);
    let diff_ibl = albedo * (1.0 - metallic) * hemi * 0.62;
    let cc_ibl = sky_color(r_dir, l) * (0.04 + 0.96 * pow(1.0 - ndv, 5.0)) * clearcoat * 0.40;

    lit += diff_ibl + spec_ibl + cc_ibl + u_draw.emissive_clearcoat.xyz;

    // Atmospheric horizon distance fog
    let dist = length(u_frame.camera_pos.xyz - in.world_pos);
    let fog_f = 1.0 - exp(-pow(dist * 0.015, 1.8));
    let view_dir = normalize(in.world_pos - u_frame.camera_pos.xyz);
    let fog_col = sky_color(vec3<f32>(view_dir.x, max(view_dir.y, 0.03), view_dir.z), l);
    lit = mix(lit, fog_col, clamp(fog_f, 0.0, 0.92));

    let mapped = pow(aces_tonemap(lit * u_frame.sun_dir.w), vec3<f32>(u_frame.params.x));
    return vec4<f32>(mapped, u_draw.base_color.a);
}
