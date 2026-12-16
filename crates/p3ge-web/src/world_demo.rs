//! Phase 4 Rust + WASM full drive world runtime (`start_p3ge_world`).
//!
//! Integrates:
//! - `p3ge-world`: `examples/drive/` oval circuit (`World` + `Track` + `world.json` hot-loader)
//! - `p3ge-vehicle`: `LegacyCompat` & `DynamicSim` with static world wall/curb/post collisions
//! - `p3ge-animation`: `RiderAnimator` (`Ride` + 7 additive layers) + live `CpuSkinner` GPU upload
//! - `p3ge-physics`: `120 Hz` skinned `RiderRagdoll` on crash, spawnable 15-joint `Body` crash
//!   mannequins indexed in `SpatialHashGrid`, and optional `PhysicsDebugDraw` overlays (`F3`)

use core::cell::RefCell;
use p3ge_animation::{CpuSkinner, RiderAnimator, SkinnedVertex};
use p3ge_assets::{load_glb_bytes, LoadedGlb};
use p3ge_core::{FixedTimestep, FrameMetrics, RuntimeStatus};
use p3ge_math::Vec3;
use p3ge_physics::{
    Body, BodyColors, BodyLimbDraw, BodyPoseParams, DebugShape, Joint, PhysicsDebugDraw,
    RiderRagdoll, SpatialHashGrid,
};
use p3ge_renderer::environment::{FxSystem, GpuPointLight, GrassSystem, ParticleKind, VehicleDirt};
use p3ge_renderer::quality::{DynamicQualityController, QualityTier};
use p3ge_renderer::scene_mesh::{build_drive_circuit_buffer, MeshVertex};
use p3ge_renderer::{ExtraDraw, ExtraShape, RenderFrameExtras, SceneRenderer, SceneViewState};
use p3ge_scene::{CameraMode, CameraTarget, ChaseCamera, SceneGraph};
use p3ge_vehicle::{GroundSample, PhysicsModel, Vehicle, VehicleInput, VehicleRigHandles, VehicleSpec};
use p3ge_world::{build_drive_oval_circuit, SurfaceKind, Track, World};
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{future_to_promise, JsFuture};
use web_sys::{HtmlCanvasElement, KeyboardEvent, PointerEvent, Response, WheelEvent, Window};

#[derive(Default)]
struct KeyState {
    up: bool,
    down: bool,
    left: bool,
    right: bool,
    lift: bool,
}

impl KeyState {
    fn to_vehicle_input(&self) -> VehicleInput {
        let steer = (if self.left { 1.0 } else { 0.0 }) - (if self.right { 1.0 } else { 0.0 });
        VehicleInput {
            gas: if self.up { 1.0 } else { 0.0 },
            brake: if self.down { 1.0 } else { 0.0 },
            steer,
            lift: if self.lift { 1.0 } else { 0.0 },
            no_reverse: false,
        }
    }
}

struct CrashDummy {
    id: u32,
    body: Body,
    x: f64,
    z: f64,
    hit: bool,
}

struct WorldApp {
    canvas: HtmlCanvasElement,
    window: Window,
    renderer: SceneRenderer,
    clock: FixedTimestep,
    metrics: FrameMetrics,
    camera: ChaseCamera,
    world: World,
    track: Track,
    spawn_pos: [f64; 3],
    spawn_yaw: f64,
    glb: LoadedGlb,
    vehicle: Vehicle,
    graph: SceneGraph,
    rig: VehicleRigHandles,
    rider_anim: Option<RiderAnimator>,
    skinner: CpuSkinner,
    skin_scratch: Vec<SkinnedVertex>,
    vert_scratch: Vec<MeshVertex>,
    rider_ragdoll: RiderRagdoll,
    dummies: Vec<CrashDummy>,
    next_dummy_id: u32,
    spatial_grid: SpatialHashGrid,
    spatial_hits: Vec<u32>,
    debug_draw: PhysicsDebugDraw,
    limb_scratch: Vec<BodyLimbDraw>,
    extra_scratch: Vec<ExtraDraw>,
    quality_ctrl: DynamicQualityController,
    grass: GrassSystem,
    fx: FxSystem,
    dirt: VehicleDirt,
    point_lights: Vec<GpuPointLight>,
    fx_accum: f32,
    surface: SurfaceKind,
    track_idx: usize,
    track_lateral: f64,
    keys: KeyState,
    input_override: Option<VehicleInput>,
    status: RuntimeStatus,
    last_raf_ms: Option<f64>,
    last_alpha: f64,
    snap_camera: bool,
    last_ptr_x: f32,
    last_ptr_y: f32,
}

impl WorldApp {
    fn load_vehicle_glb(&mut self, glb: LoadedGlb, base_spec: VehicleSpec, keep_model: PhysicsModel) {
        let mut spec = base_spec;
        spec.model = keep_model;
        if let Some(ex) = &glb.vehicle_extras {
            spec.apply_glb_extras(ex);
        }
        let quad = spec.quad;
        self.renderer.set_glb(&glb);
        let graph = SceneGraph::from_glb(&glb);
        let rig = VehicleRigHandles::bind(&graph, quad);
        let rider_anim = RiderAnimator::from_glb(&glb);
        let skinner = CpuSkinner::from_glb(&glb);
        let mut vehicle = Vehicle::new(spec);
        let sy = self.world.ground_at(self.spawn_pos[0], self.spawn_pos[2]);
        vehicle.place(self.spawn_pos[0], sy, self.spawn_pos[2], self.spawn_yaw);
        self.track.reset(self.spawn_pos[0], self.spawn_pos[2]);

        self.status.asset_name = glb.name.clone();
        self.status.asset_valid = true;
        self.status.node_count = glb.nodes.len() as u32;
        self.status.clip_count = glb.animations.len() as u32;
        self.status.bone_count = glb.skins.iter().map(|s| s.joint_nodes.len() as u32).sum();

        self.glb = glb;
        self.vehicle = vehicle;
        self.graph = graph;
        self.rig = rig;
        self.rider_anim = rider_anim;
        self.skinner = skinner;
        self.rider_ragdoll = RiderRagdoll::new();
        self.camera.set_mode(CameraMode::Chase);
        self.camera.reset();
        self.snap_camera = true;
        self.vehicle.apply_to_scene_graph(&mut self.graph, &self.rig, 1.0);
        if let Some(anim) = &mut self.rider_anim {
            let w = self.vehicle.rider_weights;
            anim.update(0.0, 0.0, &w, &mut self.graph);
        }
        self.upload_skinned_meshes();
    }

    fn reset_run(&mut self) {
        if self.rider_ragdoll.active {
            self.rider_ragdoll.stop(&mut self.graph);
        }
        let sy = self.world.ground_at(self.spawn_pos[0], self.spawn_pos[2]);
        self.vehicle
            .place(self.spawn_pos[0], sy, self.spawn_pos[2], self.spawn_yaw);
        self.track.reset(self.spawn_pos[0], self.spawn_pos[2]);
        self.fx.clear();
        self.dirt = VehicleDirt::default();
        self.camera.set_mode(CameraMode::Chase);
        self.camera.reset();
        self.status.camera_mode = String::from(self.camera.mode.as_str());
        self.snap_camera = true;
        self.vehicle.apply_to_scene_graph(&mut self.graph, &self.rig, 1.0);
        if let Some(anim) = &mut self.rider_anim {
            let w = self.vehicle.rider_weights;
            anim.update(0.0, 0.0, &w, &mut self.graph);
        }
        self.upload_skinned_meshes();
    }

    fn spawn_dummy(&mut self, ahead: f64) -> u32 {
        let fx = -self.vehicle.yaw.sin();
        let fz = -self.vehicle.yaw.cos();
        let x = self.vehicle.x + fx * ahead;
        let z = self.vehicle.z + fz * ahead;
        let y = self.world.ground_at(x, z);

        let mut body = Body::new(BodyColors::default());
        body.pose(&BodyPoseParams::default());
        body.place(
            x as f32,
            y as f32,
            z as f32,
            (self.vehicle.yaw + core::f64::consts::PI) as f32,
        );
        let id = self.next_dummy_id;
        self.next_dummy_id += 1;
        self.dummies.push(CrashDummy {
            id,
            body,
            x,
            z,
            hit: false,
        });
        if self.dummies.len() > 6 {
            self.dummies.remove(0);
        }
        id
    }

    fn trigger_crash(&mut self) {
        if self.vehicle.crashed <= 0.0 {
            if self.vehicle.speed < 8.0 {
                self.vehicle.speed = 14.0;
            }
            self.vehicle.crash("impact");
            self.launch_rider_ragdoll();
        }
    }

    fn launch_rider_ragdoll(&mut self) {
        if self.rider_ragdoll.active {
            return;
        }
        self.vehicle.apply_to_scene_graph(&mut self.graph, &self.rig, 1.0);
        let v = self.vehicle.speed.max(8.0) as f32;
        let vx = -(self.vehicle.yaw.sin() as f32) * v;
        let vz = -(self.vehicle.yaw.cos() as f32) * v;
        let launch_vel = Vec3::new(vx * 0.9, 2.2 + v * 0.10, vz * 0.9);
        if self
            .rider_ragdoll
            .start(&mut self.graph, &self.glb, launch_vel, 1.0)
        {
            self.camera.set_mode(CameraMode::Target);
            self.status.camera_mode = String::from(self.camera.mode.as_str());
            self.camera.kick(0.75);
        }
    }

    fn current_input(&self) -> VehicleInput {
        self.input_override.unwrap_or_else(|| self.keys.to_vehicle_input())
    }

    fn step_one_fixed(&mut self, dt: f64, inp: VehicleInput) {
        let dt32 = dt as f32;
        let world_ref = &self.world;
        let track_asphalt = self.track.asphalt;
        let track_ref = &self.track;

        self.vehicle.step(dt, inp, |gx, gz| {
            let s = world_ref.ground_sample(gx, gz);
            let loc = track_ref.probe(gx, gz);
            let off_track = !s.on_curb && loc.lateral.abs() > track_asphalt;
            let rough = if off_track { 0.65_f64.max(s.roughness) } else { s.roughness };
            let grip = if off_track { 0.72_f64.min(s.grip) } else { s.grip };
            GroundSample {
                height: s.height,
                grade: 0.0,
                roughness: rough,
                grip,
            }
        });

        // Static world collision (walls, hard props, roadside posts, boundaries)
        if let Some(hit) = self
            .world
            .collide_bike(self.vehicle.x, self.vehicle.z, self.vehicle.spec.collide_r)
        {
            self.vehicle.x = hit.x;
            self.vehicle.z = hit.z;
            let prev_speed = self.vehicle.speed;
            if prev_speed > 2.0 {
                let speed_before = prev_speed;
                self.vehicle.hit_wall(-hit.nz, hit.nx);
                self.camera.kick(0.6);
                self.fx.emit_crash_sparks(
                    Vec3::new(self.vehicle.x as f32, self.vehicle.y as f32 + 0.5, self.vehicle.z as f32),
                    14,
                );
                let lost = (speed_before - self.vehicle.speed) / speed_before.max(1.0);
                if speed_before > 14.0 && lost > 0.35 && self.vehicle.crashed <= 0.0 {
                    self.vehicle.crash("wall");
                }
            }
        }

        // Track location & live surface telemetry
        let gs = self.world.ground_sample(self.vehicle.x, self.vehicle.z);
        if !self.track.is_empty() {
            let loc = self.track.locate(self.vehicle.x, self.vehicle.z);
            self.track_idx = loc.index;
            self.track_lateral = loc.lateral;
            self.surface = if gs.on_curb {
                gs.surface
            } else if loc.lateral.abs() <= self.track.asphalt {
                SurfaceKind::Asphalt
            } else {
                SurfaceKind::Grass
            };
            self.vehicle.rough = if self.surface == SurfaceKind::Grass {
                0.65
            } else {
                self.surface.roughness()
            };
        } else {
            self.surface = gs.surface;
        }

        // Launch 120 Hz rider ragdoll when vehicle enters crashed state (loop-out or heavy wall hit)
        if self.vehicle.crashed > 0.0 && !self.rider_ragdoll.active {
            self.launch_rider_ragdoll();
        }

        // Vehicle-vs-Dummy broadphase via 16m SpatialHashGrid
        self.spatial_grid.clear();
        for d in &self.dummies {
            if !d.hit {
                self.spatial_grid.insert(d.id, d.x, d.z, 0.55);
            }
        }
        if self.vehicle.speed > 3.0 {
            self.spatial_grid.query(
                self.vehicle.x,
                self.vehicle.z,
                self.vehicle.spec.collide_r + 0.85,
                &mut self.spatial_hits,
            );
            if !self.spatial_hits.is_empty() {
                let vx = -self.vehicle.yaw.sin() * self.vehicle.speed;
                let vz = -self.vehicle.yaw.cos() * self.vehicle.speed;
                let n = vx.hypot(vz).max(1.0);
                let dir = Vec3::new((vx / n) as f32, 0.35, (vz / n) as f32);
                let launch = Vec3::new(
                    (vx * 0.8) as f32,
                    (2.5 + self.vehicle.speed * 0.12) as f32,
                    (vz * 0.8) as f32,
                );
                let imp_pow = (self.vehicle.speed * 0.35) as f32;
                for &hit_id in &self.spatial_hits {
                    if let Some(d) = self.dummies.iter_mut().find(|d| d.id == hit_id && !d.hit) {
                        d.hit = true;
                        d.body.to_ragdoll(launch, dt32);
                        d.body.impulse(Joint::Pelvis, dir, imp_pow, dt32);
                        self.fx.emit_blood_burst(
                            Vec3::new(d.x as f32, (self.vehicle.y + 0.9) as f32, d.z as f32),
                            launch,
                            14,
                        );
                        self.camera.kick(0.5);
                    }
                }
            }
        }

        for d in &mut self.dummies {
            if d.hit {
                d.body.step(dt32, &mut self.world);
            }
        }

        // Phase 5: Vehicle dirt, exhaust/dust/tire smoke particles, skid marks & gore simulation
        self.dirt.step(dt32, self.vehicle.speed as f32, self.surface, false);
        let vx_f = -self.vehicle.yaw.sin() as f32;
        let vz_f = -self.vehicle.yaw.cos() as f32;
        let rear_pos = Vec3::new(
            self.vehicle.x as f32 - vx_f * 0.95,
            self.vehicle.y as f32 + 0.28,
            self.vehicle.z as f32 - vz_f * 0.95,
        );
        let tire_pos = Vec3::new(
            self.vehicle.x as f32 - vx_f * 0.72,
            self.vehicle.y as f32 + 0.02,
            self.vehicle.z as f32 - vz_f * 0.72,
        );
        let spd = self.vehicle.speed as f32;
        let sliding = (inp.brake > 0.45 && spd > 4.5) || (self.vehicle.lean.abs() > 0.32 && spd > 10.0);
        self.fx.record_skid(tire_pos, 0.24, if inp.brake > 0.45 { 0.65 } else { 0.42 }, sliding && self.surface == SurfaceKind::Asphalt);

        self.fx_accum += dt32;
        if self.fx_accum >= 0.045 {
            self.fx_accum = 0.0;
            if inp.gas > 0.35 && self.vehicle.crashed <= 0.0 {
                self.fx.emit(
                    ParticleKind::Smoke,
                    rear_pos,
                    Vec3::new(-vx_f * 1.4, 0.45, -vz_f * 1.4),
                    0.55,
                );
                if self.vehicle.rpm > self.vehicle.spec.phys.redline * 0.82 {
                    self.fx.emit(
                        ParticleKind::Flame,
                        rear_pos,
                        Vec3::new(-vx_f * 3.2, 0.2, -vz_f * 3.2),
                        0.16,
                    );
                }
            }
            if matches!(self.surface, SurfaceKind::Grass | SurfaceKind::Dirt) && spd > 3.5 {
                self.fx.emit(
                    ParticleKind::Dust,
                    tire_pos + Vec3::new(0.0, 0.12, 0.0),
                    Vec3::new(-vx_f * 1.8, 0.6, -vz_f * 1.8),
                    0.75,
                );
            }
            if sliding {
                self.fx.emit(
                    ParticleKind::TireSmoke,
                    tire_pos + Vec3::new(0.0, 0.10, 0.0),
                    Vec3::new(-vx_f * 0.8, 0.55, -vz_f * 0.8),
                    0.65,
                );
            }
        }
        let world_ref2 = &self.world;
        self.fx
            .update(dt32, |gx, gz| world_ref2.ground_at(f64::from(gx), f64::from(gz)) as f32);

        // Update vehicle scene nodes, rider pose OR 120 Hz detached rider ragdoll
        self.vehicle.apply_to_scene_graph(&mut self.graph, &self.rig, 1.0);
        if self.rider_ragdoll.active {
            self.rider_ragdoll
                .update(dt32, &mut self.world, &mut self.graph);
        } else if let Some(anim) = &mut self.rider_anim {
            let w = self.vehicle.rider_weights;
            anim.update(dt32, self.vehicle.speed as f32, &w, &mut self.graph);
        }
    }

    fn upload_skinned_meshes(&mut self) {
        if !self.skinner.has_skinned_meshes() {
            return;
        }
        let n_targets = self.skinner.targets.len();
        for ti in 0..n_targets {
            if let Some((mi, pi)) =
                self.skinner
                    .skin_target(ti, &self.glb, &self.graph, &mut self.skin_scratch)
            {
                self.vert_scratch.clear();
                self.vert_scratch.extend(self.skin_scratch.iter().map(|v| MeshVertex {
                    position: v.position,
                    normal: v.normal,
                    uv: v.uv,
                }));
                self.renderer
                    .update_asset_primitive_vertices(mi, pi, &self.vert_scratch);
            }
        }
    }

    fn build_extra_draws(&mut self) {
        self.extra_scratch.clear();

        // 1. Articulated crash mannequins (`Body`)
        for d in &self.dummies {
            self.limb_scratch.clear();
            d.body.limb_draws(&mut self.limb_scratch);
            for l in &self.limb_scratch {
                self.extra_scratch.push(ExtraDraw {
                    shape: match l.shape {
                        DebugShape::Box => ExtraShape::Box,
                        DebugShape::Sphere => ExtraShape::Sphere,
                    },
                    model: l.model,
                    color: l.color,
                    roughness: l.roughness,
                    emissive: [0.0, 0.0, 0.0],
                });
            }
        }

        // 2. Optional PhysicsDebugDraw overlay (`F3`)
        self.debug_draw.clear();
        if self.debug_draw.enabled {
            for w in &self.world.data.walls {
                let cx = ((w.x0 + w.x1) * 0.5) as f32;
                let cz = ((w.z0 + w.z1) * 0.5) as f32;
                let sx = (w.x1 - w.x0) as f32 + 0.15;
                let sz = (w.z1 - w.z0) as f32 + 0.15;
                self.debug_draw
                    .push_box(Vec3::new(cx, 4.6, cz), Vec3::new(sx, 0.16, sz), [0.95, 0.25, 0.20, 1.0]);
            }
            for (i, s) in self.world.data.solids.iter().enumerate() {
                let is_curb = self.world.data.solid_curb.get(i).copied().unwrap_or(false);
                let cx = ((s.x0 + s.x1) * 0.5) as f32;
                let cz = ((s.z0 + s.z1) * 0.5) as f32;
                let sx = (s.x1 - s.x0) as f32;
                let sz = (s.z1 - s.z0) as f32;
                let (y, col) = if is_curb {
                    (0.24, [0.20, 0.82, 0.95, 1.0])
                } else {
                    (1.30, [0.98, 0.50, 0.15, 1.0])
                };
                self.debug_draw
                    .push_box(Vec3::new(cx, y, cz), Vec3::new(sx, 0.08, sz), col);
            }
            self.debug_draw.push_sphere(
                Vec3::new(
                    self.vehicle.x as f32,
                    self.vehicle.y as f32 + 0.5,
                    self.vehicle.z as f32,
                ),
                self.vehicle.spec.collide_r as f32,
                [0.25, 0.95, 0.45, 1.0],
            );
            for d in &self.dummies {
                d.body.emit_debug(&mut self.debug_draw);
            }
            self.rider_ragdoll.emit_debug(&mut self.debug_draw);

            for item in &self.debug_draw.items {
                self.extra_scratch.push(ExtraDraw {
                    shape: match item.shape {
                        DebugShape::Box => ExtraShape::Box,
                        DebugShape::Sphere => ExtraShape::Sphere,
                    },
                    model: item.model,
                    color: item.color,
                    roughness: 0.4,
                    emissive: item.emissive,
                });
            }
        }
    }

    fn sync_canvas_size(&mut self) -> (u32, u32, f32) {
        let dpr = (self.window.device_pixel_ratio() as f32).clamp(1.0, 2.0);
        let css_w = self.canvas.client_width().max(1) as f32;
        let css_h = self.canvas.client_height().max(1) as f32;
        let phys_w = (css_w * dpr).round().max(1.0) as u32;
        let phys_h = (css_h * dpr).round().max(1.0) as u32;

        if self.canvas.width() != phys_w || self.canvas.height() != phys_h {
            self.canvas.set_width(phys_w);
            self.canvas.set_height(phys_h);
        }
        self.renderer.resize(phys_w, phys_h);
        (phys_w, phys_h, dpr)
    }

    fn update_camera(&mut self, cam_dt: f32, aspect: f32) -> p3ge_scene::CameraFrame {
        let focus_pos = if self.rider_ragdoll.active {
            self.rider_ragdoll.hips().unwrap_or_else(|| {
                Vec3::new(
                    self.vehicle.x as f32,
                    self.vehicle.y as f32,
                    self.vehicle.z as f32,
                )
            })
        } else {
            Vec3::new(
                self.vehicle.x as f32,
                self.vehicle.y as f32,
                self.vehicle.z as f32,
            )
        };
        let target = CameraTarget {
            position: focus_pos,
            yaw: self.vehicle.yaw as f32,
            speed: self.vehicle.speed as f32,
            pitch: self.vehicle.pitch as f32,
            is_car: self.vehicle.spec.car,
        };
        let snap = self.metrics.frame_count == 0 || self.snap_camera;
        self.snap_camera = false;
        let w = &self.world;
        self.camera.update(
            cam_dt,
            target,
            aspect,
            snap,
            |gx, gz| w.ground_at(f64::from(gx), f64::from(gz)) as f32,
            Some(|ax, az, bx, bz, y| {
                w.clamp_camera(
                    f64::from(ax),
                    f64::from(az),
                    f64::from(bx),
                    f64::from(bz),
                    f64::from(y),
                ) as f32
            }),
        )
    }

    fn tick_and_render(&mut self, now_ms: f64) {
        let perf = self.window.performance();
        let frame_dt_sec = match self.last_raf_ms {
            Some(prev) => ((now_ms - prev) * 0.001).clamp(0.0, 0.25),
            None => self.clock.fixed_dt(),
        };
        self.last_raf_ms = Some(now_ms);

        let inp = self.current_input();
        let sim_t0 = perf.as_ref().map(|p| p.now()).unwrap_or(0.0);
        if !self.status.paused {
            let batch = self.clock.advance(frame_dt_sec);
            for _ in 0..batch.steps {
                self.step_one_fixed(batch.fixed_dt, inp);
            }
            self.last_alpha = batch.alpha;
        }
        let sim_t1 = perf.as_ref().map(|p| p.now()).unwrap_or(0.0);
        let sim_ms = (sim_t1 - sim_t0).max(0.0);

        let (w, h, dpr) = self.sync_canvas_size();
        let aspect = (w as f32) / (h.max(1) as f32);

        if !self.rider_ragdoll.active {
            self.vehicle
                .apply_to_scene_graph(&mut self.graph, &self.rig, self.last_alpha);
        }
        self.upload_skinned_meshes();
        self.build_extra_draws();

        let cam_dt = if self.status.paused {
            0.0
        } else {
            frame_dt_sec.min(0.05) as f32
        };
        let cam_frame = self.update_camera(cam_dt, aspect);
        let view = SceneViewState {
            eye: cam_frame.eye,
            target: cam_frame.target,
            fov_y_rad: cam_frame.fov_y_rad,
            aspect,
            time_sec: self.metrics.uptime_sec as f32,
        };

        // Phase 5: Dynamic quality controller, chunked grass streaming & punctual point lights
        if let Some(next_tier) = self.quality_ctrl.update(frame_dt_sec as f32) {
            self.renderer.set_quality_tier(next_tier);
        }
        let q = self.renderer.quality_settings();
        self.grass.update(
            &self.world,
            Some(&self.track),
            [cam_frame.eye.x, cam_frame.eye.z],
            q.grass_radius,
            q.grass_density,
            q.grass_max_instances,
        );
        if self.grass.take_dirty() {
            self.renderer.upload_grass_instances(self.grass.instances());
        }

        self.point_lights.clear();
        let fx = -self.vehicle.yaw.sin() as f32;
        let fz = -self.vehicle.yaw.cos() as f32;
        let vx = self.vehicle.x as f32;
        let vy = self.vehicle.y as f32;
        let vz = self.vehicle.z as f32;
        // Vehicle headlight pool + taillight glow
        self.point_lights.push(GpuPointLight::new(
            Vec3::new(vx + fx * 3.8, vy + 0.85, vz + fz * 3.8),
            12.0,
            [1.0, 0.94, 0.82],
            2.6,
        ));
        let brake_boost = if inp.brake > 0.2 { 3.2 } else { 1.1 };
        self.point_lights.push(GpuPointLight::new(
            Vec3::new(vx - fx * 1.4, vy + 0.72, vz - fz * 1.4),
            5.5,
            [1.0, 0.12, 0.08],
            brake_boost,
        ));

        let extras = RenderFrameExtras {
            extra_draws: &self.extra_scratch,
            point_lights: &self.point_lights,
            soft_particles: self.fx.soft_particles(),
            glow_particles: self.fx.glow_particles(),
            skids: self.fx.skids(),
            splats: self.fx.splats(),
            vehicle_dirt: self.dirt.as_uniform(),
            grass_push: [vx, vy, vz, 1.8],
            speed_kmh: self.vehicle.kmh() as f32,
            ..Default::default()
        };
        let render_stats = self.renderer.render_frame(&view, Some(&self.graph), &extras);
        self.metrics.record(frame_dt_sec, sim_ms);

        self.status.ready = true;
        self.status.width = w;
        self.status.height = h;
        self.status.dpr = dpr;
        self.status.fps = self.metrics.fps;
        self.status.frame_time_ms = self.metrics.frame_time_ms;
        self.status.sim_time_ms = self.metrics.sim_time_ms;
        self.status.fixed_hz = self.clock.fixed_hz() as f32;
        self.status.fixed_steps = self.clock.total_steps();
        self.status.frame_count = self.metrics.frame_count;
        self.status.draw_calls = render_stats.draw_calls;
        self.status.culled_draws = render_stats.culled_draws;
        self.status.triangles = render_stats.triangles;
        self.status.wasm_memory_bytes = wasm_memory_bytes();
        self.status.uptime_sec = self.metrics.uptime_sec;
        self.status.camera_mode = String::from(self.camera.mode.as_str());
    }

    fn step_fixed_manual(&mut self, count: u32) {
        let n = count.clamp(1, 1200);
        let dt = self.clock.fixed_dt();
        let inp = self.current_input();
        let aspect = (self.status.width.max(1) as f32) / (self.status.height.max(1) as f32);
        for _ in 0..n {
            self.step_one_fixed(dt, inp);
            let _ = self.update_camera(dt as f32, aspect);
        }
        self.clock.record_manual_steps(n);
        self.last_alpha = 1.0;
        self.status.fixed_steps = self.clock.total_steps();
        self.upload_skinned_meshes();
    }

    fn load_world_json(&mut self, raw: &str) -> Result<(), String> {
        let new_world = World::from_json(raw).map_err(|e| e.to_string())?;
        let env_buf = build_drive_circuit_buffer(&new_world.data, &p3ge_world::TrackData {
            points: self.track.points.clone(),
            half_width: self.track.half_width,
            asphalt: Some(self.track.asphalt),
            barrier: Some(self.track.barrier),
            length: self.track.length,
            spawn: self.track.spawn.clone(),
        });
        self.world = new_world;
        self.grass.clear();
        self.renderer.set_environment(env_buf);
        Ok(())
    }

    fn status_js_object(&self) -> JsValue {
        let obj = js_sys::Object::new();
        let s = &self.status;
        let v = &self.vehicle;

        let set = |k: &str, val: JsValue| {
            let _ = js_sys::Reflect::set(&obj, &k.into(), &val);
        };
        set("ready", s.ready.into());
        set("engine", s.engine.into());
        set("version", s.version.into());
        set("backend", s.backend.clone().into());
        set("adapter", s.adapter.clone().into());
        set("width", s.width.into());
        set("height", s.height.into());
        set("fps", (s.fps as f64).into());
        set("fixedHz", (s.fixed_hz as f64).into());
        set("fixedSteps", (s.fixed_steps as f64).into());
        set("frameCount", (s.frame_count as f64).into());
        set("drawCalls", s.draw_calls.into());
        set("culledDraws", s.culled_draws.into());
        set("triangles", s.triangles.into());
        set("wasmMemoryBytes", (s.wasm_memory_bytes as f64).into());
        set("paused", s.paused.into());
        set("cameraMode", s.camera_mode.clone().into());

        // Vehicle + World + Track
        set("vehicleId", v.spec.id.clone().into());
        set("quad", v.spec.quad.into());
        set("physicsModel", v.spec.model.as_str().into());
        set("kmh", v.kmh().into());
        set("gear", v.gear.into());
        set("rpm", v.rpm.into());
        set("redline", v.spec.phys.redline.into());
        set("leanDeg", v.lean.to_degrees().into());
        set("pitchDeg", v.pitch.to_degrees().into());
        set("crashed", (v.crashed > 0.0).into());
        set("posX", v.x.into());
        set("posY", v.y.into());
        set("posZ", v.z.into());
        set("surface", self.surface.as_str().into());
        set("trackIdx", (self.track_idx as u32).into());
        set("trackCount", (self.track.len() as u32).into());
        set("trackLateral", self.track_lateral.into());

        // Animation + Ragdoll + Dummies + Debug
        set(
            "riderLayers",
            (self
                .rider_anim
                .as_ref()
                .map(|a| a.active_layer_count())
                .unwrap_or(0) as u32)
                .into(),
        );
        set("riderSkinned", self.skinner.has_skinned_meshes().into());
        set("riderRagdoll", self.rider_ragdoll.active.into());
        set("riderSettled", self.rider_ragdoll.settled().into());
        if let Some(hips) = self.rider_ragdoll.hips() {
            set("riderHipsX", (hips.x as f64).into());
            set("riderHipsY", (hips.y as f64).into());
            set("riderHipsZ", (hips.z as f64).into());
        }
        set("dummyCount", (self.dummies.len() as u32).into());
        let hit_dummies = self.dummies.iter().filter(|d| d.hit).count() as u32;
        let sleeping_dummies = self.dummies.iter().filter(|d| d.body.sleeping).count() as u32;
        set("dummyHitCount", hit_dummies.into());
        set("dummySleepingCount", sleeping_dummies.into());
        set("debugDraw", self.debug_draw.enabled.into());

        // Phase 5: Quality tier, CSM, HDR, bloom, AO, grass, particles, skids, gore, dirt
        let q = self.renderer.quality_settings();
        set("qualityTier", q.tier.as_str().into());
        set("qualityAuto", self.quality_ctrl.is_auto().into());
        set("shadowCascades", q.shadow_cascades.into());
        set("shadowRes", q.shadow_resolution.into());
        set("bloomEnabled", q.bloom_enabled.into());
        set("aoEnabled", q.ao_enabled.into());
        set("hdrEnabled", q.hdr_enabled.into());
        set("grassInstances", (self.grass.instances().len() as u32).into());
        set("activeParticles", (self.fx.active_particle_count() as u32).into());
        set("skidQuads", (self.fx.skids().len() as u32).into());
        set("goreSplats", (self.fx.splats().len() as u32).into());
        set("dirtLevel", (self.dirt.level() as f64).into());

        obj.into()
    }
}

fn spec_for_id(id: &str) -> (VehicleSpec, &'static str) {
    if id.eq_ignore_ascii_case("atv") {
        (VehicleSpec::atv(), "../drive/assets/atv.glb")
    } else {
        (VehicleSpec::chopper(), "../drive/assets/chopper.glb")
    }
}

async fn fetch_glb(window: &Window, url: &str) -> Result<LoadedGlb, String> {
    let resp_val = JsFuture::from(window.fetch_with_str(url))
        .await
        .map_err(|e| format!("fetch({url}) failed: {e:?}"))?;
    let resp: Response = resp_val
        .dyn_into()
        .map_err(|_| String::from("invalid fetch Response"))?;
    if !resp.ok() {
        return Err(format!("fetch({url}) HTTP {}", resp.status()));
    }
    let buf_promise = resp
        .array_buffer()
        .map_err(|e| format!("array_buffer failed: {e:?}"))?;
    let buf = JsFuture::from(buf_promise)
        .await
        .map_err(|e| format!("array_buffer await failed: {e:?}"))?;
    let bytes = js_sys::Uint8Array::new(&buf).to_vec();
    let file_name = url.rsplit('/').next().unwrap_or(url);
    load_glb_bytes(file_name, &bytes).map_err(|e| e.to_string())
}

fn wasm_memory_bytes() -> u64 {
    let mem = wasm_bindgen::memory();
    if let Ok(wasm_mem) = mem.dyn_into::<js_sys::WebAssembly::Memory>() {
        if let Ok(buf) = wasm_mem.buffer().dyn_into::<js_sys::ArrayBuffer>() {
            return buf.byte_length() as u64;
        }
    }
    0
}

fn attach_controls(state: &Rc<RefCell<WorldApp>>, canvas: &HtmlCanvasElement, window: &Window) {
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
            let mut s = st.borrow_mut();
            s.camera.set_dragging(true);
            s.last_ptr_x = e.client_x() as f32;
            s.last_ptr_y = e.client_y() as f32;
        });
        let _ = canvas.add_event_listener_with_callback("pointerdown", cb.as_ref().unchecked_ref());
        cb.forget();
    }
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
            let mut s = st.borrow_mut();
            if !s.camera.dragging {
                return;
            }
            let x = e.client_x() as f32;
            let y = e.client_y() as f32;
            let dx = x - s.last_ptr_x;
            let dy = y - s.last_ptr_y;
            s.last_ptr_x = x;
            s.last_ptr_y = y;
            let min_dim = (s.canvas.client_width().min(s.canvas.client_height())).max(240) as f32;
            s.camera.on_drag(dx, dy, min_dim);
        });
        let _ = window.add_event_listener_with_callback("pointermove", cb.as_ref().unchecked_ref());
        cb.forget();
    }
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |_e: PointerEvent| {
            st.borrow_mut().camera.set_dragging(false);
        });
        let _ = window.add_event_listener_with_callback("pointerup", cb.as_ref().unchecked_ref());
        let _ =
            window.add_event_listener_with_callback("pointercancel", cb.as_ref().unchecked_ref());
        cb.forget();
    }
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(WheelEvent)>::new(move |e: WheelEvent| {
            e.prevent_default();
            st.borrow_mut().camera.on_zoom_wheel(e.delta_y() as f32);
        });
        let _ = canvas.add_event_listener_with_callback("wheel", cb.as_ref().unchecked_ref());
        cb.forget();
    }
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
            let mut s = st.borrow_mut();
            match e.code().as_str() {
                "ArrowUp" | "KeyW" => {
                    e.prevent_default();
                    s.keys.up = true;
                }
                "ArrowDown" | "KeyS" => {
                    e.prevent_default();
                    s.keys.down = true;
                }
                "ArrowLeft" | "KeyA" => {
                    e.prevent_default();
                    s.keys.left = true;
                }
                "ArrowRight" | "KeyD" => {
                    e.prevent_default();
                    s.keys.right = true;
                }
                "Space" => {
                    e.prevent_default();
                    s.keys.lift = true;
                }
                "KeyB" => {
                    s.spawn_dummy(14.0);
                }
                "KeyK" => {
                    s.trigger_crash();
                }
                "F3" => {
                    e.prevent_default();
                    s.debug_draw.enabled = !s.debug_draw.enabled;
                }
                "KeyC" => {
                    let next = s.camera.mode.next();
                    s.camera.set_mode(next);
                    s.status.camera_mode = String::from(next.as_str());
                }
                "KeyM" => {
                    let next = match s.vehicle.spec.model {
                        PhysicsModel::LegacyCompat => PhysicsModel::DynamicSim,
                        PhysicsModel::DynamicSim => PhysicsModel::LegacyCompat,
                    };
                    s.vehicle.set_physics_model(next);
                }
                "KeyR" => {
                    s.reset_run();
                }
                "KeyP" => {
                    s.status.paused = !s.status.paused;
                }
                _ => {}
            }
        });
        let _ = window.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref());
        cb.forget();
    }
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
            let mut s = st.borrow_mut();
            match e.code().as_str() {
                "ArrowUp" | "KeyW" => s.keys.up = false,
                "ArrowDown" | "KeyS" => s.keys.down = false,
                "ArrowLeft" | "KeyA" => s.keys.left = false,
                "ArrowRight" | "KeyD" => s.keys.right = false,
                "Space" => s.keys.lift = false,
                _ => {}
            }
        });
        let _ = window.add_event_listener_with_callback("keyup", cb.as_ref().unchecked_ref());
        cb.forget();
    }
}

fn expose_world_api(state: &Rc<RefCell<WorldApp>>, window: &Window) {
    let api = js_sys::Object::new();

    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> JsValue>::new(move || st.borrow().status_js_object());
        let _ = js_sys::Reflect::set(&api, &"status".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(JsValue)>::new(move |val: JsValue| {
            let get = |k: &str| {
                js_sys::Reflect::get(&val, &k.into())
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0)
            };
            st.borrow_mut().input_override = Some(VehicleInput {
                gas: get("gas"),
                brake: get("brake"),
                steer: get("steer"),
                lift: get("lift"),
                no_reverse: false,
            });
        });
        let _ = js_sys::Reflect::set(&api, &"setInput".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut()>::new(move || {
            st.borrow_mut().input_override = None;
        });
        let _ = js_sys::Reflect::set(&api, &"clearInputOverride".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(u32)>::new(move |n: u32| {
            st.borrow_mut().step_fixed_manual(n);
        });
        let _ = js_sys::Reflect::set(&api, &"stepFixed".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(bool)>::new(move |p: bool| {
            st.borrow_mut().status.paused = p;
        });
        let _ = js_sys::Reflect::set(&api, &"setPaused".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut()>::new(move || {
            st.borrow_mut().reset_run();
        });
        let _ = js_sys::Reflect::set(&api, &"reset".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(Option<f64>) -> u32>::new(move |ahead: Option<f64>| {
            st.borrow_mut().spawn_dummy(ahead.unwrap_or(14.0))
        });
        let _ = js_sys::Reflect::set(&api, &"spawnDummy".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut()>::new(move || {
            st.borrow_mut().trigger_crash();
        });
        let _ = js_sys::Reflect::set(&api, &"triggerCrash".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> bool>::new(move || {
            let mut s = st.borrow_mut();
            s.debug_draw.enabled = !s.debug_draw.enabled;
            s.debug_draw.enabled
        });
        let _ = js_sys::Reflect::set(&api, &"toggleDebug".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String) -> bool>::new(move |name: String| {
            if let Some(m) = PhysicsModel::from_name(&name) {
                st.borrow_mut().vehicle.set_physics_model(m);
                true
            } else {
                false
            }
        });
        let _ = js_sys::Reflect::set(&api, &"setPhysicsModel".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String) -> bool>::new(move |name: String| {
            let mut s = st.borrow_mut();
            if name.eq_ignore_ascii_case("auto") {
                s.quality_ctrl.set_auto(true);
                return true;
            }
            if let Some(tier) = QualityTier::from_str_name(&name) {
                s.quality_ctrl.set_manual(tier);
                s.renderer.set_quality_tier(tier);
                true
            } else {
                false
            }
        });
        let _ = js_sys::Reflect::set(&api, &"setQualityTier".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(f32, f32, f32)>::new(move |mud: f32, foam: f32, wet: f32| {
            let mut s = st.borrow_mut();
            s.dirt.mud = mud.clamp(0.0, 1.0);
            s.dirt.foam = foam.clamp(0.0, 1.0);
            s.dirt.wet = wet.clamp(0.0, 1.0);
        });
        let _ = js_sys::Reflect::set(&api, &"setDirt".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String) -> bool>::new(move |name: String| {
            if let Some(m) = CameraMode::from_name(&name) {
                let mut s = st.borrow_mut();
                s.camera.set_mode(m);
                s.status.camera_mode = String::from(m.as_str());
                true
            } else {
                false
            }
        });
        let _ = js_sys::Reflect::set(&api, &"setCameraMode".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String) -> Result<bool, JsValue>>::new(move |raw: String| {
            st.borrow_mut()
                .load_world_json(&raw)
                .map(|_| true)
                .map_err(|e| JsValue::from_str(&e))
        });
        let _ = js_sys::Reflect::set(&api, &"loadWorldJson".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let win = window.clone();
        let f = Closure::<dyn FnMut(String) -> js_sys::Promise>::new(move |id: String| {
            let st2 = Rc::clone(&st);
            let win2 = win.clone();
            future_to_promise(async move {
                let (spec, url) = spec_for_id(&id);
                let glb = fetch_glb(&win2, url)
                    .await
                    .map_err(|e| JsValue::from_str(&e))?;
                let mut s = st2.borrow_mut();
                let cur_model = s.vehicle.spec.model;
                s.load_vehicle_glb(glb, spec, cur_model);
                Ok(s.status_js_object())
            })
        });
        let _ = js_sys::Reflect::set(&api, &"switchVehicle".into(), f.as_ref());
        f.forget();
    }

    let _ = js_sys::Reflect::set(window, &"p3geWorld".into(), &api);
}

/// Initializes the Phase 4 P3GE Rust + WASM full oval drive world with skinned rider & ragdolls.
#[wasm_bindgen]
pub async fn start_p3ge_world(
    canvas_id: String,
    initial_vehicle: Option<String>,
) -> Result<JsValue, JsValue> {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&format!("P3GE Rust panic: {info}").into());
    }));

    let window = web_sys::window().ok_or_else(|| JsValue::from_str("window unavailable"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("document unavailable"))?;
    let el = document
        .get_element_by_id(&canvas_id)
        .ok_or_else(|| JsValue::from_str(&format!("canvas #{canvas_id} not found")))?;
    let canvas = el
        .dyn_into::<HtmlCanvasElement>()
        .map_err(|_| JsValue::from_str("element is not an HTMLCanvasElement"))?;

    let dpr = (window.device_pixel_ratio() as f32).clamp(1.0, 2.0);
    let w = ((canvas.client_width().max(1) as f32) * dpr).round().max(1.0) as u32;
    let h = ((canvas.client_height().max(1) as f32) * dpr).round().max(1.0) as u32;
    canvas.set_width(w);
    canvas.set_height(h);

    let (world_data, track_data) = build_drive_oval_circuit(true);
    let env_buf = build_drive_circuit_buffer(&world_data, &track_data);
    let spawn_pos = track_data
        .spawn
        .as_ref()
        .map(|s| s.position)
        .unwrap_or([125.0, 0.0, 0.0]);
    let spawn_yaw = track_data.spawn.as_ref().map(|s| s.yaw).unwrap_or(0.0);
    let world = World::from_data(world_data);
    let track = Track::from_data(track_data);

    let renderer = SceneRenderer::init_with_environment(canvas.clone(), w, h, env_buf)
        .await
        .map_err(|e| JsValue::from_str(&e))?;

    let binfo = renderer.backend_info().clone();
    let mut status = RuntimeStatus::default();
    status.backend = binfo.backend;
    status.adapter = binfo.adapter;
    status.surface_format = binfo.surface_format;
    status.width = w;
    status.height = h;
    status.dpr = dpr;
    status.camera_mode = String::from("chase");

    let vid = initial_vehicle.as_deref().unwrap_or("chopper");
    let (base_spec, url) = spec_for_id(vid);
    let glb = fetch_glb(&window, url)
        .await
        .map_err(|e| JsValue::from_str(&e))?;

    let mut app = WorldApp {
        canvas: canvas.clone(),
        window: window.clone(),
        renderer,
        clock: FixedTimestep::new(60.0),
        metrics: FrameMetrics::default(),
        camera: ChaseCamera::new(CameraMode::Chase, false),
        world,
        track,
        spawn_pos,
        spawn_yaw,
        glb: glb.clone(),
        vehicle: Vehicle::new(base_spec.clone()),
        graph: SceneGraph::default(),
        rig: VehicleRigHandles::default(),
        rider_anim: None,
        skinner: CpuSkinner::default(),
        skin_scratch: Vec::new(),
        vert_scratch: Vec::new(),
        rider_ragdoll: RiderRagdoll::new(),
        dummies: Vec::new(),
        next_dummy_id: 1,
        spatial_grid: SpatialHashGrid::default(),
        spatial_hits: Vec::new(),
        debug_draw: PhysicsDebugDraw::default(),
        limb_scratch: Vec::new(),
        extra_scratch: Vec::new(),
        quality_ctrl: DynamicQualityController::new(QualityTier::High, false, false),
        grass: GrassSystem::new(),
        fx: FxSystem::new(),
        dirt: VehicleDirt::default(),
        point_lights: Vec::with_capacity(8),
        fx_accum: 0.0,
        surface: SurfaceKind::Asphalt,
        track_idx: 0,
        track_lateral: 0.0,
        keys: KeyState::default(),
        input_override: None,
        status,
        last_raf_ms: None,
        last_alpha: 0.0,
        snap_camera: true,
        last_ptr_x: 0.0,
        last_ptr_y: 0.0,
    };
    app.load_vehicle_glb(glb, base_spec, PhysicsModel::LegacyCompat);

    let state = Rc::new(RefCell::new(app));
    attach_controls(&state, &canvas, &window);
    expose_world_api(&state, &window);

    let now0 = window.performance().map(|p| p.now()).unwrap_or(0.0);
    state.borrow_mut().tick_and_render(now0);
    let initial_status = state.borrow().status_js_object();

    let raf_slot: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::new(RefCell::new(None));
    let raf_slot_loop = Rc::clone(&raf_slot);
    let st_loop = Rc::clone(&state);
    let win_loop = window.clone();

    *raf_slot.borrow_mut() = Some(Closure::new(move |ts_ms: f64| {
        st_loop.borrow_mut().tick_and_render(ts_ms);
        if let Some(cb) = raf_slot_loop.borrow().as_ref() {
            let _ = win_loop.request_animation_frame(cb.as_ref().unchecked_ref());
        }
    }));

    if let Some(cb) = raf_slot.borrow().as_ref() {
        let _ = window.request_animation_frame(cb.as_ref().unchecked_ref());
    }

    Ok(initial_status)
}
