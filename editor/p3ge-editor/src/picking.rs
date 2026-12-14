//! 3D viewport ray picking and RGB transform gizmo draw generation.

use crate::document::{SceneDocument, SceneEntity};
use p3ge_math::{Mat4, Vec3, Vec4};
use p3ge_renderer::{ExtraDraw, ExtraShape};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GizmoMode {
    Translate,
    Rotate,
    Scale,
}

impl GizmoMode {
    pub fn as_str(self) -> &'static str {
        match self {
            GizmoMode::Translate => "translate",
            GizmoMode::Rotate => "rotate",
            GizmoMode::Scale => "scale",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "translate" | "move" => Some(Self::Translate),
            "rotate" => Some(Self::Rotate),
            "scale" => Some(Self::Scale),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

/// Unprojects normalized device coordinates `ndc_x, ndc_y` (`[-1, 1]`) into a world-space [`Ray`].
pub fn screen_to_ray(ndc_x: f32, ndc_y: f32, inv_view_proj: Mat4, cam_pos: Vec3) -> Ray {
    let far = inv_view_proj * Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
    let far_w = if far.w.abs() > 1e-6 {
        far.truncate() / far.w
    } else {
        cam_pos + Vec3::NEG_Z
    };
    Ray {
        origin: cam_pos,
        dir: (far_w - cam_pos).normalize_or_zero(),
    }
}

/// Slab-test ray intersection against an axis-aligned bounding box `[min, max]`.
pub fn ray_aabb_hit(ray: Ray, min: Vec3, max: Vec3) -> Option<f32> {
    let mut tmin = 0.0_f32;
    let mut tmax = 1e6_f32;
    for axis in 0..3 {
        let o = ray.origin[axis];
        let d = ray.dir[axis];
        if d.abs() < 1e-6 {
            if o < min[axis] || o > max[axis] {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t1 = (min[axis] - o) * inv;
            let mut t2 = (max[axis] - o) * inv;
            if t1 > t2 {
                core::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

/// Picks the closest visible, unlocked entity intersected by `ray`.
pub fn pick_entity(doc: &SceneDocument, ray: Ray) -> Option<u32> {
    let mut best_id = None;
    let mut best_t = f32::INFINITY;
    for e in &doc.entities {
        if !e.visible || e.locked {
            continue;
        }
        let c = Vec3::from_array(e.position);
        let h = e.world_half_extents();
        if let Some(t) = ray_aabb_hit(ray, c - h, c + h) {
            if t < best_t {
                best_t = t;
                best_id = Some(e.id);
            }
        }
    }
    best_id
}

/// Emits crisp RGB 3D transform gizmo handles around the selected entity.
pub fn push_gizmo_draws(entity: &SceneEntity, mode: GizmoMode, out: &mut Vec<ExtraDraw>) {
    let c = Vec3::from_array(entity.position) + Vec3::new(0.0, 0.35, 0.0);
    let len = 1.45_f32;
    let thick = 0.055_f32;

    // Center hub
    out.push(ExtraDraw {
        shape: ExtraShape::Sphere,
        model: Mat4::from_translation(c) * Mat4::from_scale(Vec3::splat(0.11)),
        color: [0.98, 0.92, 0.35, 1.0],
        roughness: 0.2,
        emissive: [1.4, 1.2, 0.2],
    });

    let tip_shape = match mode {
        GizmoMode::Translate => ExtraShape::Sphere,
        GizmoMode::Rotate => ExtraShape::Sphere,
        GizmoMode::Scale => ExtraShape::Box,
    };

    let axes = [
        (Vec3::X, [0.95, 0.18, 0.14, 1.0], [1.6, 0.2, 0.1]),
        (Vec3::Y, [0.18, 0.92, 0.28, 1.0], [0.2, 1.6, 0.3]),
        (Vec3::Z, [0.18, 0.52, 0.98, 1.0], [0.2, 0.6, 1.8]),
    ];

    for (axis, col, em) in axes {
        let shaft_scale = Vec3::new(
            if axis.x > 0.5 { len } else { thick },
            if axis.y > 0.5 { len } else { thick },
            if axis.z > 0.5 { len } else { thick },
        );
        out.push(ExtraDraw {
            shape: ExtraShape::Box,
            model: Mat4::from_translation(c + axis * (len * 0.5)) * Mat4::from_scale(shaft_scale),
            color: col,
            roughness: 0.25,
            emissive: em,
        });
        out.push(ExtraDraw {
            shape: tip_shape,
            model: Mat4::from_translation(c + axis * len) * Mat4::from_scale(Vec3::splat(0.15)),
            color: col,
            roughness: 0.2,
            emissive: em,
        });
    }
}
