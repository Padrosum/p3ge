// P3GE Phase 5 WGSL Shader — HDR Metallic-Roughness PBR + CSM Shadows + Triplanar World + Dirt + Point Lights
// Outputs linear HDR radiance into Rgba16Float render target.

const PI: f32 = 3.14159265359;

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
    post_params: vec4<f32>,  // x = bloom, y = ao, z = grass_radius, w = fog_density
    push_pos: vec4<f32>,
    point_lights: array<PointLight, 8>,
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    sun_color: vec4<f32>,
};

// 256-byte aligned per-draw uniform block.
struct DrawUniforms {
    model: mat4x4<f32>,
    normal_col0: vec4<f32>,
    normal_col1: vec4<f32>,
    normal_col2: vec4<f32>,
    base_color: vec4<f32>,
    emissive_clearcoat: vec4<f32>,
    // x = roughness, y = metallic, z = shader_mode (0=pbr, 1=asphalt, 2=pad, 3=grass/dirt, 4=concrete/facade), w = pad
    mat_params: vec4<f32>,
    // x = mud, y = foam, z = wet, w = reserved
    dirt_params: vec4<f32>,
    _pad1: vec4<f32>,
    _pad2: vec4<f32>,
    _pad3: vec4<f32>,
    _pad4: vec4<f32>,
    _pad5: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_frame: FrameUniforms;

@group(0) @binding(1)
var u_shadow_tex: texture_depth_2d_array;

@group(0) @binding(2)
var u_shadow_sampler: sampler_comparison;

@group(1) @binding(0)
var<uniform> u_draw: DrawUniforms;

@group(2) @binding(0)
var u_albedo_tex: texture_2d<f32>;

@group(2) @binding(1)
var u_albedo_sampler: sampler;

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
    @location(3) view_depth: f32,
};

// ============================================================================
// Shadow Depth Pass (CSM cascade 0 / 1 / 2)
// ============================================================================

@vertex
fn vs_shadow_c0(v: VertexIn) -> @builtin(position) vec4<f32> {
    return u_frame.csm_vp0 * (u_draw.model * vec4<f32>(v.position, 1.0));
}

@vertex
fn vs_shadow_c1(v: VertexIn) -> @builtin(position) vec4<f32> {
    return u_frame.csm_vp1 * (u_draw.model * vec4<f32>(v.position, 1.0));
}

@vertex
fn vs_shadow_c2(v: VertexIn) -> @builtin(position) vec4<f32> {
    return u_frame.csm_vp2 * (u_draw.model * vec4<f32>(v.position, 1.0));
}

// ============================================================================
// Main HDR PBR Pass
// ============================================================================

@vertex
fn vs_pbr(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    let wpos = u_draw.model * vec4<f32>(v.position, 1.0);
    let vpos = u_frame.view_mat * wpos;
    let nmat = mat3x3<f32>(
        u_draw.normal_col0.xyz,
        u_draw.normal_col1.xyz,
        u_draw.normal_col2.xyz,
    );
    out.clip_pos = u_frame.view_proj * wpos;
    out.world_pos = wpos.xyz;
    out.world_normal = normalize(nmat * v.normal);
    out.uv = v.uv;
    out.view_depth = max(-vpos.z, 0.0);
    return out;
}

fn hash21(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn triplanar_noise(wp: vec3<f32>, wn: vec3<f32>, scale: f32) -> f32 {
    let w = abs(wn);
    let blend = w / max(w.x + w.y + w.z, 1e-4);
    let nx = value_noise(wp.zy * scale);
    let ny = value_noise(wp.xz * scale);
    let nz = value_noise(wp.xy * scale);
    return nx * blend.x + ny * blend.y + nz * blend.z;
}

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

fn sample_cascade_pcf(layer: i32, lvp: mat4x4<f32>, wp: vec3<f32>, n: vec3<f32>, l: vec3<f32>) -> f32 {
    let ndl = max(dot(n, l), 0.0);
    let normal_bias = (0.03 + 0.05 * (1.0 - ndl)) * (1.0 + f32(layer) * 1.1);
    let biased_wp = wp + n * normal_bias;
    let ls = lvp * vec4<f32>(biased_wp, 1.0);
    let ndc = ls.xyz / ls.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let depth = ndc.z - 0.0008 * (1.0 + f32(layer) * 0.6);

    let in_bounds = uv.x >= 0.01 && uv.x <= 0.99 && uv.y >= 0.01 && uv.y <= 0.99 && depth >= 0.0 && depth <= 1.0;
    let cuv = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let cdepth = clamp(depth, 0.0, 1.0);

    // Sample unconditionally in uniform control flow (WGSL uniformity requirement)
    let texel = u_frame.params.y;
    var sum = 0.0;
    sum += textureSampleCompare(u_shadow_tex, u_shadow_sampler, cuv + vec2<f32>(-texel, -texel), layer, cdepth);
    sum += textureSampleCompare(u_shadow_tex, u_shadow_sampler, cuv + vec2<f32>( texel, -texel), layer, cdepth);
    sum += textureSampleCompare(u_shadow_tex, u_shadow_sampler, cuv + vec2<f32>(-texel,  texel), layer, cdepth);
    sum += textureSampleCompare(u_shadow_tex, u_shadow_sampler, cuv + vec2<f32>( texel,  texel), layer, cdepth);
    return select(1.0, sum * 0.25, in_bounds);
}

fn compute_csm_shadow(wp: vec3<f32>, n: vec3<f32>, l: vec3<f32>, view_depth: f32) -> f32 {
    let count = i32(u_frame.csm_splits.w + 0.5);
    let s0 = sample_cascade_pcf(0, u_frame.csm_vp0, wp, n, l);
    let s1 = sample_cascade_pcf(1, u_frame.csm_vp1, wp, n, l);
    let s2 = sample_cascade_pcf(2, u_frame.csm_vp2, wp, n, l);

    if (count <= 1 || view_depth < u_frame.csm_splits.x) {
        return s0;
    }
    if (count == 2 || view_depth < u_frame.csm_splits.y) {
        return s1;
    }
    if (view_depth < u_frame.csm_splits.z) {
        return s2;
    }
    return 1.0;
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

    let tex_sample = textureSample(u_albedo_tex, u_albedo_sampler, in.uv);
    let tex_linear = pow(max(tex_sample.rgb, vec3<f32>(0.0)), vec3<f32>(2.2));
    var albedo = u_draw.base_color.rgb * select(vec3<f32>(1.0), tex_linear, u_draw.mat_params.w > 0.5);
    var roughness = clamp(u_draw.mat_params.x, 0.045, 1.0);
    var metallic = clamp(u_draw.mat_params.y, 0.0, 1.0);
    var clearcoat = clamp(u_draw.emissive_clearcoat.w, 0.0, 1.0);
    let mode = u_draw.mat_params.z;

    // Triplanar procedural world materials (mode 1: asphalt, 2: test pad, 3: grass/dirt, 4: concrete/facade)
    if (mode > 0.5 && mode < 1.5) {
        // Road asphalt with micro-aggregate & subtle puddle sheen
        let coarse = triplanar_noise(in.world_pos, n, 0.28);
        let fine = triplanar_noise(in.world_pos, n, 3.8);
        let puddle = smoothstep(0.68, 0.84, value_noise(in.world_pos.xz * 0.09)) * step(0.85, n.y);
        albedo = albedo * (0.86 + 0.20 * coarse + 0.10 * fine);
        albedo = mix(albedo, albedo * 0.65, puddle * 0.55);
        roughness = mix(clamp(roughness - 0.06 + 0.14 * fine, 0.35, 0.96), 0.12, puddle * 0.85);
    } else if (mode >= 1.5 && mode < 2.5) {
        // Test pad grid + lane markings
        let gx = abs(fract(in.world_pos.x * 0.5 + 0.5) - 0.5);
        let gz = abs(fract(in.world_pos.z * 0.5 + 0.5) - 0.5);
        let grid_line = 1.0 - smoothstep(0.015, 0.032, min(gx, gz));
        let mx = abs(fract(in.world_pos.x * 0.1 + 0.5) - 0.5);
        let mz = abs(fract(in.world_pos.z * 0.1 + 0.5) - 0.5);
        let major_line = 1.0 - smoothstep(0.008, 0.02, min(mx, mz));
        let center_dash = step(abs(in.world_pos.x), 0.11) * step(fract(in.world_pos.z * 0.25), 0.55);
        let edge_line = step(abs(abs(in.world_pos.x) - 3.6), 0.09);
        let grain = value_noise(in.world_pos.xz * 6.0);
        albedo = albedo * (0.92 + 0.16 * grain);
        albedo = mix(albedo, vec3<f32>(0.24, 0.27, 0.31), grid_line * 0.35);
        albedo = mix(albedo, vec3<f32>(0.42, 0.45, 0.49), major_line * 0.55);
        albedo = mix(albedo, vec3<f32>(0.88, 0.68, 0.18), center_dash * 0.85);
        albedo = mix(albedo, vec3<f32>(0.82, 0.82, 0.80), edge_line * 0.65);
        roughness = mix(0.86, 0.58, major_line);
    } else if (mode >= 2.5 && mode < 3.5) {
        // Triplanar grass & terrain dirt variation
        let macro_n = value_noise(in.world_pos.xz * 0.06);
        let detail_n = triplanar_noise(in.world_pos, n, 1.4);
        let dry_tint = vec3<f32>(0.30, 0.25, 0.13);
        albedo = mix(albedo * (0.82 + 0.32 * detail_n), dry_tint, smoothstep(0.55, 0.88, macro_n) * 0.45);
        roughness = clamp(0.82 + 0.14 * detail_n, 0.70, 0.98);
    } else if (mode >= 3.5) {
        // Triplanar concrete / curb / building facade with storefront band (y < 3.35m)
        let concrete = triplanar_noise(in.world_pos, n, 0.85);
        albedo = albedo * (0.86 + 0.26 * concrete);
        if (abs(n.y) < 0.4 && in.world_pos.y < 3.35 && in.world_pos.y > 0.35) {
            let win_x = fract(in.world_pos.x * 0.35 + in.world_pos.z * 0.35);
            let is_glass = step(0.18, win_x) * step(win_x, 0.82) * step(0.7, in.world_pos.y) * step(in.world_pos.y, 2.85);
            albedo = mix(albedo, vec3<f32>(0.08, 0.13, 0.18), is_glass * 0.8);
            roughness = mix(roughness, 0.12, is_glass);
            metallic = mix(metallic, 0.45, is_glass);
        }
    }

    // Native Vehicle Dirt (mud, foam, wet) without shader string injection
    let mud = u_draw.dirt_params.x;
    let foam = u_draw.dirt_params.y;
    let wet = u_draw.dirt_params.z;
    if (mud + foam + wet > 0.005) {
        let splat = triplanar_noise(in.world_pos, n, 3.2);
        let low_mask = clamp(1.15 - in.world_pos.y * 0.55, 0.15, 1.0);
        let mud_m = clamp(mud * low_mask * (0.55 + 0.75 * splat), 0.0, 0.92);
        albedo = mix(albedo, vec3<f32>(0.18, 0.13, 0.08), mud_m);
        roughness = mix(roughness, 0.92, mud_m);
        metallic = mix(metallic, 0.0, mud_m);
        clearcoat = mix(clearcoat, 0.0, mud_m);

        let foam_m = clamp(foam * (0.45 + 0.55 * splat), 0.0, 0.85);
        albedo = mix(albedo, vec3<f32>(0.90, 0.93, 0.97), foam_m);
        roughness = mix(roughness, 0.38, foam_m);

        let wet_m = clamp(wet * (1.0 - mud_m * 0.5), 0.0, 1.0);
        albedo = mix(albedo, albedo * 0.76, wet_m * 0.45);
        roughness = mix(roughness, 0.10, wet_m * 0.75);
        clearcoat = max(clearcoat, wet_m * 0.85);
    }

    let ndl = max(dot(n, l), 0.0);
    let ndv = max(dot(n, v), 0.001);
    let ndh = max(dot(n, h), 0.0);
    let hdv = max(dot(h, v), 0.0);

    let shadow = compute_csm_shadow(in.world_pos, n, l, in.view_depth);

    // Direct sun GGX PBR
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let f = f0 + (1.0 - f0) * pow(1.0 - hdv, 5.0);
    let a = roughness * roughness;
    let ndf = d_ggx(ndh, a);
    let g = g_smith(ndv, ndl, roughness);
    let spec = (ndf * g * f) / max(4.0 * ndv * ndl, 1e-4);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    let sun_radiance = u_frame.sun_color.xyz * u_frame.sun_color.w;
    var lit = (kd * albedo / PI + spec) * sun_radiance * ndl * shadow;

    // Clearcoat layer
    if (clearcoat > 0.01) {
        let cc_rough = 0.08;
        let cc_f = 0.04 + 0.96 * pow(1.0 - hdv, 5.0);
        let cc_d = d_ggx(ndh, cc_rough * cc_rough);
        let cc_g = g_smith(ndv, ndl, cc_rough);
        let cc_spec = (cc_d * cc_g * cc_f) / max(4.0 * ndv * ndl, 1e-4);
        lit += vec3<f32>(cc_spec * clearcoat) * sun_radiance * ndl * shadow * 0.55;
    }

    // Punctual point lights (headlights, taillights, beacons)
    let light_count = min(i32(u_frame.params.w + 0.5), 8);
    for (var li = 0; li < 8; li = li + 1) {
        if (li >= light_count) {
            break;
        }
        let pl = u_frame.point_lights[li];
        let rad = pl.pos_radius.w;
        if (rad <= 0.01) {
            continue;
        }
        let to_l = pl.pos_radius.xyz - in.world_pos;
        let dist = length(to_l);
        if (dist >= rad) {
            continue;
        }
        let pl_dir = to_l / max(dist, 1e-4);
        let p_ndl = max(dot(n, pl_dir), 0.0);
        if (p_ndl <= 0.0) {
            continue;
        }
        let att = pow(clamp(1.0 - dist / rad, 0.0, 1.0), 2.0);
        let ph = normalize(pl_dir + v);
        let p_ndh = max(dot(n, ph), 0.0);
        let p_hdv = max(dot(ph, v), 0.0);
        let p_f = f0 + (1.0 - f0) * pow(1.0 - p_hdv, 5.0);
        let p_spec = (d_ggx(p_ndh, a) * g_smith(ndv, p_ndl, roughness) * p_f) / max(4.0 * ndv * p_ndl, 1e-4);
        let p_kd = (vec3<f32>(1.0) - p_f) * (1.0 - metallic);
        lit += (p_kd * albedo / PI + p_spec) * pl.color_intensity.rgb * pl.color_intensity.w * att * p_ndl;
    }

    // Hemisphere diffuse + sky-reflection IBL
    let amb = u_frame.sky_zenith.w;
    let sky_hemi = mix(vec3<f32>(0.08, 0.12, 0.22), vec3<f32>(0.42, 0.56, 0.78), clamp(amb, 0.0, 1.2));
    let ground_hemi = vec3<f32>(0.24, 0.21, 0.18) * amb;
    let hemi = mix(ground_hemi, sky_hemi, n.y * 0.5 + 0.5);
    let f_env = f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(1.0 - ndv, 5.0);
    let r_dir = reflect(-v, n);
    let sky_refl = mix(sky_radiance(r_dir, l), hemi * 1.15, roughness * roughness);
    let spec_ibl = sky_refl * f_env * (1.0 - 0.55 * roughness);
    let diff_ibl = albedo * (1.0 - metallic) * hemi * 0.58;
    let cc_ibl = sky_radiance(r_dir, l) * (0.04 + 0.96 * pow(1.0 - ndv, 5.0)) * clearcoat * 0.38;

    lit += diff_ibl + spec_ibl + cc_ibl + u_draw.emissive_clearcoat.xyz;

    // Atmospheric distance fog
    let dist = length(u_frame.camera_pos.xyz - in.world_pos);
    let fog_density = max(u_frame.post_params.w, 0.008);
    let fog_f = 1.0 - exp(-pow(dist * fog_density, 1.75));
    let view_dir = normalize(in.world_pos - u_frame.camera_pos.xyz);
    let fog_col = sky_radiance(vec3<f32>(view_dir.x, max(view_dir.y, 0.03), view_dir.z), l);
    lit = mix(lit, fog_col, clamp(fog_f, 0.0, 0.90));

    return vec4<f32>(lit, u_draw.base_color.a);
}
