//! P3GE Phase 7 Browser-Native Visual Editor Core (`p3ge-editor`).
//!
//! Strictly MIT-licensed and completely decoupled from runtime crates (runtime crates never
//! depend on `p3ge-editor`). Owns `ProjectManifest`, `SceneDocument`, `UndoStack`, 3D ray picking,
//! RGB transform gizmos, Play/Stop snapshot restoration, and structured console logging.

pub mod document;
pub mod exporter;
pub mod history;
pub mod picking;

pub use document::{EntityKind, ProjectManifest, SceneDocument, SceneEntity};
pub use exporter::{build_zip_archive, generate_exported_index_html};
pub use history::{EditorCommand, UndoStack};
pub use picking::{pick_entity, push_gizmo_draws, ray_aabb_hit, screen_to_ray, GizmoMode, Ray};

use p3ge_math::{Mat4, Vec3};
use p3ge_renderer::environment::GpuPointLight;
use p3ge_renderer::{ExtraDraw, ExtraShape};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsoleEntry {
    pub level: String,
    pub category: String,
    pub message: String,
}

/// Complete authoring session state for P3GE Browser Editor.
pub struct EditorSession {
    pub manifest: ProjectManifest,
    pub history: UndoStack,
    pub selected_id: Option<u32>,
    pub gizmo_mode: GizmoMode,
    pub playing: bool,
    pub show_gizmos: bool,
    pub show_physics_debug: bool,
    pre_play_snapshot: Option<SceneDocument>,
    pub console: Vec<ConsoleEntry>,
}

impl Default for EditorSession {
    fn default() -> Self {
        Self::new("P3GE Starter Project")
    }
}

impl EditorSession {
    pub fn new(project_name: &str) -> Self {
        let manifest = ProjectManifest::new(project_name);
        let first_id = manifest.startup_scene.entities.first().map(|e| e.id);
        let mut s = Self {
            manifest,
            history: UndoStack::new(128),
            selected_id: first_id,
            gizmo_mode: GizmoMode::Translate,
            playing: false,
            show_gizmos: true,
            show_physics_debug: false,
            pre_play_snapshot: None,
            console: Vec::new(),
        };
        s.log("info", "Editor", "P3GE Browser Editor initialized (strict MIT core)");
        s
    }

    pub fn doc(&self) -> &SceneDocument {
        &self.manifest.startup_scene
    }

    pub fn doc_mut(&mut self) -> &mut SceneDocument {
        &mut self.manifest.startup_scene
    }

    pub fn log(&mut self, level: &str, category: &str, message: impl Into<String>) {
        self.console.push(ConsoleEntry {
            level: String::from(level),
            category: String::from(category),
            message: message.into(),
        });
        if self.console.len() > 200 {
            self.console.remove(0);
        }
    }

    pub fn clear_console(&mut self) {
        self.console.clear();
    }

    /// Creates a new entity near `spawn_pos` through the Undo/Redo stack.
    pub fn create_entity(&mut self, kind: EntityKind, spawn_pos: [f32; 3]) -> u32 {
        let id = self.manifest.startup_scene.allocate_id();
        let (name, scale, color, emissive, lr, li) = match kind {
            EntityKind::PropBox => (
                format!("Box_{id}"),
                [1.4, 1.4, 1.4],
                [0.82, 0.50, 0.16, 1.0],
                [0.0; 3],
                0.0,
                0.0,
            ),
            EntityKind::PropSphere => (
                format!("Sphere_{id}"),
                [1.2, 1.2, 1.2],
                [0.18, 0.72, 0.90, 1.0],
                [0.0; 3],
                0.0,
                0.0,
            ),
            EntityKind::PointLight => (
                format!("Light_{id}"),
                [0.45, 0.45, 0.45],
                [1.0, 0.92, 0.72, 1.0],
                [2.2, 1.9, 1.2],
                16.0,
                3.0,
            ),
            EntityKind::ColliderWall => (
                format!("Wall_{id}"),
                [1.2, 1.8, 4.5],
                [0.58, 0.60, 0.64, 1.0],
                [0.0; 3],
                0.0,
                0.0,
            ),
            EntityKind::ColliderCurb => (
                format!("Curb_{id}"),
                [3.0, 0.18, 6.0],
                [0.54, 0.54, 0.52, 1.0],
                [0.0; 3],
                0.0,
                0.0,
            ),
            EntityKind::Vehicle => (
                format!("Vehicle_{id}"),
                [1.0, 1.0, 1.0],
                [0.85, 0.18, 0.15, 1.0],
                [0.0; 3],
                0.0,
                0.0,
            ),
            EntityKind::StaticMesh => (
                format!("StaticMesh_{id}"),
                [1.0, 1.0, 1.0],
                [0.82, 0.84, 0.88, 1.0],
                [0.0; 3],
                0.0,
                0.0,
            ),
            EntityKind::TriggerVolume => (
                format!("Trigger_{id}"),
                [3.0, 2.2, 3.0],
                [0.18, 0.90, 0.52, 0.45],
                [0.08, 0.45, 0.24],
                0.0,
                0.0,
            ),
            EntityKind::SpawnPoint => (
                format!("Spawn_{id}"),
                [0.9, 1.8, 0.9],
                [0.14, 0.84, 0.98, 0.85],
                [0.08, 0.52, 0.72],
                0.0,
                0.0,
            ),
        };
        let entity = SceneEntity {
            id,
            name: name.clone(),
            kind,
            visible: true,
            locked: false,
            position: [spawn_pos[0], spawn_pos[1].max(scale[1] * 0.5), spawn_pos[2]],
            rotation_deg: [0.0, 0.0, 0.0],
            scale,
            color,
            roughness: 0.45,
            metallic: 0.15,
            emissive,
            light_radius: lr,
            light_intensity: li,
            vehicle_id: if kind == EntityKind::Vehicle {
                String::from("chopper")
            } else {
                String::new()
            },
            physics_model: if kind == EntityKind::Vehicle {
                String::from("legacy")
            } else {
                String::new()
            },
            mesh_asset: String::new(),
        };
        self.history
            .execute(&mut self.manifest.startup_scene, EditorCommand::Create { entity });
        self.selected_id = Some(id);
        self.log("info", "Hierarchy", format!("Created {name} (#{id})"));
        id
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selected_id else {
            return false;
        };
        let Some(index) = self.manifest.startup_scene.entities.iter().position(|e| e.id == id) else {
            return false;
        };
        let entity = self.manifest.startup_scene.entities[index].clone();
        if entity.kind == EntityKind::Vehicle {
            self.log("warn", "Hierarchy", "Primary player vehicle cannot be deleted");
            return false;
        }
        let name = entity.name.clone();
        self.history.execute(
            &mut self.manifest.startup_scene,
            EditorCommand::Delete { index, entity },
        );
        self.selected_id = self.manifest.startup_scene.entities.first().map(|e| e.id);
        self.log("info", "Hierarchy", format!("Deleted {name} (#{id})"));
        true
    }

    pub fn duplicate_selected(&mut self) -> Option<u32> {
        let id = self.selected_id?;
        let mut copy = self.manifest.startup_scene.find(id)?.clone();
        if copy.kind == EntityKind::Vehicle {
            return None;
        }
        let new_id = self.manifest.startup_scene.allocate_id();
        copy.id = new_id;
        copy.name = format!("{}_Copy", copy.name);
        copy.position[0] += 2.0;
        self.history.execute(
            &mut self.manifest.startup_scene,
            EditorCommand::Create { entity: copy },
        );
        self.selected_id = Some(new_id);
        self.log("info", "Hierarchy", format!("Duplicated entity #{id} -> #{new_id}"));
        Some(new_id)
    }

    pub fn update_entity(&mut self, updated: SceneEntity) -> bool {
        let Some(before) = self.manifest.startup_scene.find(updated.id).cloned() else {
            return false;
        };
        if before == updated {
            return false;
        }
        self.history.execute(
            &mut self.manifest.startup_scene,
            EditorCommand::Update {
                before,
                after: updated,
            },
        );
        true
    }

    pub fn undo(&mut self) -> bool {
        let ok = self.history.undo(&mut self.manifest.startup_scene);
        if ok {
            self.log("info", "History", "Undo");
        }
        ok
    }

    pub fn redo(&mut self) -> bool {
        let ok = self.history.redo(&mut self.manifest.startup_scene);
        if ok {
            self.log("info", "History", "Redo");
        }
        ok
    }

    /// Enters Play mode, snapshotting the authored `SceneDocument` for clean restoration on Stop.
    pub fn enter_play(&mut self) -> bool {
        if self.playing {
            return false;
        }
        self.pre_play_snapshot = Some(self.manifest.startup_scene.clone());
        self.playing = true;
        self.log("info", "Viewport", "Entered Play mode (pre-play snapshot saved)");
        true
    }

    /// Exits Play mode and restores the exact pre-play `SceneDocument`.
    pub fn exit_play(&mut self) -> bool {
        if !self.playing {
            return false;
        }
        if let Some(snap) = self.pre_play_snapshot.take() {
            self.manifest.startup_scene = snap;
        }
        self.playing = false;
        self.log("info", "Viewport", "Stopped Play mode (scene restored)");
        true
    }

    pub fn player_vehicle_entity(&self) -> Option<&SceneEntity> {
        self.manifest
            .startup_scene
            .entities
            .iter()
            .find(|e| e.kind == EntityKind::Vehicle)
    }

    /// Builds GPU primitive draws for all authored non-vehicle entities, gizmos, and physics debug overlays.
    pub fn build_viewport_draws(&self, out: &mut Vec<ExtraDraw>) {
        for e in &self.manifest.startup_scene.entities {
            if !e.visible || e.kind == EntityKind::Vehicle {
                continue;
            }
            if e.kind == EntityKind::StaticMesh {
                // Static GLB geometry is packed directly into the GPU environment buffer; draw a subtle proxy only when selected.
                if self.selected_id == Some(e.id) {
                    out.push(ExtraDraw {
                        shape: ExtraShape::Box,
                        model: e.model_matrix(),
                        color: [0.28, 0.85, 1.0, 0.35],
                        roughness: 0.4,
                        emissive: [0.1, 0.4, 0.6],
                    });
                }
                continue;
            }
            if matches!(e.kind, EntityKind::TriggerVolume | EntityKind::SpawnPoint)
                && self.playing
                && !self.show_physics_debug
            {
                continue;
            }
            let shape = match e.kind {
                EntityKind::PropSphere | EntityKind::PointLight => ExtraShape::Sphere,
                _ => ExtraShape::Box,
            };
            out.push(ExtraDraw {
                shape,
                model: e.model_matrix(),
                color: e.color,
                roughness: e.roughness,
                emissive: e.emissive,
            });

            if self.show_physics_debug
                && matches!(e.kind, EntityKind::ColliderWall | EntityKind::ColliderCurb)
            {
                let c = Vec3::from_array(e.position) + Vec3::new(0.0, e.scale[1] * 0.5 + 0.12, 0.0);
                out.push(ExtraDraw {
                    shape: ExtraShape::Box,
                    model: Mat4::from_translation(c)
                        * Mat4::from_scale(Vec3::new(e.scale[0] + 0.12, 0.08, e.scale[2] + 0.12)),
                    color: [0.98, 0.35, 0.15, 1.0],
                    roughness: 0.3,
                    emissive: [1.4, 0.35, 0.1],
                });
            }
        }

        if !self.playing && self.show_gizmos {
            if let Some(sel_id) = self.selected_id {
                if let Some(sel) = self.manifest.startup_scene.find(sel_id) {
                    push_gizmo_draws(sel, self.gizmo_mode, out);
                }
            }
        }
    }

    /// Collects all visible `PointLight` entities for `p3ge-renderer`.
    pub fn collect_point_lights(&self, out: &mut Vec<GpuPointLight>) {
        for e in &self.manifest.startup_scene.entities {
            if !e.visible || e.kind != EntityKind::PointLight || e.light_radius <= 0.01 {
                continue;
            }
            out.push(GpuPointLight::new(
                Vec3::from_array(e.position),
                e.light_radius,
                [e.color[0], e.color[1], e.color[2]],
                e.light_intensity,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_and_play_stop_snapshot_restore_work() {
        let mut ed = EditorSession::new("Test Project");
        let base_count = ed.doc().entities.len();

        let id = ed.create_entity(EntityKind::PropBox, [10.0, 0.0, -5.0]);
        assert_eq!(ed.doc().entities.len(), base_count + 1);
        assert!(ed.history.can_undo());

        let mut e = ed.doc().find(id).unwrap().clone();
        e.position[0] = 22.0;
        assert!(ed.update_entity(e));
        assert!((ed.doc().find(id).unwrap().position[0] - 22.0).abs() < 1e-5);

        assert!(ed.undo());
        assert!((ed.doc().find(id).unwrap().position[0] - 10.0).abs() < 1e-5);
        assert!(ed.redo());
        assert!((ed.doc().find(id).unwrap().position[0] - 22.0).abs() < 1e-5);

        // Enter Play, mutate scene, Stop -> restored cleanly
        assert!(ed.enter_play());
        ed.doc_mut().find_mut(id).unwrap().position[0] = 99.0;
        assert!(ed.exit_play());
        assert!((ed.doc().find(id).unwrap().position[0] - 22.0).abs() < 1e-5);
    }

    #[test]
    fn ray_picking_hits_entity_and_manifest_roundtrips_json() {
        let ed = EditorSession::new("Roundtrip");
        let ray = Ray {
            origin: Vec3::new(129.5, 0.65, -2.0),
            dir: Vec3::new(0.0, 0.0, -1.0),
        };
        // Entity #3 is Trackside_Crate at (129.5, 0.65, -8.0)
        assert_eq!(pick_entity(ed.doc(), ray), Some(3));

        let json = ed.manifest.to_json_pretty().expect("serialize manifest");
        let parsed = ProjectManifest::from_json(&json).expect("deserialize manifest");
        assert_eq!(parsed, ed.manifest);
    }
}
