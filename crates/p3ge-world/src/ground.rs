//! Ground height, surface material, terrain grid (`tgrid`), road ribbons, pads, bumps,
//! offroad steep-slope pushback, and guardrail tracking (`world.js` `Ground`).

use crate::grid::PushOut;
use crate::schema::{
    BumpData, PadData, RibbonData, SurfaceKind, SurfacePatchData, TerrainGrid, ViewRectData,
    WorldData,
};
use std::collections::HashMap;

const RIBBON_CELL: f64 = 20.0;
const STEEP_SLOPE: f64 = 0.8;

#[derive(Debug, Clone, Copy)]
struct NearestRibbon {
    ri: usize,
    seg: usize,
    t: f64,
    out: f64,
    px: f64,
    pz: f64,
    cap_n: Option<[f64; 2]>,
}

/// Height and surface result from `Ground::sample_raw`.
#[derive(Debug, Clone, Copy)]
pub struct GroundRawSample {
    pub height: f64,
    pub surface: SurfaceKind,
}

/// Ground evaluator matching `engine/world/world.js` `Ground`.
#[derive(Debug, Clone)]
pub struct Ground {
    pub flat: [f64; 4],
    pub views: Vec<ViewRectData>,
    pub pads: Vec<PadData>,
    pub bumps: Vec<BumpData>,
    pub surfaces: Vec<SurfacePatchData>,
    pub ribbons: Vec<RibbonData>,
    ribbon_cells: HashMap<(i32, i32), Vec<(usize, usize)>>,
    pub tgrid: Option<TerrainGrid>,
    pub offroad: Vec<[f64; 4]>,
    pub open_side: String,
    /// Per-radius (millimeter key) guardrail side tracker: `-1` road side, `+1` offroad side.
    rail_side: HashMap<i32, i8>,
}

impl Ground {
    pub fn from_world_data(data: &WorldData) -> Self {
        let flat = data.flat.unwrap_or([-1e9, -1e9, 1e9, 1e9]);
        let views: Vec<ViewRectData> = data
            .views
            .iter()
            .filter(|v| v.y == 0.0)
            .cloned()
            .collect();

        let mut ribbon_cells: HashMap<(i32, i32), Vec<(usize, usize)>> = HashMap::new();
        for (ri, r) in data.ribbons.iter().enumerate() {
            let p = &r.pts;
            if p.len() < 2 {
                continue;
            }
            let pad = r.hw + 6.0;
            for i in 0..p.len() - 1 {
                let x0 = p[i][0].min(p[i + 1][0]) - pad;
                let x1 = p[i][0].max(p[i + 1][0]) + pad;
                let z0 = p[i][1].min(p[i + 1][1]) - pad;
                let z1 = p[i][1].max(p[i + 1][1]) + pad;
                for gx in (x0 / RIBBON_CELL).floor() as i32..=(x1 / RIBBON_CELL).floor() as i32 {
                    for gz in (z0 / RIBBON_CELL).floor() as i32..=(z1 / RIBBON_CELL).floor() as i32 {
                        ribbon_cells.entry((gx, gz)).or_default().push((ri, i));
                    }
                }
            }
        }

        Self {
            flat,
            views,
            pads: data.pads.clone(),
            bumps: data.bumps.clone(),
            surfaces: data.surfaces.clone(),
            ribbons: data.ribbons.clone(),
            ribbon_cells,
            tgrid: data.tgrid.clone(),
            offroad: data.offroad.clone(),
            open_side: data
                .offroad_open_side
                .clone()
                .unwrap_or_else(|| String::from("z0")),
            rail_side: HashMap::new(),
        }
    }

    pub fn in_flat(&self, x: f64, z: f64) -> bool {
        let f = self.flat;
        if x > f[0] && x < f[2] && z > f[1] && z < f[3] {
            return true;
        }
        for v in &self.views {
            let r = v.rect;
            if x > r[0] - 0.5 && x < r[2] + 0.5 && z > r[1] - 0.5 && z < r[3] + 0.5 {
                return true;
            }
        }
        false
    }

    pub fn offroad_at(&self, x: f64, z: f64, pad: f64) -> Option<[f64; 4]> {
        for &r in &self.offroad {
            if x > r[0] + pad && x < r[2] - pad && z > r[1] + pad && z < r[3] - pad {
                return Some(r);
            }
        }
        None
    }

    /// Exact terrain height matching Blender GLB quad triangulation (`u + v < 1` diagonal).
    pub fn terrain_at(&self, x: f64, z: f64) -> f64 {
        let Some(g) = &self.tgrid else {
            return 0.0;
        };
        if g.x.len() < 2 || g.z.len() < 2 {
            return 0.0;
        }
        let find = |a: &[f64], v: f64| -> (usize, f64) {
            if v <= a[0] {
                return (0, 0.0);
            }
            let n = a.len() - 1;
            if v >= a[n] {
                return (n - 1, 1.0);
            }
            let mut lo = 0usize;
            let mut hi = n;
            while hi - lo > 1 {
                let m = (lo + hi) >> 1;
                if a[m] <= v {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            let denom = (a[lo + 1] - a[lo]).max(1e-12);
            (lo, (v - a[lo]) / denom)
        };

        let (i, u) = find(&g.x, x);
        let (j, v) = find(&g.z, z);
        let w = g.x.len();
        let h = &g.h;
        let idx00 = j * w + i;
        let idx11 = (j + 1) * w + i + 1;
        if idx11 >= h.len() {
            return 0.0;
        }
        let h00 = h[idx00];
        let h10 = h[idx00 + 1];
        let h01 = h[(j + 1) * w + i];
        let h11 = h[idx11];
        if u + v < 1.0 {
            h00 + (h10 - h00) * u + (h01 - h00) * v
        } else {
            h11 + (h01 - h11) * (1.0 - u) + (h10 - h11) * (1.0 - v)
        }
    }

    pub fn bump_at(&self, x: f64, z: f64) -> f64 {
        for b in &self.bumps {
            let ox = x - b.p[0];
            let oz = z - b.p[1];
            if ox.abs() > 8.0 || oz.abs() > 8.0 {
                continue;
            }
            let u = ox * b.d[0] + oz * b.d[1];
            let v = -ox * b.d[1] + oz * b.d[0];
            if u.abs() < 0.45 && v.abs() < b.hw {
                let c = (core::f64::consts::PI * u / 0.9).cos();
                return 0.075 * c * c;
            }
        }
        0.0
    }

    fn nearest(&self, x: f64, z: f64) -> Option<NearestRibbon> {
        let key = (
            (x / RIBBON_CELL).floor() as i32,
            (z / RIBBON_CELL).floor() as i32,
        );
        let list = self.ribbon_cells.get(&key)?;
        let mut best: Option<NearestRibbon> = None;

        for &(ri, i) in list {
            let r = &self.ribbons[ri];
            let p = &r.pts;
            let ax = p[i][0];
            let az = p[i][1];
            let dx = p[i + 1][0] - ax;
            let dz = p[i + 1][1] - az;
            let l2 = (dx * dx + dz * dz).max(1e-6);
            let l = l2.sqrt();
            let tr = ((x - ax) * dx + (z - az) * dz) / l2;
            let t = tr.clamp(0.0, 1.0);
            let px = ax + dx * t;
            let pz = az + dz * t;
            let mut out = (x - px).hypot(z - pz) - r.hw;
            let mut cap_n = None;
            let last = i == p.len() - 2;
            let first = i == 0;
            if (last && r.cap[1] != 0 && tr > 1.0) || (first && r.cap[0] != 0 && tr < 0.0) {
                let lat = (((x - ax) * dz - (z - az) * dx) / l).abs() - r.hw;
                let over = (if tr > 1.0 { tr - 1.0 } else { -tr }) * l;
                out = lat.max(over);
                if over >= lat {
                    cap_n = Some(if tr > 1.0 {
                        [-dx / l, -dz / l]
                    } else {
                        [dx / l, dz / l]
                    });
                }
            }
            if best.map_or(true, |b| out < b.out) {
                best = Some(NearestRibbon {
                    ri,
                    seg: i,
                    t,
                    out,
                    px,
                    pz,
                    cap_n,
                });
            }
        }
        best
    }

    /// Evaluates ground height and surface material (`world.js` `Ground.at`).
    pub fn sample_raw(&self, x: f64, z: f64) -> GroundRawSample {
        if self.in_flat(x, z) {
            let mut surf = SurfaceKind::Asphalt;
            for s in &self.surfaces {
                let r = s.rect;
                if x > r[0] && x < r[2] && z > r[1] && z < r[3] {
                    surf = SurfaceKind::from_name(&s.kind);
                    break;
                }
            }
            return GroundRawSample {
                height: self.bump_at(x, z),
                surface: surf,
            };
        }

        for p in &self.pads {
            if (x - p.c[0]).hypot(z - p.c[1]) < p.r {
                let surf = match p.kind.as_str() {
                    "pasture" => SurfaceKind::Dirt,
                    "village" => SurfaceKind::Cobble,
                    _ => SurfaceKind::Asphalt,
                };
                return GroundRawSample {
                    height: p.y,
                    surface: surf,
                };
            }
        }

        let Some(q) = self.nearest(x, z) else {
            return GroundRawSample {
                height: self.terrain_at(x, z),
                surface: SurfaceKind::Dirt,
            };
        };
        if q.out > 1.5 {
            return GroundRawSample {
                height: self.terrain_at(x, z),
                surface: SurfaceKind::Dirt,
            };
        }

        let r = &self.ribbons[q.ri];
        let surf = r
            .surf
            .get(q.seg)
            .map(|s| SurfaceKind::from_name(s))
            .unwrap_or(SurfaceKind::Asphalt);
        let ry = r.pts[q.seg][2] + (r.pts[q.seg + 1][2] - r.pts[q.seg][2]) * q.t;
        let height = if q.out > 0.0 {
            let ty = self.terrain_at(x, z).max(ry - 3.0);
            ry + (ty - ry) * (q.out / 1.5)
        } else {
            ry
        };
        GroundRawSample {
            height,
            surface: surf,
        }
    }

    fn rail(&mut self, x: f64, z: f64, r: f64) -> Option<PushOut> {
        let q = self.nearest(x, z)?;
        if q.cap_n.is_some() {
            return None;
        }
        let cob = self.ribbons[q.ri]
            .surf
            .get(q.seg)
            .map(|s| s == "cobble")
            .unwrap_or(false);
        let w = if cob { 0.5 } else { 0.4 };
        let t = if cob { 0.42 } else { 0.12 };
        let lo = w - t - r;
        let hi = w + t + r;
        let r_key = (r * 1000.0).round() as i32;
        let mut side = self.rail_side.get(&r_key).copied();
        if side.is_none() || q.out < lo - 3.0 || q.out > hi + 3.0 {
            side = Some(if q.out < w { -1 } else { 1 });
        }
        let side = side.unwrap();
        self.rail_side.insert(r_key, side);
        if if side < 0 { q.out <= lo } else { q.out >= hi } {
            return None;
        }
        let dx = x - q.px;
        let dz = z - q.pz;
        let d = dx.hypot(dz).max(1e-6);
        let ux = dx / d;
        let uz = dz / d;
        let push = (if side < 0 { lo } else { hi }) - q.out;
        let sgn = if push >= 0.0 { 1.0 } else { -1.0 };
        Some(PushOut {
            x: x + ux * push,
            z: z + uz * push,
            nx: ux * sgn,
            nz: uz * sgn,
        })
    }

    /// Off-flat road/pad/offroad containment (`world.js` `Ground.contain`).
    pub fn contain(&mut self, x: f64, z: f64, r: f64) -> Option<PushOut> {
        if self.in_flat(x, z) {
            return None;
        }
        if let Some(oz) = self.offroad_at(x, z, -6.0) {
            if self.offroad_at(x, z, r).is_none() {
                if let Some(q) = self.nearest(x, z) {
                    if q.out < 0.0 {
                        return self.rail(x, z, r);
                    }
                }
                if self.open_side == "z0" && z < oz[1] + r {
                    return None;
                }
                let cx = x.clamp(oz[0] + r, oz[2] - r);
                let cz = z.clamp(oz[1] + r, oz[3] - r);
                let dx = cx - x;
                let dz = cz - z;
                let d = dx.hypot(dz).max(1.0);
                return Some(PushOut {
                    x: cx,
                    z: cz,
                    nx: dx / d,
                    nz: dz / d,
                });
            }
            if let Some(rail_hit) = self.rail(x, z, r) {
                return Some(rail_hit);
            }
            let e = 0.6;
            let h0 = self.terrain_at(x, z);
            let gx = (self.terrain_at(x + e, z) - h0) / e;
            let gz = (self.terrain_at(x, z + e) - h0) / e;
            let sl = gx.hypot(gz);
            if sl > STEEP_SLOPE {
                if let Some(q) = self.nearest(x, z) {
                    if q.out < 0.0 {
                        return None;
                    }
                }
                let nx = -gx / sl;
                let nz = -gz / sl;
                return Some(PushOut {
                    x: x + nx * 0.25,
                    z: z + nz * 0.25,
                    nx,
                    nz,
                });
            }
            return None;
        }

        let mut best: Option<(f64, PushOut)> = None;
        for p in &self.pads {
            let dx = x - p.c[0];
            let dz = z - p.c[1];
            let d = dx.hypot(dz).max(1e-6);
            let o = d - p.r + r;
            if o <= 0.0 {
                return None;
            }
            if best.map_or(true, |(bo, _)| o < bo) {
                best = Some((
                    o,
                    PushOut {
                        x: p.c[0] + (dx / d) * (p.r - r),
                        z: p.c[1] + (dz / d) * (p.r - r),
                        nx: -dx / d,
                        nz: -dz / d,
                    },
                ));
            }
        }

        if let Some(q) = self.nearest(x, z) {
            let o = q.out + r;
            if o <= 0.0 {
                return None;
            }
            if best.map_or(true, |(bo, _)| o < bo) {
                let po = if let Some(cn) = q.cap_n {
                    PushOut {
                        x: x + cn[0] * o,
                        z: z + cn[1] * o,
                        nx: cn[0],
                        nz: cn[1],
                    }
                } else {
                    let dx = x - q.px;
                    let dz = z - q.pz;
                    let d = dx.hypot(dz).max(1e-6);
                    PushOut {
                        x: x - (dx / d) * o,
                        z: z - (dz / d) * o,
                        nx: -dx / d,
                        nz: -dz / d,
                    }
                };
                best = Some((o, po));
            }
        }

        let (o, po) = best?;
        if o > 30.0 {
            return None;
        }
        Some(po)
    }
}
