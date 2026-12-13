//! Playable Phase 3 Rust + WASM vehicle sandbox runtime (`start_p3ge_vehicle`).
//!
//! Runs `p3ge-vehicle` (`LegacyCompat` & `DynamicSim`) at a fixed 60 Hz timestep on a
//! proving ground with speed bumps and a jump ramp, animates the loaded Blender GLB
//! (`chopper.glb` / `atv.glb`) via `SceneGraph`, drives `ChaseCamera`, and exposes
//! live telemetry & deterministic automation hooks at `window.p3geVehicle`.

use core::cell::RefCell;
use p3ge_assets::{load_glb_bytes, LoadedGlb};
use p3ge_core::{FixedTimestep, FrameMetrics, RuntimeStatus};
use p3ge_renderer::scene_mesh::proving_ground_height_and_surface;
use p3ge_renderer::{EnvironmentPreset, SceneRenderer, SceneViewState};
use p3ge_scene::{CameraMode, CameraTarget, ChaseCamera, SceneGraph};
use p3ge_vehicle::{GroundSample, PhysicsModel, Vehicle, VehicleInput, VehicleRigHandles, VehicleSpec};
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

struct VehicleApp {
    canvas: HtmlCanvasElement,
    window: Window,
    renderer: SceneRenderer,
    clock: FixedTimestep,
    metrics: FrameMetrics,
    camera: ChaseCamera,
    vehicle: Vehicle,
    graph: SceneGraph,
    rig: VehicleRigHandles,
    keys: KeyState,
    input_override: Option<VehicleInput>,
    status: RuntimeStatus,
    last_raf_ms: Option<f64>,
    last_alpha: f64,
    snap_camera: bool,
    last_ptr_x: f32,
    last_ptr_y: f32,
}

fn ground_query(x: f64, z: f64) -> GroundSample {
    let (height, grade, roughness, grip) = proving_ground_height_and_surface(x, z);
    GroundSample {
        height,
        grade,
        roughness,
        grip,
    }
}

impl VehicleApp {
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
        let mut vehicle = Vehicle::new(spec);
        vehicle.place(0.0, 0.0, 8.0, 0.0);

        self.status.asset_name = glb.name.clone();
        self.status.asset_valid = true;
        self.status.node_count = glb.nodes.len() as u32;
        self.status.clip_count = glb.animations.len() as u32;
        self.status.bone_count = glb.skins.iter().map(|s| s.joint_nodes.len() as u32).sum();

        self.vehicle = vehicle;
        self.graph = graph;
        self.rig = rig;
        self.snap_camera = true;
        self.vehicle.apply_to_scene_graph(&mut self.graph, &self.rig, 1.0);
    }

    fn current_input(&self) -> VehicleInput {
        self.input_override.unwrap_or_else(|| self.keys.to_vehicle_input())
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

        let inp = self.current_input();
        let sim_t0 = perf.as_ref().map(|p| p.now()).unwrap_or(0.0);
        if !self.status.paused {
            let batch = self.clock.advance(frame_dt_sec);
            for _ in 0..batch.steps {
                self.vehicle.step(batch.fixed_dt, inp, ground_query);
                // Soft proving ground boundary wrap/clamp at ±145m
                if self.vehicle.x.abs() > 145.0 || self.vehicle.z.abs() > 145.0 {
                    self.vehicle.x = self.vehicle.x.clamp(-145.0, 145.0);
                    self.vehicle.z = self.vehicle.z.clamp(-145.0, 145.0);
                    self.vehicle.speed *= 0.5;
                }
            }
            self.last_alpha = batch.alpha;
        }
        let sim_t1 = perf.as_ref().map(|p| p.now()).unwrap_or(0.0);
        let sim_ms = (sim_t1 - sim_t0).max(0.0);

        let (w, h, dpr) = self.sync_canvas_size();
        let aspect = (w as f32) / (h.max(1) as f32);
        let pose = self
            .vehicle
            .apply_to_scene_graph(&mut self.graph, &self.rig, self.last_alpha);

        let cam_dt = if self.status.paused {
            0.0
        } else {
            frame_dt_sec.min(0.05) as f32
        };
        let target = CameraTarget {
            position: pose.position,
            yaw: pose.yaw,
            speed: self.vehicle.speed as f32,
            pitch: pose.pitch,
            is_car: self.vehicle.spec.car,
        };
        let snap = self.metrics.frame_count == 0 || self.snap_camera;
        self.snap_camera = false;
        let cam_frame = self.camera.update(
            cam_dt,
            target,
            aspect,
            snap,
            |gx, gz| proving_ground_height_and_surface(f64::from(gx), f64::from(gz)).0 as f32,
            None::<fn(f32, f32, f32, f32, f32) -> f32>,
        );

        let view = SceneViewState {
            eye: cam_frame.eye,
            target: cam_frame.target,
            fov_y_rad: cam_frame.fov_y_rad,
            aspect,
            time_sec: self.metrics.uptime_sec as f32,
        };
        let render_stats = self.renderer.render(&view, Some(&self.graph));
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
            self.vehicle.step(dt, inp, ground_query);
            if self.vehicle.x.abs() > 145.0 || self.vehicle.z.abs() > 145.0 {
                self.vehicle.x = self.vehicle.x.clamp(-145.0, 145.0);
                self.vehicle.z = self.vehicle.z.clamp(-145.0, 145.0);
                self.vehicle.speed *= 0.5;
            }
            let target = CameraTarget {
                position: p3ge_math::Vec3::new(
                    self.vehicle.x as f32,
                    self.vehicle.y as f32,
                    self.vehicle.z as f32,
                ),
                yaw: self.vehicle.yaw as f32,
                speed: self.vehicle.speed as f32,
                pitch: self.vehicle.pitch as f32,
                is_car: self.vehicle.spec.car,
            };
            let snap = self.snap_camera;
            self.snap_camera = false;
            self.camera.update(
                dt as f32,
                target,
                aspect,
                snap,
                |gx, gz| proving_ground_height_and_surface(f64::from(gx), f64::from(gz)).0 as f32,
                None::<fn(f32, f32, f32, f32, f32) -> f32>,
            );
        }
        self.clock.record_manual_steps(n);
        self.last_alpha = 1.0;
        self.status.fixed_steps = self.clock.total_steps();
        self.vehicle.apply_to_scene_graph(&mut self.graph, &self.rig, 1.0);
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
        set("surfaceFormat", s.surface_format.clone().into());
        set("width", s.width.into());
        set("height", s.height.into());
        set("dpr", (s.dpr as f64).into());
        set("fps", (s.fps as f64).into());
        set("frameTimeMs", (s.frame_time_ms as f64).into());
        set("simTimeMs", (s.sim_time_ms as f64).into());
        set("fixedHz", (s.fixed_hz as f64).into());
        set("fixedSteps", (s.fixed_steps as f64).into());
        set("frameCount", (s.frame_count as f64).into());
        set("drawCalls", s.draw_calls.into());
        set("culledDraws", s.culled_draws.into());
        set("triangles", s.triangles.into());
        set("wasmMemoryBytes", (s.wasm_memory_bytes as f64).into());
        set("paused", s.paused.into());
        set("cameraMode", s.camera_mode.clone().into());

        // Vehicle physics telemetry
        set("vehicleId", v.spec.id.clone().into());
        set("quad", v.spec.quad.into());
        set("physicsModel", v.spec.model.as_str().into());
        set("speed", v.speed.into());
        set("kmh", v.kmh().into());
        set("gear", v.gear.into());
        set("rpm", v.rpm.into());
        set("redline", v.spec.phys.redline.into());
        set("leanDeg", v.lean.to_degrees().into());
        set("pitchDeg", v.pitch.to_degrees().into());
        set("reverse", v.reverse.into());
        set("crashed", (v.crashed > 0.0).into());
        set("airborne", v.dyn_sim.airborne.into());
        set("posX", v.x.into());
        set("posY", v.y.into());
        set("posZ", v.z.into());
        set("yaw", v.yaw.into());
        set("latG", v.lat_g.into());
        set("weightTransferLongN", v.dyn_sim.weight_transfer_long_n.into());

        let wheels_arr = js_sys::Array::new();
        let wcount = if v.spec.quad { 4 } else { 2 };
        for w in v.dyn_sim.wheels.iter().take(wcount) {
            let wo = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&wo, &"contact".into(), &w.in_contact.into());
            let _ = js_sys::Reflect::set(&wo, &"compression".into(), &w.compression.into());
            let _ = js_sys::Reflect::set(&wo, &"slipRatio".into(), &w.slip_ratio.into());
            let _ = js_sys::Reflect::set(&wo, &"normalLoadN".into(), &w.normal_load_n.into());
            wheels_arr.push(&wo);
        }
        set("wheels", wheels_arr.into());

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

fn attach_controls(state: &Rc<RefCell<VehicleApp>>, canvas: &HtmlCanvasElement, window: &Window) {
    // Pointer orbit / free-look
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

    // Keyboard driving + shortcuts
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
                    s.vehicle.place(0.0, 0.0, 8.0, 0.0);
                    s.camera.reset();
                    s.snap_camera = true;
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

fn expose_vehicle_api(state: &Rc<RefCell<VehicleApp>>, window: &Window) {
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
            let mut s = st.borrow_mut();
            s.vehicle.place(0.0, 0.0, 8.0, 0.0);
            s.camera.reset();
            s.snap_camera = true;
        });
        let _ = js_sys::Reflect::set(&api, &"reset".into(), f.as_ref());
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

    let _ = js_sys::Reflect::set(window, &"p3geVehicle".into(), &api);
}

/// Initializes the playable P3GE Rust + WASM vehicle sandbox on `#canvas_id`.
#[wasm_bindgen]
pub async fn start_p3ge_vehicle(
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

    let renderer =
        SceneRenderer::init_with_preset(canvas.clone(), w, h, EnvironmentPreset::ProvingGround)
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

    let mut app = VehicleApp {
        canvas: canvas.clone(),
        window: window.clone(),
        renderer,
        clock: FixedTimestep::new(60.0),
        metrics: FrameMetrics::default(),
        camera: ChaseCamera::new(CameraMode::Chase, false),
        vehicle: Vehicle::new(base_spec.clone()),
        graph: SceneGraph::default(),
        rig: VehicleRigHandles::default(),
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
    expose_vehicle_api(&state, &window);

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
