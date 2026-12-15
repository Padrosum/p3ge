//! General-purpose glTF animation state machine with crossfading and spring-damper secondary motion.

use crate::clip::sample_channel;
use p3ge_assets::AnimationClipAsset;
use p3ge_math::Vec3;
use p3ge_scene::{NodeId, SceneGraph};

/// Second-order spring-damper for procedural secondary motion (head inertia, antennas, suspension).
#[derive(Debug, Clone, Copy)]
pub struct SpringVec3 {
    pub value: Vec3,
    pub velocity: Vec3,
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringVec3 {
    pub fn new(initial: Vec3, stiffness: f32, damping: f32) -> Self {
        Self {
            value: initial,
            velocity: Vec3::ZERO,
            stiffness: stiffness.max(1.0),
            damping: damping.max(0.1),
        }
    }

    /// Advances the spring toward `target` over `dt` seconds.
    pub fn step(&mut self, dt: f32, target: Vec3) -> Vec3 {
        let dt = dt.clamp(0.0, 0.05);
        let force = (target - self.value) * self.stiffness - self.velocity * self.damping;
        self.velocity += force * dt;
        self.value += self.velocity * dt;
        self.value
    }
}

/// One named state inside an [`AnimationStateMachine`].
#[derive(Debug, Clone)]
pub struct AnimationState {
    pub name: String,
    pub clip: AnimationClipAsset,
    pub looping: bool,
    pub speed: f32,
}

/// Crossfading skeletal/node animation state machine for characters, props, and vehicles.
#[derive(Debug, Default, Clone)]
pub struct AnimationStateMachine {
    states: Vec<AnimationState>,
    current_idx: Option<usize>,
    current_time: f32,
    prev_idx: Option<usize>,
    prev_time: f32,
    blend_elapsed: f32,
    blend_duration: f32,
}

impl AnimationStateMachine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_state(
        &mut self,
        name: impl Into<String>,
        clip: AnimationClipAsset,
        looping: bool,
        speed: f32,
    ) -> usize {
        let idx = self.states.len();
        self.states.push(AnimationState {
            name: name.into(),
            clip,
            looping,
            speed,
        });
        if self.current_idx.is_none() {
            self.current_idx = Some(idx);
        }
        idx
    }

    pub fn current_state_name(&self) -> Option<&str> {
        self.current_idx
            .and_then(|i| self.states.get(i))
            .map(|s| s.name.as_str())
    }

    pub fn is_crossfading(&self) -> bool {
        self.prev_idx.is_some() && self.blend_duration > 0.0 && self.blend_elapsed < self.blend_duration
    }

    /// Transitions to `state_name` over `crossfade_sec` seconds.
    pub fn play(&mut self, state_name: &str, crossfade_sec: f32) -> bool {
        let Some(target_idx) = self.states.iter().position(|s| s.name == state_name) else {
            return false;
        };
        if self.current_idx == Some(target_idx) {
            return true;
        }
        if crossfade_sec > 1e-4 && self.current_idx.is_some() {
            self.prev_idx = self.current_idx;
            self.prev_time = self.current_time;
            self.blend_elapsed = 0.0;
            self.blend_duration = crossfade_sec;
        } else {
            self.prev_idx = None;
            self.blend_elapsed = 0.0;
            self.blend_duration = 0.0;
        }
        self.current_idx = Some(target_idx);
        self.current_time = 0.0;
        true
    }

    fn eval_state_time(state: &AnimationState, raw_t: f32) -> f32 {
        let dur = state.clip.duration_sec;
        if dur <= 1e-6 {
            return 0.0;
        }
        if state.looping {
            raw_t.rem_euclid(dur)
        } else {
            raw_t.clamp(0.0, dur)
        }
    }

    fn apply_blended_clip(
        clip: &AnimationClipAsset,
        time_sec: f32,
        weight: f32,
        graph: &mut SceneGraph,
    ) {
        for ch in &clip.channels {
            let Some(val) = sample_channel(ch, time_sec) else {
                continue;
            };
            let Some(node) = graph.get_mut(NodeId(ch.target_node)) else {
                continue;
            };
            match val {
                crate::clip::SampledValue::Translation(v) => {
                    node.local.translation = node.local.translation.lerp(v, weight);
                }
                crate::clip::SampledValue::Rotation(q) => {
                    let dot = node.local.rotation.dot(q);
                    let target = if dot < 0.0 { -q } else { q };
                    node.local.rotation = node.local.rotation.slerp(target, weight).normalize();
                }
                crate::clip::SampledValue::Scale(s) => {
                    node.local.scale = node.local.scale.lerp(s, weight);
                }
            }
        }
    }

    /// Advances active (and fading-out) clips and updates `graph` world transforms.
    pub fn update(&mut self, dt: f32, graph: &mut SceneGraph) {
        let dt = dt.max(0.0);
        let Some(cur_i) = self.current_idx else {
            return;
        };
        self.current_time += dt * self.states[cur_i].speed;

        if let Some(prev_i) = self.prev_idx {
            self.prev_time += dt * self.states[prev_i].speed;
            self.blend_elapsed += dt;
            let alpha = (self.blend_elapsed / self.blend_duration.max(1e-5)).clamp(0.0, 1.0);

            let prev_t = Self::eval_state_time(&self.states[prev_i], self.prev_time);
            let cur_t = Self::eval_state_time(&self.states[cur_i], self.current_time);
            Self::apply_blended_clip(&self.states[prev_i].clip, prev_t, 1.0, graph);
            Self::apply_blended_clip(&self.states[cur_i].clip, cur_t, alpha, graph);

            if alpha >= 1.0 {
                self.prev_idx = None;
            }
        } else {
            let cur_t = Self::eval_state_time(&self.states[cur_i], self.current_time);
            Self::apply_blended_clip(&self.states[cur_i].clip, cur_t, 1.0, graph);
        }

        graph.update_world_transforms();
    }
}
