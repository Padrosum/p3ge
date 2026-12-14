//! Phase 5 Environment, Lighting & FX Systems:
//! - Punctual `GpuPointLight` list (headlights, taillights, street beacons)
//! - `VehicleDirt` (mud, foam, wet state fed directly into PBR shader)
//! - Chunked instanced `GrassSystem` (12m spatial chunks, Mulberry32 deterministic clumps, wind & push)
//! - Pooled `FxSystem` (soft alpha & additive glow billboard particles, ring-buffered `SkidMarks`, `GoreSystem`)

use bytemuck::{Pod, Zeroable};
use core::f32::consts::{PI, TAU};
use p3ge_core::Mulberry32;
use p3ge_math::Vec3;
use p3ge_world::{SurfaceKind, Track, World};
use std::collections::HashMap;

pub const MAX_POINT_LIGHTS: usize = 8;
pub const MAX_PARTICLES: usize = 512;
pub const MAX_SKID_QUADS: usize = 480;
pub const MAX_GORE_SPLATS: usize = 160;
pub const GRASS_CHUNK_SIZE: f32 = 12.0;

/// GPU punctual point light (32 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default)]
pub struct GpuPointLight {
    /// `xyz` = world position, `w` = effective radius (`<= 0` disables light).
    pub pos_radius: [f32; 4],
    /// `rgb` = linear color, `w` = intensity.
    pub color_intensity: [f32; 4],
}

impl GpuPointLight {
    pub fn new(pos: Vec3, radius: f32, color: [f32; 3], intensity: f32) -> Self {
        Self {
            pos_radius: [pos.x, pos.y, pos.z, radius.max(0.0)],
            color_intensity: [color[0], color[1], color[2], intensity.max(0.0)],
        }
    }
}

/// Vehicle surface dirt state matching legacy `engine/vehicle/dirt.js` (`mud`, `foam`, `wet`).
#[derive(Debug, Clone, Copy, Default)]
pub struct VehicleDirt {
    pub mud: f32,
    pub foam: f32,
    pub wet: f32,
}

impl VehicleDirt {
    pub fn step(&mut self, dt: f32, speed_mps: f32, surface: SurfaceKind, washing: bool) {
        let dt = dt.clamp(0.0, 0.1);
        let move_f = (speed_mps.abs() / 18.0).clamp(0.0, 1.4);
        if washing {
            self.mud = (self.mud - dt * 0.45).max(0.0);
            self.foam = (self.foam + dt * 0.65).min(1.0);
            self.wet = (self.wet + dt * 0.80).min(1.0);
            return;
        }
        self.foam = (self.foam - dt * 0.18).max(0.0);
        match surface {
            SurfaceKind::WashPad => {
                self.mud = (self.mud - dt * 0.45).max(0.0);
                self.foam = (self.foam + dt * 0.65).min(1.0);
                self.wet = (self.wet + dt * 0.80).min(1.0);
            }
            SurfaceKind::Dirt | SurfaceKind::Grass | SurfaceKind::Gravel => {
                self.mud = (self.mud + dt * 0.055 * move_f).min(1.0);
                self.wet = (self.wet - dt * 0.03).max(0.0);
            }
            SurfaceKind::Shore => {
                self.mud = (self.mud + dt * 0.03 * move_f).min(1.0);
                self.wet = (self.wet + dt * 0.45).min(1.0);
            }
            _ => {
                // Dry road slowly shakes off dust/wetness at speed
                self.mud = (self.mud - dt * 0.008 * move_f).max(0.0);
                self.wet = (self.wet - dt * 0.04 * (0.25 + move_f)).max(0.0);
            }
        }
    }

    pub fn as_uniform(&self) -> [f32; 4] {
        [self.mud, self.foam, self.wet, 0.0]
    }

    pub fn level(&self) -> f32 {
        (self.mud * 0.7 + self.wet * 0.2 + self.foam * 0.1).clamp(0.0, 1.0)
    }
}

/// Per-instance GPU data for one 4-5 blade grass clump (32 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GrassInstance {
    /// `xyz` = world root position, `w` = yaw rotation radians.
    pub pos_rot: [f32; 4],
    /// `x` = height scale, `y` = dry factor (`0`=lush, `1`=dry), `z` = random seed, `w` = flower flag.
    pub style: [f32; 4],
}

/// Procedural 5-blade grass clump mesh vertex (16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GrassBladeVertex {
    /// `xyz` = local offset (`y` in `0..1`), `w` = normalized height `t` in `0..1`.
    pub pos_h: [f32; 4],
}

/// Builds the shared 5-blade grass clump mesh (25 verts, 45 indices) matching `engine/render/grass.js`.
pub fn build_grass_clump_mesh(blades: usize) -> (Vec<GrassBladeVertex>, Vec<u32>) {
    let mut rng = Mulberry32::new(5);
    let mut verts = Vec::with_capacity(blades * 5);
    let mut indices = Vec::with_capacity(blades * 9);

    for _ in 0..blades {
        let a = rng.next_f32() * PI;
        let ox = (rng.next_f32() - 0.5) * 0.24;
        let oz = (rng.next_f32() - 0.5) * 0.24;
        let w = 0.014 + rng.next_f32() * 0.011;
        let h = 0.62 + rng.next_f32() * 0.40;
        let lean = (rng.next_f32() - 0.5) * 0.26;
        let ca = a.cos();
        let sa = a.sin();
        let lx = (a + 1.5707964).cos() * lean;
        let lz = (a + 1.5707964).sin() * lean;

        let v0 = verts.len() as u32;
        let ring = [
            (-w, 0.0_f32),
            (w, 0.0),
            (-w * 0.6, 0.5),
            (w * 0.6, 0.5),
            (0.0, 1.0),
        ];
        for (s, t) in ring {
            verts.push(GrassBladeVertex {
                pos_h: [
                    ox + ca * s + lx * t * t,
                    t * h,
                    oz + sa * s + lz * t * t,
                    t,
                ],
            });
        }
        indices.extend_from_slice(&[
            v0,
            v0 + 1,
            v0 + 2,
            v0 + 2,
            v0 + 1,
            v0 + 3,
            v0 + 2,
            v0 + 3,
            v0 + 4,
        ]);
    }
    (verts, indices)
}

/// 12m spatial-chunked instanced grass generator streaming around the camera.
pub struct GrassSystem {
    chunks: HashMap<(i32, i32), Vec<GrassInstance>>,
    visible: Vec<GrassInstance>,
    last_cam_xz: [f32; 2],
    last_radius: f32,
    last_max: usize,
    dirty: bool,
}

impl Default for GrassSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl GrassSystem {
    pub fn new() -> Self {
        Self {
            chunks: HashMap::new(),
            visible: Vec::with_capacity(4096),
            last_cam_xz: [1e9, 1e9],
            last_radius: 0.0,
            last_max: 0,
            dirty: true,
        }
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
        self.visible.clear();
        self.last_cam_xz = [1e9, 1e9];
        self.dirty = true;
    }

    pub fn instances(&self) -> &[GrassInstance] {
        &self.visible
    }

    pub fn take_dirty(&mut self) -> bool {
        let d = self.dirty;
        self.dirty = false;
        d
    }

    /// Streams 12m chunks around `cam_xz`, sampling off-road `Grass`/`Dirt` ground surfaces
    /// (and, when a circuit `Track` is provided, the grass verge outside the track corridor).
    pub fn update(
        &mut self,
        world: &World,
        track: Option<&Track>,
        cam_xz: [f32; 2],
        radius: f32,
        density_per_m2: f32,
        max_instances: usize,
    ) {
        let moved_sq = (cam_xz[0] - self.last_cam_xz[0]).powi(2) + (cam_xz[1] - self.last_cam_xz[1]).powi(2);
        if moved_sq < 6.25 && (radius - self.last_radius).abs() < 0.5 && max_instances == self.last_max {
            return;
        }
        self.last_cam_xz = cam_xz;
        self.last_radius = radius;
        self.last_max = max_instances;
        self.visible.clear();

        if max_instances == 0 || radius < 1.0 {
            self.dirty = true;
            return;
        }

        let r_chunks = (radius / GRASS_CHUNK_SIZE).ceil() as i32;
        let cx0 = (cam_xz[0] / GRASS_CHUNK_SIZE).floor() as i32;
        let cz0 = (cam_xz[1] / GRASS_CHUNK_SIZE).floor() as i32;
        let r_sq = radius * radius;
        let near_sq = (radius * 0.45).powi(2);

        // Keep per-chunk base sample count bounded and deterministic
        let per_chunk = ((GRASS_CHUNK_SIZE * GRASS_CHUNK_SIZE) * density_per_m2 * 0.16)
            .round()
            .clamp(12.0, 96.0) as usize;

        for dz in -r_chunks..=r_chunks {
            for dx in -r_chunks..=r_chunks {
                let key = (cx0 + dx, cz0 + dz);
                let chunk_cx = (key.0 as f32 + 0.5) * GRASS_CHUNK_SIZE;
                let chunk_cz = (key.1 as f32 + 0.5) * GRASS_CHUNK_SIZE;
                let dist_sq = (chunk_cx - cam_xz[0]).powi(2) + (chunk_cz - cam_xz[1]).powi(2);
                if dist_sq > (radius + GRASS_CHUNK_SIZE * 0.85).powi(2) {
                    continue;
                }

                let chunk = self.chunks.entry(key).or_insert_with(|| {
                    generate_grass_chunk(world, track, key.0, key.1, per_chunk)
                });
                let step = if dist_sq > near_sq { 2 } else { 1 };
                for (idx, inst) in chunk.iter().enumerate() {
                    if idx % step != 0 {
                        continue;
                    }
                    let d2 = (inst.pos_rot[0] - cam_xz[0]).powi(2) + (inst.pos_rot[2] - cam_xz[1]).powi(2);
                    if d2 <= r_sq {
                        self.visible.push(*inst);
                        if self.visible.len() >= max_instances {
                            self.dirty = true;
                            return;
                        }
                    }
                }
            }
        }
        self.dirty = true;
    }
}

fn generate_grass_chunk(
    world: &World,
    track: Option<&Track>,
    cx: i32,
    cz: i32,
    samples: usize,
) -> Vec<GrassInstance> {
    let seed = (cx as u32)
        .wrapping_mul(73856093)
        ^ (cz as u32).wrapping_mul(19349663)
        ^ 0x51A7_C0DE;
    let mut rng = Mulberry32::new(seed);
    let mut out = Vec::with_capacity(samples);
    let x0 = cx as f32 * GRASS_CHUNK_SIZE;
    let z0 = cz as f32 * GRASS_CHUNK_SIZE;

    for _ in 0..samples {
        let x = x0 + rng.next_f32() * GRASS_CHUNK_SIZE;
        let z = z0 + rng.next_f32() * GRASS_CHUNK_SIZE;
        let gs = world.ground_sample(x as f64, z as f64);
        let surf = gs.surface;
        let mut is_grass_area = matches!(surf, SurfaceKind::Grass | SurfaceKind::Dirt);
        if !is_grass_area {
            if let Some(tr) = track {
                let verge = tr.half_width + 1.6;
                if min_dist_to_track_sq(tr, x as f64, z as f64) > verge * verge
                    && !gs.on_curb
                    && !world.curb_at(x as f64, z as f64)
                {
                    is_grass_area = true;
                }
            }
        }
        if !is_grass_area {
            continue;
        }
        let y = gs.height as f32;
        let dry = if surf == SurfaceKind::Dirt {
            0.78 + rng.next_f32() * 0.22
        } else {
            rng.next_f32() * 0.25
        };
        let height = 0.22 + rng.next_f32() * 0.28;
        let rand_v = rng.next_f32();
        let flower = if rand_v > 0.94 && dry < 0.35 { 1.0 } else { 0.0 };
        out.push(GrassInstance {
            pos_rot: [x, y - 0.01, z, rng.next_f32() * TAU],
            style: [height, dry, rand_v, flower],
        });
    }
    out
}

fn min_dist_to_track_sq(track: &Track, x: f64, z: f64) -> f64 {
    let mut best = f64::INFINITY;
    for &[px, pz] in &track.points {
        let dx = x - px;
        let dz = z - pz;
        let d2 = dx * dx + dz * dz;
        if d2 < best {
            best = d2;
        }
    }
    best
}

/// Particle kinds matching legacy `engine/render/fx.js` + `gore.js`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleKind {
    Smoke,
    Flame,
    Spark,
    Dust,
    TireSmoke,
    BloodDrop,
}

impl ParticleKind {
    pub fn is_additive(self) -> bool {
        matches!(self, ParticleKind::Flame | ParticleKind::Spark)
    }

    fn spec(self) -> ParticleSpec {
        match self {
            ParticleKind::Smoke => ParticleSpec {
                c0: [0.55, 0.55, 0.58],
                c1: [0.42, 0.42, 0.45],
                alpha: 0.28,
                s0: 0.14,
                s1: 0.72,
                drag: 1.4,
                gravity: -0.35,
            },
            ParticleKind::Flame => ParticleSpec {
                c0: [1.8, 1.35, 0.45],
                c1: [1.6, 0.32, 0.04],
                alpha: 0.95,
                s0: 0.36,
                s1: 0.10,
                drag: 5.0,
                gravity: -0.5,
            },
            ParticleKind::Spark => ParticleSpec {
                c0: [2.2, 1.9, 0.95],
                c1: [1.8, 0.65, 0.12],
                alpha: 1.0,
                s0: 0.09,
                s1: 0.03,
                drag: 0.6,
                gravity: 9.8,
            },
            ParticleKind::Dust => ParticleSpec {
                c0: [0.52, 0.41, 0.28],
                c1: [0.47, 0.40, 0.31],
                alpha: 0.24,
                s0: 0.28,
                s1: 1.25,
                drag: 2.5,
                gravity: -0.15,
            },
            ParticleKind::TireSmoke => ParticleSpec {
                c0: [0.85, 0.85, 0.88],
                c1: [0.72, 0.72, 0.76],
                alpha: 0.20,
                s0: 0.24,
                s1: 1.05,
                drag: 2.0,
                gravity: -0.35,
            },
            ParticleKind::BloodDrop => ParticleSpec {
                c0: [0.45, 0.02, 0.02],
                c1: [0.28, 0.01, 0.01],
                alpha: 0.92,
                s0: 0.11,
                s1: 0.07,
                drag: 0.5,
                gravity: 9.8,
            },
        }
    }
}

struct ParticleSpec {
    c0: [f32; 3],
    c1: [f32; 3],
    alpha: f32,
    s0: f32,
    s1: f32,
    drag: f32,
    gravity: f32,
}

#[derive(Clone, Copy)]
struct Particle {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
    kind: ParticleKind,
}

/// GPU instance record for one camera-facing billboard particle (32 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ParticleInstance {
    /// `xyz` = world center, `w` = world diameter.
    pub pos_size: [f32; 4],
    /// `rgb` = linear HDR color, `a` = opacity.
    pub color_alpha: [f32; 4],
}

/// One ground-aligned tire skid mark quad.
#[derive(Debug, Clone, Copy)]
pub struct SkidQuad {
    pub p0: Vec3,
    pub p1: Vec3,
    pub width: f32,
    pub alpha: f32,
}

/// One persistent ground blood splat / pool decal.
#[derive(Debug, Clone, Copy)]
pub struct GoreSplat {
    pub pos: Vec3,
    pub radius: f32,
    pub target_radius: f32,
}

/// Pooled driving FX (particles, road skid marks, and impact gore splats).
pub struct FxSystem {
    particles: Vec<Particle>,
    cursor: usize,
    soft_instances: Vec<ParticleInstance>,
    glow_instances: Vec<ParticleInstance>,
    skids: Vec<SkidQuad>,
    skid_cursor: usize,
    last_skid_pos: Option<Vec3>,
    splats: Vec<GoreSplat>,
    splat_cursor: usize,
    rng: Mulberry32,
}

impl Default for FxSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl FxSystem {
    pub fn new() -> Self {
        Self {
            particles: Vec::with_capacity(MAX_PARTICLES),
            cursor: 0,
            soft_instances: Vec::with_capacity(MAX_PARTICLES),
            glow_instances: Vec::with_capacity(MAX_PARTICLES / 2),
            skids: Vec::with_capacity(MAX_SKID_QUADS),
            skid_cursor: 0,
            last_skid_pos: None,
            splats: Vec::with_capacity(MAX_GORE_SPLATS),
            splat_cursor: 0,
            rng: Mulberry32::new(0xF00D_CAFE),
        }
    }

    pub fn clear(&mut self) {
        self.particles.clear();
        self.cursor = 0;
        self.soft_instances.clear();
        self.glow_instances.clear();
        self.skids.clear();
        self.skid_cursor = 0;
        self.last_skid_pos = None;
        self.splats.clear();
        self.splat_cursor = 0;
    }

    pub fn emit(&mut self, kind: ParticleKind, pos: Vec3, vel: Vec3, life: f32) {
        let p = Particle {
            pos,
            vel,
            age: 0.0,
            life: life.max(0.05),
            kind,
        };
        if self.particles.len() < MAX_PARTICLES {
            self.particles.push(p);
        } else {
            self.particles[self.cursor] = p;
            self.cursor = (self.cursor + 1) % MAX_PARTICLES;
        }
    }

    /// Emits a burst of sparks on collision/crash.
    pub fn emit_crash_sparks(&mut self, origin: Vec3, count: usize) {
        for _ in 0..count {
            let a = self.rng.next_f32() * TAU;
            let spd = 2.5 + self.rng.next_f32() * 6.5;
            let vy = 1.8 + self.rng.next_f32() * 4.2;
            let life = 0.32 + self.rng.next_f32() * 0.35;
            self.emit(
                ParticleKind::Spark,
                origin,
                Vec3::new(a.cos() * spd, vy, a.sin() * spd),
                life,
            );
        }
    }

    /// Emits impact blood droplets that turn into ground splats when landing (legacy `gore.js` parity).
    pub fn emit_blood_burst(&mut self, origin: Vec3, velocity: Vec3, count: usize) {
        for _ in 0..count {
            let a = self.rng.next_f32() * TAU;
            let spread = 1.2 + self.rng.next_f32() * 3.8;
            let vel = velocity * 0.35
                + Vec3::new(a.cos() * spread, 1.4 + self.rng.next_f32() * 2.8, a.sin() * spread);
            let life = 0.75 + self.rng.next_f32() * 0.75;
            self.emit(ParticleKind::BloodDrop, origin, vel, life);
        }
        // Immediate central pool splat
        self.add_splat(Vec3::new(origin.x, origin.y.max(0.02), origin.z), 0.24, 0.58);
    }

    pub fn add_splat(&mut self, pos: Vec3, initial_r: f32, target_r: f32) {
        let s = GoreSplat {
            pos,
            radius: initial_r,
            target_radius: target_r,
        };
        if self.splats.len() < MAX_GORE_SPLATS {
            self.splats.push(s);
        } else {
            self.splats[self.splat_cursor] = s;
            self.splat_cursor = (self.splat_cursor + 1) % MAX_GORE_SPLATS;
        }
    }

    /// Records a tire skid mark segment when braking/sliding; pass `active = false` to break the ribbon.
    pub fn record_skid(&mut self, pos: Vec3, width: f32, alpha: f32, active: bool) {
        if !active {
            self.last_skid_pos = None;
            return;
        }
        if let Some(prev) = self.last_skid_pos {
            let d = (pos - prev).length();
            if d > 0.25 && d < 4.0 {
                let q = SkidQuad {
                    p0: prev,
                    p1: pos,
                    width,
                    alpha: alpha.clamp(0.1, 0.85),
                };
                if self.skids.len() < MAX_SKID_QUADS {
                    self.skids.push(q);
                } else {
                    self.skids[self.skid_cursor] = q;
                    self.skid_cursor = (self.skid_cursor + 1) % MAX_SKID_QUADS;
                }
                self.last_skid_pos = Some(pos);
            } else if d >= 4.0 {
                self.last_skid_pos = Some(pos);
            }
        } else {
            self.last_skid_pos = Some(pos);
        }
    }

    pub fn update(&mut self, dt: f32, ground_fn: impl Fn(f32, f32) -> f32) {
        let dt = dt.clamp(0.0, 0.1);
        self.soft_instances.clear();
        self.glow_instances.clear();

        let mut landed_blood: Vec<Vec3> = Vec::new();
        for p in &mut self.particles {
            if p.age >= p.life {
                continue;
            }
            p.age += dt;
            if p.age >= p.life {
                continue;
            }
            let spec = p.kind.spec();
            let t = (p.age / p.life).clamp(0.0, 1.0);
            let drag = (-spec.drag * dt).exp();
            p.vel.x *= drag;
            p.vel.y = p.vel.y * drag - spec.gravity * dt;
            p.vel.z *= drag;
            p.pos += p.vel * dt;

            if p.kind == ParticleKind::BloodDrop {
                let gy = ground_fn(p.pos.x, p.pos.z);
                if p.pos.y <= gy + 0.03 {
                    landed_blood.push(Vec3::new(p.pos.x, gy + 0.025, p.pos.z));
                    p.age = p.life;
                    continue;
                }
            }

            let c = [
                spec.c0[0] + (spec.c1[0] - spec.c0[0]) * t,
                spec.c0[1] + (spec.c1[1] - spec.c0[1]) * t,
                spec.c0[2] + (spec.c1[2] - spec.c0[2]) * t,
            ];
            let size = spec.s0 + (spec.s1 - spec.s0) * t.sqrt();
            let alpha = spec.alpha * (1.0 - t) * (p.age * 25.0).min(1.0);
            let inst = ParticleInstance {
                pos_size: [p.pos.x, p.pos.y, p.pos.z, size],
                color_alpha: [c[0], c[1], c[2], alpha],
            };
            if p.kind.is_additive() {
                self.glow_instances.push(inst);
            } else {
                self.soft_instances.push(inst);
            }
        }

        for pos in landed_blood {
            let r = 0.12 + self.rng.next_f32() * 0.22;
            self.add_splat(pos, r * 0.45, r);
        }

        for s in &mut self.splats {
            if s.radius < s.target_radius {
                s.radius = (s.radius + dt * 0.35).min(s.target_radius);
            }
        }
    }

    pub fn soft_particles(&self) -> &[ParticleInstance] {
        &self.soft_instances
    }

    pub fn glow_particles(&self) -> &[ParticleInstance] {
        &self.glow_instances
    }

    pub fn active_particle_count(&self) -> usize {
        self.soft_instances.len() + self.glow_instances.len()
    }

    pub fn skids(&self) -> &[SkidQuad] {
        &self.skids
    }

    pub fn splats(&self) -> &[GoreSplat] {
        &self.splats
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p3ge_world::build_drive_oval_circuit;

    #[test]
    fn structs_match_gpu_alignments() {
        assert_eq!(core::mem::size_of::<GpuPointLight>(), 32);
        assert_eq!(core::mem::size_of::<GrassInstance>(), 32);
        assert_eq!(core::mem::size_of::<GrassBladeVertex>(), 16);
        assert_eq!(core::mem::size_of::<ParticleInstance>(), 32);
    }

    #[test]
    fn grass_streams_deterministically_off_road() {
        let (wdata, tdata) = build_drive_oval_circuit(true);
        let world = World::from_data(wdata);
        let mut track = Track::from_data(tdata);
        let mut grass = GrassSystem::new();
        grass.update(&world, Some(&track), [125.0, 0.0], 45.0, 5.0, 4096);
        assert!(!grass.instances().is_empty(), "expected grass instances on oval grass areas");
        for g in grass.instances() {
            let loc = track.locate(g.pos_rot[0] as f64, g.pos_rot[2] as f64);
            assert!(
                loc.lateral.abs() > track.half_width,
                "grass spawned on asphalt track surface: lat={}",
                loc.lateral
            );
        }
    }

    #[test]
    fn fx_pool_particles_skids_and_gore_work() {
        let mut fx = FxSystem::new();
        fx.emit_crash_sparks(Vec3::new(0.0, 1.0, 0.0), 12);
        fx.emit_blood_burst(Vec3::new(0.0, 1.2, 0.0), Vec3::new(2.0, 0.0, 0.0), 10);
        fx.record_skid(Vec3::new(0.0, 0.02, 0.0), 0.22, 0.55, true);
        fx.record_skid(Vec3::new(0.0, 0.02, 1.0), 0.22, 0.55, true);
        fx.update(0.05, |_, _| 0.0);
        assert!(fx.glow_particles().len() >= 12);
        assert_eq!(fx.skids().len(), 1);
        assert!(!fx.splats().is_empty());

        // Advance until blood drops hit ground and create additional splats
        for _ in 0..40 {
            fx.update(0.05, |_, _| 0.0);
        }
        assert!(fx.splats().len() > 1, "expected landed blood drops to create splats");
    }

    #[test]
    fn vehicle_dirt_accumulates_on_dirt_and_washes_clean() {
        let mut d = VehicleDirt::default();
        for _ in 0..60 {
            d.step(1.0 / 60.0, 18.0, SurfaceKind::Dirt, false);
        }
        assert!(d.mud > 0.04);
        for _ in 0..120 {
            d.step(1.0 / 60.0, 0.0, SurfaceKind::Asphalt, true);
        }
        assert!(d.mud < 0.01 && d.foam > 0.5 && d.wet > 0.5);
    }
}
