//! Unified browser game runner (`P3geGame` + `GameContext` + `run_p3ge_game`).
//!
//! Eliminates per-game boilerplate: handles canvas sizing, WebGPU/WebGL2 initialization,
//! `InputState` DOM listeners, fixed-timestep loop, `requestAnimationFrame`, and `window.p3geRust`.

use core::cell::RefCell;
use p3ge_core::{ActionMap, FixedTimestep, FrameMetrics, InputState, RuntimeStatus};
use p3ge_renderer::quality::QualityTier;
use p3ge_renderer::scene_mesh::PackedBuffer;
use p3ge_renderer::SceneRenderer;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlCanvasElement, KeyboardEvent, PointerEvent, WheelEvent, Window};

/// Shared engine context passed to [`P3geGame::fixed_update`] and [`P3geGame::render`].
pub struct GameContext {
    pub window: Window,
    pub canvas: HtmlCanvasElement,
    pub renderer: SceneRenderer,
    pub input: InputState,
    pub actions: ActionMap,
    pub clock: FixedTimestep,
    pub metrics: FrameMetrics,
    pub status: RuntimeStatus,
    pub paused: bool,
    pub width: u32,
    pub height: u32,
    pub dpr: f32,
}

impl GameContext {
    pub fn aspect(&self) -> f32 {
        (self.width as f32) / (self.height as f32).max(1.0)
    }

    pub fn min_dim(&self) -> f32 {
        self.width.min(self.height).max(320) as f32
    }

    /// Requests browser Pointer Lock on the active canvas (for FPS/TPS mouse look).
    pub fn request_pointer_lock(&self) {
        let el: &web_sys::Element = self.canvas.as_ref();
        el.request_pointer_lock();
    }

    /// Exits Pointer Lock if active.
    pub fn exit_pointer_lock(&self) {
        if let Some(doc) = self.window.document() {
            doc.exit_pointer_lock();
        }
    }

    pub fn base_status_js(&self) -> JsValue {
        let obj = js_sys::Object::new();
        let set = |k: &str, v: JsValue| {
            let _ = js_sys::Reflect::set(&obj, &JsValue::from_str(k), &v);
        };
        set("ready", JsValue::from_bool(self.status.ready));
        set("engine", JsValue::from_str(self.status.engine));
        set("version", JsValue::from_str(self.status.version));
        set("backend", JsValue::from_str(&self.status.backend));
        set("adapter", JsValue::from_str(&self.status.adapter));
        set("fps", JsValue::from_f64(self.status.fps as f64));
        set("frameTimeMs", JsValue::from_f64(self.status.frame_time_ms as f64));
        set("simTimeMs", JsValue::from_f64(self.status.sim_time_ms as f64));
        set("width", JsValue::from_f64(self.width as f64));
        set("height", JsValue::from_f64(self.height as f64));
        set("dpr", JsValue::from_f64(self.dpr as f64));
        set("fixedSteps", JsValue::from_f64(self.status.fixed_steps as f64));
        set("frameCount", JsValue::from_f64(self.status.frame_count as f64));
        set("drawCalls", JsValue::from_f64(self.status.draw_calls as f64));
        set("culledDraws", JsValue::from_f64(self.status.culled_draws as f64));
        set("triangles", JsValue::from_f64(self.status.triangles as f64));
        set("assetName", JsValue::from_str(&self.status.asset_name));
        set("assetValid", JsValue::from_bool(self.status.asset_valid));
        set("paused", JsValue::from_bool(self.paused));
        obj.into()
    }
}

/// Lifecycle trait implemented by any game running on P3GE.
pub trait P3geGame: 'static {
    fn fixed_update(&mut self, ctx: &mut GameContext, dt: f64);
    fn render(&mut self, ctx: &mut GameContext, alpha: f64);
    fn status_extras(&self, _obj: &js_sys::Object) {}
    fn on_set_input(&mut self, _gas: f64, _brake: f64, _steer: f64, _lift: f64) {}
    fn on_reset(&mut self) {}
    fn on_quality_tier(&mut self, _ctx: &mut GameContext, _tier: &str) {}
}

struct RunnerState<G: P3geGame> {
    ctx: GameContext,
    game: G,
    last_raf_ms: Option<f64>,
    last_ptr_x: f32,
    last_ptr_y: f32,
}

impl<G: P3geGame> RunnerState<G> {
    fn sync_canvas_size(&mut self) {
        let dpr = self.ctx.window.device_pixel_ratio().clamp(1.0, 2.0) as f32;
        let rect = self.ctx.canvas.get_bounding_client_rect();
        let w = (rect.width() as f32 * dpr).round().max(1.0) as u32;
        let h = (rect.height() as f32 * dpr).round().max(1.0) as u32;
        if w != self.ctx.width || h != self.ctx.height {
            self.ctx.canvas.set_width(w);
            self.ctx.canvas.set_height(h);
            self.ctx.renderer.resize(w, h);
            self.ctx.width = w;
            self.ctx.height = h;
            self.ctx.dpr = dpr;
        }
    }

    fn tick_and_render(&mut self, ts_ms: f64) {
        let dt_sec = match self.last_raf_ms {
            Some(prev) => ((ts_ms - prev) * 0.001).clamp(0.0, 0.25),
            None => 1.0 / 60.0,
        };
        self.last_raf_ms = Some(ts_ms);
        self.sync_canvas_size();
        poll_primary_gamepad(&self.ctx.window, &mut self.ctx.input);

        let t0 = self.ctx.window.performance().map(|p| p.now()).unwrap_or(ts_ms);
        let alpha = if self.ctx.paused {
            1.0
        } else {
            let batch = self.ctx.clock.advance(dt_sec);
            for _ in 0..batch.steps {
                self.game.fixed_update(&mut self.ctx, batch.fixed_dt);
            }
            batch.alpha
        };
        let t1 = self.ctx.window.performance().map(|p| p.now()).unwrap_or(t0);
        let sim_ms = (t1 - t0).max(0.0);

        self.game.render(&mut self.ctx, alpha);
        self.ctx.metrics.record(dt_sec, sim_ms);

        self.ctx.status.ready = true;
        self.ctx.status.width = self.ctx.width;
        self.ctx.status.height = self.ctx.height;
        self.ctx.status.dpr = self.ctx.dpr;
        self.ctx.status.fps = self.ctx.metrics.fps;
        self.ctx.status.frame_time_ms = self.ctx.metrics.frame_time_ms;
        self.ctx.status.sim_time_ms = self.ctx.metrics.sim_time_ms;
        self.ctx.status.fixed_steps = self.ctx.clock.total_steps();
        self.ctx.status.frame_count = self.ctx.metrics.frame_count;
        self.ctx.status.paused = self.ctx.paused;

        self.ctx.input.end_frame();
    }

    fn status_js(&self) -> JsValue {
        let val = self.ctx.base_status_js();
        if let Some(obj) = val.dyn_ref::<js_sys::Object>() {
            self.game.status_extras(obj);
        }
        val
    }
}

fn attach_listeners<G: P3geGame>(st: &Rc<RefCell<RunnerState<G>>>, canvas: &HtmlCanvasElement, window: &Window) {
    let s1 = Rc::clone(st);
    let kd = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
        s1.borrow_mut().ctx.input.on_key_down(&e.code());
    });
    let _ = window.add_event_listener_with_callback("keydown", kd.as_ref().unchecked_ref());
    kd.forget();

    let s2 = Rc::clone(st);
    let ku = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
        s2.borrow_mut().ctx.input.on_key_up(&e.code());
    });
    let _ = window.add_event_listener_with_callback("keyup", ku.as_ref().unchecked_ref());
    ku.forget();

    let s_blur = Rc::clone(st);
    let blur = Closure::<dyn FnMut()>::new(move || {
        s_blur.borrow_mut().ctx.input.clear_held();
    });
    let _ = window.add_event_listener_with_callback("blur", blur.as_ref().unchecked_ref());
    blur.forget();

    let s3 = Rc::clone(st);
    let pd = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
        let mut r = s3.borrow_mut();
        r.last_ptr_x = e.client_x() as f32;
        r.last_ptr_y = e.client_y() as f32;
        r.ctx.input.on_pointer_buttons(e.buttons());
    });
    let _ = canvas.add_event_listener_with_callback("pointerdown", pd.as_ref().unchecked_ref());
    pd.forget();

    let s4 = Rc::clone(st);
    let pm = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
        let mut r = s4.borrow_mut();
        let x = e.client_x() as f32;
        let y = e.client_y() as f32;
        let (dx, dy) = if r.ctx.input.pointer_locked {
            (e.movement_x() as f32, e.movement_y() as f32)
        } else {
            (x - r.last_ptr_x, y - r.last_ptr_y)
        };
        r.last_ptr_x = x;
        r.last_ptr_y = y;
        r.ctx.input.on_pointer_move(x, y, dx, dy, e.buttons());
    });
    let _ = canvas.add_event_listener_with_callback("pointermove", pm.as_ref().unchecked_ref());
    pm.forget();

    if let Some(doc) = window.document() {
        let s_pl = Rc::clone(st);
        let doc_pl = doc.clone();
        let canvas_el: web_sys::Element = canvas.clone().into();
        let plc = Closure::<dyn FnMut()>::new(move || {
            let locked = doc_pl
                .pointer_lock_element()
                .is_some_and(|el| el == canvas_el);
            s_pl.borrow_mut().ctx.input.on_pointer_lock_change(locked);
        });
        let _ = doc.add_event_listener_with_callback("pointerlockchange", plc.as_ref().unchecked_ref());
        plc.forget();
    }

    let s5 = Rc::clone(st);
    let pu = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
        s5.borrow_mut().ctx.input.on_pointer_buttons(e.buttons());
    });
    let _ = window.add_event_listener_with_callback("pointerup", pu.as_ref().unchecked_ref());
    pu.forget();

    let s6 = Rc::clone(st);
    let wh = Closure::<dyn FnMut(WheelEvent)>::new(move |e: WheelEvent| {
        e.prevent_default();
        s6.borrow_mut().ctx.input.on_wheel(e.delta_y() as f32);
    });
    let _ = canvas.add_event_listener_with_callback("wheel", wh.as_ref().unchecked_ref());
    wh.forget();
}

fn expose_api<G: P3geGame>(st: &Rc<RefCell<RunnerState<G>>>, window: &Window) {
    let api = js_sys::Object::new();

    let s1 = Rc::clone(st);
    let status_fn = Closure::<dyn FnMut() -> JsValue>::new(move || s1.borrow().status_js());
    let _ = js_sys::Reflect::set(&api, &JsValue::from_str("status"), status_fn.as_ref());
    status_fn.forget();

    let s2 = Rc::clone(st);
    let inp_fn = Closure::<dyn FnMut(f64, f64, f64, f64)>::new(move |gas, brake, steer, lift| {
        s2.borrow_mut().game.on_set_input(gas, brake, steer, lift);
    });
    let _ = js_sys::Reflect::set(&api, &JsValue::from_str("setInput"), inp_fn.as_ref());
    inp_fn.forget();

    let s3 = Rc::clone(st);
    let reset_fn = Closure::<dyn FnMut()>::new(move || s3.borrow_mut().game.on_reset());
    let _ = js_sys::Reflect::set(&api, &JsValue::from_str("reset"), reset_fn.as_ref());
    reset_fn.forget();

    let s4 = Rc::clone(st);
    let pause_fn = Closure::<dyn FnMut(bool)>::new(move |p: bool| {
        s4.borrow_mut().ctx.paused = p;
    });
    let _ = js_sys::Reflect::set(&api, &JsValue::from_str("setPaused"), pause_fn.as_ref());
    pause_fn.forget();

    let s5 = Rc::clone(st);
    let step_fn = Closure::<dyn FnMut(u32)>::new(move |n: u32| {
        let mut r = s5.borrow_mut();
        let dt = 1.0 / 60.0;
        let RunnerState { ctx, game, .. } = &mut *r;
        for _ in 0..n {
            game.fixed_update(ctx, dt);
        }
        game.render(ctx, 1.0);
    });
    let _ = js_sys::Reflect::set(&api, &JsValue::from_str("stepFixed"), step_fn.as_ref());
    step_fn.forget();

    let s6 = Rc::clone(st);
    let qual_fn = Closure::<dyn FnMut(String)>::new(move |tier_str: String| {
        let tier = match tier_str.as_str() {
            "low" => QualityTier::Low,
            "med" => QualityTier::Med,
            _ => QualityTier::High,
        };
        let mut r = s6.borrow_mut();
        r.ctx.renderer.set_quality_tier(tier);
        let RunnerState { ctx, game, .. } = &mut *r;
        game.on_quality_tier(ctx, &tier_str);
    });
    let _ = js_sys::Reflect::set(&api, &JsValue::from_str("setQualityTier"), qual_fn.as_ref());
    qual_fn.forget();

    let s7 = Rc::clone(st);
    let pl_fn = Closure::<dyn FnMut()>::new(move || {
        s7.borrow().ctx.request_pointer_lock();
    });
    let _ = js_sys::Reflect::set(&api, &JsValue::from_str("requestPointerLock"), pl_fn.as_ref());
    pl_fn.forget();

    let _ = js_sys::Reflect::set(window, &JsValue::from_str("p3geRust"), &api);
}

fn poll_primary_gamepad(window: &Window, input: &mut InputState) {
    let Ok(pads) = window.navigator().get_gamepads() else {
        return;
    };
    let mut found = false;
    for i in 0..pads.length() {
        let val = pads.get(i);
        let Ok(pad) = val.dyn_into::<web_sys::Gamepad>() else {
            continue;
        };
        if !pad.connected() {
            continue;
        }
        found = true;
        let axes = pad.axes();
        let ax = |idx: u32| axes.get(idx).as_f64().unwrap_or(0.0) as f32;
        input.set_gamepad_axes(ax(0), -ax(1), ax(2), ax(3));
        let btns = pad.buttons();
        let btn = |idx: u32| {
            btns.get(idx)
                .dyn_into::<web_sys::GamepadButton>()
                .map(|b| b.pressed())
                .unwrap_or(false)
        };
        input.set_gamepad_action("jump", btn(0));
        input.set_gamepad_action("interact", btn(2));
        input.set_gamepad_action("sprint", btn(10) || btn(4) || btn(6));
        input.set_gamepad_action("pause", btn(9));
        break;
    }
    if !found {
        input.set_gamepad_axes(0.0, 0.0, 0.0, 0.0);
    }
}

/// Initializes renderer + input + fixed-step rAF loop and runs `game` on `#canvas_id`.
pub async fn run_p3ge_game<G, F>(
    canvas_id: &str,
    env_mesh: PackedBuffer,
    build_game: F,
) -> Result<JsValue, JsValue>
where
    G: P3geGame,
    F: FnOnce(&mut GameContext) -> Result<G, JsValue>,
{
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    let doc = window.document().ok_or_else(|| JsValue::from_str("no document"))?;
    let canvas = doc
        .get_element_by_id(canvas_id)
        .ok_or_else(|| JsValue::from_str("canvas not found"))?
        .dyn_into::<HtmlCanvasElement>()?;

    let dpr = window.device_pixel_ratio().clamp(1.0, 2.0) as f32;
    let rect = canvas.get_bounding_client_rect();
    let w = (rect.width() as f32 * dpr).round().max(1.0) as u32;
    let h = (rect.height() as f32 * dpr).round().max(1.0) as u32;
    canvas.set_width(w);
    canvas.set_height(h);

    let renderer = SceneRenderer::init_with_environment(canvas.clone(), w, h, env_mesh)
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

    let mut ctx = GameContext {
        window: window.clone(),
        canvas: canvas.clone(),
        renderer,
        input: InputState::new(),
        actions: ActionMap::default_game(),
        clock: FixedTimestep::new(60.0),
        metrics: FrameMetrics::default(),
        status,
        paused: false,
        width: w,
        height: h,
        dpr,
    };

    let game = build_game(&mut ctx)?;
    let state = Rc::new(RefCell::new(RunnerState {
        ctx,
        game,
        last_raf_ms: None,
        last_ptr_x: 0.0,
        last_ptr_y: 0.0,
    }));

    attach_listeners(&state, &canvas, &window);
    expose_api(&state, &window);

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

/// Decodes all embedded PNG/JPEG/WebP textures inside `glb` via browser `createImageBitmap`
/// (zero external Rust image-decoding crates) and binds them to `handle` on `renderer`.
pub async fn upload_glb_textures(
    renderer: &mut SceneRenderer,
    handle: p3ge_renderer::MeshHandle,
    glb: &p3ge_assets::LoadedGlb,
) -> usize {
    if glb.textures.is_empty() {
        return 0;
    }
    let Some(window) = web_sys::window() else {
        return 0;
    };
    let Some(doc) = window.document() else {
        return 0;
    };
    let mut handles = Vec::with_capacity(glb.textures.len());
    let mut uploaded = 0usize;

    for tex in &glb.textures {
        let mut h = p3ge_renderer::TextureHandle::WHITE;
        let arr = js_sys::Uint8Array::from(tex.bytes.as_slice());
        let parts = js_sys::Array::of1(&arr.buffer());
        let bag = web_sys::BlobPropertyBag::new();
        bag.set_type(&tex.mime_type);
        if let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &bag) {
            if let Ok(promise) = window.create_image_bitmap_with_blob(&blob) {
                if let Ok(val) = wasm_bindgen_futures::JsFuture::from(promise).await {
                    if let Ok(bmp) = val.dyn_into::<web_sys::ImageBitmap>() {
                        let w = bmp.width();
                        let ht = bmp.height();
                        if w > 0 && ht > 0 {
                            if let Ok(el) = doc.create_element("canvas") {
                                if let Ok(cvs) = el.dyn_into::<HtmlCanvasElement>() {
                                    cvs.set_width(w);
                                    cvs.set_height(ht);
                                    if let Ok(Some(ctx_obj)) = cvs.get_context("2d") {
                                        if let Ok(ctx2d) = ctx_obj.dyn_into::<web_sys::CanvasRenderingContext2d>() {
                                            if ctx2d.draw_image_with_image_bitmap(&bmp, 0.0, 0.0).is_ok() {
                                                if let Ok(img_data) = ctx2d.get_image_data(0.0, 0.0, w as f64, ht as f64) {
                                                    let raw = img_data.data();
                                                    h = renderer.register_texture_rgba(w, ht, &raw.0);
                                                    uploaded += 1;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        bmp.close();
                    }
                }
            }
        }
        handles.push(h);
    }

    renderer.set_asset_texture_map(handle, handles);
    uploaded
}
