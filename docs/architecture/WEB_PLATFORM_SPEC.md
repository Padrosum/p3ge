# Web Platform Specification — P3GE

P3GE is a **web-only 3D game engine**. Both the engine runtime and the visual editor execute entirely inside modern desktop and mobile web browsers via WebAssembly, HTML5 Canvas, WebGPU (with WebGL2 fallback), and standard Web APIs.

---

## 1. Execution Model & Browser Compatibility

### Target Browsers
| Platform | Primary Rendering Backend | Fallback Backend | Requirements |
|---|---|---|---|
| Desktop Chrome / Edge (113+) | **WebGPU (`wgpu` + WGSL)** | Internal MIT WebGL2 | Secure context (`https://` or `http://localhost` / `127.0.0.1`) for `navigator.gpu` |
| Desktop Firefox (WebGPU enabled) / Safari (18+ / 26+) | **WebGPU (`wgpu` + WGSL)** | Internal MIT WebGL2 | ES Modules, WebAssembly, WebAudio |
| Android Chrome / iOS Safari | **WebGPU** where supported | Internal MIT WebGL2 | Touch events, `visualViewport`, optional `DeviceOrientationEvent` |
| Headless CI (`google-chrome-stable` + SwiftShader) | WebGPU (when Vulkan/Dawn enabled) | Internal MIT WebGL2 (ANGLE SwiftShader) | Verified via `tools/cdp.py` on `http://127.0.0.1` |

### Why WebGPU Primary + Internal MIT WebGL2 Fallback?
- `wgpu 31.0.1` compiled with `default-features = false, features = ["std", "webgpu", "wgsl"]` binds directly to the browser's native WebGPU API and sends WGSL directly to the browser's shader compiler (Dawn/Tint/wgpu-native in Gecko/WebKit). It requires **zero** bundled `naga` shader transpiler, keeping the WASM payload compact and avoiding `naga`'s Apache-2.0-only transitive dependency `codespan-reporting` (see `LICENSE_POLICY.md`).
- When `navigator.gpu` is missing, unavailable on insecure origins, or `requestAdapter()` returns `null`, `p3ge-renderer` transparently falls back to an internal MIT-licensed `WebGl2RenderingContext` backend (`GLSL ES 3.00` shaders mirroring the WGSL uniforms/bindings). The runtime status reports the active backend (`"WebGPU (wgpu)"` vs `"WebGL2 (fallback)"`) clearly to both developer HUDs and automated tests.

---

## 2. Canvas Lifecycle, Sizing & DPI

- The runtime attaches to an explicit `<canvas>` element by ID (no implicit `document.body.appendChild` side effects).
- Physical backing store size is computed as:
  - `css_w = canvas.clientWidth`, `css_h = canvas.clientHeight`
  - `dpr = clamp(window.devicePixelRatio, 1.0, max_dpr)` (default `max_dpr = 2.0` desktop, `1.5` mobile; scaled dynamically by quality tiers in Phase 5).
  - `phys_w = max(1, round(css_w * dpr))`, `phys_h = max(1, round(css_h * dpr))`.
- Resize is detected cleanly via `ResizeObserver` / `window.resize` + per-frame dimension check before `surface.configure()` / `gl.viewport()`, preventing WebGPU surface out-of-date errors and aspect distortion.
- `alphaMode` is opaque where supported (`CompositeAlphaMode::Opaque` or `Auto`), avoiding unintended page-backdrop alpha blending overhead.

---

## 3. Preserving P3GE Mobile Landscape & Orientation Behavior

Existing `engine/platform/orient.js` solves a critical mobile gameplay constraint: P3GE driving/action games require landscape framing even when mobile browsers lock or open in portrait orientation.

The Rust web platform preserves this exact contract in `p3ge-web` + host shell CSS:
1. **Detection:** Coarse pointer (`(pointer: coarse)`) with `innerHeight > innerWidth` enables `body.rot` (CSS `transform: rotate(90deg)` or `-90deg` with `body.flip` on `#app`), sets `--vw` and `--vh` CSS custom properties to the rotated logical viewport, and applies responsive classes (`body.narrow`, `body.short`, `body.short5`).
2. **Coordinate Unrotation (`pt` / `rect`):** Pointer and touch coordinates are transformed from physical viewport space into rotated logical `#app` space before entering the Rust input queue so touch steering, wheelie swipe-up, camera drag, and HUD hit-testing remain 100% consistent.
3. **Tilt & Gravity Flip:** `DeviceOrientationEvent` listeners are registered **only after an explicit user gesture** (calling `DeviceOrientationEvent.requestPermission()` on iOS Safari where present). `deviceorientation` / `devicemotion` gravity sign automatically toggles `body.flip` so the screen never sits upside down when rotating the phone.
4. **Fullscreen:** Triggered optionally from user gestures via `Element.requestFullscreen()` with graceful no-op fallback on iOS Safari where Fullscreen API is restricted.

---

## 4. Input Architecture

All browser DOM events are captured at the `p3ge-web` boundary and written into a double-buffered, allocation-free `InputFrame` struct consumed by the fixed-timestep simulation:

| Input Source | Browser API | Engine Semantics |
|---|---|---|
| Keyboard | `keydown` / `keyup` on `window` (`e.code`) | Digital axes (`Arrow*`/`WASD`), brake/reverse, handbrake/wheelie (`Space`), camera cycle (`C`), reset (`R`), pause (`Escape`), editor shortcuts |
| Pointer / Mouse | Pointer Events (`pointerdown/move/up/cancel`, `wheel`) | Orbit/free-look drag, pinch zoom, editor viewport picking & transform gizmo drag, optional pointer lock for first-person modes |
| Touch Controls | Multi-touch Pointer/Touch Events with identifier tracking | Preserves P3GE's 3 steering modes (`drag`, `buttons`, `tilt`), independent gas/brake pedals, and swipe-up wheelie on the gas button |
| Gamepad (Future) | `navigator.getGamepads()` polled once per frame | Analog throttle, brake, steering, camera stick |

---

## 5. Audio, Storage, Loading & Asset Streaming

1. **WebAudio Gesture Gate:** `AudioContext` is created lazily or resumed on the first `pointerdown` / `keydown` / `touchstart` event. Before unlock, audio synthesis updates state silently without throwing browser autoplay errors.
2. **Browser Storage:** `window.localStorage` (namespaced `p3ge:<project>:<key>`) stores graphics quality preference, touch steering mode, audio volume, and editor layout state; all reads/writes catch `SecurityError` / `QuotaExceededError` (private browsing safe).
3. **Loading Screens & Progressive Asset Streaming:**
   - Static HTML renders an immediate lightweight shell (zero external CDN dependencies, no blocking synchronous CPU texture stalls).
   - WASM module streams via `WebAssembly.instantiateStreaming(fetch(...))` (requires `application/wasm` MIME type, supported by `tools/serve.py`).
   - Large assets (`world.json`, `track.json`, `.glb` vehicles/world chunks, textures) load asynchronously via `fetch()` with progress callbacks; textures and grass chunks stream progressively across frames within a per-frame upload budget.
4. **Static Hosting Constraints:**
   - Exported games require **zero** server-side code — only standard static HTTP hosting (`GitHub Pages`, `Cloudflare Pages`, `Netlify`, local `tools/serve.py`).
   - Do **not** require `SharedArrayBuffer` / COOP+COEP headers for core single-threaded WASM execution so deployments work on any static host out of the box. (Optional multithreaded Web Workers can be added later as a progressive enhancement when `crossOriginIsolated === true`.)

---

## 6. Runtime Telemetry & Diagnostics Contract

Every P3GE Rust web app exposes a structured JS inspection interface (`window.p3geRust`) for both developer overlays and automated headless Chrome (`tools/cdp.py`) verification:

- `window.p3geRust.status()` → returns JSON object:
  - `ready: boolean`
  - `engine: "p3ge-rust"`
  - `version: string`
  - `backend: "WebGPU (wgpu)" | "WebGL2 (fallback)"`
  - `adapter: string`
  - `surfaceFormat: string`
  - `width: number`, `height: number`, `dpr: number`
  - `fps: number`, `frameTimeMs: number`, `simTimeMs: number`
  - `fixedHz: number`, `fixedSteps: number`, `frameCount: number`
  - `drawCalls: number`, `triangles: number`
  - `wasmMemoryBytes: number`
  - `paused: boolean`
- `window.p3geRust.setPaused(bool)` / `window.p3geRust.stepFixed(n)` → enables deterministic headless physics & visual regression testing equivalent to legacy `app.simulate()`.
