//! GLB cutscene player with animated embedded camera and timed subtitles (`engine/scene/cutscene.js`).

use crate::clip::apply_clip_to_graph;
use p3ge_assets::LoadedGlb;
use p3ge_math::{Quat, Vec3};
use p3ge_scene::{NodeId, SceneGraph, Transform};

/// One timed subtitle entry `[time_sec, speaker, text]`.
#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleLine {
    pub time_sec: f32,
    pub speaker: String,
    pub text: String,
}

/// Camera pose produced by an active cutscene frame.
#[derive(Debug, Clone, Copy)]
pub struct CutsceneCameraFrame {
    pub position: Vec3,
    pub rotation: Quat,
    pub target: Vec3,
    pub fov_y_rad: f32,
}

/// Output from one [`CutscenePlayer::update`] step.
#[derive(Debug, Clone)]
pub struct CutsceneStepResult {
    pub active: bool,
    pub camera: Option<CutsceneCameraFrame>,
    pub triggered_subtitle: Option<SubtitleLine>,
    /// Set to `Some(fov_y_rad)` on the frame the cutscene ends so caller restores gameplay FOV.
    pub restore_fov_y_rad: Option<f32>,
}

/// Self-contained GLB cutscene playback engine matching `engine/scene/cutscene.js`.
#[derive(Debug, Clone, Default)]
pub struct CutscenePlayer {
    pub active: bool,
    pub time: f32,
    pub duration: f32,
    tail: f32,
    prev_fov_y_rad: f32,
    cam_node: Option<NodeId>,
    cam_fov_y_rad: f32,
    lines: Vec<SubtitleLine>,
    last_line_idx: Option<usize>,
    asset: Option<LoadedGlb>,
    pub graph: SceneGraph,
}

impl CutscenePlayer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts playing all clips in `asset` once (clamped at finish), tracking its first camera.
    pub fn start(
        &mut self,
        asset: LoadedGlb,
        placement: Transform,
        lines: Vec<SubtitleLine>,
        tail_sec: f32,
        prev_fov_y_rad: f32,
    ) {
        let mut graph = SceneGraph::from_glb(&asset);
        graph.set_root_transform(placement);
        graph.update_world_transforms();

        let duration = asset
            .animation_clips
            .iter()
            .map(|c| c.duration_sec)
            .fold(0.0_f32, f32::max);

        let (cam_node, cam_fov_y_rad) = asset
            .cameras
            .first()
            .map(|c| (Some(NodeId(c.node_index)), c.fov_y_rad))
            .unwrap_or((None, prev_fov_y_rad));

        self.asset = Some(asset);
        self.graph = graph;
        self.active = true;
        self.time = 0.0;
        self.duration = duration;
        self.tail = tail_sec.max(0.0);
        self.prev_fov_y_rad = prev_fov_y_rad;
        self.cam_node = cam_node;
        self.cam_fov_y_rad = cam_fov_y_rad;
        self.lines = lines;
        self.last_line_idx = None;
    }

    /// Advances cutscene time by `dt`; auto-stops after `duration + tail`.
    pub fn update(&mut self, dt: f32) -> CutsceneStepResult {
        if !self.active {
            return CutsceneStepResult {
                active: false,
                camera: None,
                triggered_subtitle: None,
                restore_fov_y_rad: None,
            };
        }

        self.time += dt;
        if let Some(asset) = &self.asset {
            for clip in &asset.animation_clips {
                apply_clip_to_graph(clip, self.time, false, &mut self.graph);
            }
        }
        self.graph.update_world_transforms();

        let camera = self.cam_node.and_then(|cid| {
            let world = self.graph.get(cid)?.world;
            let (_, rot, pos) = world.to_scale_rotation_translation();
            let rot = rot.normalize();
            let fwd = rot * Vec3::NEG_Z;
            Some(CutsceneCameraFrame {
                position: pos,
                rotation: rot,
                target: pos + fwd * 4.0,
                fov_y_rad: self.cam_fov_y_rad,
            })
        });

        let line_idx = self.lines.iter().rposition(|l| self.time >= l.time_sec);
        let triggered_subtitle = if line_idx != self.last_line_idx {
            self.last_line_idx = line_idx;
            line_idx.and_then(|i| self.lines.get(i).cloned())
        } else {
            None
        };

        if self.time > self.duration + self.tail {
            let restore = self.stop();
            return CutsceneStepResult {
                active: false,
                camera: None,
                triggered_subtitle,
                restore_fov_y_rad: restore,
            };
        }

        CutsceneStepResult {
            active: true,
            camera,
            triggered_subtitle,
            restore_fov_y_rad: None,
        }
    }

    /// Stops/skips the cutscene immediately and returns the caller's saved FOV to restore.
    pub fn stop(&mut self) -> Option<f32> {
        if !self.active {
            return None;
        }
        self.active = false;
        self.asset = None;
        Some(self.prev_fov_y_rad)
    }
}
