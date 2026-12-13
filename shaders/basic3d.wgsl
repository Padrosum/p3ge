// P3GE Milestone 1 WGSL Shader — Procedural Golden-Hour Sky + Lit 3D Scene
// Coordinate system: Right-handed Y-up (+X right, +Y up, -Z forward).

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,   // xyz = eye, w = time_sec
    sun_dir: vec4<f32>,      // xyz = normalized sun direction, w = exposure
    params: vec4<f32>,       // x = gamma_inv (1.0 if sRGB surface, 1/2.2 if unorm), yzw = reserved
    model: mat4x4<f32>,      // dynamic hero group transform
};

@group(0) @binding(0)
var<uniform> u_frame: FrameUniforms;

// ACESFilmic tone mapping (Narkowicz approximation) matching P3GE visual tone.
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

    // Legacy P3GE golden-hour sun disc + atmospheric glow (app.js parity)
    let s = max(dot(dir, sun_dir), 0.0);
    col += vec3<f32>(1.0, 0.88, 0.66) * (pow(s, 720.0) * 3.6 + pow(s, 10.0) * 0.36);
    return col;
}

// ============================================================================
// Pass 1: Full-screen procedural sky backdrop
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
    let far_clip = vec4<f32>(in.ndc, 1.0, 1.0);
    let far_world = u_frame.inv_view_proj * far_clip;
    let dir = normalize(far_world.xyz / far_world.w - u_frame.camera_pos.xyz);
    let sun_dir = normalize(u_frame.sun_dir.xyz);
    let hdr = sky_color(dir, sun_dir) * u_frame.sun_dir.w;
    let out_col = pow(aces_tonemap(hdr), vec3<f32>(u_frame.params.x));
    return vec4<f32>(out_col, 1.0);
}

// ============================================================================
// Pass 2: Lit 3D geometry (world ground grid + rotating hero chassis)
// ============================================================================

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    // material_flags: x = roughness [0..1], y = metallic [0..1], z = mode (0=static, 1=hero, 2=ground)
    @location(3) mat_flags: vec3<f32>,
};

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) mat_flags: vec3<f32>,
};

@vertex
fn vs_mesh(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    let is_hero = v.mat_flags.z > 0.5 && v.mat_flags.z < 1.5;
    var wpos = vec4<f32>(v.position, 1.0);
    var wnorm = v.normal;
    if (is_hero) {
        wpos = u_frame.model * wpos;
        wnorm = (u_frame.model * vec4<f32>(v.normal, 0.0)).xyz;
    }
    out.clip_pos = u_frame.view_proj * wpos;
    out.world_pos = wpos.xyz;
    out.world_normal = normalize(wnorm);
    out.color = v.color;
    out.mat_flags = v.mat_flags;
    return out;
}

@fragment
fn fs_mesh(in: VertexOut) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let v = normalize(u_frame.camera_pos.xyz - in.world_pos);
    let l = normalize(u_frame.sun_dir.xyz);
    let h = normalize(l + v);

    var albedo = in.color;
    var roughness = clamp(in.mat_flags.x, 0.08, 1.0);
    let metallic = clamp(in.mat_flags.y, 0.0, 1.0);

    // Procedural asphalt test-pad grid + Turkish road dashed center stripe for ground (mode == 2)
    if (in.mat_flags.z > 1.5) {
        let gx = abs(fract(in.world_pos.x * 0.5 + 0.5) - 0.5);
        let gz = abs(fract(in.world_pos.z * 0.5 + 0.5) - 0.5);
        let grid_line = 1.0 - smoothstep(0.015, 0.032, min(gx, gz));
        let major_x = abs(fract(in.world_pos.x * 0.1 + 0.5) - 0.5);
        let major_z = abs(fract(in.world_pos.z * 0.1 + 0.5) - 0.5);
        let major_line = 1.0 - smoothstep(0.008, 0.02, min(major_x, major_z));

        // Center test lane markings along -Z/+Z
        let center_dash = step(abs(in.world_pos.x), 0.11) * step(fract(in.world_pos.z * 0.25), 0.55);
        let edge_line = step(abs(abs(in.world_pos.x) - 3.6), 0.09);

        // Subtle asphalt grain
        let grain = fract(sin(dot(floor(in.world_pos.xz * 8.0), vec2<f32>(12.9898, 78.233))) * 43758.5453);
        albedo = albedo * (0.94 + 0.12 * grain);
        albedo = mix(albedo, vec3<f32>(0.24, 0.27, 0.31), grid_line * 0.35);
        albedo = mix(albedo, vec3<f32>(0.42, 0.45, 0.49), major_line * 0.55);
        albedo = mix(albedo, vec3<f32>(0.88, 0.68, 0.18), center_dash * 0.85);
        albedo = mix(albedo, vec3<f32>(0.82, 0.82, 0.80), edge_line * 0.65);

        // Subtle contact AO under the hero showcase pad
        let r_pad = length(in.world_pos.xz);
        let ao = smoothstep(0.8, 3.2, r_pad);
        albedo *= mix(0.62, 1.0, ao);
        roughness = mix(0.88, 0.65, major_line);
    }

    let ndl = max(dot(n, l), 0.0);
    let ndh = max(dot(n, h), 0.0);
    let ndv = max(dot(n, v), 0.001);

    // Direct sun + stylized Cook-Torrance specular approximation
    let spec_pow = mix(140.0, 12.0, roughness * roughness);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let fresnel = f0 + (1.0 - f0) * pow(1.0 - ndv, 5.0);
    let spec = fresnel * pow(ndh, spec_pow) * (1.2 - 0.8 * roughness) * step(0.001, ndl);

    let sun_col = vec3<f32>(1.18, 0.96, 0.78) * 1.95;
    let sky_hemi = vec3<f32>(0.34, 0.48, 0.68);
    let ground_hemi = vec3<f32>(0.24, 0.20, 0.17);
    let hemi = mix(ground_hemi, sky_hemi, n.y * 0.5 + 0.5);

    // Reflection hint from sky for metallic surfaces
    let r_dir = reflect(-v, n);
    let env_spec = sky_color(r_dir, l) * fresnel * (1.0 - roughness) * 0.45;

    let diffuse = albedo * (1.0 - metallic) * (ndl * sun_col + hemi * 0.65);
    var lit = diffuse + spec * sun_col + env_spec;

    // Atmospheric horizon distance fog
    let dist = length(u_frame.camera_pos.xyz - in.world_pos);
    let fog_f = 1.0 - exp(-pow(dist * 0.017, 1.8));
    let view_dir = normalize(in.world_pos - u_frame.camera_pos.xyz);
    let fog_col = sky_color(vec3<f32>(view_dir.x, max(view_dir.y, 0.03), view_dir.z), l);
    lit = mix(lit, fog_col, clamp(fog_f, 0.0, 0.92));

    let mapped = pow(aces_tonemap(lit * u_frame.sun_dir.w), vec3<f32>(u_frame.params.x));
    return vec4<f32>(mapped, 1.0);
}
