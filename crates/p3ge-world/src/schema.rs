//! Serde schemas for P3GE `world.json` and `track.json` (`docs/BICIMLER.md`).
//!
//! All `WorldData` fields are optional so an empty `{}` produces a flat, unbounded
//! asphalt plane identical to `engine/world/world.js`.

use serde::{Deserialize, Serialize};

/// Axis-aligned rectangle with optional per-corner rounding radii `[r_nw, r_ne, r_se, r_sw]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RoundedRect {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
    pub radii: [f64; 4],
}

impl RoundedRect {
    pub fn from_bounds(x0: f64, z0: f64, x1: f64, z1: f64) -> Self {
        Self {
            x0,
            z0,
            x1,
            z1,
            radii: [0.0; 4],
        }
    }

    pub fn with_radii(x0: f64, z0: f64, x1: f64, z1: f64, radii: [f64; 4]) -> Self {
        Self {
            x0,
            z0,
            x1,
            z1,
            radii,
        }
    }

    pub fn from_slice(s: &[f64]) -> Option<Self> {
        if s.len() < 4 {
            return None;
        }
        Some(Self {
            x0: s[0],
            z0: s[1],
            x1: s[2],
            z1: s[3],
            radii: [
                s.get(4).copied().unwrap_or(0.0),
                s.get(5).copied().unwrap_or(0.0),
                s.get(6).copied().unwrap_or(0.0),
                s.get(7).copied().unwrap_or(0.0),
            ],
        })
    }
}

impl<'de> Deserialize<'de> for RoundedRect {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let vals = Vec::<f64>::deserialize(deserializer)?;
        RoundedRect::from_slice(&vals).ok_or_else(|| {
            serde::de::Error::invalid_length(vals.len(), &"at least 4 coordinates [x0, z0, x1, z1]")
        })
    }
}

/// Physical surface material type returned by `World::ground_sample`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceKind {
    #[default]
    Asphalt,
    Sidewalk,
    Cobble,
    Dirt,
    Grass,
    Wood,
    Bridge,
    Gravel,
    Rock,
    Shore,
    WashPad,
}

impl SurfaceKind {
    /// Parses a P3GE / legacy PMG surface string (case-insensitive).
    pub fn from_name(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "asphalt" | "road" => Self::Asphalt,
            "sidewalk" | "curb" | "plaza" => Self::Sidewalk,
            "cobble" | "village" => Self::Cobble,
            "dirt" | "dirt_road" | "pasture" => Self::Dirt,
            "grass" | "park" => Self::Grass,
            "wood" | "pier_wood" => Self::Wood,
            "bridge" | "bridge_concrete" => Self::Bridge,
            "gravel" | "lot_gravel" => Self::Gravel,
            "rock" | "terrain_rock" => Self::Rock,
            "shore" | "terrain_shore" => Self::Shore,
            "wash" | "wash_pad" => Self::WashPad,
            _ => Self::Asphalt,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Asphalt => "asphalt",
            Self::Sidewalk => "sidewalk",
            Self::Cobble => "cobble",
            Self::Dirt => "dirt",
            Self::Grass => "grass",
            Self::Wood => "wood",
            Self::Bridge => "bridge",
            Self::Gravel => "gravel",
            Self::Rock => "rock",
            Self::Shore => "shore",
            Self::WashPad => "wash_pad",
        }
    }

    /// Surface roughness `[0..1]` for P3GE vehicle rolling resistance (`Vehicle.rough`).
    pub fn roughness(self) -> f64 {
        match self {
            Self::Asphalt | Self::Bridge | Self::WashPad => 0.0,
            Self::Sidewalk => 0.08,
            Self::Wood => 0.12,
            Self::Cobble => 0.22,
            Self::Gravel => 0.45,
            Self::Grass => 0.65,
            Self::Dirt => 0.78,
            Self::Shore => 0.88,
            Self::Rock => 0.92,
        }
    }

    /// Tire grip multiplier `[0.5..1.05]` for `DynamicSim`.
    pub fn grip(self) -> f64 {
        match self {
            Self::Asphalt | Self::Bridge => 1.0,
            Self::Sidewalk => 0.96,
            Self::Cobble => 0.88,
            Self::Wood => 0.82,
            Self::WashPad => 0.76,
            Self::Gravel => 0.74,
            Self::Grass => 0.70,
            Self::Dirt => 0.68,
            Self::Rock => 0.64,
            Self::Shore => 0.56,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LotData {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub name: String,
    pub rect: [f64; 4],
    #[serde(default)]
    pub center: Option<[f64; 2]>,
    #[serde(default)]
    pub yaw: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ViewRectData {
    pub rect: [f64; 4],
    #[serde(default)]
    pub y: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SurfacePatchData {
    pub rect: [f64; 4],
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BumpData {
    pub p: [f64; 2],
    pub d: [f64; 2],
    pub hw: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PadData {
    pub c: [f64; 2],
    pub r: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RibbonData {
    /// Centerline points `[[x, z, y], ...]`.
    pub pts: Vec<[f64; 3]>,
    pub hw: f64,
    #[serde(default)]
    pub surf: Vec<String>,
    #[serde(default)]
    pub cap: [u8; 2],
}

/// Exact terrain height grid matching Blender's terrain mesh triangulation (`world.js` `tgrid`).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TerrainGrid {
    pub x: Vec<f64>,
    pub z: Vec<f64>,
    pub h: Vec<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RoadData {
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub hw: f64,
    #[serde(default)]
    pub boulevard: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TrafficSegData {
    pub pts: Vec<[f64; 2]>,
    #[serde(default = "default_seg_speed")]
    pub speed: f64,
    #[serde(default)]
    pub next: Vec<usize>,
    #[serde(default)]
    pub node: Option<usize>,
    #[serde(default)]
    pub approach: Option<usize>,
}

fn default_seg_speed() -> f64 {
    12.0
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TrafficNodeData {
    #[serde(default = "default_arms")]
    pub arms: usize,
    #[serde(default)]
    pub offset: f64,
}

fn default_arms() -> usize {
    4
}

/// Complete `world.json` document (`docs/BICIMLER.md`).
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct WorldData {
    #[serde(default)]
    pub bounds: Option<[f64; 4]>,
    #[serde(default)]
    pub flat: Option<[f64; 4]>,
    #[serde(default)]
    pub solids: Vec<RoundedRect>,
    #[serde(default)]
    pub solid_curb: Vec<bool>,
    #[serde(default)]
    pub walls: Vec<RoundedRect>,
    #[serde(default)]
    pub parks: Vec<RoundedRect>,
    /// Circular tree trunks `[x, z, radius]`.
    #[serde(default)]
    pub trees: Vec<[f64; 3]>,
    #[serde(default)]
    pub lots: Vec<LotData>,
    #[serde(default)]
    pub views: Vec<ViewRectData>,
    #[serde(default)]
    pub surfaces: Vec<SurfacePatchData>,
    #[serde(default)]
    pub bumps: Vec<BumpData>,
    #[serde(default)]
    pub pads: Vec<PadData>,
    #[serde(default)]
    pub ribbons: Vec<RibbonData>,
    #[serde(default)]
    pub offroad: Vec<[f64; 4]>,
    #[serde(default)]
    pub offroad_open_side: Option<String>,
    #[serde(default)]
    pub tgrid: Option<TerrainGrid>,
    #[serde(default)]
    pub roads: Vec<RoadData>,
    #[serde(default)]
    pub segs: Vec<TrafficSegData>,
    #[serde(default)]
    pub nodes: Vec<TrafficNodeData>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SpawnData {
    pub position: [f64; 3],
    #[serde(default)]
    pub yaw: f64,
}

/// Complete `track.json` document (`docs/BICIMLER.md`).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TrackData {
    pub points: Vec<[f64; 2]>,
    pub half_width: f64,
    #[serde(default)]
    pub asphalt: Option<f64>,
    #[serde(default)]
    pub barrier: Option<f64>,
    #[serde(default)]
    pub length: f64,
    #[serde(default)]
    pub spawn: Option<SpawnData>,
}
