//! glTF keyframe sampler, additive clip precomputation, and P3GE [`RiderAnimator`].

use p3ge_assets::{
    AnimationChannel, AnimationClipAsset, ChannelValues, KeyInterpolation, LoadedGlb,
};
use p3ge_math::{Quat, Vec3};
use p3ge_scene::{NodeId, SceneGraph};
use p3ge_vehicle::RiderBlendWeights;
use std::collections::HashMap;

/// Sampled property value from an [`AnimationChannel`].
#[derive(Debug, Clone, Copy)]
pub enum SampledValue {
    Translation(Vec3),
    Rotation(Quat),
    Scale(Vec3),
}

fn find_keyframe(times: &[f32], t: f32) -> (usize, usize, f32) {
    if times.len() <= 1 || t <= times[0] {
        return (0, 0, 0.0);
    }
    let last = times.len() - 1;
    if t >= times[last] {
        return (last, last, 0.0);
    }
    let mut lo = 0usize;
    let mut hi = last;
    while hi - lo > 1 {
        let mid = (lo + hi) >> 1;
        if times[mid] <= t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let span = (times[hi] - times[lo]).max(1e-7);
    let alpha = ((t - times[lo]) / span).clamp(0.0, 1.0);
    (lo, hi, alpha)
}

/// Evaluates one glTF animation channel at time `t` (seconds).
pub fn sample_channel(ch: &AnimationChannel, t: f32) -> Option<SampledValue> {
    if ch.times.is_empty() {
        return None;
    }
    let (i0, i1, alpha) = find_keyframe(&ch.times, t);
    let dt = if i1 > i0 {
        ch.times[i1] - ch.times[i0]
    } else {
        0.0
    };
    let step = ch.interpolation == KeyInterpolation::Step || i0 == i1;

    match &ch.values {
        ChannelValues::Translation(vals) => {
            let v = match ch.interpolation {
                KeyInterpolation::CubicSpline if vals.len() >= (i1 + 1) * 3 => {
                    let v0 = vals[i0 * 3 + 1];
                    let b0 = vals[i0 * 3 + 2];
                    let a1 = vals[i1 * 3];
                    let v1 = vals[i1 * 3 + 1];
                    cubic_vec3(v0, b0, a1, v1, dt, alpha)
                }
                _ => {
                    let v0 = *vals.get(i0)?;
                    if step {
                        v0
                    } else {
                        let v1 = *vals.get(i1).unwrap_or(&v0);
                        v0.lerp(v1, alpha)
                    }
                }
            };
            Some(SampledValue::Translation(v))
        }
        ChannelValues::Scale(vals) => {
            let v = match ch.interpolation {
                KeyInterpolation::CubicSpline if vals.len() >= (i1 + 1) * 3 => {
                    let v0 = vals[i0 * 3 + 1];
                    let b0 = vals[i0 * 3 + 2];
                    let a1 = vals[i1 * 3];
                    let v1 = vals[i1 * 3 + 1];
                    cubic_vec3(v0, b0, a1, v1, dt, alpha)
                }
                _ => {
                    let v0 = *vals.get(i0)?;
                    if step {
                        v0
                    } else {
                        let v1 = *vals.get(i1).unwrap_or(&v0);
                        v0.lerp(v1, alpha)
                    }
                }
            };
            Some(SampledValue::Scale(v))
        }
        ChannelValues::Rotation(vals) => {
            let q = match ch.interpolation {
                KeyInterpolation::CubicSpline if vals.len() >= (i1 + 1) * 3 => {
                    let v0 = vals[i0 * 3 + 1];
                    let v1 = vals[i1 * 3 + 1];
                    shortest_slerp(v0, v1, alpha)
                }
                _ => {
                    let q0 = *vals.get(i0)?;
                    if step {
                        q0
                    } else {
                        let q1 = *vals.get(i1).unwrap_or(&q0);
                        shortest_slerp(q0, q1, alpha)
                    }
                }
            };
            Some(SampledValue::Rotation(q.normalize()))
        }
    }
}

fn cubic_vec3(v0: Vec3, b0: Vec3, a1: Vec3, v1: Vec3, dt: f32, s: f32) -> Vec3 {
    let s2 = s * s;
    let s3 = s2 * s;
    let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
    let h10 = s3 - 2.0 * s2 + s;
    let h01 = -2.0 * s3 + 3.0 * s2;
    let h11 = s3 - s2;
    v0 * h00 + b0 * (dt * h10) + v1 * h01 + a1 * (dt * h11)
}

#[inline]
fn shortest_slerp(a: Quat, b: Quat, t: f32) -> Quat {
    let b2 = if a.dot(b) < 0.0 { -b } else { b };
    a.slerp(b2, t).normalize()
}

/// Applies an absolute glTF clip at `time_sec` (looping or clamped) directly onto a [`SceneGraph`].
pub fn apply_clip_to_graph(
    clip: &AnimationClipAsset,
    time_sec: f32,
    looping: bool,
    graph: &mut SceneGraph,
) {
    let t = if clip.duration_sec <= 1e-6 {
        0.0
    } else if looping {
        time_sec.rem_euclid(clip.duration_sec)
    } else {
        time_sec.clamp(0.0, clip.duration_sec)
    };

    for ch in &clip.channels {
        let Some(val) = sample_channel(ch, t) else {
            continue;
        };
        if let Some(node) = graph.get_mut(NodeId(ch.target_node)) {
            match val {
                SampledValue::Translation(v) => node.local.translation = v,
                SampledValue::Rotation(q) => node.local.rotation = q,
                SampledValue::Scale(s) => node.local.scale = s,
            }
        }
    }
}

/// One precomputed additive pose delta channel relative to a reference clip frame 0.
#[derive(Debug, Clone)]
struct AdditiveChannel {
    target_node: usize,
    clip_ch: AnimationChannel,
    ref_translation: Option<Vec3>,
    ref_rotation_inv: Option<Quat>,
    ref_scale: Option<Vec3>,
}

/// Precomputed additive layer matching Three.js `AnimationUtils.makeClipAdditive(clip, 0, ref)`.
#[derive(Debug, Clone)]
struct AdditiveLayer {
    duration_sec: f32,
    channels: Vec<AdditiveChannel>,
}

impl AdditiveLayer {
    fn from_clip(clip: &AnimationClipAsset, reference: &AnimationClipAsset) -> Self {
        let mut ref_t: HashMap<usize, Vec3> = HashMap::new();
        let mut ref_q: HashMap<usize, Quat> = HashMap::new();
        let mut ref_s: HashMap<usize, Vec3> = HashMap::new();

        for ch in &reference.channels {
            if let Some(val) = sample_channel(ch, 0.0) {
                match val {
                    SampledValue::Translation(v) => {
                        ref_t.insert(ch.target_node, v);
                    }
                    SampledValue::Rotation(q) => {
                        ref_q.insert(ch.target_node, q);
                    }
                    SampledValue::Scale(s) => {
                        ref_s.insert(ch.target_node, s);
                    }
                }
            }
        }

        let channels = clip
            .channels
            .iter()
            .map(|ch| {
                let n = ch.target_node;
                AdditiveChannel {
                    target_node: n,
                    clip_ch: ch.clone(),
                    ref_translation: ref_t.get(&n).copied(),
                    ref_rotation_inv: ref_q.get(&n).map(|q| q.inverse()),
                    ref_scale: ref_s.get(&n).copied(),
                }
            })
            .collect();

        Self {
            duration_sec: clip.duration_sec,
            channels,
        }
    }

    fn accumulate(&self, time_sec: f32, weight: f32, graph: &mut SceneGraph) {
        if weight <= 1e-4 {
            return;
        }
        let w = weight.clamp(0.0, 1.0);
        let t = if self.duration_sec <= 1e-6 {
            0.0
        } else {
            time_sec.rem_euclid(self.duration_sec)
        };

        for ach in &self.channels {
            let Some(val) = sample_channel(&ach.clip_ch, t) else {
                continue;
            };
            let Some(node) = graph.get_mut(NodeId(ach.target_node)) else {
                continue;
            };
            match val {
                SampledValue::Translation(v) => {
                    let base = ach.ref_translation.unwrap_or(node.base_local.translation);
                    node.local.translation += (v - base) * w;
                }
                SampledValue::Rotation(q) => {
                    let ref_inv = ach
                        .ref_rotation_inv
                        .unwrap_or_else(|| node.base_local.rotation.inverse());
                    let delta = (ref_inv * q).normalize();
                    let weighted = shortest_slerp(Quat::IDENTITY, delta, w);
                    node.local.rotation = (node.local.rotation * weighted).normalize();
                }
                SampledValue::Scale(s) => {
                    let base = ach.ref_scale.unwrap_or(node.base_local.scale);
                    node.local.scale += (s - base) * w;
                }
            }
        }
    }
}

/// Blends the P3GE Blender rider `Ride` base clip with up to 7 additive pose layers
/// (`Steer_L`, `Steer_R`, `Lean_L`, `Lean_R`, `Tuck`, `FootDown_L`, `Wheelie`).
#[derive(Debug, Clone)]
pub struct RiderAnimator {
    ride: AnimationClipAsset,
    steer_l: Option<AdditiveLayer>,
    steer_r: Option<AdditiveLayer>,
    lean_l: Option<AdditiveLayer>,
    lean_r: Option<AdditiveLayer>,
    tuck: Option<AdditiveLayer>,
    foot_down_l: Option<AdditiveLayer>,
    wheelie: Option<AdditiveLayer>,
    pub time: f32,
}

impl RiderAnimator {
    /// Builds a [`RiderAnimator`] from a loaded vehicle GLB if it contains a `Ride` clip.
    pub fn from_glb(asset: &LoadedGlb) -> Option<Self> {
        let find = |name: &str| asset.animation_clips.iter().find(|c| c.name == name);
        let ride = find("Ride")?.clone();
        let make = |name: &str| find(name).map(|c| AdditiveLayer::from_clip(c, &ride));
        Some(Self {
            steer_l: make("Steer_L"),
            steer_r: make("Steer_R"),
            lean_l: make("Lean_L"),
            lean_r: make("Lean_R"),
            tuck: make("Tuck"),
            foot_down_l: make("FootDown_L"),
            wheelie: make("Wheelie"),
            ride,
            time: 0.0,
        })
    }

    /// Number of bound additive layers (out of the 7 P3GE Blender standard layers).
    pub fn active_layer_count(&self) -> usize {
        [
            self.steer_l.is_some(),
            self.steer_r.is_some(),
            self.lean_l.is_some(),
            self.lean_r.is_some(),
            self.tuck.is_some(),
            self.foot_down_l.is_some(),
            self.wheelie.is_some(),
        ]
        .into_iter()
        .filter(|&b| b)
        .count()
    }

    /// Evaluates `Ride` + 7 additive pose layers into `graph` matching `engine/vehicle/vehicle.js`.
    pub fn update(
        &mut self,
        dt: f32,
        speed_mps: f32,
        weights: &RiderBlendWeights,
        graph: &mut SceneGraph,
    ) {
        let rate = 0.6 + (speed_mps.abs() / 30.0).min(1.0);
        self.time += dt * rate;

        apply_clip_to_graph(&self.ride, self.time, true, graph);

        let pairs = [
            (&self.steer_l, weights.steer_l),
            (&self.steer_r, weights.steer_r),
            (&self.lean_l, weights.lean_l),
            (&self.lean_r, weights.lean_r),
            (&self.tuck, weights.tuck),
            (&self.foot_down_l, weights.foot_down_l),
            (&self.wheelie, weights.wheelie),
        ];
        for (layer, w) in pairs {
            if let Some(l) = layer {
                l.accumulate(self.time, w as f32, graph);
            }
        }
        // Subtle procedural breathing & speed vibration on Head/Neck if present
        if let Some(head_id) = graph.find_by_name("Head") {
            if let Some(node) = graph.get_mut(head_id) {
                let speed_norm = (speed_mps.abs() / 35.0).clamp(0.0, 1.0);
                let pitch = (self.time * 2.4).sin() * 0.018 + (self.time * 18.0).sin() * 0.008 * speed_norm;
                let roll = (self.time * 1.7).cos() * 0.012;
                let micro = Quat::from_rotation_x(pitch) * Quat::from_rotation_z(roll);
                node.local.rotation = (node.local.rotation * micro).normalize();
            }
        }
        graph.update_world_transforms();
    }
}
