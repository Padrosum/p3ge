//! P3GE WebAssembly browser runtime (`wasm32-unknown-unknown`).
//!
//! Phase 2 runtime capabilities:
//! - Initializes `SceneRenderer` (WebGPU via `wgpu` + WGSL primary, MIT-pure WebGL2 fallback)
//! - Asynchronously fetches and validates real Blender GLB vehicles (`p3ge-assets`)
//! - Animates real GLB node hierarchies (`Steer`, `Wheel_Front/Rear`, `Knuckle_L/R`, `Wheel_FL/FR`)
//! - Drives `p3ge-scene::ChaseCamera` (`orbit` / `chase` / `target`) + frustum culling
//! - Exposes live telemetry & control hooks on `window.p3geRust`

#[cfg(target_arch = "wasm32")]
mod runtime {
    use core::cell::RefCell;
    use core::f32::consts::TAU;
    use p3ge_assets::{load_glb_bytes, validate_vehicle_asset, AssetValidationReport, LoadedGlb};
    use p3ge_core::{FixedTimestep, FrameMetrics, RuntimeStatus};
    use p3ge_math::{Quat, Vec3};
    use p3ge_renderer::{SceneRenderer, SceneViewState};
    use p3ge_scene::{CameraMode, CameraTarget, ChaseCamera, NodeId, SceneGraph, Transform};
    use std::rc::Rc;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::{future_to_promise, JsFuture};
    use web_sys::{HtmlCanvasElement, KeyboardEvent, PointerEvent, Response, WheelEvent, Window};

    const PLINTH_TOP_Y: f32 = 0.14;

    struct ActiveVehicleRig {
        graph: SceneGraph,
        report: AssetValidationReport,
        steer_node: Option<NodeId>,
        knuckle_l: Option<NodeId>,
        knuckle_r: Option<NodeId>,
        wheels: Vec<NodeId>,
        steer_max_rad: f32,
        is_car: bool,
    }

    impl ActiveVehicleRig {
        fn from_glb(glb: &LoadedGlb) -> Self {
            let report = validate_vehicle_asset(glb);
            let mut graph = SceneGraph::from_glb(glb);
            graph.set_root_transform(Transform {
                translation: Vec3::new(0.0, PLINTH_TOP_Y, 0.0),
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            });
            graph.update_world_transforms();

            let steer_node = graph.find_by_name("Steer");
            let knuckle_l = graph.find_by_name("Knuckle_L");
            let knuckle_r = graph.find_by_name("Knuckle_R");
            let mut wheels = Vec::new();
            for name in ["Wheel_Front", "Wheel_Rear", "Wheel_FL", "Wheel_FR"] {
                if let Some(id) = graph.find_by_name(name) {
                    wheels.push(id);
                }
            }
            let steer_max_rad = glb
                .vehicle_extras
                .as_ref()
                .and_then(|e| e.steer_max_deg)
                .unwrap_or(30.0)
                .to_radians();
            let is_car = glb.vehicle_extras.as_ref().map(|e| e.car).unwrap_or(false);

            Self {
                graph,
                report,
                steer_node,
                knuckle_l,
                knuckle_r,
                wheels,
                steer_max_rad,
                is_car,
            }
        }

        fn apply_demo_pose(&mut self, sim_time: f32) {
            let steer_angle = (sim_time * 1.15).sin() * self.steer_max_rad * 0.42;
            let wheel_spin = -(sim_time * 4.8).rem_euclid(TAU);

            if let Some(id) = self.steer_node {
                self.graph
                    .set_local_rotation_offset(id, Quat::from_rotation_y(steer_angle));
            }
            if let Some(id) = self.knuckle_l {
                self.graph
                    .set_local_rotation_offset(id, Quat::from_rotation_y(steer_angle));
            }
            if let Some(id) = self.knuckle_r {
                self.graph
                    .set_local_rotation_offset(id, Quat::from_rotation_y(steer_angle));
            }
            for &wid in &self.wheels {
                self.graph
                    .set_local_rotation_offset(wid, Quat::from_rotation_x(wheel_spin));
            }

            self.graph.update_world_transforms();
        }
    }

    struct SimState {
        prev_sim_time: f64,
        sim_time: f64,
    }

    impl Default for SimState {
        fn default() -> Self {
            Self {
                prev_sim_time: 0.0,
                sim_time: 0.0,
            }
        }
    }

    impl SimState {
        fn step(&mut self, dt: f64) {
            self.prev_sim_time = self.sim_time;
            self.sim_time += dt;
        }

        fn interpolated_time(&self, alpha: f64) -> f32 {
            (self.prev_sim_time + (self.sim_time - self.prev_sim_time) * alpha) as f32
        }
    }

    struct AppState {
        canvas: HtmlCanvasElement,
        window: Window,
        renderer: SceneRenderer,
        clock: FixedTimestep,
        metrics: FrameMetrics,
        sim: SimState,
        camera: ChaseCamera,
        rig: Option<ActiveVehicleRig>,
        status: RuntimeStatus,
        last_raf_ms: Option<f64>,
        last_alpha: f64,
        last_ptr_x: f32,
        last_ptr_y: f32,
    }

    impl AppState {
        fn install_glb(&mut self, glb: LoadedGlb) {
            self.renderer.set_glb(&glb);
            let mut rig = ActiveVehicleRig::from_glb(&glb);
            rig.apply_demo_pose(self.sim.interpolated_time(self.last_alpha));

            self.status.asset_name = rig.report.asset_name.clone();
            self.status.asset_valid = rig.report.passed;
            self.status.node_count = rig.report.node_count as u32;
            self.status.clip_count = rig.report.clip_names.len() as u32;
            self.status.bone_count = rig.report.bone_count as u32;
            self.rig = Some(rig);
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
            if !self.status.paused {
                let batch = self.clock.advance(frame_dt_sec);
                for _ in 0..batch.steps {
                    self.sim.step(batch.fixed_dt);
                }
                self.last_alpha = batch.alpha;
            }
            let sim_t1 = perf.as_ref().map(|p| p.now()).unwrap_or(0.0);
            let sim_ms = (sim_t1 - sim_t0).max(0.0);

            let (w, h, dpr) = self.sync_canvas_size();
            let aspect = (w as f32) / (h.max(1) as f32);
            let sim_t = self.sim.interpolated_time(self.last_alpha);

            if let Some(rig) = &mut self.rig {
                rig.apply_demo_pose(sim_t);
            }

            let cam_dt = if self.status.paused {
                0.0
            } else {
                frame_dt_sec.min(0.05) as f32
            };
            let is_car = self.rig.as_ref().map(|r| r.is_car).unwrap_or(false);
            let target = CameraTarget {
                position: Vec3::new(0.0, PLINTH_TOP_Y, 0.0),
                yaw: 0.0,
                speed: 0.0,
                pitch: 0.0,
                is_car,
            };
            let cam_frame = self.camera.update(
                cam_dt,
                target,
                aspect,
                self.metrics.frame_count == 0,
                |_, _| 0.0,
                None::<fn(f32, f32, f32, f32, f32) -> f32>,
            );

            let view = SceneViewState {
                eye: cam_frame.eye,
                target: cam_frame.target,
                fov_y_rad: cam_frame.fov_y_rad,
                aspect,
                time_sec: sim_t,
            };

            let graph_ref = self.rig.as_ref().map(|r| &r.graph);
            let render_stats = self.renderer.render(&view, graph_ref);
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
            let n = count.clamp(1, 600);
            let dt = self.clock.fixed_dt();
            for _ in 0..n {
                self.sim.step(dt);
            }
            self.clock.record_manual_steps(n);
            self.last_alpha = 1.0;
            self.status.fixed_steps = self.clock.total_steps();
        }

        fn status_js_object(&self) -> JsValue {
            let obj = js_sys::Object::new();
            let s = &self.status;
            let _ = js_sys::Reflect::set(&obj, &"ready".into(), &s.ready.into());
            let _ = js_sys::Reflect::set(&obj, &"engine".into(), &s.engine.into());
            let _ = js_sys::Reflect::set(&obj, &"version".into(), &s.version.into());
            let _ = js_sys::Reflect::set(&obj, &"backend".into(), &s.backend.clone().into());
            let _ = js_sys::Reflect::set(&obj, &"adapter".into(), &s.adapter.clone().into());
            let _ = js_sys::Reflect::set(
                &obj,
                &"surfaceFormat".into(),
                &s.surface_format.clone().into(),
            );
            let _ = js_sys::Reflect::set(&obj, &"width".into(), &s.width.into());
            let _ = js_sys::Reflect::set(&obj, &"height".into(), &s.height.into());
            let _ = js_sys::Reflect::set(&obj, &"dpr".into(), &(s.dpr as f64).into());
            let _ = js_sys::Reflect::set(&obj, &"fps".into(), &(s.fps as f64).into());
            let _ = js_sys::Reflect::set(
                &obj,
                &"frameTimeMs".into(),
                &(s.frame_time_ms as f64).into(),
            );
            let _ = js_sys::Reflect::set(&obj, &"simTimeMs".into(), &(s.sim_time_ms as f64).into());
            let _ = js_sys::Reflect::set(&obj, &"fixedHz".into(), &(s.fixed_hz as f64).into());
            let _ = js_sys::Reflect::set(
                &obj,
                &"fixedSteps".into(),
                &(s.fixed_steps as f64).into(),
            );
            let _ = js_sys::Reflect::set(
                &obj,
                &"frameCount".into(),
                &(s.frame_count as f64).into(),
            );
            let _ = js_sys::Reflect::set(&obj, &"drawCalls".into(), &s.draw_calls.into());
            let _ = js_sys::Reflect::set(&obj, &"culledDraws".into(), &s.culled_draws.into());
            let _ = js_sys::Reflect::set(&obj, &"triangles".into(), &s.triangles.into());
            let _ = js_sys::Reflect::set(
                &obj,
                &"wasmMemoryBytes".into(),
                &(s.wasm_memory_bytes as f64).into(),
            );
            let _ = js_sys::Reflect::set(&obj, &"paused".into(), &s.paused.into());
            let _ = js_sys::Reflect::set(&obj, &"uptimeSec".into(), &s.uptime_sec.into());
            let _ = js_sys::Reflect::set(&obj, &"cameraMode".into(), &s.camera_mode.clone().into());
            let _ = js_sys::Reflect::set(&obj, &"assetName".into(), &s.asset_name.clone().into());
            let _ = js_sys::Reflect::set(&obj, &"assetValid".into(), &s.asset_valid.into());
            let _ = js_sys::Reflect::set(&obj, &"nodeCount".into(), &s.node_count.into());
            let _ = js_sys::Reflect::set(&obj, &"clipCount".into(), &s.clip_count.into());
            let _ = js_sys::Reflect::set(&obj, &"boneCount".into(), &s.bone_count.into());
            obj.into()
        }

        fn asset_report_js(&self) -> JsValue {
            match &self.rig {
                Some(r) => match serde_json::to_string(&r.report) {
                    Ok(json) => js_sys::JSON::parse(&json).unwrap_or(JsValue::NULL),
                    Err(_) => JsValue::NULL,
                },
                None => JsValue::NULL,
            }
        }
    }

    async fn fetch_glb_from_url(window: &Window, url: &str) -> Result<LoadedGlb, String> {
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
        let u8arr = js_sys::Uint8Array::new(&buf);
        let bytes = u8arr.to_vec();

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

    fn install_panic_hook() {
        std::panic::set_hook(Box::new(|info| {
            let msg = format!("P3GE Rust panic: {info}");
            web_sys::console::error_1(&msg.into());
        }));
    }

    fn attach_input_listeners(
        state: &Rc<RefCell<AppState>>,
        canvas: &HtmlCanvasElement,
        window: &Window,
    ) {
        {
            let st = Rc::clone(state);
            let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
                let mut s = st.borrow_mut();
                s.camera.set_dragging(true);
                s.last_ptr_x = e.client_x() as f32;
                s.last_ptr_y = e.client_y() as f32;
            });
            let _ =
                canvas.add_event_listener_with_callback("pointerdown", cb.as_ref().unchecked_ref());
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
            let _ =
                window.add_event_listener_with_callback("pointermove", cb.as_ref().unchecked_ref());
            cb.forget();
        }
        {
            let st = Rc::clone(state);
            let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |_e: PointerEvent| {
                st.borrow_mut().camera.set_dragging(false);
            });
            let _ =
                window.add_event_listener_with_callback("pointerup", cb.as_ref().unchecked_ref());
            let _ = window
                .add_event_listener_with_callback("pointercancel", cb.as_ref().unchecked_ref());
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
                let code = e.code();
                if code == "Space" {
                    e.prevent_default();
                    let mut s = st.borrow_mut();
                    s.status.paused = !s.status.paused;
                } else if code == "KeyR" {
                    st.borrow_mut().camera.reset();
                } else if code == "KeyC" {
                    let mut s = st.borrow_mut();
                    let next = s.camera.mode.next();
                    s.camera.set_mode(next);
                    s.status.camera_mode = String::from(next.as_str());
                }
            });
            let _ = window.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref());
            cb.forget();
        }
    }

    fn expose_window_api(state: &Rc<RefCell<AppState>>, window: &Window) {
        let api = js_sys::Object::new();

        {
            let st = Rc::clone(state);
            let f = Closure::<dyn FnMut() -> JsValue>::new(move || st.borrow().status_js_object());
            let _ = js_sys::Reflect::set(&api, &"status".into(), f.as_ref());
            f.forget();
        }
        {
            let st = Rc::clone(state);
            let f = Closure::<dyn FnMut() -> JsValue>::new(move || st.borrow().asset_report_js());
            let _ = js_sys::Reflect::set(&api, &"assetReport".into(), f.as_ref());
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
                st.borrow_mut().camera.reset();
            });
            let _ = js_sys::Reflect::set(&api, &"resetCamera".into(), f.as_ref());
            f.forget();
        }
        {
            let st = Rc::clone(state);
            let f = Closure::<dyn FnMut(String) -> bool>::new(move |mode_name: String| {
                if let Some(mode) = CameraMode::from_name(&mode_name) {
                    let mut s = st.borrow_mut();
                    s.camera.set_mode(mode);
                    s.status.camera_mode = String::from(mode.as_str());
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
            let f = Closure::<dyn FnMut(String) -> js_sys::Promise>::new(move |url: String| {
                let st2 = Rc::clone(&st);
                let win2 = win.clone();
                future_to_promise(async move {
                    let glb = fetch_glb_from_url(&win2, &url)
                        .await
                        .map_err(|e| JsValue::from_str(&e))?;
                    let mut s = st2.borrow_mut();
                    s.install_glb(glb);
                    Ok(s.asset_report_js())
                })
            });
            let _ = js_sys::Reflect::set(&api, &"loadAsset".into(), f.as_ref());
            f.forget();
        }

        let _ = js_sys::Reflect::set(window, &"p3geRust".into(), &api);
    }

    /// Initializes the P3GE Rust + WASM 3D scene and loads an optional initial `.glb` asset URL.
    #[wasm_bindgen]
    pub async fn start_p3ge_scene(
        canvas_id: String,
        initial_glb_url: Option<String>,
    ) -> Result<JsValue, JsValue> {
        install_panic_hook();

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

        let renderer = SceneRenderer::init(canvas.clone(), w, h)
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

        let initial_glb = match initial_glb_url {
            Some(url) if !url.is_empty() => Some(
                fetch_glb_from_url(&window, &url)
                    .await
                    .map_err(|e| JsValue::from_str(&e))?,
            ),
            _ => None,
        };

        let mut app = AppState {
            canvas: canvas.clone(),
            window: window.clone(),
            renderer,
            clock: FixedTimestep::new(60.0),
            metrics: FrameMetrics::default(),
            sim: SimState::default(),
            camera: ChaseCamera::new(CameraMode::Orbit, false),
            rig: None,
            status,
            last_raf_ms: None,
            last_alpha: 0.0,
            last_ptr_x: 0.0,
            last_ptr_y: 0.0,
        };
        if let Some(glb) = initial_glb {
            app.install_glb(glb);
        }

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
    }
}

#[cfg(target_arch = "wasm32")]
pub mod app_runner;
#[cfg(all(target_arch = "wasm32", feature = "editor"))]
mod editor_demo;
#[cfg(target_arch = "wasm32")]
mod project_demo;
#[cfg(target_arch = "wasm32")]
pub mod save_store;
#[cfg(target_arch = "wasm32")]
mod traffic_demo;
#[cfg(target_arch = "wasm32")]
mod vehicle_demo;
#[cfg(target_arch = "wasm32")]
mod world_demo;

#[cfg(target_arch = "wasm32")]
pub use app_runner::{run_p3ge_game, upload_glb_textures, GameContext, P3geGame};
#[cfg(all(target_arch = "wasm32", feature = "editor"))]
pub use editor_demo::start_p3ge_editor;
#[cfg(target_arch = "wasm32")]
pub use project_demo::start_p3ge_project;
#[cfg(target_arch = "wasm32")]
pub use runtime::start_p3ge_scene;
#[cfg(target_arch = "wasm32")]
pub use save_store::{HudOverlay, SaveStore};
#[cfg(target_arch = "wasm32")]
pub use traffic_demo::start_p3ge_traffic;
#[cfg(target_arch = "wasm32")]
pub use vehicle_demo::start_p3ge_vehicle;
#[cfg(target_arch = "wasm32")]
pub use world_demo::start_p3ge_world;

/// Non-wasm stub helper verifying crate linkage on native host tests.
pub fn crate_version() -> &'static str {
    p3ge_core::ENGINE_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_core_version() {
        assert_eq!(crate_version(), p3ge_core::ENGINE_VERSION);
    }
}
