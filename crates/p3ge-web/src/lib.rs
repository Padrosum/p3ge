//! P3GE WebAssembly browser runtime (`wasm32-unknown-unknown`).
//!
//! Initializes the rendering backend (WebGPU via `wgpu` + WGSL, with automatic MIT-pure WebGL2
//! fallback), drives the fixed-timestep 60 Hz simulation + render interpolation loop, wires
//! interactive camera orbit/zoom/keyboard controls, and exposes live runtime status at
//! `window.p3geRust.status()`.

#[cfg(target_arch = "wasm32")]
mod runtime {
    use core::cell::RefCell;
    use core::f32::consts::PI;
    use p3ge_core::{FixedTimestep, FrameMetrics, RuntimeStatus};
    use p3ge_math::Vec3;
    use p3ge_renderer::{SceneRenderer, SceneViewState};
    use std::rc::Rc;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;
    use web_sys::{HtmlCanvasElement, KeyboardEvent, PointerEvent, WheelEvent, Window};

    struct CameraOrbit {
        yaw: f32,
        pitch: f32,
        distance: f32,
        target: Vec3,
        dragging: bool,
        last_x: f32,
        last_y: f32,
    }

    impl Default for CameraOrbit {
        fn default() -> Self {
            Self {
                yaw: 0.68,
                pitch: 0.19,
                distance: 6.4,
                target: Vec3::new(0.0, 1.02, 0.0),
                dragging: false,
                last_x: 0.0,
                last_y: 0.0,
            }
        }
    }

    impl CameraOrbit {
        fn eye(&self) -> Vec3 {
            let cp = self.pitch.cos();
            let sp = self.pitch.sin();
            let sy = self.yaw.sin();
            let cy = self.yaw.cos();
            self.target + Vec3::new(sy * cp, sp, cy * cp) * self.distance
        }
    }

    struct SimState {
        prev_hero_yaw: f32,
        hero_yaw: f32,
        prev_sim_time: f64,
        sim_time: f64,
    }

    impl Default for SimState {
        fn default() -> Self {
            Self {
                prev_hero_yaw: 0.45,
                hero_yaw: 0.45,
                prev_sim_time: 0.0,
                sim_time: 0.0,
            }
        }
    }

    impl SimState {
        fn step(&mut self, dt: f64) {
            self.prev_hero_yaw = self.hero_yaw;
            self.prev_sim_time = self.sim_time;
            self.sim_time += dt;
            // Smooth turntable rotation at 0.42 rad/s
            self.hero_yaw = (self.hero_yaw + (0.42 * dt) as f32).rem_euclid(2.0 * PI);
        }

        fn interpolated_yaw(&self, alpha: f64) -> f32 {
            p3ge_math::lerp_angle(self.prev_hero_yaw, self.hero_yaw, alpha as f32)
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
        camera: CameraOrbit,
        status: RuntimeStatus,
        last_raf_ms: Option<f64>,
        last_alpha: f64,
    }

    impl AppState {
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
            let alpha = self.last_alpha;
            let sim_t = self.sim.interpolated_time(alpha);
            let view = SceneViewState {
                eye: self.camera.eye(),
                target: self.camera.target,
                fov_y_rad: 46.0_f32.to_radians(),
                aspect: (w as f32) / (h.max(1) as f32),
                hero_yaw: self.sim.interpolated_yaw(alpha),
                hero_bob_y: (sim_t * 1.4).sin() * 0.008,
                time_sec: sim_t,
            };

            let render_stats = self.renderer.render(&view);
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
            self.status.triangles = render_stats.triangles;
            self.status.wasm_memory_bytes = wasm_memory_bytes();
            self.status.uptime_sec = self.metrics.uptime_sec;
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
            let _ = js_sys::Reflect::set(&obj, &"triangles".into(), &s.triangles.into());
            let _ = js_sys::Reflect::set(
                &obj,
                &"wasmMemoryBytes".into(),
                &(s.wasm_memory_bytes as f64).into(),
            );
            let _ = js_sys::Reflect::set(&obj, &"paused".into(), &s.paused.into());
            let _ = js_sys::Reflect::set(&obj, &"uptimeSec".into(), &s.uptime_sec.into());
            obj.into()
        }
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

    fn attach_input_listeners(state: &Rc<RefCell<AppState>>, canvas: &HtmlCanvasElement, window: &Window) {
        // Pointer down
        {
            let st = Rc::clone(state);
            let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
                let mut s = st.borrow_mut();
                s.camera.dragging = true;
                s.camera.last_x = e.client_x() as f32;
                s.camera.last_y = e.client_y() as f32;
            });
            let _ = canvas.add_event_listener_with_callback("pointerdown", cb.as_ref().unchecked_ref());
            cb.forget();
        }
        // Pointer move
        {
            let st = Rc::clone(state);
            let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
                let mut s = st.borrow_mut();
                if !s.camera.dragging {
                    return;
                }
                let x = e.client_x() as f32;
                let y = e.client_y() as f32;
                let dx = x - s.camera.last_x;
                let dy = y - s.camera.last_y;
                s.camera.last_x = x;
                s.camera.last_y = y;
                s.camera.yaw -= dx * 0.0075;
                s.camera.pitch = (s.camera.pitch + dy * 0.006).clamp(0.08, 1.35);
            });
            let _ = window.add_event_listener_with_callback("pointermove", cb.as_ref().unchecked_ref());
            cb.forget();
        }
        // Pointer up / cancel
        {
            let st = Rc::clone(state);
            let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |_e: PointerEvent| {
                st.borrow_mut().camera.dragging = false;
            });
            let _ = window.add_event_listener_with_callback("pointerup", cb.as_ref().unchecked_ref());
            let _ = window.add_event_listener_with_callback("pointercancel", cb.as_ref().unchecked_ref());
            cb.forget();
        }
        // Wheel zoom
        {
            let st = Rc::clone(state);
            let cb = Closure::<dyn FnMut(WheelEvent)>::new(move |e: WheelEvent| {
                e.prevent_default();
                let mut s = st.borrow_mut();
                let factor = 1.0 + (e.delta_y() as f32).clamp(-120.0, 120.0) * 0.0012;
                s.camera.distance = (s.camera.distance * factor).clamp(2.4, 18.0);
            });
            let _ = canvas.add_event_listener_with_callback("wheel", cb.as_ref().unchecked_ref());
            cb.forget();
        }
        // Keyboard: Space toggles pause, R resets camera
        {
            let st = Rc::clone(state);
            let cb = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
                let code = e.code();
                if code == "Space" {
                    e.prevent_default();
                    let mut s = st.borrow_mut();
                    s.status.paused = !s.status.paused;
                } else if code == "KeyR" {
                    let mut s = st.borrow_mut();
                    s.camera = CameraOrbit::default();
                }
            });
            let _ = window.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref());
            cb.forget();
        }
    }

    fn expose_window_api(state: &Rc<RefCell<AppState>>, window: &Window) {
        let api = js_sys::Object::new();

        // window.p3geRust.status()
        {
            let st = Rc::clone(state);
            let f = Closure::<dyn FnMut() -> JsValue>::new(move || st.borrow().status_js_object());
            let _ = js_sys::Reflect::set(&api, &"status".into(), f.as_ref());
            f.forget();
        }
        // window.p3geRust.setPaused(bool)
        {
            let st = Rc::clone(state);
            let f = Closure::<dyn FnMut(bool)>::new(move |p: bool| {
                st.borrow_mut().status.paused = p;
            });
            let _ = js_sys::Reflect::set(&api, &"setPaused".into(), f.as_ref());
            f.forget();
        }
        // window.p3geRust.stepFixed(count)
        {
            let st = Rc::clone(state);
            let f = Closure::<dyn FnMut(u32)>::new(move |n: u32| {
                st.borrow_mut().step_fixed_manual(n);
            });
            let _ = js_sys::Reflect::set(&api, &"stepFixed".into(), f.as_ref());
            f.forget();
        }
        // window.p3geRust.resetCamera()
        {
            let st = Rc::clone(state);
            let f = Closure::<dyn FnMut()>::new(move || {
                st.borrow_mut().camera = CameraOrbit::default();
            });
            let _ = js_sys::Reflect::set(&api, &"resetCamera".into(), f.as_ref());
            f.forget();
        }

        let _ = js_sys::Reflect::set(window, &"p3geRust".into(), &api);
    }

    /// Initializes the P3GE Rust + WASM 3D scene on the target `<canvas>` element ID.
    #[wasm_bindgen]
    pub async fn start_p3ge_scene(canvas_id: String) -> Result<JsValue, JsValue> {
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

        let state = Rc::new(RefCell::new(AppState {
            canvas: canvas.clone(),
            window: window.clone(),
            renderer,
            clock: FixedTimestep::new(60.0),
            metrics: FrameMetrics::default(),
            sim: SimState::default(),
            camera: CameraOrbit::default(),
            status,
            last_raf_ms: None,
            last_alpha: 0.0,
        }));

        attach_input_listeners(&state, &canvas, &window);
        expose_window_api(&state, &window);

        // Render an immediate first frame so status is ready synchronously upon Promise resolve.
        let now0 = window.performance().map(|p| p.now()).unwrap_or(0.0);
        state.borrow_mut().tick_and_render(now0);
        let initial_status = state.borrow().status_js_object();

        // Kick off continuous requestAnimationFrame loop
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
pub use runtime::start_p3ge_scene;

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
