//! P3GE world representation (`world.json`, `track.json`, `RectGrid`, `Ground`, `Track`).

pub mod grid;
pub mod ground;
pub mod schema;
pub mod track;

pub use grid::{in_rounded, push_out, PushOut, RectGrid, TreeGrid, CELL_SIZE};
pub use ground::{Ground, GroundRawSample};
pub use schema::{
    BumpData, LotData, PadData, RibbonData, RoadData, RoundedRect, SpawnData, SurfaceKind,
    SurfacePatchData, TerrainGrid, TrackData, TrafficNodeData, TrafficSegData, ViewRectData,
    WorldData,
};
pub use track::{Track, TrackFrame, TrackLocation};

use core::f64::consts::TAU;
use p3ge_math::Vec3;

/// Standard curb / sidewalk elevation (`world.js` `CURB = 0.15`).
pub const CURB_HEIGHT: f64 = 0.15;

/// Semantic category of a static world obstacle hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitKind {
    Building,
    Prop,
    Tree,
    Solid,
    Edge,
}

/// Static world collision result (`world.js` `collideBike` / `collide`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldHit {
    pub x: f64,
    pub z: f64,
    pub nx: f64,
    pub nz: f64,
    pub kind: HitKind,
}

/// Full ground sample returned by [`World::ground_sample`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldGroundSample {
    pub height: f64,
    pub normal: Vec3,
    pub surface: SurfaceKind,
    pub on_curb: bool,
    pub roughness: f64,
    pub grip: f64,
}

/// Complete spatial world matching `engine/world/world.js` `World`.
#[derive(Debug, Clone)]
pub struct World {
    pub data: WorldData,
    pub solids: RectGrid,
    pub walls: RectGrid,
    pub curbs: RectGrid,
    pub hard: RectGrid,
    pub parks: RectGrid,
    pub trees: TreeGrid,
    pub ground: Ground,
}

impl Default for World {
    fn default() -> Self {
        Self::from_data(WorldData::default())
    }
}

impl World {
    pub fn from_data(data: WorldData) -> Self {
        let solids = RectGrid::new(data.solids.clone());
        let walls = RectGrid::new(data.walls.clone());
        let mut curb_rects = Vec::new();
        let mut hard_rects = Vec::new();
        for (i, r) in data.solids.iter().enumerate() {
            if data.solid_curb.get(i).copied().unwrap_or(false) {
                curb_rects.push(*r);
            } else {
                hard_rects.push(*r);
            }
        }
        let curbs = RectGrid::new(curb_rects);
        let hard = RectGrid::new(hard_rects);
        let parks = RectGrid::new(data.parks.clone());
        let trees = TreeGrid::new(data.trees.clone());
        let ground = Ground::from_world_data(&data);

        Self {
            data,
            solids,
            walls,
            curbs,
            hard,
            parks,
            trees,
            ground,
        }
    }

    pub fn from_json(raw: &str) -> Result<Self, serde_json::Error> {
        let data: WorldData = serde_json::from_str(raw)?;
        Ok(Self::from_data(data))
    }

    /// Returns `true` if `(x, z)` lies on a drivable curb/sidewalk/median island.
    pub fn curb_at(&self, x: f64, z: f64) -> bool {
        for &i in self.curbs.near(x, z) {
            if in_rounded(&self.curbs.rects[i], x, z) {
                return true;
            }
        }
        false
    }

    /// Ground height in meters (`world.js` `World.groundAt`).
    pub fn ground_at(&self, x: f64, z: f64) -> f64 {
        let raw = self.ground.sample_raw(x, z);
        if self.curb_at(x, z) {
            raw.height + CURB_HEIGHT
        } else {
            raw.height
        }
    }

    /// Ground height, surface material, roughness, grip, and finite-difference normal.
    pub fn ground_sample(&self, x: f64, z: f64) -> WorldGroundSample {
        let raw = self.ground.sample_raw(x, z);
        let on_curb = self.curb_at(x, z);
        let (height, surface) = if on_curb {
            let surf = if self.parks.inside(x, z, 0.0).is_some() {
                SurfaceKind::Grass
            } else {
                SurfaceKind::Sidewalk
            };
            (raw.height + CURB_HEIGHT, surf)
        } else {
            (raw.height, raw.surface)
        };

        let eps = 0.25;
        let hx = self.ground_at(x + eps, z) - self.ground_at(x - eps, z);
        let hz = self.ground_at(x, z + eps) - self.ground_at(x, z - eps);
        let normal = Vec3::new((-hx / (2.0 * eps)) as f32, 1.0, (-hz / (2.0 * eps)) as f32)
            .normalize_or_zero();

        WorldGroundSample {
            height,
            normal,
            surface,
            on_curb,
            roughness: surface.roughness(),
            grip: surface.grip(),
        }
    }

    /// Collision for vehicles and ragdolls: curbs are drivable; walls, hard props, trees, and world edges block.
    pub fn collide_bike(&mut self, mut x: f64, mut z: f64, r: f64) -> Option<WorldHit> {
        let mut hit: Option<WorldHit> = None;
        for _pass in 0..2 {
            let mut h: Option<(PushOut, HitKind)> = None;
            if let Some(w) = self.walls.inside(x, z, r) {
                if let Some(po) = push_out(w, x, z, r) {
                    h = Some((po, HitKind::Building));
                }
            }
            if h.is_none() {
                if let Some(s) = self.hard.inside(x, z, r) {
                    if let Some(po) = push_out(s, x, z, r) {
                        h = Some((po, HitKind::Prop));
                    }
                }
            }
            if h.is_none() {
                for &i in self.trees.near(x, z) {
                    let t = self.trees.trees[i];
                    let dx = x - t[0];
                    let dz = z - t[1];
                    let d = dx.hypot(dz);
                    let rr = t[2] + r;
                    if d < rr {
                        let (nx, nz) = if d > 1e-6 { (dx / d, dz / d) } else { (1.0, 0.0) };
                        h = Some((
                            PushOut {
                                x: t[0] + nx * rr,
                                z: t[1] + nz * rr,
                                nx,
                                nz,
                            },
                            HitKind::Tree,
                        ));
                        break;
                    }
                }
            }
            let Some((po, kind)) = h else {
                break;
            };
            x = po.x;
            z = po.z;
            hit = Some(WorldHit {
                x: po.x,
                z: po.z,
                nx: po.nx,
                nz: po.nz,
                kind,
            });
        }
        if hit.is_some() {
            return hit;
        }
        self.ground.contain(x, z, r).map(|po| WorldHit {
            x: po.x,
            z: po.z,
            nx: po.nx,
            nz: po.nz,
            kind: HitKind::Edge,
        })
    }

    /// Strict solid collision (curbs + hard solids + world edge) (`world.js` `World.collide`).
    pub fn collide(&mut self, mut x: f64, mut z: f64, r: f64) -> Option<WorldHit> {
        let mut hit: Option<WorldHit> = None;
        for _pass in 0..2 {
            let Some(rect) = self.solids.inside(x, z, r) else {
                break;
            };
            let Some(po) = push_out(rect, x, z, r) else {
                break;
            };
            x = po.x;
            z = po.z;
            hit = Some(WorldHit {
                x: po.x,
                z: po.z,
                nx: po.nx,
                nz: po.nz,
                kind: HitKind::Solid,
            });
        }
        if hit.is_some() {
            return hit;
        }
        self.ground.contain(x, z, r).map(|po| WorldHit {
            x: po.x,
            z: po.z,
            nx: po.nx,
            nz: po.nz,
            kind: HitKind::Edge,
        })
    }

    /// Camera wall-occlusion clamp returning `[0..1]` fraction along `(ax, az) -> (bx, bz)`.
    pub fn clamp_camera(&self, ax: f64, az: f64, bx: f64, bz: f64, y: f64) -> f64 {
        const STEPS: usize = 12;
        for i in 1..=STEPS {
            let k = (i as f64) / (STEPS as f64);
            let x = ax + (bx - ax) * k;
            let z = az + (bz - az) * k;
            if self.walls.inside(x, z, 0.6).is_some()
                || (y < 0.6 && self.solids.inside(x, z, 0.2).is_some())
            {
                return ((i - 1) as f64) / (STEPS as f64);
            }
        }
        1.0
    }

    /// Returns the first named lot containing `(x, z)`.
    pub fn lot_at(&self, x: f64, z: f64) -> Option<&LotData> {
        self.data
            .lots
            .iter()
            .find(|l| x > l.rect[0] && x < l.rect[2] && z > l.rect[1] && z < l.rect[3])
    }
}

/// Builds the exact oval circuit world & track data matching `examples/drive/main.js`
/// plus optional test pit-lane wall/curb plaza inside the oval for Phase 4 collision verification.
pub fn build_drive_oval_circuit(include_pit_obstacles: bool) -> (WorldData, TrackData) {
    const N: usize = 240;
    let rx = 125.0_f64;
    let rz = 78.0_f64;
    let hw = 7.5_f64;

    let mut pts = Vec::with_capacity(N);
    for i in 0..N {
        let a = (i as f64 / N as f64) * TAU;
        pts.push([a.cos() * rx, a.sin() * rz]);
    }
    let mut length = 0.0;
    for i in 0..N {
        let a = pts[i];
        let b = pts[(i + 1) % N];
        length += (b[0] - a[0]).hypot(b[1] - a[1]);
    }

    let mut trees = Vec::new();
    for i in (0..N).step_by(4) {
        let a = pts[i];
        let prev = pts[(i + N - 1) % N];
        let next = pts[(i + 1) % N];
        let tx = next[0] - prev[0];
        let tz = next[1] - prev[1];
        let l = tx.hypot(tz).max(1e-9);
        let nx = tz / l;
        let nz = -tx / l;
        for s in [-1.0_f64, 1.0_f64] {
            let px = a[0] + nx * (hw + 1.4) * s;
            let pz = a[1] + nz * (hw + 1.4) * s;
            trees.push([px, pz, 0.35]);
        }
    }

    let p0 = pts[0];
    let p1 = pts[1];
    let yaw = (-(p1[0] - p0[0])).atan2(-(p1[1] - p0[1]));

    let mut ribbon_pts: Vec<[f64; 3]> = pts.iter().map(|&[x, z]| [x, z, 0.0]).collect();
    ribbon_pts.push([pts[0][0], pts[0][1], 0.0]);

    let mut solids = Vec::new();
    let mut solid_curb = Vec::new();
    let mut walls = Vec::new();
    let mut bumps = Vec::new();
    let mut lots = Vec::new();

    if include_pit_obstacles {
        // Pit island curb (+0.15m drivable sidewalk) and pit garage building wall inside the east straight
        solids.push(RoundedRect::with_radii(
            98.0,
            -20.0,
            114.0,
            20.0,
            [3.0, 3.0, 3.0, 3.0],
        ));
        solid_curb.push(true);
        walls.push(RoundedRect::from_bounds(100.0, -12.0, 111.0, 12.0));
        // Concrete chicane barrier block off to the infield side for crash testing
        solids.push(RoundedRect::from_bounds(114.5, 28.0, 116.5, 34.0));
        solid_curb.push(false);
        // Speed bump near pit entry
        bumps.push(BumpData {
            p: [125.0, 16.0],
            d: [0.0, 1.0],
            hw: 7.5,
        });
        lots.push(LotData {
            id: 1,
            name: String::from("Pit Lane"),
            rect: [96.0, -24.0, 116.0, 24.0],
            center: Some([106.0, 0.0]),
            yaw: 0.0,
        });
    }

    let world_data = WorldData {
        bounds: Some([-160.0, -110.0, 160.0, 110.0]),
        flat: Some([-300.0, -300.0, 300.0, 300.0]),
        solids,
        solid_curb,
        walls,
        parks: Vec::new(),
        trees,
        lots,
        views: Vec::new(),
        surfaces: Vec::new(),
        bumps,
        pads: Vec::new(),
        ribbons: vec![RibbonData {
            pts: ribbon_pts,
            hw,
            surf: vec![String::from("asphalt"); N],
            cap: [0, 0],
        }],
        offroad: Vec::new(),
        offroad_open_side: None,
        tgrid: None,
        roads: Vec::new(),
        segs: Vec::new(),
        nodes: Vec::new(),
    };

    let track_data = TrackData {
        points: pts,
        half_width: hw,
        asphalt: Some(hw + 1.0),
        barrier: Some(hw + 1.5),
        length,
        spawn: Some(SpawnData {
            position: [p0[0], 0.0, p0[1]],
            yaw,
        }),
    };

    (world_data, track_data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_world_json_gives_flat_asphalt_plane() {
        let mut w = World::from_json("{}").expect("parse empty world.json");
        let s = w.ground_sample(1234.5, -987.6);
        assert_eq!(s.height, 0.0);
        assert_eq!(s.surface, SurfaceKind::Asphalt);
        assert!(w.collide_bike(10.0, 20.0, 0.45).is_none());
    }

    #[test]
    fn full_world_json_curbs_walls_trees_and_tgrid_diagonal() {
        let json = r#"{
            "bounds": [-300, -300, 300, 300],
            "flat": [-100, -100, 100, 100],
            "solids": [[-50, -50, -10, -10, 5, 5, 5, 5], [20, 20, 24, 24]],
            "solid_curb": [true, false],
            "walls": [[-46, -46, -14, -14]],
            "trees": [[12.5, -8.0, 0.45]],
            "lots": [{ "id": 0, "name": "Wash", "rect": [0, 0, 10, 10], "center": [5, 5], "yaw": 0 }],
            "tgrid": {
                "x": [100, 110],
                "z": [0, 10],
                "h": [0, 10, 0, 20]
            },
            "segs": [{ "pts": [[0, 0], [40, 0]], "speed": 13, "next": [0], "node": 0, "approach": 0 }],
            "nodes": [{ "arms": 4, "offset": 0 }]
        }"#;
        let mut w = World::from_json(json).expect("parse full world.json");

        // Inside rounded curb island (not inside wall): drivable +0.15m sidewalk
        let s_curb = w.ground_sample(-48.0, -30.0);
        assert!((s_curb.height - CURB_HEIGHT).abs() < 1e-9);
        assert_eq!(s_curb.surface, SurfaceKind::Sidewalk);
        assert!(w.collide_bike(-48.0, -30.0, 0.45).is_none());

        // Inside building wall: pushed out cleanly
        let hit_wall = w.collide_bike(-14.2, -30.0, 0.45).expect("hit wall");
        assert_eq!(hit_wall.kind, HitKind::Building);
        assert!((hit_wall.x - (-13.55)).abs() < 1e-6);
        assert_eq!(hit_wall.nx, 1.0);

        // Hard prop solid (solid_curb = false): pushed out
        let hit_prop = w.collide_bike(20.1, 22.0, 0.45).expect("hit prop");
        assert_eq!(hit_prop.kind, HitKind::Prop);

        // Tree trunk circle collision
        let hit_tree = w.collide_bike(12.8, -8.0, 0.45).expect("hit tree");
        assert_eq!(hit_tree.kind, HitKind::Tree);
        assert!((hit_tree.x - 13.4).abs() < 1e-6);

        // Exact tgrid triangle diagonal check:
        // Cell [100..110] x [0..10], h00=0, h10=10, h01=0, h11=20
        // At (u=0.25, v=0.25): u+v=0.5 < 1 -> h00 + 10*0.25 + 0*0.25 = 2.5
        assert!((w.ground.terrain_at(102.5, 2.5) - 2.5).abs() < 1e-9);
        // At (u=0.75, v=0.75): u+v=1.5 >= 1 -> h11 + (0-20)*0.25 + (10-20)*0.25 = 20 - 5 - 2.5 = 12.5
        assert!((w.ground.terrain_at(107.5, 7.5) - 12.5).abs() < 1e-9);

        // Lot lookup
        assert_eq!(w.lot_at(5.0, 5.0).unwrap().name, "Wash");

        // Camera wall clamp
        let t = w.clamp_camera(-5.0, -30.0, -30.0, -30.0, 2.0);
        assert!(t < 1.0, "camera must clamp before entering wall");
    }

    #[test]
    fn oval_circuit_track_locates_and_wraps_cleanly() {
        let (wd, td) = build_drive_oval_circuit(true);
        let mut world = World::from_data(wd);
        let mut track = Track::from_data(td);

        assert_eq!(track.len(), 240);
        assert!(track.length > 600.0 && track.length < 700.0);
        let sp = track.spawn.clone().unwrap();
        track.reset(sp.position[0], sp.position[2]);
        let loc = track.locate(sp.position[0], sp.position[2]);
        assert_eq!(loc.index, 0);
        assert!(loc.dist < 1e-6);

        // Check pit wall obstacle inside oval
        assert!(world.collide_bike(105.0, 0.0, 0.45).is_some());
        // Check pit island curb height (+0.15m)
        assert!((world.ground_at(99.0, 0.0) - CURB_HEIGHT).abs() < 1e-6);
    }
}
