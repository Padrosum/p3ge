//! Phase 8 Runtime Project Loader (`start_p3ge_project`).
//!
//! Loads an exported `p3ge.project.json` manifest, fetches referenced GLB vehicle assets,
//! populates lights/props/colliders from `SceneDocument`, and runs the full playable runtime
//! with zero editor code linked.

use core::cell::RefCell;
use p3ge_animation::{CpuSkinner, RiderAnimator, SkinnedVertex};
use p3ge_assets::{load_glb_bytes, validate_vehicle_asset, LoadedGlb};
use p3ge_core::{FixedTimestep, FrameMetrics, RuntimeStatus};
use p3ge_math::{Quat, Vec3};
use p3ge_physics::{RigidBody, RigidWorld};
use p3ge_renderer::environment::{GpuPointLight, GrassSystem};
use p3ge_renderer::quality::QualityTier;
use p3ge_renderer::scene_mesh::{
    append_glb_to_packed_buffer, build_drive_circuit_buffer, build_world_data_buffer, MeshVertex,
};
use p3ge_renderer::{ExtraDraw, ExtraShape, RenderFrameExtras, SceneRenderer, SceneViewState};
use p3ge_scene::{
    CameraMode, CameraTarget, ChaseCamera, EntityKind, ProjectManifest, SceneEntity, SceneGraph,
};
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

struct ProjectApp {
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
    rigid_world: RigidWorld,
    manifest: ProjectManifest,
    spawn_pos: [f32; 3],
    spawn_yaw_deg: f32,
    keys: KeyState,
    input_override: Option<VehicleInput>,
    status: RuntimeStatus,
    last_raf_ms: Option<f64>,
    snap_camera: bool,
    last_ptr_x: f32,
    last_ptr_y: f32,
}

impl ProjectApp {
    fn reset_to_spawn(&mut self) {
        let sy = self
            .world
            .ground_at(self.spawn_pos[0] as f64, self.spawn_pos[2] as f64);
        self.vehicle.place(
            self.spawn_pos[0] as f64,
            sy,
            self.spawn_pos[2] as f64,
            self.spawn_yaw_deg.to_radians() as f64,
        );
        self.vehicle.apply_to_scene_graph(&mut self.graph, &self.rig, 1.0);
        if let Some(anim) = &mut self.rider_anim {
            let w = self.vehicle.rider_weights;
            anim.update(0.0, 0.0, &w, &mut self.graph);
        }
        self.upload_skinned_meshes();
        self.rebuild_rigid_world();
        self.camera.reset();
        self.snap_camera = true;
    }

    fn rebuild_rigid_world(&mut self) {
        self.rigid_world.clear();
        for ent in &self.manifest.startup_scene.entities {
            if !ent.visible {
                continue;
            }
            match ent.kind {
                EntityKind::PropBox => {
                    let r = Quat::from_rotation_y(ent.rotation_deg[1].to_radians())
                        * Quat::from_rotation_x(ent.rotation_deg[0].to_radians())
                        * Quat::from_rotation_z(ent.rotation_deg[2].to_radians());
                    let he = Vec3::new(
                        (ent.scale[0].abs() * 0.5).max(0.1),
                        (ent.scale[1].abs() * 0.5).max(0.1),
                        (ent.scale[2].abs() * 0.5).max(0.1),
                    );
                    self.rigid_world.add_body(RigidBody::new_box(
                        ent.id,
                        Vec3::from_array(ent.position),
                        r,
                        he,
                        18.0,
                    ));
                }
                EntityKind::PropSphere => {
                    let rad = (ent.scale[0].max(ent.scale[1]).max(ent.scale[2]) * 0.5).max(0.1);
                    self.rigid_world.add_body(RigidBody::new_sphere(
                        ent.id,
                        Vec3::from_array(ent.position),
                        rad,
                        12.0,
                    ));
                }
                _ => {}
            }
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

    fn step_one_fixed(&mut self, dt: f64) {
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

        // Collide against authored ColliderWall / ColliderCurb entities in p3ge.project.json
        for ent in &self.manifest.startup_scene.entities {
            if !ent.visible {
                continue;
            }
            if !matches!(ent.kind, EntityKind::ColliderWall | EntityKind::ColliderCurb) {
                continue;
            }
            let hx = (ent.scale[0].abs() * 0.5).max(0.25) as f64;
            let hz = (ent.scale[2].abs() * 0.5).max(0.25) as f64;
            let dx = self.vehicle.x - ent.position[0] as f64;
            let dz = self.vehicle.z - ent.position[2] as f64;
            let r = self.vehicle.spec.collide_r;
            let cx = dx.clamp(-hx, hx);
            let cz = dz.clamp(-hz, hz);
            let ox = dx - cx;
            let oz = dz - cz;
            let dist2 = ox * ox + oz * oz;
            if dist2 < r * r {
                let dist = dist2.sqrt().max(1e-5);
                let nx = ox / dist;
                let nz = oz / dist;
                let push = r - dist;
                self.vehicle.x += nx * push;
                self.vehicle.z += nz * push;
                self.vehicle.hit_wall(-nz, nx);
            }
        }
        // Collide vehicle against dynamic rigid-body props and step RigidWorld
        let v_vx = -self.vehicle.yaw.sin() * self.vehicle.speed;
        let v_vz = -self.vehicle.yaw.cos() * self.vehicle.speed;
        let fb = self.rigid_world.collide_vehicle(
            self.vehicle.x,
            self.vehicle.y,
            self.vehicle.z,
            self.vehicle.spec.collide_r,
            v_vx,
            v_vz,
        );
        if fb.hit_count > 0 {
            self.vehicle.x += fb.push_x;
            self.vehicle.z += fb.push_z;
            self.vehicle.speed *= fb.speed_scale;
        }
        self.rigid_world.step(dt as f32, &mut self.world);
    }

    fn build_scene_extras(&mut self) {
        self.extra_scratch.clear();
        self.lights_scratch.clear();
        for ent in &self.manifest.startup_scene.entities {
            if !ent.visible {
                continue;
            }
            match ent.kind {
                EntityKind::Vehicle | EntityKind::StaticMesh => {}
                EntityKind::PointLight => {
                    self.lights_scratch.push(GpuPointLight::new(
                        ent.position.into(),
                        ent.light_radius.max(1.0),
                        [ent.color[0], ent.color[1], ent.color[2]],
                        ent.light_intensity.max(0.0),
                    ));
                }
                EntityKind::PropSphere => {
                    let model = self
                        .rigid_world
                        .get(ent.id)
                        .map(|b| b.model_matrix())
                        .unwrap_or_else(|| ent.model_matrix());
                    self.extra_scratch.push(ExtraDraw {
                        shape: ExtraShape::Sphere,
                        model,
                        color: ent.color,
                        roughness: ent.roughness,
                        emissive: ent.emissive,
                    });
                }
                EntityKind::PropBox | EntityKind::ColliderWall | EntityKind::ColliderCurb => {
                    let model = if ent.kind == EntityKind::PropBox {
                        self.rigid_world
                            .get(ent.id)
                            .map(|b| b.model_matrix())
                            .unwrap_or_else(|| ent.model_matrix())
                    } else {
                        ent.model_matrix()
                    };
                    self.extra_scratch.push(ExtraDraw {
                        shape: ExtraShape::Box,
                        model,
                        color: ent.color,
                        roughness: ent.roughness,
                        emissive: ent.emissive,
                    });
                }
            }
        }
    }

    fn tick_and_render(&mut self, ts_ms: f64) {
        let dt_sec = match self.last_raf_ms {
            Some(prev) => ((ts_ms - prev) * 0.001).clamp(0.0, 0.25),
            None => 1.0 / 60.0,
        };
        self.last_raf_ms = Some(ts_ms);

        let dpr = self.window.device_pixel_ratio().clamp(1.0, 2.0) as f32;
        let rect = self.canvas.get_bounding_client_rect();
        let w = (rect.width() as f32 * dpr).round().max(1.0) as u32;
        let h = (rect.height() as f32 * dpr).round().max(1.0) as u32;
        self.renderer.resize(w, h);

        let t0 = self.window.performance().map(|p| p.now()).unwrap_or(ts_ms);
        let batch = self.clock.advance(dt_sec);
        for _ in 0..batch.steps {
            self.step_one_fixed(batch.fixed_dt);
        }
        let t1 = self.window.performance().map(|p| p.now()).unwrap_or(t0);
        let sim_ms = (t1 - t0).max(0.0);

        self.vehicle
            .apply_to_scene_graph(&mut self.graph, &self.rig, batch.alpha);
        if let Some(anim) = &mut self.rider_anim {
            let weights = self.vehicle.rider_weights;
            anim.update(dt_sec as f32, self.vehicle.speed as f32, &weights, &mut self.graph);
        }
        self.upload_skinned_meshes();

        let aspect = (w as f32) / (h as f32).max(1.0);
        let target = CameraTarget {
            position: Vec3::new(
                self.vehicle.x as f32,
                self.vehicle.y as f32,
                self.vehicle.z as f32,
            ),
            yaw: self.vehicle.yaw as f32,
            speed: self.vehicle.speed as f32,
            pitch: 0.0,
            is_car: self.vehicle.spec.quad,
        };
        let snap = self.metrics.frame_count == 0 || self.snap_camera;
        self.snap_camera = false;
        let w_ref = &self.world;
        let cam_frame = self.camera.update(
            dt_sec.min(0.05) as f32,
            target,
            aspect,
            snap,
            |gx, gz| w_ref.ground_at(f64::from(gx), f64::from(gz)) as f32,
            None::<fn(f32, f32, f32, f32, f32) -> f32>,
        );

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

        self.build_scene_extras();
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
        self.metrics.record(dt_sec, sim_ms);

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
    }

    fn status_js_object(&self) -> JsValue {
        let obj = js_sys::Object::new();
        let set = |k: &str, v: JsValue| {
            let _ = js_sys::Reflect::set(&obj, &JsValue::from_str(k), &v);
        };
        set("ready", JsValue::from_bool(self.status.ready));
        set("version", JsValue::from_str(&self.status.version));
        set("backend", JsValue::from_str(&self.status.backend));
        set("projectName", JsValue::from_str(&self.manifest.project_name));
        set("sceneName", JsValue::from_str(&self.manifest.startup_scene.name));
        set("worldPreset", JsValue::from_str(&self.manifest.startup_scene.world_preset));
        set("qualityTier", JsValue::from_str(&self.manifest.startup_scene.quality_tier));
        set("entityCount", JsValue::from_f64(self.manifest.startup_scene.entities.len() as f64));
        set("fps", JsValue::from_f64(self.status.fps as f64));
        set("frameTimeMs", JsValue::from_f64(self.status.frame_time_ms as f64));
        set("simTimeMs", JsValue::from_f64(self.status.sim_time_ms as f64));
        set("width", JsValue::from_f64(self.status.width as f64));
        set("height", JsValue::from_f64(self.status.height as f64));
        set("drawCalls", JsValue::from_f64(self.status.draw_calls as f64));
        set("triangles", JsValue::from_f64(self.status.triangles as f64));
        set("assetName", JsValue::from_str(&self.status.asset_name));
        set("assetValid", JsValue::from_bool(self.status.asset_valid));
        set("kmh", JsValue::from_f64(self.vehicle.kmh()));
        set("gear", JsValue::from_f64(self.vehicle.gear as f64));
        set("posX", JsValue::from_f64(self.vehicle.x));
        set("posY", JsValue::from_f64(self.vehicle.y));
        set("posZ", JsValue::from_f64(self.vehicle.z));
        obj.into()
    }
}

async fn fetch_text(window: &Window, url: &str) -> Result<String, JsValue> {
    let resp_val = JsFuture::from(window.fetch_with_str(url)).await?;
    let resp: Response = resp_val.dyn_into()?;
    if !resp.ok() {
        return Err(JsValue::from_str(&format!("HTTP {} for {}", resp.status(), url)));
    }
    let text_val = JsFuture::from(resp.text()?).await?;
    Ok(text_val.as_string().unwrap_or_default())
}

async fn fetch_bytes(window: &Window, url: &str) -> Result<Vec<u8>, JsValue> {
    let resp_val = JsFuture::from(window.fetch_with_str(url)).await?;
    let resp: Response = resp_val.dyn_into()?;
    if !resp.ok() {
        return Err(JsValue::from_str(&format!("HTTP {} for {}", resp.status(), url)));
    }
    let buf_val = JsFuture::from(resp.array_buffer()?).await?;
    let u8_arr = js_sys::Uint8Array::new(&buf_val);
    Ok(u8_arr.to_vec())
}

fn attach_input_listeners(app: &Rc<RefCell<ProjectApp>>, canvas: &HtmlCanvasElement, window: &Window) {
    let app_kd = Rc::clone(app);
    let kd = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
        let mut st = app_kd.borrow_mut();
        match e.code().as_str() {
            "KeyW" | "ArrowUp" => st.keys.up = true,
            "KeyS" | "ArrowDown" => st.keys.down = true,
            "KeyA" | "ArrowLeft" => st.keys.left = true,
            "KeyD" | "ArrowRight" => st.keys.right = true,
            "Space" => st.keys.lift = true,
            "KeyR" => st.reset_to_spawn(),
            _ => {}
        }
    });
    let _ = window.add_event_listener_with_callback("keydown", kd.as_ref().unchecked_ref());
    kd.forget();

    let app_ku = Rc::clone(app);
    let ku = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
        let mut st = app_ku.borrow_mut();
        match e.code().as_str() {
            "KeyW" | "ArrowUp" => st.keys.up = false,
            "KeyS" | "ArrowDown" => st.keys.down = false,
            "KeyA" | "ArrowLeft" => st.keys.left = false,
            "KeyD" | "ArrowRight" => st.keys.right = false,
            "Space" => st.keys.lift = false,
            _ => {}
        }
    });
    let _ = window.add_event_listener_with_callback("keyup", ku.as_ref().unchecked_ref());
    ku.forget();

    let app_pd = Rc::clone(app);
    let pd = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
        let mut st = app_pd.borrow_mut();
        st.last_ptr_x = e.client_x() as f32;
        st.last_ptr_y = e.client_y() as f32;
    });
    let _ = canvas.add_event_listener_with_callback("pointerdown", pd.as_ref().unchecked_ref());
    pd.forget();

    let app_pm = Rc::clone(app);
    let pm = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
        if (e.buttons() & 1) == 0 {
            return;
        }
        let mut st = app_pm.borrow_mut();
        let dx = e.client_x() as f32 - st.last_ptr_x;
        let dy = e.client_y() as f32 - st.last_ptr_y;
        st.last_ptr_x = e.client_x() as f32;
        st.last_ptr_y = e.client_y() as f32;
        let min_dim = st.status.width.min(st.status.height).max(320) as f32;
        st.camera.on_drag(dx, dy, min_dim);
    });
    let _ = canvas.add_event_listener_with_callback("pointermove", pm.as_ref().unchecked_ref());
    pm.forget();

    let app_wh = Rc::clone(app);
    let wh = Closure::<dyn FnMut(WheelEvent)>::new(move |e: WheelEvent| {
        e.prevent_default();
        app_wh.borrow_mut().camera.on_zoom_wheel(e.delta_y() as f32);
    });
    let _ = canvas.add_event_listener_with_callback("wheel", wh.as_ref().unchecked_ref());
    wh.forget();
}

fn expose_window_api(app: &Rc<RefCell<ProjectApp>>, window: &Window) {
    let api = js_sys::Object::new();

    let a1 = Rc::clone(app);
    let status_fn = Closure::<dyn FnMut() -> JsValue>::new(move || a1.borrow().status_js_object());
    let _ = js_sys::Reflect::set(&api, &JsValue::from_str("status"), status_fn.as_ref());
    status_fn.forget();

    let a2 = Rc::clone(app);
    let inp_fn = Closure::<dyn FnMut(f64, f64, f64, f64)>::new(move |gas, brake, steer, lift| {
        a2.borrow_mut().input_override = Some(VehicleInput {
            gas,
            brake,
            steer,
            lift,
            no_reverse: false,
        });
    });
    let _ = js_sys::Reflect::set(&api, &JsValue::from_str("setInput"), inp_fn.as_ref());
    inp_fn.forget();

    let a3 = Rc::clone(app);
    let reset_fn = Closure::<dyn FnMut()>::new(move || a3.borrow_mut().reset_to_spawn());
    let _ = js_sys::Reflect::set(&api, &JsValue::from_str("reset"), reset_fn.as_ref());
    reset_fn.forget();

    let a4 = Rc::clone(app);
    let qual_fn = Closure::<dyn FnMut(String)>::new(move |tier_str: String| {
        let tier = match tier_str.as_str() {
            "low" => QualityTier::Low,
            "med" => QualityTier::Med,
            _ => QualityTier::High,
        };
        let mut st = a4.borrow_mut();
        st.renderer.set_quality_tier(tier);
        st.manifest.startup_scene.quality_tier = tier_str;
    });
    let _ = js_sys::Reflect::set(&api, &JsValue::from_str("setQualityTier"), qual_fn.as_ref());
    qual_fn.forget();

    let _ = js_sys::Reflect::set(window, &JsValue::from_str("p3geRust"), &api);
}

#[wasm_bindgen]
pub fn start_p3ge_project(canvas_id: &str, project_url: &str) -> js_sys::Promise {
    let cid = canvas_id.to_string();
    let purl = if project_url.is_empty() {
        String::from("./p3ge.project.json")
    } else {
        project_url.to_string()
    };

    future_to_promise(async move {
        let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
        let doc = window.document().ok_or_else(|| JsValue::from_str("no document"))?;
        let canvas = doc
            .get_element_by_id(&cid)
            .ok_or_else(|| JsValue::from_str("canvas not found"))?
            .dyn_into::<HtmlCanvasElement>()?;

        let raw_json = fetch_text(&window, &purl).await?;
        let manifest = ProjectManifest::from_json(&raw_json)
            .map_err(|e| JsValue::from_str(&format!("Invalid project JSON: {e}")))?;

        let vehicle_ent: Option<SceneEntity> = manifest
            .startup_scene
            .entities
            .iter()
            .find(|e| e.kind == EntityKind::Vehicle)
            .cloned();
        let vehicle_id = vehicle_ent
            .as_ref()
            .map(|e| e.vehicle_id.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| String::from("chopper"));

        let glb_url = format!("./assets/{vehicle_id}.glb");
        let glb_bytes = fetch_bytes(&window, &glb_url).await?;
        let glb = load_glb_bytes(&vehicle_id, &glb_bytes)
            .map_err(|e| JsValue::from_str(&format!("GLB load failed: {e}")))?;
        let report = validate_vehicle_asset(&glb);

        let dpr = window.device_pixel_ratio().clamp(1.0, 2.0) as f32;
        let rect = canvas.get_bounding_client_rect();
        let w = (rect.width() as f32 * dpr).round().max(1.0) as u32;
        let h = (rect.height() as f32 * dpr).round().max(1.0) as u32;

        let (mut env_mesh, world, track) = if let Some(wpath) = &manifest.startup_scene.world_json {
            let url = if wpath.starts_with("./") || wpath.starts_with('/') {
                wpath.clone()
            } else {
                format!("./{wpath}")
            };
            let w_raw = fetch_text(&window, &url).await?;
            let w_data: WorldData = serde_json::from_str(&w_raw)
                .map_err(|e| JsValue::from_str(&format!("Invalid world.json: {e}")))?;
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
        } else if manifest.startup_scene.world_preset == "flat" {
            let w_data = WorldData::default();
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
            let (world_data, track_data) = build_drive_oval_circuit(false);
            let buf = build_drive_circuit_buffer(&world_data, &track_data);
            (buf, World::from_data(world_data), Track::from_data(track_data))
        };

        // Load & bake any StaticMesh GLB entities into the environment buffer
        let mut static_glb_cache: Vec<(String, LoadedGlb)> = Vec::new();
        for ent in &manifest.startup_scene.entities {
            if !ent.visible || ent.kind != EntityKind::StaticMesh || ent.mesh_asset.is_empty() {
                continue;
            }
            if let Some((_, cached)) = static_glb_cache.iter().find(|(p, _)| p == &ent.mesh_asset) {
                append_glb_to_packed_buffer(&mut env_mesh, cached, ent.model_matrix());
                continue;
            }
            let url = if ent.mesh_asset.starts_with("./") || ent.mesh_asset.starts_with('/') {
                ent.mesh_asset.clone()
            } else {
                format!("./{}", ent.mesh_asset)
            };
            let bytes = fetch_bytes(&window, &url).await?;
            let static_glb = load_glb_bytes(&ent.mesh_asset, &bytes)
                .map_err(|e| JsValue::from_str(&format!("Static GLB load failed: {e}")))?;
            append_glb_to_packed_buffer(&mut env_mesh, &static_glb, ent.model_matrix());
            static_glb_cache.push((ent.mesh_asset.clone(), static_glb));
        }

        let mut renderer = SceneRenderer::init_with_environment(canvas.clone(), w, h, env_mesh)
            .await
            .map_err(|e| JsValue::from_str(&e))?;

        let tier = match manifest.startup_scene.quality_tier.as_str() {
            "low" => QualityTier::Low,
            "med" => QualityTier::Med,
            _ => QualityTier::High,
        };
        renderer.set_quality_tier(tier);
        renderer.set_glb(&glb);

        let binfo = renderer.backend_info().clone();

        let mut spec = if vehicle_id == "atv" {
            VehicleSpec::atv()
        } else {
            VehicleSpec::chopper()
        };
        if let Some(ex) = &glb.vehicle_extras {
            spec.apply_glb_extras(ex);
        }
        let mut vehicle = Vehicle::new(spec.clone());
        if let Some(ve) = &vehicle_ent {
            let model =
                PhysicsModel::from_name(&ve.physics_model).unwrap_or(PhysicsModel::LegacyCompat);
            vehicle.set_physics_model(model);
        }

        let spawn_pos = vehicle_ent
            .as_ref()
            .map(|e| e.position)
            .unwrap_or([125.0, 0.0, 0.0]);
        let spawn_yaw_deg = vehicle_ent
            .as_ref()
            .map(|e| e.rotation_deg[1])
            .unwrap_or(180.0);

        let graph = SceneGraph::from_glb(&glb);
        let rig = VehicleRigHandles::bind(&graph, spec.quad);
        let rider_anim = RiderAnimator::from_glb(&glb);
        let skinner = CpuSkinner::from_glb(&glb);

        let mut status = RuntimeStatus::default();
        status.backend = binfo.backend;
        status.asset_name = glb.name.clone();
        status.asset_valid = report.errors.is_empty();

        let mut app = ProjectApp {
            canvas: canvas.clone(),
            window: window.clone(),
            renderer,
            clock: FixedTimestep::new(60.0),
            metrics: FrameMetrics::default(),
            camera: ChaseCamera::new(CameraMode::Chase, false),
            world,
            track,
            glb,
            vehicle,
            graph,
            rig,
            rider_anim,
            skinner,
            skin_scratch: Vec::new(),
            vert_scratch: Vec::new(),
            grass: GrassSystem::default(),
            extra_scratch: Vec::with_capacity(64),
            lights_scratch: Vec::with_capacity(8),
            rigid_world: RigidWorld::default(),
            manifest,
            spawn_pos,
            spawn_yaw_deg,
            keys: KeyState::default(),
            input_override: None,
            status,
            last_raf_ms: None,
            snap_camera: true,
            last_ptr_x: 0.0,
            last_ptr_y: 0.0,
        };
        app.reset_to_spawn();

        let state = Rc::new(RefCell::new(app));
        attach_input_listeners(&state, &canvas, &window);
        expose_window_api(&state, &window);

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
    })
}
