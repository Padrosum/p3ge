//! Dynamic spatial hash grid, narrow-phase capsule raycast, collision events, and debug draw collector.

use p3ge_math::{Mat4, Vec3};
use std::collections::HashMap;

/// Default cell size (16m) for dynamic vehicles, pedestrians, and ragdolls.
pub const DYNAMIC_CELL_SIZE: f64 = 16.0;

#[derive(Debug, Clone, Copy)]
struct SpatialEntry {
    id: u32,
    x: f64,
    z: f64,
    radius: f64,
}

/// Uniform spatial hash grid updated each fixed step to eliminate `O(N²)` dynamic scans.
#[derive(Debug, Clone)]
pub struct SpatialHashGrid {
    cell_size: f64,
    entries: Vec<SpatialEntry>,
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl Default for SpatialHashGrid {
    fn default() -> Self {
        Self::new(DYNAMIC_CELL_SIZE)
    }
}

impl SpatialHashGrid {
    pub fn new(cell_size: f64) -> Self {
        Self {
            cell_size: cell_size.max(1.0),
            entries: Vec::new(),
            cells: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        for v in self.cells.values_mut() {
            v.clear();
        }
    }

    pub fn insert(&mut self, id: u32, x: f64, z: f64, radius: f64) {
        let idx = self.entries.len();
        let r = radius.max(0.0);
        self.entries.push(SpatialEntry { id, x, z, radius: r });
        let gx0 = ((x - r) / self.cell_size).floor() as i32;
        let gx1 = ((x + r) / self.cell_size).floor() as i32;
        let gz0 = ((z - r) / self.cell_size).floor() as i32;
        let gz1 = ((z + r) / self.cell_size).floor() as i32;
        for gx in gx0..=gx1 {
            for gz in gz0..=gz1 {
                self.cells.entry((gx, gz)).or_default().push(idx);
            }
        }
    }

    /// Queries all inserted body IDs overlapping the circle `(x, z, radius)`.
    pub fn query(&self, x: f64, z: f64, radius: f64, out: &mut Vec<u32>) {
        out.clear();
        let r = radius.max(0.0);
        let gx0 = ((x - r) / self.cell_size).floor() as i32;
        let gx1 = ((x + r) / self.cell_size).floor() as i32;
        let gz0 = ((z - r) / self.cell_size).floor() as i32;
        let gz1 = ((z + r) / self.cell_size).floor() as i32;
        for gx in gx0..=gx1 {
            for gz in gz0..=gz1 {
                if let Some(list) = self.cells.get(&(gx, gz)) {
                    for &idx in list {
                        let e = self.entries[idx];
                        let rr = e.radius + r;
                        let dx = e.x - x;
                        let dz = e.z - z;
                        if dx * dx + dz * dz <= rr * rr && !out.contains(&e.id) {
                            out.push(e.id);
                        }
                    }
                }
            }
        }
    }
}

/// Typed collision event emitted by physics resolution for audio, FX, denting, and gameplay.
#[derive(Debug, Clone, Copy)]
pub struct CollisionEvent {
    pub body_a: u32,
    pub body_b: u32,
    pub point: Vec3,
    pub normal: Vec3,
    pub penetration: f32,
    pub impulse: f32,
}

/// Narrow-phase ray vs. capsule intersection (`body.js` `rayCapsule`).
pub fn ray_capsule(
    o: Vec3,
    d: Vec3,
    max_t: f32,
    a: Vec3,
    b: Vec3,
    r: f32,
) -> Option<f32> {
    let u = b - a;
    let w = o - a;
    let c_dot = u.dot(u);
    let b_dot = d.dot(u);
    let d_dot = d.dot(w);
    let e_dot = u.dot(w);
    let den = c_dot - b_dot * b_dot;

    let mut s = if c_dot < 1e-9 || den < 1e-9 {
        0.0
    } else {
        (e_dot - b_dot * d_dot) / den
    };
    s = s.clamp(0.0, 1.0);

    let t = (u * s - w).dot(d);
    if t < 0.0 || t > max_t {
        return None;
    }
    let diff = (o + d * t) - (a + u * s);
    let dist2 = diff.length_squared();
    if dist2 > r * r {
        return None;
    }
    Some((t - (r * r - dist2).sqrt()).max(0.0))
}

/// Lightweight debug primitive shape rendered via the unified PBR primitive draw list.
#[derive(Debug, Clone, Copy)]
pub enum DebugShape {
    Box,
    Sphere,
}

/// One debug visual item emitted by [`PhysicsDebugDraw`].
#[derive(Debug, Clone, Copy)]
pub struct DebugDrawItem {
    pub shape: DebugShape,
    pub model: Mat4,
    pub color: [f32; 4],
    pub emissive: [f32; 3],
}

/// Optional zero-overhead debug geometry collector for walls, curbs, ragdoll bones, and wheel rays.
#[derive(Debug, Clone, Default)]
pub struct PhysicsDebugDraw {
    pub enabled: bool,
    pub items: Vec<DebugDrawItem>,
}

impl PhysicsDebugDraw {
    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn push_box(&mut self, center: Vec3, size: Vec3, color: [f32; 4]) {
        if !self.enabled {
            return;
        }
        let model = Mat4::from_translation(center) * Mat4::from_scale(size);
        self.items.push(DebugDrawItem {
            shape: DebugShape::Box,
            model,
            color,
            emissive: [color[0] * 0.45, color[1] * 0.45, color[2] * 0.45],
        });
    }

    pub fn push_sphere(&mut self, center: Vec3, radius: f32, color: [f32; 4]) {
        if !self.enabled {
            return;
        }
        let model = Mat4::from_translation(center) * Mat4::from_scale(Vec3::splat(radius));
        self.items.push(DebugDrawItem {
            shape: DebugShape::Sphere,
            model,
            color,
            emissive: [color[0] * 0.5, color[1] * 0.5, color[2] * 0.5],
        });
    }

    /// Emits a thin oriented box segment connecting `a` to `b`.
    pub fn push_segment(&mut self, a: Vec3, b: Vec3, thickness: f32, color: [f32; 4]) {
        if !self.enabled {
            return;
        }
        let diff = b - a;
        let len = diff.length();
        if len < 1e-4 {
            return;
        }
        let y = diff / len;
        let ref_v = if y.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let x = ref_v.cross(y).normalize_or_zero();
        let z = x.cross(y);
        let mid = (a + b) * 0.5;
        let model = Mat4::from_cols(
            (x * thickness).extend(0.0),
            (y * len).extend(0.0),
            (z * thickness).extend(0.0),
            mid.extend(1.0),
        );
        self.items.push(DebugDrawItem {
            shape: DebugShape::Box,
            model,
            color,
            emissive: [color[0] * 0.55, color[1] * 0.55, color[2] * 0.55],
        });
    }
}
