//! Phase 6 Rust + WASM open-world traffic, crowd, autopilot, audio & mobile HUD runtime (`start_p3ge_traffic`).
//!
//! Integrates:
//! - `p3ge-ai`: IDM `Traffic` (28 cars, signals, `maganda` neon lane-changers), `Crowd` (24 articulated
//!   pedestrians with panic & speech bubbles), and pure-pursuit `Autopilot` (`A`)
//! - `p3ge-audio`: WebAudio harmonic `EngineSound`, procedural SFX (horn `H`, crash, shift),
//!   FM `Radio` (`Q`: Rock FM / Soft FM / Gece FM / Off), and Web Speech `Voice` (`V`)
//! - `p3ge-renderer`: Full Phase 5 HDR PBR, CSM shadows, triplanar world, instanced grass & FX
//! - Exposes `window.p3geTraffic` including `mapSnapshot()` for live Minimap/BigMap & bubble overlays

use core::cell::RefCell;
use p3ge_ai::{Autopilot, Crowd, PedState, SignalState, Traffic, TrafficEvent};
use p3ge_animation::{CpuSkinner, RiderAnimator, SkinnedVertex};
use p3ge_assets::{load_glb_bytes, LoadedGlb};
use p3ge_audio::AudioEngine;
use p3ge_core::{FixedTimestep, FrameMetrics, RuntimeStatus};
use p3ge_math::{Mat4, Vec3};
use p3ge_physics::{BodyLimbDraw, DebugShape, RiderRagdoll};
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

struct TrafficApp {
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
    traffic: Traffic,
    crowd: Crowd,
    autopilot: Autopilot,
    audio: AudioEngine,
    prev_gear: u8,
    quality_ctrl: DynamicQualityController,
    grass: GrassSystem,
    fx: FxSystem,
    dirt: VehicleDirt,
    point_lights: Vec<GpuPointLight>,
    limb_scratch: Vec<BodyLimbDraw>,
    extra_scratch: Vec<ExtraDraw>,
    fx_accum: f32,
    surface: SurfaceKind,
    track_idx: usize,
    keys: KeyState,
    input_override: Option<VehicleInput>,
    status: RuntimeStatus,
    last_raf_ms: Option<f64>,
    last_alpha: f64,
    snap_camera: bool,
    last_ptr_x: f32,
    last_ptr_y: f32,
}

impl TrafficApp {
    fn load_vehicle_glb(&mut self, glb: LoadedGlb, base_spec: VehicleSpec) {
        let mut spec = base_spec;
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
        self.glb = glb;
        self.vehicle = vehicle;
        self.prev_gear = self.vehicle.gear;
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
        self.prev_gear = self.vehicle.gear;
        self.track.reset(self.spawn_pos[0], self.spawn_pos[2]);
        self.fx.clear();
        self.dirt = VehicleDirt::default();
        self.camera.set_mode(CameraMode::Chase);
        self.camera.reset();
        self.snap_camera = true;
    }

    fn honk(&mut self) -> usize {
        self.audio.unlock();
        self.audio.play_horn();
        self.crowd
            .scare([self.vehicle.x, self.vehicle.y, self.vehicle.z], 22.0)
    }

    fn current_input(&mut self, dt: f64) -> VehicleInput {
        if let Some(ov) = self.input_override {
            return ov;
        }
        if self.autopilot.enabled {
            return self
                .autopilot
                .drive(&self.vehicle, &self.track, Some(&self.traffic), self.track_idx, dt);
        }
        self.keys.to_vehicle_input()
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
            GroundSample {
                height: s.height,
                grade: 0.0,
                roughness: if off_track { 0.65_f64.max(s.roughness) } else { s.roughness },
                grip: if off_track { 0.72_f64.min(s.grip) } else { s.grip },
            }
        });

        if self.vehicle.gear != self.prev_gear {
            self.prev_gear = self.vehicle.gear;
            self.audio.play_shift();
        }

        // Static world collision
        if let Some(hit) = self
            .world
            .collide_bike(self.vehicle.x, self.vehicle.z, self.vehicle.spec.collide_r)
        {
            self.vehicle.x = hit.x;
            self.vehicle.z = hit.z;
            if self.vehicle.speed > 2.0 {
                let before = self.vehicle.speed;
                self.vehicle.hit_wall(-hit.nz, hit.nx);
                self.camera.kick(0.5);
                self.audio.play_crash((before / 25.0) as f32);
                self.fx.emit_crash_sparks(
                    Vec3::new(self.vehicle.x as f32, self.vehicle.y as f32 + 0.5, self.vehicle.z as f32),
                    12,
                );
            }
        }

        // IDM Traffic step & player collision
        self.traffic.step(
            dt,
            &self.world,
            [self.vehicle.x, self.vehicle.y, self.vehicle.z],
            self.vehicle.speed,
        );
        if let Some((nx, nz, hit_nx, hit_nz, _cid)) = self.traffic.collide_player(
            self.vehicle.x,
            self.vehicle.z,
            self.vehicle.spec.collide_r,
            self.vehicle.speed,
        ) {
            self.vehicle.x = nx;
            self.vehicle.z = nz;
            self.vehicle.hit_wall(-hit_nz, hit_nx);
            self.camera.kick(0.65);
            self.audio.play_crash(0.75);
            self.fx.emit_crash_sparks(
                Vec3::new(self.vehicle.x as f32, self.vehicle.y as f32 + 0.55, self.vehicle.z as f32),
                14,
            );
        }
        for ev in &self.traffic.events {
            if let TrafficEvent::Honk { .. } = ev {
                self.audio.play_horn();
            }
        }

        // Track & surface update
        let gs = self.world.ground_sample(self.vehicle.x, self.vehicle.z);
        if !self.track.is_empty() {
            let loc = self.track.locate(self.vehicle.x, self.vehicle.z);
            self.track_idx = loc.index;
            self.surface = if gs.on_curb {
                gs.surface
            } else if loc.lateral.abs() <= self.track.asphalt {
                SurfaceKind::Asphalt
            } else {
                SurfaceKind::Grass
            };
        } else {
            self.surface = gs.surface;
        }

        // Crowd walk / panic / knockdown / revive
        let vx = -self.vehicle.yaw.sin() * self.vehicle.speed;
        let vz = -self.vehicle.yaw.cos() * self.vehicle.speed;
        let ped_hits = self.crowd.hit_test(
            self.vehicle.x,
            self.vehicle.z,
            self.vehicle.spec.collide_r,
            vx,
            vz,
            self.vehicle.speed,
            dt32,
        );
        for hp in ped_hits {
            self.fx.emit_blood_burst(
                Vec3::new(hp[0], hp[1], hp[2]),
                Vec3::new(vx as f32, 2.0, vz as f32),
                12,
            );
            self.audio.play_crash(0.5);
            self.camera.kick(0.4);
        }
        self.crowd.step(dt32, &mut self.world);

        // Dirt & FX
        self.dirt.step(dt32, self.vehicle.speed as f32, self.surface, false);
        let vx_f = -self.vehicle.yaw.sin() as f32;
        let vz_f = -self.vehicle.yaw.cos() as f32;
        let rear_pos = Vec3::new(
            self.vehicle.x as f32 - vx_f * 0.95,
            self.vehicle.y as f32 + 0.28,
            self.vehicle.z as f32 - vz_f * 0.95,
        );
        self.fx_accum += dt32;
        if self.fx_accum >= 0.05 {
            self.fx_accum = 0.0;
            if inp.gas > 0.35 && self.vehicle.crashed <= 0.0 {
                self.fx.emit(
                    ParticleKind::Smoke,
                    rear_pos,
                    Vec3::new(-vx_f * 1.4, 0.45, -vz_f * 1.4),
                    0.5,
                );
            }
        }
        let world_ref2 = &self.world;
        self.fx
            .update(dt32, |gx, gz| world_ref2.ground_at(f64::from(gx), f64::from(gz)) as f32);

        // Audio continuous engine synth
        self.audio.update_engine(
            self.vehicle.rpm as f32,
            self.vehicle.spec.phys.redline as f32,
            inp.gas as f32,
            self.vehicle.spec.quad,
        );

        // Vehicle & Rider animation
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
        let px = self.vehicle.x;
        let pz = self.vehicle.z;

        // 1. Traffic cars (body + cabin + brake glow + maganda neon strip)
        for c in &self.traffic.cars {
            let d2 = (c.x - px).powi(2) + (c.z - pz).powi(2);
            if d2 > 140.0 * 140.0 {
                continue;
            }
            let dims = c.kind.dimensions();
            let base = Mat4::from_translation(Vec3::new(c.x as f32, c.y as f32, c.z as f32))
                * Mat4::from_rotation_y(c.yaw as f32);
            // Lower chassis
            self.extra_scratch.push(ExtraDraw {
                shape: ExtraShape::Box,
                model: base
                    * Mat4::from_translation(Vec3::new(0.0, dims[1] * 0.34, 0.0))
                    * Mat4::from_scale(Vec3::new(dims[0], dims[1] * 0.56, dims[2])),
                color: c.color,
                roughness: 0.32,
                emissive: [0.0; 3],
            });
            // Cabin roof
            self.extra_scratch.push(ExtraDraw {
                shape: ExtraShape::Box,
                model: base
                    * Mat4::from_translation(Vec3::new(0.0, dims[1] * 0.78, 0.15))
                    * Mat4::from_scale(Vec3::new(dims[0] * 0.84, dims[1] * 0.38, dims[2] * 0.54)),
                color: [0.12, 0.15, 0.19, 1.0],
                roughness: 0.16,
                emissive: [0.0; 3],
            });
            // Taillight bar (bright red when braking)
            let tail_e = if c.brake_light {
                [2.2, 0.10, 0.05]
            } else {
                [0.45, 0.03, 0.02]
            };
            self.extra_scratch.push(ExtraDraw {
                shape: ExtraShape::Box,
                model: base
                    * Mat4::from_translation(Vec3::new(0.0, dims[1] * 0.44, dims[2] * 0.50))
                    * Mat4::from_scale(Vec3::new(dims[0] * 0.86, 0.16, 0.08)),
                color: [0.75, 0.06, 0.04, 1.0],
                roughness: 0.2,
                emissive: tail_e,
            });
            // Maganda neon underglow plate
            if let Some(neon) = c.neon_color {
                self.extra_scratch.push(ExtraDraw {
                    shape: ExtraShape::Box,
                    model: base
                        * Mat4::from_translation(Vec3::new(0.0, 0.04, 0.0))
                        * Mat4::from_scale(Vec3::new(dims[0] * 1.15, 0.04, dims[2] * 1.04)),
                    color: [neon[0], neon[1], neon[2], 0.9],
                    roughness: 0.1,
                    emissive: [neon[0] * 1.6, neon[1] * 1.6, neon[2] * 1.6],
                });
            }
        }

        // 2. Traffic light signal poles
        for (pos, st) in self.traffic.signal_positions() {
            self.extra_scratch.push(ExtraDraw {
                shape: ExtraShape::Box,
                model: Mat4::from_translation(pos + Vec3::new(0.0, 2.2, 0.0))
                    * Mat4::from_scale(Vec3::new(0.22, 4.4, 0.22)),
                color: [0.18, 0.20, 0.22, 1.0],
                roughness: 0.5,
                emissive: [0.0; 3],
            });
            let (col, em) = match st {
                SignalState::Green => ([0.1, 0.95, 0.25, 1.0], [0.2, 2.4, 0.5]),
                SignalState::Yellow => ([0.98, 0.78, 0.08, 1.0], [2.4, 1.8, 0.1]),
                SignalState::Red => ([0.98, 0.14, 0.10, 1.0], [2.6, 0.2, 0.1]),
            };
            self.extra_scratch.push(ExtraDraw {
                shape: ExtraShape::Sphere,
                model: Mat4::from_translation(pos + Vec3::new(0.0, 4.35, 0.0))
                    * Mat4::from_scale(Vec3::splat(0.32)),
                color: col,
                roughness: 0.15,
                emissive: em,
            });
        }

        // 3. Nearby Crowd pedestrians (articulated 15-joint Bodies)
        for p in &self.crowd.peds {
            let d2 = (p.x - px).powi(2) + (p.z - pz).powi(2);
            if d2 > 65.0 * 65.0 {
                continue;
            }
            self.limb_scratch.clear();
            p.body.limb_draws(&mut self.limb_scratch);
            for l in &self.limb_scratch {
                self.extra_scratch.push(ExtraDraw {
                    shape: match l.shape {
                        DebugShape::Box => ExtraShape::Box,
                        DebugShape::Sphere => ExtraShape::Sphere,
                    },
                    model: l.model,
                    color: l.color,
                    roughness: l.roughness,
                    emissive: [0.0; 3],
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
        let target = CameraTarget {
            position: Vec3::new(self.vehicle.x as f32, self.vehicle.y as f32, self.vehicle.z as f32),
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

        let sim_t0 = perf.as_ref().map(|p| p.now()).unwrap_or(0.0);
        if !self.status.paused {
            let batch = self.clock.advance(frame_dt_sec);
            for _ in 0..batch.steps {
                let inp = self.current_input(batch.fixed_dt);
                self.step_one_fixed(batch.fixed_dt, inp);
            }
            self.last_alpha = batch.alpha;
        }
        let sim_t1 = perf.as_ref().map(|p| p.now()).unwrap_or(0.0);
        let sim_ms = (sim_t1 - sim_t0).max(0.0);

        let (w, h, dpr) = self.sync_canvas_size();
        let aspect = (w as f32) / (h.max(1) as f32);

        self.vehicle
            .apply_to_scene_graph(&mut self.graph, &self.rig, self.last_alpha);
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
        self.point_lights.push(GpuPointLight::new(
            Vec3::new(vx + fx * 3.8, vy + 0.85, vz + fz * 3.8),
            12.0,
            [1.0, 0.94, 0.82],
            2.4,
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
    }

    fn step_fixed_manual(&mut self, count: u32) {
        let n = count.clamp(1, 1200);
        let dt = self.clock.fixed_dt();
        let aspect = (self.status.width.max(1) as f32) / (self.status.height.max(1) as f32);
        for _ in 0..n {
            let inp = self.current_input(dt);
            self.step_one_fixed(dt, inp);
            let _ = self.update_camera(dt as f32, aspect);
        }
        self.clock.record_manual_steps(n);
        self.last_alpha = 1.0;
        self.status.fixed_steps = self.clock.total_steps();
        self.upload_skinned_meshes();
    }

    fn status_js_object(&self) -> JsValue {
        let obj = js_sys::Object::new();
        let s = &self.status;
        let v = &self.vehicle;
        let q = self.renderer.quality_settings();
        let set = |k: &str, val: JsValue| {
            let _ = js_sys::Reflect::set(&obj, &k.into(), &val);
        };
        set("ready", s.ready.into());
        set("engine", s.engine.into());
        set("backend", s.backend.clone().into());
        set("adapter", s.adapter.clone().into());
        set("width", s.width.into());
        set("height", s.height.into());
        set("fps", (s.fps as f64).into());
        set("fixedSteps", (s.fixed_steps as f64).into());
        set("frameCount", (s.frame_count as f64).into());
        set("drawCalls", s.draw_calls.into());
        set("triangles", s.triangles.into());
        set("wasmMemoryBytes", (s.wasm_memory_bytes as f64).into());
        set("paused", s.paused.into());
        set("kmh", v.kmh().into());
        set("gear", v.gear.into());
        set("rpm", v.rpm.into());
        set("redline", v.spec.phys.redline.into());
        set("posX", v.x.into());
        set("posZ", v.z.into());
        set("yaw", v.yaw.into());
        set("trackIdx", (self.track_idx as u32).into());
        set("trackCount", (self.track.len() as u32).into());
        set("qualityTier", q.tier.as_str().into());
        // Phase 6 AI + Audio telemetry
        set("trafficCount", (self.traffic.cars.len() as u32).into());
        set("magandaCount", (self.traffic.maganda_count() as u32).into());
        set("crowdCount", (self.crowd.peds.len() as u32).into());
        set("crowdPanic", (self.crowd.panic_count() as u32).into());
        set("crowdKnockdowns", self.crowd.knockdowns.into());
        set("autopilot", self.autopilot.enabled.into());
        set("radioStation", match self.audio.radio.station_name() {
            Some(name) => JsValue::from_str(name),
            None => JsValue::NULL,
        });
        set("sfxCount", self.audio.sfx_count.into());
        set("engineHz", (self.audio.last_engine.fundamental_hz as f64).into());
        obj.into()
    }

    /// Compact snapshot for the 2D Minimap, BigMap & speech bubble HUD overlay.
    fn map_snapshot_js(&self) -> JsValue {
        let obj = js_sys::Object::new();
        let set = |k: &str, val: JsValue| {
            let _ = js_sys::Reflect::set(&obj, &k.into(), &val);
        };
        set("px", self.vehicle.x.into());
        set("pz", self.vehicle.z.into());
        set("pyaw", self.vehicle.yaw.into());

        // Downsampled track outline (60 pts)
        let t_arr = js_sys::Array::new();
        for p in self.track.points.iter().step_by(4) {
            let pair = js_sys::Array::new();
            pair.push(&p[0].into());
            pair.push(&p[1].into());
            t_arr.push(&pair);
        }
        set("track", t_arr.into());

        // Traffic dots [x, z, maganda]
        let c_arr = js_sys::Array::new();
        for c in &self.traffic.cars {
            let row = js_sys::Array::new();
            row.push(&c.x.into());
            row.push(&c.z.into());
            row.push(&c.maganda.into());
            c_arr.push(&row);
        }
        set("cars", c_arr.into());

        // Crowd dots [x, z, panic] + active bubbles
        let p_arr = js_sys::Array::new();
        let b_arr = js_sys::Array::new();
        for p in &self.crowd.peds {
            let row = js_sys::Array::new();
            row.push(&p.x.into());
            row.push(&p.z.into());
            row.push(&(p.state == PedState::Panic).into());
            p_arr.push(&row);
            if let Some(txt) = &p.bubble_text {
                b_arr.push(&JsValue::from_str(txt));
            }
        }
        set("peds", p_arr.into());
        set("bubbles", b_arr.into());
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
    let name = url.rsplit('/').next().unwrap_or(url);
    load_glb_bytes(name, &bytes).map_err(|e| e.to_string())
}

fn wasm_memory_bytes() -> u64 {
    let mem = wasm_bindgen::memory();
    if let Ok(buf) = js_sys::Reflect::get(&mem, &"buffer".into()) {
        if let Ok(len) = js_sys::Reflect::get(&buf, &"byteLength".into()) {
            return len.as_f64().unwrap_or(0.0) as u64;
        }
    }
    0
}

fn attach_controls(state: &Rc<RefCell<TrafficApp>>, canvas: &HtmlCanvasElement, window: &Window) {
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(KeyboardEvent)>::new(move |ev: KeyboardEvent| {
            let mut s = st.borrow_mut();
            s.audio.unlock();
            match ev.code().as_str() {
                "KeyW" | "ArrowUp" => s.keys.up = true,
                "KeyS" | "ArrowDown" => s.keys.down = true,
                "KeyA" | "ArrowLeft" => s.keys.left = true,
                "KeyD" | "ArrowRight" => s.keys.right = true,
                "Space" => {
                    ev.prevent_default();
                    s.keys.lift = true;
                }
                "KeyH" => {
                    let _ = s.honk();
                }
                "KeyQ" => {
                    let _ = s.audio.next_radio_station();
                }
                "KeyP" => {
                    s.autopilot.enabled = !s.autopilot.enabled;
                }
                "KeyV" => {
                    s.audio.speak("Yol açık, iyi sürüşler!", "tr-TR");
                }
                "KeyR" => s.reset_run(),
                _ => {}
            }
        });
        let _ = window.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref());
        cb.forget();
    }
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(KeyboardEvent)>::new(move |ev: KeyboardEvent| {
            let mut s = st.borrow_mut();
            match ev.code().as_str() {
                "KeyW" | "ArrowUp" => s.keys.up = false,
                "KeyS" | "ArrowDown" => s.keys.down = false,
                "KeyA" | "ArrowLeft" => s.keys.left = false,
                "KeyD" | "ArrowRight" => s.keys.right = false,
                "Space" => s.keys.lift = false,
                _ => {}
            }
        });
        let _ = window.add_event_listener_with_callback("keyup", cb.as_ref().unchecked_ref());
        cb.forget();
    }
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |ev: PointerEvent| {
            let mut s = st.borrow_mut();
            s.audio.unlock();
            s.last_ptr_x = ev.client_x() as f32;
            s.last_ptr_y = ev.client_y() as f32;
            s.camera.dragging = true;
        });
        let _ = canvas.add_event_listener_with_callback("pointerdown", cb.as_ref().unchecked_ref());
        cb.forget();
    }
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |ev: PointerEvent| {
            let mut s = st.borrow_mut();
            if s.camera.dragging {
                let x = ev.client_x() as f32;
                let y = ev.client_y() as f32;
                let dx = x - s.last_ptr_x;
                let dy = y - s.last_ptr_y;
                s.last_ptr_x = x;
                s.last_ptr_y = y;
                let min_dim = s.status.width.min(s.status.height).max(320) as f32;
                s.camera.on_drag(dx, dy, min_dim);
            }
        });
        let _ = window.add_event_listener_with_callback("pointermove", cb.as_ref().unchecked_ref());
        cb.forget();
    }
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |_ev: PointerEvent| {
            st.borrow_mut().camera.dragging = false;
        });
        let _ = window.add_event_listener_with_callback("pointerup", cb.as_ref().unchecked_ref());
        cb.forget();
    }
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(WheelEvent)>::new(move |ev: WheelEvent| {
            ev.prevent_default();
            st.borrow_mut().camera.on_zoom_wheel(ev.delta_y() as f32);
        });
        let _ = canvas.add_event_listener_with_callback("wheel", cb.as_ref().unchecked_ref());
        cb.forget();
    }
}

fn expose_traffic_api(state: &Rc<RefCell<TrafficApp>>, window: &Window) {
    let api = js_sys::Object::new();
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> JsValue>::new(move || st.borrow().status_js_object());
        let _ = js_sys::Reflect::set(&api, &"status".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> JsValue>::new(move || st.borrow().map_snapshot_js());
        let _ = js_sys::Reflect::set(&api, &"mapSnapshot".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(JsValue)>::new(move |val: JsValue| {
            let get_f = |k: &str| {
                js_sys::Reflect::get(&val, &k.into())
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0)
            };
            st.borrow_mut().input_override = Some(VehicleInput {
                gas: get_f("gas").clamp(0.0, 1.0),
                brake: get_f("brake").clamp(0.0, 1.0),
                steer: get_f("steer").clamp(-1.0, 1.0),
                lift: get_f("lift").clamp(0.0, 1.0),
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
        let f = Closure::<dyn FnMut(bool)>::new(move |en: bool| {
            st.borrow_mut().autopilot.enabled = en;
        });
        let _ = js_sys::Reflect::set(&api, &"setAutopilot".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> u32>::new(move || st.borrow_mut().honk() as u32);
        let _ = js_sys::Reflect::set(&api, &"honk".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> JsValue>::new(move || {
            let mut s = st.borrow_mut();
            match s.audio.next_radio_station() {
                Some(name) => JsValue::from_str(name),
                None => JsValue::NULL,
            }
        });
        let _ = js_sys::Reflect::set(&api, &"nextRadio".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String)>::new(move |txt: String| {
            st.borrow_mut().audio.speak(&txt, "tr-TR");
        });
        let _ = js_sys::Reflect::set(&api, &"speak".into(), f.as_ref());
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
        let f = Closure::<dyn FnMut(u32)>::new(move |n: u32| {
            st.borrow_mut().step_fixed_manual(n);
        });
        let _ = js_sys::Reflect::set(&api, &"stepFixed".into(), f.as_ref());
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
        let f = Closure::<dyn FnMut(String) -> bool>::new(move |name: String| {
            let mut s = st.borrow_mut();
            if let Some(t) = QualityTier::from_str_name(&name) {
                s.quality_ctrl.set_manual(t);
                s.renderer.set_quality_tier(t);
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
                s.load_vehicle_glb(glb, spec);
                Ok(s.status_js_object())
            })
        });
        let _ = js_sys::Reflect::set(&api, &"switchVehicle".into(), f.as_ref());
        f.forget();
    }

    let _ = js_sys::Reflect::set(window, &"p3geTraffic".into(), &api);
}

/// Initializes the Phase 6 P3GE Traffic + Crowd + Autopilot + Audio + Mobile HUD runtime.
#[wasm_bindgen]
pub async fn start_p3ge_traffic(
    canvas_id: String,
    initial_vehicle: Option<String>,
    auto_drive: Option<bool>,
) -> Result<JsValue, JsValue> {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&format!("P3GE Traffic panic: {info}").into());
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

    let traffic = Traffic::from_track(&track, &world, 28, 0.25, 42);
    let crowd = Crowd::spawn_along_track(&world, &track, 24, 77);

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

    let vid = initial_vehicle.as_deref().unwrap_or("chopper");
    let (mut base_spec, url) = spec_for_id(vid);
    base_spec.model = PhysicsModel::LegacyCompat;
    let glb = fetch_glb(&window, url)
        .await
        .map_err(|e| JsValue::from_str(&e))?;

    let mut app = TrafficApp {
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
        traffic,
        crowd,
        autopilot: Autopilot::new(auto_drive.unwrap_or(false)),
        audio: AudioEngine::new(),
        prev_gear: 1,
        quality_ctrl: DynamicQualityController::new(QualityTier::Med, false, false),
        grass: GrassSystem::new(),
        fx: FxSystem::new(),
        dirt: VehicleDirt::default(),
        point_lights: Vec::with_capacity(8),
        limb_scratch: Vec::new(),
        extra_scratch: Vec::new(),
        fx_accum: 0.0,
        surface: SurfaceKind::Asphalt,
        track_idx: 0,
        keys: KeyState::default(),
        input_override: None,
        status,
        last_raf_ms: None,
        last_alpha: 0.0,
        snap_camera: true,
        last_ptr_x: 0.0,
        last_ptr_y: 0.0,
    };
    app.load_vehicle_glb(glb, base_spec);

    let state = Rc::new(RefCell::new(app));
    attach_controls(&state, &canvas, &window);
    expose_traffic_api(&state, &window);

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
