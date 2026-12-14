//! Cascaded Shadow Maps (CSM) with texel-snapped orthographic light frusta.
//!
//! Supports 1 (`low`), 2 (`med`), or 3 (`high`) cascades covering `[0..18m, 18..65m, 65..220m]`,
//! matching `docs/architecture/RENDERING_SPEC.md`.

use p3ge_math::{look_at_rh, Mat4, Vec3, Vec4};

pub const MAX_CASCADES: usize = 3;

/// Computed CSM light-space matrices and view-space split depths for one frame.
#[derive(Debug, Clone, Copy)]
pub struct CascadeMatrices {
    pub light_view_proj: [[f32; 16]; MAX_CASCADES],
    /// `xyz` = far view-space distance of cascades 0, 1, 2; `w` = active cascade count (`1..=3`).
    pub splits: [f32; 4],
}

impl Default for CascadeMatrices {
    fn default() -> Self {
        let id = Mat4::IDENTITY.to_cols_array();
        Self {
            light_view_proj: [id; MAX_CASCADES],
            splits: [18.0, 65.0, 220.0, 1.0],
        }
    }
}

/// Computes texel-snapped orthographic light view-projection matrices for 1..=3 cascades.
#[allow(clippy::too_many_arguments)]
pub fn compute_cascades(
    camera_view: Mat4,
    fov_y_rad: f32,
    aspect: f32,
    near: f32,
    sun_dir: Vec3,
    cascade_count: u32,
    shadow_resolution: u32,
    webgpu_depth: bool,
) -> CascadeMatrices {
    let count = cascade_count.clamp(1, MAX_CASCADES as u32) as usize;
    let res = shadow_resolution.max(128) as f32;
    let light_dir = sun_dir.normalize_or_zero();
    let up = if light_dir.y.abs() > 0.96 {
        Vec3::Z
    } else {
        Vec3::Y
    };

    let split_ranges: [(f32, f32); MAX_CASCADES] = match count {
        1 => [(near, 38.0), (38.0, 90.0), (90.0, 220.0)],
        2 => [(near, 20.0), (20.0, 85.0), (85.0, 220.0)],
        _ => [(near, 18.0), (18.0, 65.0), (65.0, 220.0)],
    };

    let inv_view = camera_view.inverse();
    let tan_half_fov = (fov_y_rad * 0.5).tan();
    let mut out = CascadeMatrices {
        light_view_proj: [Mat4::IDENTITY.to_cols_array(); MAX_CASCADES],
        splits: [
            split_ranges[0].1,
            split_ranges[1].1,
            split_ranges[2].1,
            count as f32,
        ],
    };

    for (i, &(zn, zf)) in split_ranges.iter().enumerate().take(count) {
        let hn = zn * tan_half_fov;
        let wn = hn * aspect;
        let hf = zf * tan_half_fov;
        let wf = hf * aspect;

        // 8 frustum slice corners in camera view space (-Z forward), transformed to world space.
        let view_corners = [
            Vec3::new(-wn, -hn, -zn),
            Vec3::new(wn, -hn, -zn),
            Vec3::new(-wn, hn, -zn),
            Vec3::new(wn, hn, -zn),
            Vec3::new(-wf, -hf, -zf),
            Vec3::new(wf, -hf, -zf),
            Vec3::new(-wf, hf, -zf),
            Vec3::new(wf, hf, -zf),
        ];

        let mut world_corners = [Vec3::ZERO; 8];
        let mut center = Vec3::ZERO;
        for (k, vc) in view_corners.iter().enumerate() {
            let wc = (inv_view * Vec4::new(vc.x, vc.y, vc.z, 1.0)).truncate();
            world_corners[k] = wc;
            center += wc;
        }
        center *= 1.0 / 8.0;

        // Bounding sphere radius keeps cascade extent invariant under camera rotation (eliminates swimming).
        let mut radius = 0.0_f32;
        for wc in &world_corners {
            radius = radius.max((*wc - center).length());
        }
        radius = (radius * 16.0).ceil() / 16.0;
        let extent = radius.max(4.0);

        let shadow_dist = extent * 2.5 + 45.0;
        let light_view = look_at_rh(center + light_dir * shadow_dist, center, up);

        // Snap center in light space to exact shadow map texel grid.
        let texel_world = (extent * 2.0) / res;
        let center_ls = (light_view * Vec4::new(center.x, center.y, center.z, 1.0)).truncate();
        let snapped_x = (center_ls.x / texel_world).floor() * texel_world;
        let snapped_y = (center_ls.y / texel_world).floor() * texel_world;
        let dx = snapped_x - center_ls.x;
        let dy = snapped_y - center_ls.y;

        let left = -extent + dx;
        let right = extent + dx;
        let bottom = -extent + dy;
        let top = extent + dy;
        let z_near = 1.0_f32;
        let z_far = shadow_dist + extent * 2.2;

        let light_proj = if webgpu_depth {
            orthographic_rh_webgpu(left, right, bottom, top, z_near, z_far)
        } else {
            orthographic_rh_gl(left, right, bottom, top, z_near, z_far)
        };

        out.light_view_proj[i] = (light_proj * light_view).to_cols_array();
    }

    out
}

fn orthographic_rh_webgpu(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> Mat4 {
    let rml = 1.0 / (right - left);
    let tmb = 1.0 / (top - bottom);
    let fmn = 1.0 / (far - near);
    Mat4::from_cols(
        Vec4::new(2.0 * rml, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 2.0 * tmb, 0.0, 0.0),
        Vec4::new(0.0, 0.0, -fmn, 0.0),
        Vec4::new(-(right + left) * rml, -(top + bottom) * tmb, -near * fmn, 1.0),
    )
}

fn orthographic_rh_gl(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> Mat4 {
    let rml = 1.0 / (right - left);
    let tmb = 1.0 / (top - bottom);
    let fmn = 1.0 / (far - near);
    Mat4::from_cols(
        Vec4::new(2.0 * rml, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 2.0 * tmb, 0.0, 0.0),
        Vec4::new(0.0, 0.0, -2.0 * fmn, 0.0),
        Vec4::new(-(right + left) * rml, -(top + bottom) * tmb, -(far + near) * fmn, 1.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csm_produces_finite_texel_snapped_matrices_for_all_tiers() {
        let view = look_at_rh(Vec3::new(0.0, 3.0, 8.0), Vec3::new(0.0, 1.0, 0.0), Vec3::Y);
        let sun = Vec3::new(0.62, 0.36, -0.70).normalize();
        for count in [1u32, 2, 3] {
            for webgpu in [true, false] {
                let csm = compute_cascades(view, 48.0_f32.to_radians(), 16.0 / 9.0, 0.08, sun, count, 1024, webgpu);
                assert_eq!(csm.splits[3] as u32, count);
                for i in 0..(count as usize) {
                    assert!(csm.light_view_proj[i].iter().all(|v| v.is_finite()));
                    let m = Mat4::from_cols_array(&csm.light_view_proj[i]);
                    let p = m * Vec4::new(0.0, 1.0, 0.0, 1.0);
                    let ndc = p.truncate() / p.w;
                    assert!(ndc.x.abs() <= 1.05 && ndc.y.abs() <= 1.05, "origin outside cascade {i}: {ndc:?}");
                    if webgpu {
                        assert!(ndc.z >= -0.05 && ndc.z <= 1.05, "webgpu z out of range: {ndc:?}");
                    } else {
                        assert!(ndc.z >= -1.05 && ndc.z <= 1.05, "gl z out of range: {ndc:?}");
                    }
                }
            }
        }
    }
}
