# Rust Migration Specification — P3GE

This document defines the target Rust workspace architecture, crate boundaries, JS-to-Rust system mapping, and incremental migration rules for evolving P3GE into a browser-native Rust + WebAssembly + `wgpu` + WGSL 3D game engine.

---

## 1. Architectural Principles

1. **Web-First, Runtime-Clean:** Every runtime crate targets `wasm32-unknown-unknown` as its primary execution environment while keeping pure logic crates (`p3ge-core`, `p3ge-math`, `p3ge-physics`, `p3ge-vehicle`, `p3ge-world`, `p3ge-ai`, `p3ge-scene`, `p3ge-animation`, `p3ge-assets`) target-agnostic so native `cargo test` runs deterministic unit and regression suites at full speed.
2. **No Empty Crate Bloat:** Target crate boundaries are defined up front, but crates are created **incrementally** when their phase begins (Milestone 1 creates only `p3ge-core`, `p3ge-math`, `p3ge-renderer`, and `p3ge-web`).
3. **Strict Separation of Editor & Runtime:** `editor/p3ge-editor` depends on runtime crates; runtime crates **never** depend on editor code.
4. **Legacy Preservation:** Existing JS/Three.js modules remain intact and runnable (`examples/drive/`, `tools/smoke.py`) throughout early phases and will be archived under `legacy/threejs/` only once the Rust runtime reaches full gameplay parity.
5. **Strict MIT Dependency Hygiene:** Every crate added to the workspace must pass the transitive `wasm32-unknown-unknown` MIT license audit (`tools/audit_licenses.py` and `deny.toml`).

---

## 2. Target Rust Workspace Layout

```text
p3ge/
├── Cargo.toml                  # Workspace manifest (resolver = "2", shared deps, release WASM profile)
├── Cargo.lock                  # Committed lockfile for reproducible builds & license audits
├── LICENSE                     # MIT (Copyright 2026 Adrian Padros)
├── THIRD_PARTY_LICENSES.md     # Generated & audited inventory of all transitive dependencies
├── deny.toml                   # cargo-deny policy enforcing strict MIT compatibility
│
├── crates/
│   ├── p3ge-core/              # [Phase 1] Fixed timestep, frame metrics, deterministic PRNG, engine status
│   ├── p3ge-math/              # [Phase 1] glam re-exports + right-handed Y-up (-Z forward) P3GE helpers
│   ├── p3ge-renderer/          # [Phase 1+] wgpu WebGPU+WGSL primary + MIT-pure WebGL2 fallback, PBR, CSM, sky, grass, FX
│   ├── p3ge-web/               # [Phase 1+] wasm-bindgen browser runtime, canvas, rAF loop, input/orient/storage bridge
│   ├── p3ge-scene/             # [Phase 2] Scene graph, transforms, camera, frustum culling, cutscene player
│   ├── p3ge-assets/            # [Phase 2] glTF/GLB loader (p3ge/pmg extras, rig/clips, validation), world/track JSON
│   ├── p3ge-vehicle/           # [Phase 3] Vehicle dynamics (moto/ATV/car), gearbox, wheelie, lean, suspension, tires, denting
│   ├── p3ge-physics/           # [Phase 4] Spatial hash, rounded-rect/wall/terrain collision, Verlet Body & Ragdoll
│   ├── p3ge-world/             # [Phase 4] World/Ground/Track models, exact tgrid triangle queries, surface metadata
│   ├── p3ge-animation/         # [Phase 4] Skeletal skinning, base + additive clip blending (Ride + 7 rider layers)
│   ├── p3ge-ai/                # [Phase 6] Traffic IDM + signals + maganda profiles, Pedestrian crowd + panic, Autopilot
│   └── p3ge-audio/             # [Phase 6] Procedural engine wavetable, SFX, radio sequencer driving WebAudio
│
├── editor/
│   └── p3ge-editor/            # [Phase 7] Browser-native visual editor + Phase 8 static web game exporter
│
├── shaders/
│   ├── basic3d.wgsl            # [Phase 1] Lit 3D milestone shader (sky/grid/lit geometry)
│   ├── pbr.wgsl                # [Phase 5] Metallic-roughness PBR + triplanar surface detail + CSM shadows
│   ├── sky.wgsl                # [Phase 5] Procedural golden-hour sky dome + sun disc
│   ├── grass.wgsl              # [Phase 5] Instanced wind-sway & vehicle-push grass blades
│   ├── particles.wgsl          # [Phase 5] GPU/instanced soft & additive particles + skids
│   └── postprocess.wgsl        # [Phase 5] ACESFilmic tone map, bloom, exposure, fog, color grading
│
├── examples/
│   ├── drive/                  # Existing JS/Three.js reference demo (preserved until parity)
│   ├── scene/                  # [Phase 1] Rust + WASM + wgpu/WebGL2 3D scene & runtime status app
│   ├── vehicle/                # [Phase 3] Rust vehicle physics sandbox & JS comparison harness
│   └── traffic/                # [Phase 6] Open-world city + traffic + crowd benchmark scene
│
├── tools/
│   ├── audit_licenses.py       # Automated transitive wasm32 license auditor & THIRD_PARTY_LICENSES verifier
│   ├── build_wasm.py           # Reproducible wasm32 build + wasm-bindgen packaging script
│   ├── serve.py                # Local HTTP server (supports WASM MIME + static files)
│   ├── cdp.py                  # Headless Chrome DevTools driver
│   └── smoke.py                # Automated browser smoke suite (legacy JS + Rust WASM)
│
└── docs/
    └── architecture/           # 8 architecture & migration specification documents
```

---

## 3. System-by-System JS → Rust Migration Map

| Legacy JS Module | Target Rust Crate | Phase | Migration Strategy |
|---|---|---|---|
| `engine/core/app.js` (loop, timing, quality) | `p3ge-core` + `p3ge-web` | 1 | Replace variable `dt` with fixed-timestep accumulator (`60 Hz` default, configurable) + render alpha interpolation; keep auto-quality tier controller. |
| `engine/core/app.js` (renderer, sky, shadows, post) | `p3ge-renderer` | 1, 2, 5 | Replace Three.js WebGLRenderer with `wgpu` (WebGPU + WGSL) + MIT-pure WebGL2 fallback; add CSM shadows and unified HDR post pipeline. |
| `engine/camera/chase-camera.js` | `p3ge-scene` | 2 | Port `chase`, `orbit`, `target` modes, speed FOV/lag, free-look auto-recenter, and world ray-clamp. |
| `engine/scene/cutscene.js` | `p3ge-scene` + `p3ge-animation` | 4 | Drive camera transforms and clip playback from glTF animations + subtitle timeline events. |
| `engine/vehicle/vehicle.js` | `p3ge-vehicle` | 3 | Port exact legacy motorcycle/ATV equations first (verified by JS-vs-Rust regression tests), then layer optional tire/suspension model. |
| `engine/vehicle/dirt.js` | `p3ge-renderer` (`pbr.wgsl`) | 5 | Move per-vertex `(mud, foam, wet)` mask into native WGSL PBR material attributes (no `onBeforeCompile` string patching). |
| `engine/vehicle/autopilot.js` | `p3ge-ai` | 6 | Port pure-pursuit + curvature braking + traffic/signal anticipation over `p3ge-world::Track`. |
| `engine/world/world.js` (`World`, `Ground`, `RectGrid`) | `p3ge-world` + `p3ge-physics` | 4 | Deserialize `world.json` with `serde_json`, preserve exact `tgrid` triangle diagonal math and 24m spatial hash; add broadphase/narrowphase contacts. |
| `engine/world/track.js` | `p3ge-world` | 4 | Deserialize `track.json`; preserve `locate()`, `frame()`, `probe()` semantics. |
| `engine/physics/body.js` & `ragdoll.js` | `p3ge-physics` + `p3ge-animation` | 4 | Fixed-substep (`120 Hz`) Verlet solver with joint angle limits, ground friction, sleep detection, and skinned bone reconstruction. |
| `engine/world/traffic.js` | `p3ge-ai` | 6 | Port Mulberry32 PRNG, IDM + `maganda` profiles, signal phases, lane/junction decisions, spatial-hashed neighbor lookup, instanced GPU matrices. |
| `engine/world/crowd.js` | `p3ge-ai` | 6 | Port perimeter navigation, panic/scatter, spatial-hashed vehicle avoidance, batched instanced rendering, canvas/UI speech bubbles. |
| `engine/render/textures.js` | `p3ge-renderer` | 5 | Replace synchronous JS CPU generation with fast Rust/GPU procedural texture + triplanar WGSL material layers; preserve all 21 material names & facade/storefront conventions. |
| `engine/render/grass.js`, `fx.js`, `gore.js` | `p3ge-renderer` | 5 | Chunked instanced grass WGSL shader, pooled GPU particles, skid ring buffer, instanced blood decals. |
| `engine/input/input.js`, `engine/platform/orient.js` | `p3ge-web` | 1, 3 | Keep lightweight CSS forced-landscape shell (`body.rot`/`flip`), pass unrotated pointer/touch/tilt/keyboard state into Rust input buffer. |
| `engine/audio/{engine-sound,sfx,radio,voice}.js` | `p3ge-audio` + `p3ge-web` | 6 | Generate control parameters / PCM buffers in Rust, drive WebAudio nodes/AudioWorklet + `speechSynthesis` in `p3ge-web`. |
| `engine/ui/{minimap,map-draw,touch-controls,p3ge.css}` | `p3ge-web` / game HUD layer | 6 | Keep responsive HTML/Canvas2D HUD & map renderer cleanly decoupled from core simulation, reading compact state snapshots from WASM. |

---

## 4. Dependency Graph & Crate Boundaries

```text
p3ge-math (glam)
   ▲
   │
p3ge-core (zero platform deps; fixed timestep, PRNG, FrameStats, RuntimeStatus)
   ▲
   ├── p3ge-assets (serde, serde_json, gltf)
   ├── p3ge-world (p3ge-math, p3ge-assets)
   ├── p3ge-physics (p3ge-math, p3ge-core, p3ge-world)
   ├── p3ge-vehicle (p3ge-math, p3ge-core, p3ge-physics)
   ├── p3ge-animation (p3ge-math, p3ge-assets)
   ├── p3ge-ai (p3ge-math, p3ge-core, p3ge-world, p3ge-physics)
   ├── p3ge-scene (p3ge-math, p3ge-core, p3ge-assets)
   ├── p3ge-audio (p3ge-core)
   └── p3ge-renderer (p3ge-math, p3ge-core, bytemuck, wgpu[webgpu], web-sys[WebGl2])
           ▲
           │
       p3ge-web (wasm-bindgen, wasm-bindgen-futures, web-sys, js-sys, p3ge-core, p3ge-math, p3ge-renderer, ...)
           ▲
           │
    editor/p3ge-editor (authoring shell + gizmos + project/export tooling — NEVER linked into exported game runtime)
```

---

## 5. Key API Contracts (Milestone 1 Baseline)

- **`p3ge-core::FixedTimestep`:** Configurable `fixed_dt` (default `1.0 / 60.0`), clamp `max_frame_dt = 0.05` (matching existing P3GE clamp), bounded `max_substeps = 5` to prevent spiral of death, returns `(steps_executed, alpha)`.
- **`p3ge-core::Mulberry32`:** Deterministic 32-bit PRNG matching `engine/world/traffic.js` (`t += 0x6D2B79F5`, identical integer bit-mix) so traffic and vehicle stochastic effects are 100% reproducible across host tests and WASM.
- **`p3ge-core::RuntimeStatus`:** Serializable runtime telemetry snapshot (`engine_version`, `backend`, `adapter_name`, `adapter_info`, `surface_format`, `viewport_width`, `viewport_height`, `dpr`, `fps`, `frame_time_ms`, `sim_time_ms`, `fixed_hz`, `fixed_steps_total`, `draw_calls`, `triangles`, `wasm_memory_bytes`, `uptime_sec`).
- **`p3ge-math`:** Right-handed Y-up perspective projection (`glam::camera::rh::proj::directx::perspective` for WebGPU `[0, 1]` depth and `opengl::perspective` for WebGL2 `[-1, 1]` depth), `look_at_mat4`, P3GE heading helpers (`forward_from_yaw`, `right_from_yaw`, `smoothstep`, `wrap_angle`, `lerp_angle`).
- **`p3ge-renderer::SceneRenderer`:** Async `init(canvas)` selecting WebGPU (`wgpu`) first and falling back automatically to MIT-pure WebGL2 (`WebGl2RenderingContext`), exposing `resize(w, h, dpr)`, `render(state)`, and `backend_info()`.
- **`p3ge-web`:** Exports `start_scene(canvas_id)` via `wasm-bindgen`, registers `window.p3geRust` inspection handle (`status()`, `pause()`, `resume()`, `step(n)` for deterministic automated testing), and drives `requestAnimationFrame`.

---

## 6. Build & Optimization Profile

Workspace `Cargo.toml` configures WASM release builds for fast download and low allocation overhead:

```toml
[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
panic = "abort"
```

All Milestone 1 crates compile cleanly on both `x86_64-unknown-linux-gnu` (unit tests for `p3ge-core` and `p3ge-math`) and `wasm32-unknown-unknown` (full browser runtime via `wasm-bindgen --target web`).
