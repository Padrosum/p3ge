//! 24-meter spatial hash grid for rounded rectangles (`world.js` `RectGrid`).

use crate::schema::RoundedRect;
use std::collections::HashMap;

pub const CELL_SIZE: f64 = 24.0;

/// Contact resolution result from circle-vs-rounded-rectangle pushout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PushOut {
    pub x: f64,
    pub z: f64,
    pub nx: f64,
    pub nz: f64,
}

/// Returns `true` if `(x, z)` lies strictly inside a rounded rectangle (`world.js` `inRounded`).
pub fn in_rounded(r: &RoundedRect, x: f64, z: f64) -> bool {
    if !(x > r.x0 && x < r.x1 && z > r.z0 && z < r.z1) {
        return false;
    }
    let corners = [
        (r.x0, r.z0, 1.0, 1.0),
        (r.x1, r.z0, -1.0, 1.0),
        (r.x1, r.z1, -1.0, -1.0),
        (r.x0, r.z1, 1.0, -1.0),
    ];
    for (k, &(cx, cz, sx, sz)) in corners.iter().enumerate() {
        let rc = r.radii[k];
        if rc <= 0.0 {
            continue;
        }
        let ox = cx + sx * rc;
        let oz = cz + sz * rc;
        if (x - ox) * sx < 0.0 && (z - oz) * sz < 0.0 {
            return (x - ox).hypot(z - oz) < rc;
        }
    }
    true
}

/// Pushes a circle `(x, z, r)` outside a rounded rectangle along the shortest path (`world.js` `pushOut`).
pub fn push_out(rect: &RoundedRect, mut x: f64, mut z: f64, r: f64) -> Option<PushOut> {
    let corners = [
        (rect.x0, rect.z0, 1.0, 1.0),
        (rect.x1, rect.z0, -1.0, 1.0),
        (rect.x1, rect.z1, -1.0, -1.0),
        (rect.x0, rect.z1, 1.0, -1.0),
    ];
    let mut corner = None;
    for (k, &(cx, cz, sx, sz)) in corners.iter().enumerate() {
        let rc = rect.radii[k];
        if rc <= 0.0 {
            continue;
        }
        let ox = cx + sx * rc;
        let oz = cz + sz * rc;
        if (x - ox) * sx < 0.0 && (z - oz) * sz < 0.0 {
            corner = Some((ox, oz, rc));
            break;
        }
    }

    let (nx, nz);
    if let Some((ox, oz, rc)) = corner {
        let dx = x - ox;
        let dz = z - oz;
        let d = dx.hypot(dz).max(1e-6);
        if d >= rc + r {
            return None;
        }
        nx = dx / d;
        nz = dz / d;
        x = ox + nx * (rc + r);
        z = oz + nz * (rc + r);
    } else {
        let dl = x - (rect.x0 - r);
        let dr = rect.x1 + r - x;
        let dt = z - (rect.z0 - r);
        let db = rect.z1 + r - z;
        let m = dl.min(dr).min(dt).min(db);
        if m == dl {
            x = rect.x0 - r;
            nx = -1.0;
            nz = 0.0;
        } else if m == dr {
            x = rect.x1 + r;
            nx = 1.0;
            nz = 0.0;
        } else if m == dt {
            z = rect.z0 - r;
            nx = 0.0;
            nz = -1.0;
        } else {
            z = rect.z1 + r;
            nx = 0.0;
            nz = 1.0;
        }
    }
    Some(PushOut { x, z, nx, nz })
}

/// Static 24m spatial grid over `RoundedRect`s.
#[derive(Debug, Clone, Default)]
pub struct RectGrid {
    pub rects: Vec<RoundedRect>,
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl RectGrid {
    pub fn new(rects: Vec<RoundedRect>) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, r) in rects.iter().enumerate() {
            let gx0 = (r.x0 / CELL_SIZE).floor() as i32;
            let gx1 = (r.x1 / CELL_SIZE).floor() as i32;
            let gz0 = (r.z0 / CELL_SIZE).floor() as i32;
            let gz1 = (r.z1 / CELL_SIZE).floor() as i32;
            for gx in gx0..=gx1 {
                for gz in gz0..=gz1 {
                    cells.entry((gx, gz)).or_default().push(i);
                }
            }
        }
        Self { rects, cells }
    }

    pub fn near(&self, x: f64, z: f64) -> &[usize] {
        let key = ((x / CELL_SIZE).floor() as i32, (z / CELL_SIZE).floor() as i32);
        self.cells.get(&key).map(|v| v.as_slice()).unwrap_or(&[])
    }

    pub fn inside(&self, x: f64, z: f64, pad: f64) -> Option<&RoundedRect> {
        for &i in self.near(x, z) {
            let r = &self.rects[i];
            if x > r.x0 - pad && x < r.x1 + pad && z > r.z0 - pad && z < r.z1 + pad {
                return Some(r);
            }
        }
        None
    }
}

/// Spatial grid for circular obstacles (tree trunks `[cx, cz, radius]`).
#[derive(Debug, Clone, Default)]
pub struct TreeGrid {
    pub trees: Vec<[f64; 3]>,
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl TreeGrid {
    pub fn new(trees: Vec<[f64; 3]>) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, &[tx, tz, tr]) in trees.iter().enumerate() {
            let gx0 = ((tx - tr) / CELL_SIZE).floor() as i32;
            let gx1 = ((tx + tr) / CELL_SIZE).floor() as i32;
            let gz0 = ((tz - tr) / CELL_SIZE).floor() as i32;
            let gz1 = ((tz + tr) / CELL_SIZE).floor() as i32;
            for gx in gx0..=gx1 {
                for gz in gz0..=gz1 {
                    cells.entry((gx, gz)).or_default().push(i);
                }
            }
        }
        Self { trees, cells }
    }

    pub fn near(&self, x: f64, z: f64) -> &[usize] {
        let key = ((x / CELL_SIZE).floor() as i32, (z / CELL_SIZE).floor() as i32);
        self.cells.get(&key).map(|v| v.as_slice()).unwrap_or(&[])
    }
}
