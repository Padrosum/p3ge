//! Shared `SceneDocument` and `ProjectManifest` (`p3ge.project.json`) for P3GE Runtime & Editor.

use p3ge_math::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Vehicle,
    PropBox,
    PropSphere,
    PointLight,
    ColliderWall,
    ColliderCurb,
    StaticMesh,
    TriggerVolume,
    SpawnPoint,
}

impl EntityKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EntityKind::Vehicle => "vehicle",
            EntityKind::PropBox => "prop_box",
            EntityKind::PropSphere => "prop_sphere",
            EntityKind::PointLight => "point_light",
            EntityKind::ColliderWall => "collider_wall",
            EntityKind::ColliderCurb => "collider_curb",
            EntityKind::StaticMesh => "static_mesh",
            EntityKind::TriggerVolume => "trigger_volume",
            EntityKind::SpawnPoint => "spawn_point",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "vehicle" => Some(Self::Vehicle),
            "prop_box" | "box" => Some(Self::PropBox),
            "prop_sphere" | "sphere" => Some(Self::PropSphere),
            "point_light" | "light" => Some(Self::PointLight),
            "collider_wall" | "wall" => Some(Self::ColliderWall),
            "collider_curb" | "curb" => Some(Self::ColliderCurb),
            "static_mesh" | "mesh" | "glb" => Some(Self::StaticMesh),
            "trigger_volume" | "trigger" => Some(Self::TriggerVolume),
            "spawn_point" | "spawn" => Some(Self::SpawnPoint),
            _ => None,
        }
    }
}

/// One editable object in a P3GE scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneEntity {
    pub id: u32,
    pub name: String,
    pub kind: EntityKind,
    pub visible: bool,
    pub locked: bool,
    pub position: [f32; 3],
    pub rotation_deg: [f32; 3],
    pub scale: [f32; 3],
    pub color: [f32; 4],
    pub roughness: f32,
    pub metallic: f32,
    pub emissive: [f32; 3],
    pub light_radius: f32,
    pub light_intensity: f32,
    pub vehicle_id: String,
    pub physics_model: String,
    #[serde(default)]
    pub mesh_asset: String,
}

impl SceneEntity {
    pub fn model_matrix(&self) -> Mat4 {
        let t = Vec3::from_array(self.position);
        let r = Quat::from_rotation_y(self.rotation_deg[1].to_radians())
            * Quat::from_rotation_x(self.rotation_deg[0].to_radians())
            * Quat::from_rotation_z(self.rotation_deg[2].to_radians());
        let s = Vec3::new(
            self.scale[0].max(0.05),
            self.scale[1].max(0.05),
            self.scale[2].max(0.05),
        );
        Mat4::from_scale_rotation_translation(s, r, t)
    }

    pub fn world_half_extents(&self) -> Vec3 {
        match self.kind {
            EntityKind::Vehicle => Vec3::new(0.85, 0.75, 1.35),
            EntityKind::PointLight => Vec3::splat(0.35),
            EntityKind::SpawnPoint => Vec3::new(0.45, 0.9, 0.45),
            _ => Vec3::new(
                (self.scale[0].abs() * 0.5).max(0.25),
                (self.scale[1].abs() * 0.5).max(0.25),
                (self.scale[2].abs() * 0.5).max(0.25),
            ),
        }
    }
}

fn default_world_preset() -> String {
    String::from("oval_circuit")
}

/// Editable scene serialized inside `p3ge.project.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneDocument {
    pub name: String,
    pub quality_tier: String,
    #[serde(default = "default_world_preset")]
    pub world_preset: String,
    #[serde(default)]
    pub world_json: Option<String>,
    pub next_id: u32,
    pub entities: Vec<SceneEntity>,
}

impl SceneDocument {
    /// Creates the default starter scene (Chopper + 2 lights + ramp/barrier props + curb).
    pub fn starter_scene() -> Self {
        let entities = vec![
            SceneEntity {
                id: 1,
                name: String::from("Player_Chopper"),
                kind: EntityKind::Vehicle,
                visible: true,
                locked: false,
                position: [125.0, 0.0, 0.0],
                rotation_deg: [0.0, 180.0, 0.0],
                scale: [1.0, 1.0, 1.0],
                color: [0.85, 0.16, 0.14, 1.0],
                roughness: 0.25,
                metallic: 0.4,
                emissive: [0.0; 3],
                light_radius: 0.0,
                light_intensity: 0.0,
                vehicle_id: String::from("chopper"),
                physics_model: String::from("legacy"),
                mesh_asset: String::new(),
            },
            SceneEntity {
                id: 2,
                name: String::from("Pit_Floodlight"),
                kind: EntityKind::PointLight,
                visible: true,
                locked: false,
                position: [121.0, 3.6, -4.0],
                rotation_deg: [0.0, 0.0, 0.0],
                scale: [0.45, 0.45, 0.45],
                color: [1.0, 0.88, 0.65, 1.0],
                roughness: 0.2,
                metallic: 0.0,
                emissive: [2.2, 1.8, 1.1],
                light_radius: 18.0,
                light_intensity: 3.2,
                vehicle_id: String::new(),
                physics_model: String::new(),
                mesh_asset: String::new(),
            },
            SceneEntity {
                id: 3,
                name: String::from("Trackside_Crate"),
                kind: EntityKind::PropBox,
                visible: true,
                locked: false,
                position: [129.5, 0.65, -8.0],
                rotation_deg: [0.0, 18.0, 0.0],
                scale: [1.4, 1.3, 1.4],
                color: [0.86, 0.48, 0.14, 1.0],
                roughness: 0.65,
                metallic: 0.1,
                emissive: [0.0; 3],
                light_radius: 0.0,
                light_intensity: 0.0,
                vehicle_id: String::new(),
                physics_model: String::new(),
                mesh_asset: String::new(),
            },
            SceneEntity {
                id: 4,
                name: String::from("Trackside_Beacon"),
                kind: EntityKind::PropSphere,
                visible: true,
                locked: false,
                position: [120.5, 0.75, -10.5],
                rotation_deg: [0.0, 0.0, 0.0],
                scale: [1.1, 1.1, 1.1],
                color: [0.16, 0.72, 0.94, 1.0],
                roughness: 0.22,
                metallic: 0.35,
                emissive: [0.12, 0.45, 0.65],
                light_radius: 0.0,
                light_intensity: 0.0,
                vehicle_id: String::new(),
                physics_model: String::new(),
                mesh_asset: String::new(),
            },
            SceneEntity {
                id: 5,
                name: String::from("Barrier_Wall"),
                kind: EntityKind::ColliderWall,
                visible: true,
                locked: false,
                position: [131.5, 0.8, -16.0],
                rotation_deg: [0.0, 0.0, 0.0],
                scale: [1.2, 1.6, 5.0],
                color: [0.62, 0.64, 0.67, 1.0],
                roughness: 0.82,
                metallic: 0.05,
                emissive: [0.0; 3],
                light_radius: 0.0,
                light_intensity: 0.0,
                vehicle_id: String::new(),
                physics_model: String::new(),
                mesh_asset: String::new(),
            },
        ];
        Self {
            name: String::from("Oval Circuit Starter"),
            quality_tier: String::from("high"),
            world_preset: default_world_preset(),
            world_json: None,
            next_id: 6,
            entities,
        }
    }

    pub fn find(&self, id: u32) -> Option<&SceneEntity> {
        self.entities.iter().find(|e| e.id == id)
    }

    pub fn find_mut(&mut self, id: u32) -> Option<&mut SceneEntity> {
        self.entities.iter_mut().find(|e| e.id == id)
    }

    pub fn allocate_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }
}

/// Top-level `p3ge.project.json` manifest shared by Editor OPFS persistence & Phase 8 Static Exporter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub schema_version: u32,
    pub engine_version: String,
    pub project_name: String,
    pub startup_scene: SceneDocument,
    pub assets: Vec<String>,
}

impl ProjectManifest {
    pub fn new(project_name: &str) -> Self {
        Self {
            schema_version: 1,
            engine_version: String::from(env!("CARGO_PKG_VERSION")),
            project_name: String::from(project_name),
            startup_scene: SceneDocument::starter_scene(),
            assets: vec![
                String::from("assets/chopper.glb"),
                String::from("assets/atv.glb"),
            ],
        }
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(raw: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(raw)
    }
}
