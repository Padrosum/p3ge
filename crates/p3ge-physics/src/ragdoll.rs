//! 19-bone skinned rider Verlet ragdoll (`120 Hz`, exact port of `engine/physics/ragdoll.js`).
//!
//! Detaches `Rider_Armature` into world space on vehicle crash, integrates joint + tip
//! particles against ground & world obstacles at fixed `120 Hz`, reconstructs local bone
//! orientations with lateral twist alignment, and restores the rig cleanly on `stop()`.

use crate::spatial::PhysicsDebugDraw;
use p3ge_assets::LoadedGlb;
use p3ge_math::{Quat, Vec3};
use p3ge_scene::{NodeId, SceneGraph, Transform};
use p3ge_world::World;
use std::collections::HashMap;

const SUB_DT: f32 = 1.0 / 120.0;
const G: f32 = -9.81;

fn bone_key(name: &str) -> String {
    name.chars()
        .filter(|&c| c != '.' && !c.is_whitespace())
        .collect()
}

fn tip_len(key: &str) -> Option<f32> {
    match key {
        "head" => Some(0.22),
        "handL" | "handR" => Some(0.10),
        "footL" | "footR" => Some(0.16),
        _ => None,
    }
}

const TORSO: [&str; 10] = [
    "hips",
    "spine",
    "chest",
    "neck",
    "shoulderL",
    "shoulderR",
    "upper_armL",
    "upper_armR",
    "thighL",
    "thighR",
];

const MINS: [(&str, &str, f32); 5] = [
    ("thighL", "footL", 0.55),
    ("thighR", "footR", 0.55),
    ("upper_armL", "handL", 0.30),
    ("upper_armR", "handR", 0.30),
    ("headTip", "chest", 0.30),
];

fn twist_pair(key: &str) -> Option<(&'static str, &'static str)> {
    match key {
        "hips" => Some(("thighL", "thighR")),
        "spine" | "chest" => Some(("upper_armL", "upper_armR")),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
struct Particle {
    p: Vec3,
    o: Vec3,
    r: f32,
}

#[derive(Debug, Clone, Copy)]
struct Constraint {
    a: usize,
    b: usize,
    dist: f32,
    min_only: bool,
}

#[derive(Debug, Clone)]
struct BoneChainEntry {
    node: NodeId,
    parent_bone: Option<NodeId>,
    key: String,
    head: usize,
    tail: Option<usize>,
    world_q: Quat,
}

/// Skinned rider Verlet ragdoll operating directly on a [`SceneGraph`].
#[derive(Debug, Clone, Default)]
pub struct RiderRagdoll {
    pub active: bool,
    pub time: f32,
    pub rest: f32,
    acc: f32,
    armature: Option<NodeId>,
    saved_arm_local: Transform,
    saved_arm_detached: bool,
    saved_bones: Vec<(NodeId, Transform)>,
    particles: Vec<Particle>,
    constraints: Vec<Constraint>,
    by_name: HashMap<String, usize>,
    chain: Vec<BoneChainEntry>,
}

impl RiderRagdoll {
    pub fn new() -> Self {
        Self::default()
    }

    /// World position of the rider's `hips` particle (for `CameraMode::Target` tracking).
    pub fn hips(&self) -> Option<Vec3> {
        let &idx = self.by_name.get("hips")?;
        self.particles.get(idx).map(|pt| pt.p)
    }

    /// True once the ragdoll has come to rest on the ground (or after 4s safety cap).
    pub fn settled(&self) -> bool {
        self.active && (self.rest > 0.5 || self.time > 4.0)
    }

    pub fn particle_count(&self) -> usize {
        self.particles.len()
    }

    /// Detaches `Rider_Armature` from the vehicle and launches the skinned rider with `vel` (m/s).
    pub fn start(
        &mut self,
        graph: &mut SceneGraph,
        asset: &LoadedGlb,
        vel: Vec3,
        spin: f32,
    ) -> bool {
        if self.active {
            self.stop(graph);
        }
        graph.update_world_transforms();

        let Some(arm_id) = graph.find_by_name("Rider_Armature") else {
            return false;
        };
        let Some(skin) = asset.skins.first() else {
            return false;
        };
        if skin.joint_nodes.is_empty() {
            return false;
        }
        let Some(arm_node) = graph.get(arm_id) else {
            return false;
        };
        if !arm_node.visible {
            return false;
        }

        self.saved_arm_local = arm_node.local;
        self.saved_arm_detached = arm_node.detached;
        let arm_world = arm_node.world;
        let (arm_scale, arm_rot, arm_trans) = arm_world.to_scale_rotation_translation();

        let joint_set: Vec<NodeId> = skin.joint_nodes.iter().copied().map(NodeId).collect();
        self.saved_bones.clear();
        for &bid in &joint_set {
            if let Some(n) = graph.get(bid) {
                self.saved_bones.push((bid, n.local));
            }
        }

        // Detach Rider_Armature into world space (keeping its current world transform).
        if let Some(arm_mut) = graph.get_mut(arm_id) {
            arm_mut.detached = true;
            arm_mut.local = Transform {
                translation: arm_trans,
                rotation: arm_rot.normalize(),
                scale: arm_scale,
            };
        }
        graph.update_world_transforms();

        self.armature = Some(arm_id);
        self.particles.clear();
        self.constraints.clear();
        self.by_name.clear();
        self.chain.clear();

        // 1. Add one particle per skeleton bone head
        for &bid in &joint_set {
            let Some(node) = graph.get(bid) else {
                continue;
            };
            let k = bone_key(&node.name);
            let pos = node.world.w_axis.truncate();
            let r = if k == "head" { 0.13 } else { 0.09 };
            let idx = self.particles.len();
            self.particles.push(Particle { p: pos, o: pos, r });
            self.by_name.insert(k, idx);
        }

        // 2. Add tip particles + build parent/tail bone chain
        for &bid in &joint_set {
            let Some(node) = graph.get(bid) else {
                continue;
            };
            let k = bone_key(&node.name);
            let head = self.by_name[&k];
            let tail = if let Some(tlen) = tip_len(&k) {
                let tip_world = node.world.transform_point3(Vec3::new(0.0, tlen, 0.0));
                let tip_name = if k == "head" {
                    String::from("headTip")
                } else {
                    format!("{k}Tip")
                };
                let r = if k == "head" { 0.13 } else { 0.06 };
                let idx = self.particles.len();
                self.particles.push(Particle {
                    p: tip_world,
                    o: tip_world,
                    r,
                });
                self.by_name.insert(tip_name, idx);
                Some(idx)
            } else {
                // Pick child bone with greatest local Y offset
                let mut best: Option<(NodeId, f32)> = None;
                for &cid in &node.children {
                    if joint_set.contains(&cid) {
                        if let Some(cn) = graph.get(cid) {
                            let y = cn.local.translation.y;
                            if best.map_or(true, |(_, by)| y > by) {
                                best = Some((cid, y));
                            }
                        }
                    }
                }
                best.and_then(|(cid, _)| {
                    graph
                        .get(cid)
                        .and_then(|cn| self.by_name.get(&bone_key(&cn.name)).copied())
                })
            };

            let parent_bone = node.parent.filter(|p| joint_set.contains(p));
            let (_, wq, _) = node.world.to_scale_rotation_translation();
            self.chain.push(BoneChainEntry {
                node: bid,
                parent_bone,
                key: k,
                head,
                tail,
                world_q: wq.normalize(),
            });
        }

        // 3. Build distance constraints (bones + rigid torso clique + braces + min limits)
        let mut add_link = |a: usize, b: usize, factor: f32, min_only: bool| {
            let d = self.particles[a].p.distance(self.particles[b].p) * factor;
            self.constraints.push(Constraint {
                a,
                b,
                dist: d,
                min_only,
            });
        };

        for c in &self.chain {
            if let Some(node) = graph.get(c.node) {
                for &cid in &node.children {
                    if joint_set.contains(&cid) {
                        if let Some(cn) = graph.get(cid) {
                            if let Some(&bi) = self.by_name.get(&bone_key(&cn.name)) {
                                add_link(c.head, bi, 1.0, false);
                            }
                        }
                    }
                }
            }
            if tip_len(&c.key).is_some() {
                if let Some(ti) = c.tail {
                    add_link(c.head, ti, 1.0, false);
                }
            }
        }

        for i in 0..TORSO.len() {
            for j in (i + 1)..TORSO.len() {
                if let (Some(&ia), Some(&ib)) =
                    (self.by_name.get(TORSO[i]), self.by_name.get(TORSO[j]))
                {
                    add_link(ia, ib, 1.0, false);
                }
            }
        }
        for (na, nb) in [
            ("headTip", "neck"),
            ("head", "shoulderL"),
            ("head", "shoulderR"),
            ("footLTip", "shinL"),
            ("footRTip", "shinR"),
        ] {
            if let (Some(&ia), Some(&ib)) = (self.by_name.get(na), self.by_name.get(nb)) {
                add_link(ia, ib, 1.0, false);
            }
        }
        for &(na, nb, factor) in &MINS {
            if let (Some(&ia), Some(&ib)) = (self.by_name.get(na), self.by_name.get(nb)) {
                add_link(ia, ib, factor, true);
            }
        }

        // 4. Launch velocities: upper body gets forward tumble spin + upward pop
        let head_idx = self.by_name.get("head").copied();
        for (i, pt) in self.particles.iter_mut().enumerate() {
            let h = (pt.p.y - 0.4).max(0.0);
            let mut v = vel * (1.0 + h * 0.25 * spin);
            v.y += 1.4 + if Some(i) == head_idx { 0.6 } else { 0.0 };
            pt.o = pt.p - v * SUB_DT;
        }

        self.active = true;
        self.time = 0.0;
        self.rest = 0.0;
        self.acc = 0.0;
        true
    }

    /// Steps the `120 Hz` Verlet simulation and writes reconstructed bone transforms into `graph`.
    pub fn update(&mut self, dt: f32, world: &mut World, graph: &mut SceneGraph) {
        if !self.active {
            return;
        }
        self.time += dt;
        self.acc = (self.acc + dt).min(0.1);
        let mut moved = 0.0_f32;
        while self.acc >= SUB_DT {
            self.acc -= SUB_DT;
            moved = moved.max(self.substep(world));
        }
        self.rest = if moved < 0.004 { self.rest + dt } else { 0.0 };
        self.write_pose(graph);
    }

    fn substep(&mut self, world: &mut World) -> f32 {
        let mut maxd = 0.0_f32;
        for pt in &mut self.particles {
            let v = (pt.p - pt.o) * 0.998;
            pt.o = pt.p;
            pt.p += v + Vec3::new(0.0, G * SUB_DT * SUB_DT, 0.0);
            maxd = maxd.max(v.x.abs() + v.y.abs() + v.z.abs());
        }

        for _it in 0..10 {
            for c in &self.constraints {
                let pa = self.particles[c.a].p;
                let pb = self.particles[c.b].p;
                let diff = pb - pa;
                let l = diff.length().max(1e-6);
                if c.min_only && l >= c.dist {
                    continue;
                }
                let corr = diff * (((l - c.dist) / l) * 0.5);
                self.particles[c.a].p += corr;
                self.particles[c.b].p -= corr;
            }
            for pt in &mut self.particles {
                let gy = world.ground_at(f64::from(pt.p.x), f64::from(pt.p.z)) as f32;
                if pt.p.y < gy + pt.r {
                    pt.p.y = gy + pt.r;
                    pt.o.x = pt.p.x - (pt.p.x - pt.o.x) * 0.9;
                    pt.o.z = pt.p.z - (pt.p.z - pt.o.z) * 0.9;
                    if pt.o.y < pt.p.y {
                        pt.o.y = pt.p.y;
                    }
                }
                if pt.p.y < gy + 1.6 {
                    if let Some(hit) = world.collide_bike(
                        f64::from(pt.p.x),
                        f64::from(pt.p.z),
                        f64::from(pt.r),
                    ) {
                        pt.p.x = hit.x as f32;
                        pt.p.z = hit.z as f32;
                        pt.o.x = pt.p.x - (pt.p.x - pt.o.x) * 0.3;
                        pt.o.z = pt.p.z - (pt.p.z - pt.o.z) * 0.3;
                    }
                }
            }
        }
        maxd
    }

    fn write_pose(&mut self, graph: &mut SceneGraph) {
        let Some(arm_id) = self.armature else {
            return;
        };
        let Some(arm_node) = graph.get(arm_id) else {
            return;
        };
        let arm_world = arm_node.world;
        let arm_inv = arm_world.inverse();
        let (_, arm_q, _) = arm_world.to_scale_rotation_translation();
        let arm_q = arm_q.normalize();

        let mut q_of: HashMap<NodeId, Quat> = HashMap::with_capacity(self.chain.len());

        for c in &mut self.chain {
            let parent_q = c
                .parent_bone
                .and_then(|pid| q_of.get(&pid).copied())
                .unwrap_or(arm_q);

            if let Some(tail_idx) = c.tail {
                let dir = (self.particles[tail_idx].p - self.particles[c.head].p).normalize_or_zero();
                if dir.length_squared() > 1e-6 {
                    let cur = c.world_q * Vec3::Y;
                    let delta = Quat::from_rotation_arc(cur, dir);
                    c.world_q = (delta * c.world_q).normalize();
                    if let Some((left_k, right_k)) = twist_pair(&c.key) {
                        if let (Some(&il), Some(&ir)) =
                            (self.by_name.get(left_k), self.by_name.get(right_k))
                        {
                            let mut lat = self.particles[ir].p - self.particles[il].p;
                            let y_ax = c.world_q * Vec3::Y;
                            lat -= y_ax * lat.dot(y_ax);
                            if lat.length_squared() > 1e-6 {
                                lat = lat.normalize();
                                let x_ax = c.world_q * Vec3::X;
                                let mut ang = x_ax.dot(lat).clamp(-1.0, 1.0).acos();
                                if x_ax.cross(lat).dot(y_ax) < 0.0 {
                                    ang = -ang;
                                }
                                c.world_q = (Quat::from_axis_angle(y_ax, ang) * c.world_q).normalize();
                            }
                        }
                    }
                }
            }

            q_of.insert(c.node, c.world_q);
            let local_q = (parent_q.inverse() * c.world_q).normalize();
            if let Some(bn) = graph.get_mut(c.node) {
                bn.local.rotation = local_q;
                if c.key == "hips" {
                    bn.local.translation = arm_inv.transform_point3(self.particles[c.head].p);
                }
            }
        }
        graph.update_world_transforms();
    }

    /// Reattaches `Rider_Armature` back to the vehicle and restores authoring rest transforms.
    pub fn stop(&mut self, graph: &mut SceneGraph) {
        if !self.active {
            return;
        }
        if let Some(arm_id) = self.armature {
            if let Some(arm) = graph.get_mut(arm_id) {
                arm.detached = self.saved_arm_detached;
                arm.local = self.saved_arm_local;
            }
        }
        for &(bid, tr) in &self.saved_bones {
            if let Some(bn) = graph.get_mut(bid) {
                bn.local = tr;
            }
        }
        graph.update_world_transforms();
        self.active = false;
    }

    pub fn emit_debug(&self, dbg: &mut PhysicsDebugDraw) {
        if !dbg.enabled || !self.active {
            return;
        }
        for c in &self.constraints {
            if !c.min_only {
                dbg.push_segment(
                    self.particles[c.a].p,
                    self.particles[c.b].p,
                    0.018,
                    [0.98, 0.45, 0.14, 1.0],
                );
            }
        }
        for pt in &self.particles {
            dbg.push_sphere(pt.p, 0.032, [0.98, 0.90, 0.25, 1.0]);
        }
    }
}
