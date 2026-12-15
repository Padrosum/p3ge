//! Phase 7 Browser-Native Visual Editor WASM bridge (`start_p3ge_editor`).
//!
//! Compiled ONLY under `--features editor` so runtime-only game bundles carry 0 bytes of editor code.

use core::cell::RefCell;
use p3ge_animation::{CpuSkinner, RiderAnimator, SkinnedVertex};
use p3ge_assets::{load_glb_bytes, validate_vehicle_asset, LoadedGlb};
use p3ge_core::{FixedTimestep, FrameMetrics, RuntimeStatus};
use p3ge_editor::{
    build_zip_archive, generate_exported_index_html, pick_entity, screen_to_ray, EditorSession,
    EntityKind, GizmoMode, ProjectManifest, SceneEntity,
};
use p3ge_math::{look_at_rh, perspective_rh_gl, perspective_rh_webgpu, Vec3};
use p3ge_renderer::environment::{GpuPointLight, GrassSystem};
use p3ge_renderer::quality::QualityTier;
use p3ge_renderer::scene_mesh::{
    append_glb_to_packed_buffer, build_drive_circuit_buffer, build_world_data_buffer, MeshVertex,
};
use p3ge_renderer::{ExtraDraw, ExtraShape, RenderFrameExtras, SceneRenderer, SceneViewState};
use p3ge_scene::{CameraMode, CameraTarget, ChaseCamera, SceneGraph};
use p3ge_vehicle::{GroundSample, PhysicsModel, Vehicle, VehicleInput, VehicleRigHandles, VehicleSpec};
use p3ge_world::{build_drive_oval_circuit, Track, TrackData, World, WorldData};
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

struct EditorApp {
    canvas: HtmlCanvasElement,
    window: Window,
    renderer: SceneRenderer,
    clock: FixedTimestep,
    metrics: FrameMetrics,
    camera: ChaseCamera,
    world: World,
    track: Track,
    glb: LoadedGlb,
    vehicle: Vehicle,
    graph: SceneGraph,
    rig: VehicleRigHandles,
    rider_anim: Option<RiderAnimator>,
    skinner: CpuSkinner,
    skin_scratch: Vec<SkinnedVertex>,
    vert_scratch: Vec<MeshVertex>,
    grass: GrassSystem,
    extra_scratch: Vec<ExtraDraw>,
    lights_scratch: Vec<GpuPointLight>,
    session: EditorSession,
    custom_world_json: Option<String>,
    custom_glbs: Vec<(String, LoadedGlb, Vec<u8>)>,
    keys: KeyState,
    input_override: Option<VehicleInput>,
    status: RuntimeStatus,
    last_raf_ms: Option<f64>,
    last_view_eye: Vec3,
    last_inv_vp: p3ge_math::Mat4,
    snap_camera: bool,
    ptr_down_x: f32,
    ptr_down_y: f32,
    last_ptr_x: f32,
    last_ptr_y: f32,
    ptr_moved: bool,
}

impl EditorApp {
    fn sync_vehicle_from_doc(&mut self) {
        if let Some(ve) = self.session.player_vehicle_entity().cloned() {
            let model = PhysicsModel::from_name(&ve.physics_model).unwrap_or(PhysicsModel::LegacyCompat);
            self.vehicle.set_physics_model(model);
            let yaw = ve.rotation_deg[1].to_radians() as f64;
            let sy = self.world.ground_at(ve.position[0] as f64, ve.position[2] as f64);
            self.vehicle.place(ve.position[0] as f64, sy, ve.position[2] as f64, yaw);
            self.vehicle.apply_to_scene_graph(&mut self.graph, &self.rig, 1.0);
            if let Some(anim) = &mut self.rider_anim {
                let w = self.vehicle.rider_weights;
                anim.update(0.0, 0.0, &w, &mut self.graph);
            }
            self.upload_skinned_meshes();
        }
    }

    fn load_vehicle_glb(&mut self, glb: LoadedGlb, base_spec: VehicleSpec) {
        let mut spec = base_spec;
        if let Some(ex) = &glb.vehicle_extras {
            spec.apply_glb_extras(ex);
        }
        let quad = spec.quad;
        let report = validate_vehicle_asset(&glb);
        self.renderer.set_glb(&glb);
        let graph = SceneGraph::from_glb(&glb);
        let rig = VehicleRigHandles::bind(&graph, quad);
        let rider_anim = RiderAnimator::from_glb(&glb);
        let skinner = CpuSkinner::from_glb(&glb);
        self.vehicle = Vehicle::new(spec);
        self.glb = glb;
        self.graph = graph;
        self.rig = rig;
        self.rider_anim = rider_anim;
        self.skinner = skinner;
        self.status.asset_name = self.glb.name.clone();
        self.status.asset_valid = report.errors.is_empty();
        self.sync_vehicle_from_doc();
        self.session.log(
            "info",
            "Assets",
            format!("Loaded {} ({} tris, contract={})", self.glb.name, self.glb.total_triangles(), report.errors.is_empty()),
        );
    }

    fn rebuild_environment(&mut self) {
        let (mut env_buf, world, track) = if let Some(raw) = &self.custom_world_json {
            if let Ok(w_data) = serde_json::from_str::<WorldData>(raw) {
                let buf = build_world_data_buffer(&w_data);
                let empty_track = TrackData {
                    points: Vec::new(),
                    half_width: 0.0,
                    asphalt: None,
                    barrier: None,
                    length: 0.0,
                    spawn: None,
                };
                (buf, World::from_data(w_data), Track::from_data(empty_track))
            } else {
                let (wd, td) = build_drive_oval_circuit(true);
                (build_drive_circuit_buffer(&wd, &td), World::from_data(wd), Track::from_data(td))
            }
        } else if self.session.doc().world_preset == "flat" {
            let wd = WorldData::default();
            let buf = build_world_data_buffer(&wd);
            let empty_track = TrackData {
                points: Vec::new(),
                half_width: 0.0,
                asphalt: None,
                barrier: None,
                length: 0.0,
                spawn: None,
            };
            (buf, World::from_data(wd), Track::from_data(empty_track))
        } else {
            let (wd, td) = build_drive_oval_circuit(true);
            (build_drive_circuit_buffer(&wd, &td), World::from_data(wd), Track::from_data(td))
        };

        for ent in &self.session.doc().entities {
            if !ent.visible || ent.kind != EntityKind::StaticMesh || ent.mesh_asset.is_empty() {
                continue;
            }
            if let Some((_, glb, _)) = self.custom_glbs.iter().find(|(p, _, _)| p == &ent.mesh_asset) {
                append_glb_to_packed_buffer(&mut env_buf, glb, ent.model_matrix());
            }
        }
        self.world = world;
        self.track = track;
        self.renderer.set_environment(env_buf);
        self.grass = GrassSystem::new();
    }

    fn enter_play(&mut self) -> bool {
        if !self.session.enter_play() {
            return false;
        }
        self.sync_vehicle_from_doc();
        self.camera.set_mode(CameraMode::Chase);
        self.camera.reset();
        self.snap_camera = true;
        true
    }

    fn exit_play(&mut self) -> bool {
        if !self.session.exit_play() {
            return false;
        }
        self.sync_vehicle_from_doc();
        self.camera.set_mode(CameraMode::Orbit);
        self.snap_camera = true;
        true
    }

    fn step_one_fixed(&mut self, dt: f64) {
        if !self.session.playing {
            return;
        }
        let inp = self.input_override.unwrap_or_else(|| self.keys.to_vehicle_input());
        let world_ref = &self.world;
        self.vehicle.step(dt, inp, |gx, gz| {
            let s = world_ref.ground_sample(gx, gz);
            GroundSample {
                height: s.height,
                grade: 0.0,
                roughness: s.roughness,
                grip: s.grip,
            }
        });
        if let Some(hit) = self
            .world
            .collide_bike(self.vehicle.x, self.vehicle.z, self.vehicle.spec.collide_r)
        {
            self.vehicle.x = hit.x;
            self.vehicle.z = hit.z;
            self.vehicle.hit_wall(-hit.nz, hit.nx);
        }
        // Keep vehicle entity transform synced during live Play
        if let Some(ve) = self
            .session
            .doc_mut()
            .entities
            .iter_mut()
            .find(|e| e.kind == EntityKind::Vehicle)
        {
            ve.position = [self.vehicle.x as f32, self.vehicle.y as f32, self.vehicle.z as f32];
            ve.rotation_deg[1] = self.vehicle.yaw.to_degrees() as f32;
        }
        self.vehicle.apply_to_scene_graph(&mut self.graph, &self.rig, 1.0);
        if let Some(anim) = &mut self.rider_anim {
            let w = self.vehicle.rider_weights;
            anim.update(dt as f32, self.vehicle.speed as f32, &w, &mut self.graph);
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

    fn tick_and_render(&mut self, now_ms: f64) {
        let perf = self.window.performance();
        let frame_dt_sec = match self.last_raf_ms {
            Some(prev) => ((now_ms - prev) * 0.001).clamp(0.0, 0.25),
            None => self.clock.fixed_dt(),
        };
        self.last_raf_ms = Some(now_ms);

        let sim_t0 = perf.as_ref().map(|p| p.now()).unwrap_or(0.0);
        if self.session.playing && !self.status.paused {
            let batch = self.clock.advance(frame_dt_sec);
            for _ in 0..batch.steps {
                self.step_one_fixed(batch.fixed_dt);
            }
        }
        let sim_t1 = perf.as_ref().map(|p| p.now()).unwrap_or(0.0);
        let sim_ms = (sim_t1 - sim_t0).max(0.0);

        let (w, h, dpr) = self.sync_canvas_size();
        let aspect = (w as f32) / (h.max(1) as f32);

        self.upload_skinned_meshes();

        self.extra_scratch.clear();
        self.session.build_viewport_draws(&mut self.extra_scratch);
        if self.session.show_physics_debug {
            self.extra_scratch.push(ExtraDraw {
                shape: ExtraShape::Sphere,
                model: p3ge_math::Mat4::from_translation(Vec3::new(
                    self.vehicle.x as f32,
                    self.vehicle.y as f32 + 0.5,
                    self.vehicle.z as f32,
                )) * p3ge_math::Mat4::from_scale(Vec3::splat(self.vehicle.spec.collide_r as f32)),
                color: [0.22, 0.95, 0.45, 1.0],
                roughness: 0.3,
                emissive: [0.2, 1.2, 0.4],
            });
        }

        let focus = if !self.session.playing {
            self.session
                .selected_id
                .and_then(|id| self.session.doc().find(id))
                .map(|e| Vec3::from_array(e.position))
                .unwrap_or(Vec3::new(self.vehicle.x as f32, self.vehicle.y as f32, self.vehicle.z as f32))
        } else {
            Vec3::new(self.vehicle.x as f32, self.vehicle.y as f32, self.vehicle.z as f32)
        };
        let target = CameraTarget {
            position: focus,
            yaw: self.vehicle.yaw as f32,
            speed: if self.session.playing { self.vehicle.speed as f32 } else { 0.0 },
            pitch: 0.0,
            is_car: false,
        };
        let snap = self.metrics.frame_count == 0 || self.snap_camera;
        self.snap_camera = false;
        let w_ref = &self.world;
        let cam_frame = self.camera.update(
            frame_dt_sec.min(0.05) as f32,
            target,
            aspect,
            snap,
            |gx, gz| w_ref.ground_at(f64::from(gx), f64::from(gz)) as f32,
            None::<fn(f32, f32, f32, f32, f32) -> f32>,
        );

        let webgpu_z = self.renderer.backend_info().backend.contains("WebGPU");
        let view_mat = look_at_rh(cam_frame.eye, cam_frame.target, Vec3::Y);
        let proj_mat = if webgpu_z {
            perspective_rh_webgpu(cam_frame.fov_y_rad, aspect, 0.08, 450.0)
        } else {
            perspective_rh_gl(cam_frame.fov_y_rad, aspect, 0.08, 450.0)
        };
        self.last_view_eye = cam_frame.eye;
        self.last_inv_vp = (proj_mat * view_mat).inverse();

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

        self.lights_scratch.clear();
        self.session.collect_point_lights(&mut self.lights_scratch);

        let view = SceneViewState {
            eye: cam_frame.eye,
            target: cam_frame.target,
            fov_y_rad: cam_frame.fov_y_rad,
            aspect,
            time_sec: self.metrics.uptime_sec as f32,
        };
        let extras = RenderFrameExtras {
            extra_draws: &self.extra_scratch,
            point_lights: &self.lights_scratch,
            grass_push: [self.vehicle.x as f32, self.vehicle.y as f32, self.vehicle.z as f32, 1.8],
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
        self.status.fixed_steps = self.clock.total_steps();
        self.status.frame_count = self.metrics.frame_count;
        self.status.draw_calls = render_stats.draw_calls;
        self.status.culled_draws = render_stats.culled_draws;
        self.status.triangles = render_stats.triangles;
        self.status.wasm_memory_bytes = wasm_memory_bytes();
    }

    fn pick_at_client_coords(&mut self, client_x: f32, client_y: f32) -> Option<u32> {
        let rect = self.canvas.get_bounding_client_rect();
        let w = rect.width().max(1.0) as f32;
        let h = rect.height().max(1.0) as f32;
        let nx = ((client_x - rect.left() as f32) / w) * 2.0 - 1.0;
        let ny = 1.0 - ((client_y - rect.top() as f32) / h) * 2.0;
        let ray = screen_to_ray(nx, ny, self.last_inv_vp, self.last_view_eye);
        let hit = pick_entity(self.session.doc(), ray);
        if let Some(id) = hit {
            self.session.selected_id = Some(id);
            self.session.log("info", "Viewport", format!("Selected entity #{id}"));
        }
        hit
    }

    fn status_js(&self) -> JsValue {
        let obj = js_sys::Object::new();
        let s = &self.status;
        let q = self.renderer.quality_settings();
        let set = |k: &str, v: JsValue| {
            let _ = js_sys::Reflect::set(&obj, &k.into(), &v);
        };
        set("ready", s.ready.into());
        set("backend", s.backend.clone().into());
        set("adapter", s.adapter.clone().into());
        set("fps", (s.fps as f64).into());
        set("frameTimeMs", (s.frame_time_ms as f64).into());
        set("simTimeMs", (s.sim_time_ms as f64).into());
        set("drawCalls", s.draw_calls.into());
        set("triangles", s.triangles.into());
        set("wasmMemoryBytes", (s.wasm_memory_bytes as f64).into());
        set("playing", self.session.playing.into());
        set("paused", s.paused.into());
        set("selectedId", match self.session.selected_id {
            Some(id) => id.into(),
            None => JsValue::NULL,
        });
        set("gizmoMode", self.session.gizmo_mode.as_str().into());
        set("canUndo", self.session.history.can_undo().into());
        set("canRedo", self.session.history.can_redo().into());
        set("entityCount", (self.session.doc().entities.len() as u32).into());
        set("physicsDebug", self.session.show_physics_debug.into());
        set("qualityTier", q.tier.as_str().into());
        set("kmh", self.vehicle.kmh().into());
        set("posX", self.vehicle.x.into());
        set("posZ", self.vehicle.z.into());
        obj.into()
    }
}

fn spec_for_id(id: &str) -> (VehicleSpec, &'static str) {
    if id.eq_ignore_ascii_case("atv") {
        (VehicleSpec::atv(), "../../examples/drive/assets/atv.glb")
    } else {
        (VehicleSpec::chopper(), "../../examples/drive/assets/chopper.glb")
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

fn attach_editor_controls(state: &Rc<RefCell<EditorApp>>, canvas: &HtmlCanvasElement, window: &Window) {
    {
        let st = Rc::clone(state);
        let cb = Closure::<dyn FnMut(KeyboardEvent)>::new(move |ev: KeyboardEvent| {
            let mut s = st.borrow_mut();
            if s.session.playing {
                match ev.code().as_str() {
                    "KeyW" | "ArrowUp" => s.keys.up = true,
                    "KeyS" | "ArrowDown" => s.keys.down = true,
                    "KeyA" | "ArrowLeft" => s.keys.left = true,
                    "KeyD" | "ArrowRight" => s.keys.right = true,
                    "Space" => {
                        ev.prevent_default();
                        s.keys.lift = true;
                    }
                    _ => {}
                }
            } else {
                if (ev.ctrl_key() || ev.meta_key()) && ev.code() == "KeyZ" {
                    ev.prevent_default();
                    let _ = s.session.undo();
                    s.sync_vehicle_from_doc();
                } else if (ev.ctrl_key() || ev.meta_key()) && ev.code() == "KeyY" {
                    ev.prevent_default();
                    let _ = s.session.redo();
                    s.sync_vehicle_from_doc();
                } else {
                    match ev.code().as_str() {
                        "KeyW" => s.session.gizmo_mode = GizmoMode::Translate,
                        "KeyE" => s.session.gizmo_mode = GizmoMode::Rotate,
                        "KeyR" => s.session.gizmo_mode = GizmoMode::Scale,
                        _ => {}
                    }
                }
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
            let x = ev.client_x() as f32;
            let y = ev.client_y() as f32;
            s.ptr_down_x = x;
            s.ptr_down_y = y;
            s.last_ptr_x = x;
            s.last_ptr_y = y;
            s.ptr_moved = false;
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
                if (x - s.ptr_down_x).hypot(y - s.ptr_down_y) > 4.0 {
                    s.ptr_moved = true;
                }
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
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |ev: PointerEvent| {
            let mut s = st.borrow_mut();
            if s.camera.dragging {
                s.camera.dragging = false;
                if !s.ptr_moved && !s.session.playing {
                    let _ = s.pick_at_client_coords(ev.client_x() as f32, ev.client_y() as f32);
                }
            }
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

fn expose_editor_api(state: &Rc<RefCell<EditorApp>>, window: &Window) {
    let api = js_sys::Object::new();
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> JsValue>::new(move || st.borrow().status_js());
        let _ = js_sys::Reflect::set(&api, &"status".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> String>::new(move || {
            serde_json::to_string(st.borrow().session.doc()).unwrap_or_else(|_| String::from("{}"))
        });
        let _ = js_sys::Reflect::set(&api, &"getSceneJson".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> String>::new(move || {
            serde_json::to_string(&st.borrow().session.console).unwrap_or_else(|_| String::from("[]"))
        });
        let _ = js_sys::Reflect::set(&api, &"getConsoleJson".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut()>::new(move || st.borrow_mut().session.clear_console());
        let _ = js_sys::Reflect::set(&api, &"clearConsole".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(u32)>::new(move |id: u32| {
            let mut s = st.borrow_mut();
            s.session.selected_id = Some(id);
            s.snap_camera = true;
        });
        let _ = js_sys::Reflect::set(&api, &"selectEntity".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String) -> u32>::new(move |kind_str: String| {
            let mut s = st.borrow_mut();
            let kind = EntityKind::from_name(&kind_str).unwrap_or(EntityKind::PropBox);
            let base = [s.vehicle.x as f32 + 3.5, 0.0, s.vehicle.z as f32 - 5.0];
            s.session.create_entity(kind, base)
        });
        let _ = js_sys::Reflect::set(&api, &"createEntity".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> bool>::new(move || st.borrow_mut().session.delete_selected());
        let _ = js_sys::Reflect::set(&api, &"deleteSelected".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> JsValue>::new(move || match st.borrow_mut().session.duplicate_selected() {
            Some(id) => id.into(),
            None => JsValue::NULL,
        });
        let _ = js_sys::Reflect::set(&api, &"duplicateSelected".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String) -> bool>::new(move |raw: String| {
            let Ok(entity) = serde_json::from_str::<SceneEntity>(&raw) else {
                return false;
            };
            let mut s = st.borrow_mut();
            let is_veh = entity.kind == EntityKind::Vehicle;
            let ok = s.session.update_entity(entity);
            if ok && is_veh {
                s.sync_vehicle_from_doc();
            }
            ok
        });
        let _ = js_sys::Reflect::set(&api, &"updateEntityJson".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> bool>::new(move || {
            let mut s = st.borrow_mut();
            let ok = s.session.undo();
            if ok {
                s.sync_vehicle_from_doc();
            }
            ok
        });
        let _ = js_sys::Reflect::set(&api, &"undo".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> bool>::new(move || {
            let mut s = st.borrow_mut();
            let ok = s.session.redo();
            if ok {
                s.sync_vehicle_from_doc();
            }
            ok
        });
        let _ = js_sys::Reflect::set(&api, &"redo".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String) -> bool>::new(move |m: String| {
            if let Some(gm) = GizmoMode::from_name(&m) {
                st.borrow_mut().session.gizmo_mode = gm;
                true
            } else {
                false
            }
        });
        let _ = js_sys::Reflect::set(&api, &"setGizmoMode".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> bool>::new(move || st.borrow_mut().enter_play());
        let _ = js_sys::Reflect::set(&api, &"play".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> bool>::new(move || st.borrow_mut().exit_play());
        let _ = js_sys::Reflect::set(&api, &"stop".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(bool)>::new(move |p: bool| st.borrow_mut().status.paused = p);
        let _ = js_sys::Reflect::set(&api, &"setPaused".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(u32)>::new(move |n: u32| {
            let mut s = st.borrow_mut();
            let dt = s.clock.fixed_dt();
            for _ in 0..n.clamp(1, 600) {
                s.step_one_fixed(dt);
            }
            s.clock.record_manual_steps(n.clamp(1, 600));
            s.upload_skinned_meshes();
        });
        let _ = js_sys::Reflect::set(&api, &"stepFixed".into(), f.as_ref());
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
        let f = Closure::<dyn FnMut()>::new(move || st.borrow_mut().input_override = None);
        let _ = js_sys::Reflect::set(&api, &"clearInputOverride".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> bool>::new(move || {
            let mut s = st.borrow_mut();
            s.session.show_physics_debug = !s.session.show_physics_debug;
            s.session.show_physics_debug
        });
        let _ = js_sys::Reflect::set(&api, &"togglePhysicsDebug".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String) -> bool>::new(move |name: String| {
            if let Some(t) = QualityTier::from_str_name(&name) {
                let mut s = st.borrow_mut();
                s.renderer.set_quality_tier(t);
                s.session.doc_mut().quality_tier = String::from(t.as_str());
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
        let f = Closure::<dyn FnMut() -> String>::new(move || {
            st.borrow()
                .session
                .manifest
                .to_json_pretty()
                .unwrap_or_else(|_| String::from("{}"))
        });
        let _ = js_sys::Reflect::set(&api, &"exportProjectJson".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(js_sys::Array) -> js_sys::Uint8Array>::new(
            move |extra_files: js_sys::Array| {
                let mut s = st.borrow_mut();
                let manifest = s.session.manifest.clone();
                let html = generate_exported_index_html(&manifest);
                let json = manifest
                    .to_json_pretty()
                    .unwrap_or_else(|_| String::from("{}"));

                let mut owned: Vec<(String, Vec<u8>)> = Vec::with_capacity(extra_files.length() as usize + 2);
                owned.push((String::from("index.html"), html.into_bytes()));
                owned.push((String::from("p3ge.project.json"), json.into_bytes()));

                for item in extra_files.iter() {
                    if let (Ok(p), Ok(b)) = (
                        js_sys::Reflect::get(&item, &JsValue::from_str("path")),
                        js_sys::Reflect::get(&item, &JsValue::from_str("bytes")),
                    ) {
                        if let Some(path) = p.as_string() {
                            let bytes = js_sys::Uint8Array::new(&b).to_vec();
                            owned.push((path, bytes));
                        }
                    }
                }

                let refs: Vec<(&str, &[u8])> =
                    owned.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
                let zip_bytes = build_zip_archive(&refs);
                s.session.log(
                    "info",
                    "Export",
                    format!("Exported static web bundle ({} files, {} KiB)", refs.len(), zip_bytes.len() / 1024),
                );
                js_sys::Uint8Array::from(zip_bytes.as_slice())
            },
        );
        let _ = js_sys::Reflect::set(&api, &"buildExportZip".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String) -> bool>::new(move |raw: String| {
            let Ok(manifest) = ProjectManifest::from_json(&raw) else {
                return false;
            };
            let mut s = st.borrow_mut();
            s.session.manifest = manifest;
            s.session.history.clear();
            s.session.selected_id = s.session.doc().entities.first().map(|e| e.id);
            s.sync_vehicle_from_doc();
            s.session.log("info", "Project", "Loaded p3ge.project.json");
            true
        });
        let _ = js_sys::Reflect::set(&api, &"importProjectJson".into(), f.as_ref());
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
                if let Some(ve) = s
                    .session
                    .doc_mut()
                    .entities
                    .iter_mut()
                    .find(|e| e.kind == EntityKind::Vehicle)
                {
                    ve.vehicle_id = id;
                }
                s.load_vehicle_glb(glb, spec);
                Ok(s.status_js())
            })
        });
        let _ = js_sys::Reflect::set(&api, &"switchVehicle".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String) -> bool>::new(move |preset: String| {
            let mut s = st.borrow_mut();
            match preset.as_str() {
                "oval_circuit" | "flat" => {
                    s.custom_world_json = None;
                    s.session.doc_mut().world_preset = preset.clone();
                    s.session.doc_mut().world_json = None;
                    s.rebuild_environment();
                    s.sync_vehicle_from_doc();
                    s.session.log("info", "World", format!("Switched world preset to {preset}"));
                    true
                }
                _ => false,
            }
        });
        let _ = js_sys::Reflect::set(&api, &"setWorldPreset".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String) -> bool>::new(move |raw_json: String| {
            let Ok(_wd) = serde_json::from_str::<WorldData>(&raw_json) else {
                st.borrow_mut().session.log("error", "World", "Invalid world.json syntax");
                return false;
            };
            let mut s = st.borrow_mut();
            s.custom_world_json = Some(raw_json);
            s.session.doc_mut().world_preset = String::from("custom_json");
            s.session.doc_mut().world_json = Some(String::from("assets/world.json"));
            if !s.session.manifest.assets.iter().any(|a| a == "assets/world.json") {
                s.session.manifest.assets.push(String::from("assets/world.json"));
            }
            s.rebuild_environment();
            s.sync_vehicle_from_doc();
            s.session.log("info", "World", "Imported custom world.json");
            true
        });
        let _ = js_sys::Reflect::set(&api, &"importWorldJson".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut(String, js_sys::Uint8Array) -> u32>::new(
            move |file_name: String, bytes_js: js_sys::Uint8Array| {
                let bytes = bytes_js.to_vec();
                let clean = file_name.rsplit(['/', '\\']).next().unwrap_or("mesh.glb").to_string();
                let asset_path = format!("assets/{clean}");
                let glb = match load_glb_bytes(&clean, &bytes) {
                    Ok(g) => g,
                    Err(e) => {
                        st.borrow_mut().session.log(
                            "error",
                            "Assets",
                            format!("Rejected {clean}: {e}"),
                        );
                        return 0;
                    }
                };
                let tris = glb.total_triangles();
                let mut s = st.borrow_mut();
                if let Some(entry) = s.custom_glbs.iter_mut().find(|(p, _, _)| p == &asset_path) {
                    *entry = (asset_path.clone(), glb, bytes);
                } else {
                    s.custom_glbs.push((asset_path.clone(), glb, bytes));
                }
                if !s.session.manifest.assets.iter().any(|a| a == &asset_path) {
                    s.session.manifest.assets.push(asset_path.clone());
                }
                let spawn = [
                    s.vehicle.x as f32 + 6.0,
                    s.world.ground_at(s.vehicle.x + 6.0, s.vehicle.z) as f32,
                    s.vehicle.z as f32 - 6.0,
                ];
                let id = s.session.create_entity(EntityKind::StaticMesh, spawn);
                if let Some(ent) = s.session.doc_mut().find_mut(id) {
                    ent.name = clean.trim_end_matches(".glb").to_string();
                    ent.mesh_asset = asset_path;
                }
                s.rebuild_environment();
                s.session.log(
                    "info",
                    "Assets",
                    format!("Imported static GLB {clean} ({tris} tris) as entity #{id}"),
                );
                id
            },
        );
        let _ = js_sys::Reflect::set(&api, &"importStaticGlb".into(), f.as_ref());
        f.forget();
    }
    {
        let st = Rc::clone(state);
        let f = Closure::<dyn FnMut() -> js_sys::Array>::new(move || {
            let s = st.borrow();
            let arr = js_sys::Array::new();
            if let Some(raw) = &s.custom_world_json {
                let obj = js_sys::Object::new();
                let _ = js_sys::Reflect::set(&obj, &"path".into(), &"assets/world.json".into());
                let bytes = js_sys::Uint8Array::from(raw.as_bytes());
                let _ = js_sys::Reflect::set(&obj, &"bytes".into(), &bytes);
                arr.push(&obj);
            }
            for (path, _, bytes) in &s.custom_glbs {
                let obj = js_sys::Object::new();
                let _ = js_sys::Reflect::set(&obj, &"path".into(), &JsValue::from_str(path));
                let u8 = js_sys::Uint8Array::from(bytes.as_slice());
                let _ = js_sys::Reflect::set(&obj, &"bytes".into(), &u8);
                arr.push(&obj);
            }
            arr
        });
        let _ = js_sys::Reflect::set(&api, &"getCustomExportFiles".into(), f.as_ref());
        f.forget();
    }

    let _ = js_sys::Reflect::set(window, &"p3geEditor".into(), &api);
}

/// Initializes the Phase 7 P3GE Browser-Native Visual Editor (`editor/web/`).
#[wasm_bindgen]
pub async fn start_p3ge_editor(canvas_id: String) -> Result<JsValue, JsValue> {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&format!("P3GE Editor panic: {info}").into());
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

    let (base_spec, url) = spec_for_id("chopper");
    let glb = fetch_glb(&window, url)
        .await
        .map_err(|e| JsValue::from_str(&e))?;

    let mut app = EditorApp {
        canvas: canvas.clone(),
        window: window.clone(),
        renderer,
        clock: FixedTimestep::new(60.0),
        metrics: FrameMetrics::default(),
        camera: ChaseCamera::new(CameraMode::Orbit, false),
        world,
        track,
        glb: glb.clone(),
        vehicle: Vehicle::new(base_spec.clone()),
        graph: SceneGraph::default(),
        rig: VehicleRigHandles::default(),
        rider_anim: None,
        skinner: CpuSkinner::default(),
        skin_scratch: Vec::new(),
        vert_scratch: Vec::new(),
        grass: GrassSystem::new(),
        extra_scratch: Vec::new(),
        lights_scratch: Vec::new(),
        session: EditorSession::new("P3GE Starter Project"),
        custom_world_json: None,
        custom_glbs: Vec::new(),
        keys: KeyState::default(),
        input_override: None,
        status,
        last_raf_ms: None,
        last_view_eye: Vec3::ZERO,
        last_inv_vp: p3ge_math::Mat4::IDENTITY,
        snap_camera: true,
        ptr_down_x: 0.0,
        ptr_down_y: 0.0,
        last_ptr_x: 0.0,
        last_ptr_y: 0.0,
        ptr_moved: false,
    };
    app.load_vehicle_glb(glb, base_spec);

    let state = Rc::new(RefCell::new(app));
    attach_editor_controls(&state, &canvas, &window);
    expose_editor_api(&state, &window);

    let now0 = window.performance().map(|p| p.now()).unwrap_or(0.0);
    state.borrow_mut().tick_and_render(now0);
    let initial = state.borrow().status_js();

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

    Ok(initial)
}
