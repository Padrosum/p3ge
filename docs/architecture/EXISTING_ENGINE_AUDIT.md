# Existing Engine Audit — P3GE (Padros' 3D Game Engine)

**Repository:** `https://github.com/Padrosum/p3ge` (audited at commit `f837bdb`)  
**Engine Stack (Current):** Vanilla ES Modules (no bundler), Three.js r187 (`vendor/three/`), WebAudio, HTML5 Canvas 2D, Blender Python (`bpy`/`bmesh`) procedural GLB pipeline.  
**Scope:** Complete source-level audit of all 23 JavaScript modules in `engine/`, `engine/ui/p3ge.css`, `examples/drive/`, `blender/`, `tools/`, `docs/`, `vendor/`, and `LICENSE`. Every finding below is backed directly by inspected source files.

---

## 1. Repository & Module Inventory

| Area | File | Lines | Responsibility |
|---|---|---:|---|
| Entry | `engine/index.js` | 29 | Public barrel export of all engine classes and helpers |
| Core | `engine/core/app.js` | 331 | WebGL2 renderer setup, procedural sky dome + PMREM IBL, sun shadow map, optional `EffectComposer` (GTAO + Bloom + ACES OutputPass), variable-`dt` `setAnimationLoop`, desktop auto-quality tiers, `simulate()` headless helper, `loadGLB()` with optional Draco |
| Vehicle | `engine/vehicle/vehicle.js` | 469 | Motorcycle/ATV/car vehicle model, GLB node contract (`Steer`, `Wheel_Front`/`FL`/`FR`, `Wheel_Rear`, `Body`, `Exhaust_*`, `Rider_Armature`), 6-speed auto gearbox, lean/wheelie/pitch dynamics, reverse, crash/repair, mesh denting, 7-layer additive rider skeletal animation |
| Vehicle | `engine/vehicle/autopilot.js` | 81 | Pure-pursuit track follower with curvature lookahead braking and traffic/signal lookahead |
| Vehicle | `engine/vehicle/dirt.js` | 177 | Per-vertex `aDirt (mud, foam, wet)` `onBeforeCompile` shader patch modifying albedo, roughness, metalness, clearcoat |
| Vehicle | `engine/vehicle/engine-sound.js` | 136 | Procedural WebAudio engine synth using 720° firing-order wavetables (`vtwin`, `single`, `twin`, `i4`, `v4`) + filtered wind noise |
| World | `engine/world/world.js` | 396 | `RectGrid` 24m spatial hash for rounded rectangles (`solids`, `solid_curb`, `walls`, `parks`, circular `trees`, `lots`), `World` 2-pass vehicle/character collision + 12-step camera ray clamp, `Ground` height/slope/surface queries (`flat`, `views`, `pads`, `bumps`, `surfaces`, `ribbons`, `tgrid`, `offroad` + `#rail` barrier side tracking) |
| World | `engine/world/track.js` | 76 | Closed polyline road/track representation (2m samples), local window `±25` fallback full scan `locate()`, `frame()`, `probe()` |
| World | `engine/world/traffic.js` | 444 | Directed road segment graph (`segs`, `nodes`, `signals`), deterministic Mulberry32 PRNG (seed `42`), Intelligent Driver Model (IDM) + aggressive `maganda` driving profile, `GREEN=8s / YELLOW=2.5s / ALLRED=1.5s` signal controller, `InstancedMesh` + `CarLOD_*` car rendering, OBB vehicle pushout |
| World | `engine/world/crowd.js` | 285 | Sidewalk perimeter pedestrians on large `solids` (>22m), 7-part `InstancedMesh` rendering, `hitTest`/`knockDown`/`revive`/`scare`, 8-slot canvas-texture `Sprite` speech `Bubbles` |
| Physics | `engine/physics/body.js` | 380 | 15-joint articulated procedural human pose + Verlet ragdoll (10 iterations, 22 sticks, 7 min-distance push constraints, friction `0.45`, bounce `0.2`, sleep detection, 10-capsule ray hit test) |
| Physics | `engine/physics/ragdoll.js` | 208 | Skinned `Rider_Armature` (19 bones) crash ragdoll using fixed `H = 1/120` Verlet accumulator, bone world quaternion + torso twist reconstruction, clean reattach on `stop()` |
| Camera | `engine/camera/chase-camera.js` | 212 | `chase`, `orbit`, `target` modes, speed-reactive FOV/lag, free-look pointer drag/pinch/wheel with 2.5s auto-recenter, world collision clamp |
| Input | `engine/input/input.js` | 182 | Keyboard + 3 touch steering modes (`drag`, `buttons`, `tilt`), swipe-up wheelie gesture on gas pedal |
| Platform | `engine/platform/orient.js` | 132 | Forced-landscape CSS transform (`rotate(±90deg)`) on coarse-pointer portrait devices (`body.rot`, `body.flip`, `body.narrow`, `body.short`, `body.short5`, `--vw`, `--vh`), `pt()`/`rect()` coordinate unrotation, iOS `DeviceOrientationEvent.requestPermission()` + gravity flip detection |
| Render | `engine/render/fx.js` | 348 | Pooled `Points` particles (`soft` 320/520, `glow` 220/360; smoke/flame/spark/dust/tire), 1400-quad `Skids` ring buffer, 2D canvas `#speedfx` vignette & speed lines (>95 km/h) |
| Render | `engine/render/gore.js` | 120 | 3 `InstancedMesh` pools for drops (200/360), ground splats (80/140), and growing pools under sleeping bodies (max 40) |
| Render | `engine/render/grass.js` | 258 | Chunked (12m) `InstancedBufferGeometry` grass (4–5 blades/clump, 8k mobile / 34k desktop cap, 6 chunks/frame stream budget), `onBeforeCompile` wind sway + `uPush` vehicle/player bend |
| Render | `engine/render/textures.js` | 1013 | CPU procedural noise (`vnoise`, `fbm`, `voronoi`, `crack`) generating albedo + normal textures for 21 world material classes, `onBeforeCompile` triplanar shader (`TP_ANTI`, `TP_TOP`, `TP_TINT`, `TP_PUDDLE`), 4 procedural 4-floor building facades, 16 Turkish storefront ground-floor textures blended below `y < 3.35m` |
| Scene | `engine/scene/cutscene.js` | 101 | GLB camera + animation playback with timed subtitle callback (`onLine`), FOV save/restore, `stop()` skip |
| Audio | `engine/audio/radio.js` | 489 | 3 procedural 16th-note WebAudio synth stations (`Rock FM`, `Soft FM`, `Gece FM`) with compressor, convolver reverb, delay |
| Audio | `engine/audio/sfx.js` | 519 | Procedural WebAudio SFX (wash foam/water, car/truck/moto horns, 128 BPM bass, formant vocal/animal synths, crash, tire skid/scrape) |
| Audio | `engine/audio/voice.js` | 43 | `window.speechSynthesis` Turkish (`tr-TR`) TTS wrapper |
| UI | `engine/ui/*` | 826 | `p3ge.css` (64), `touch-controls.js` (42), `minimap.js` (97), `map-draw.js` (623 — 2D canvas pan/zoom/pinch `BigMap` + POI list + road/block renderer) |
| Examples | `examples/drive/*` | ~400 | Working driving demo (`index.html`, `main.js`, `world.json`, `track.json`, `chopper.glb`, `atv.glb`, `cars.glb`, `BarlowCondensed` SIL OFL 1.1 fonts) |
| Blender | `blender/p3ge/*` & `blender/examples/*` | ~1500+ | `lib.py` (`Builder` bmesh API, `export_glb`), `rider.py` (19-bone rig + 8 NLA actions), `inspect_glb.py`, `chopper.py`, `atv.py`, `cars.py` |
| Tools | `tools/*` | 403 | `serve.py` (64 — local HTTP server), `cdp.py` (195 — zero-dependency Chrome DevTools Protocol driver), `smoke.py` (144 — automated desktop/mobile headless Chrome regression suite) |

---

## 2. Core Conventions & Contracts That MUST Be Preserved

1. **Coordinate System (`docs/VARLIKLAR.md`, `blender/p3ge/lib.py`):**
   - Runtime is **right-handed Y-up**: `+X` east/right, `+Y` up, `-Z` forward, `+Z` south/back.
   - Blender authoring uses `+Y` forward, `+Z` up, `+X` right; `bpy.ops.export_scene.gltf(..., export_yup=True)` maps `(x, y, z) -> (x, z, -y)`.
   - Vehicle heading `yaw = 0` faces `-Z`; forward unit vector is `(-sin(yaw), 0, -cos(yaw))`, right unit vector is `(cos(yaw), 0, -sin(yaw))`.
2. **GLB Vehicle & Rider Contract (`engine/vehicle/vehicle.js`, `blender/p3ge/rider.py`, `docs/VARLIKLAR.md`):**
   - Root node `extras.p3ge` (with fallback to legacy `extras.pmg`) stores `wheelbase`, `wheel_radius_front`, `wheel_radius_rear`, `steer_max_deg`, `collide_r`, `quad`, `car`.
   - Required/optional named nodes: `Steer`, `Wheel_Front`, `Wheel_Rear`, `Knuckle_L`, `Knuckle_R`, `Wheel_FL`, `Wheel_FR`, `Body`, `Exhaust_1`, `Exhaust_2`, `Rider_Armature`, `Rider`.
   - Animation clips: base looping `Ride` + 7 additive clips (`Steer_L`, `Steer_R`, `Lean_L`, `Lean_R`, `Tuck`, `FootDown_L`, `Wheelie`).
   - Traffic GLB (`cars.glb`): named meshes/groups `Car_<type>` and optional `CarLOD_<type>` for `sedan`, `hatch`, `suv`, `taxi`, `van`.
3. **JSON Data Formats (`docs/BICIMLER.md`, `engine/world/world.js`, `engine/world/track.js`, `engine/world/traffic.js`):**
   - `world.json`: `solids`, `solid_curb`, `walls`, `parks`, `trees`, `lots`, `flat`, `views`, `pads`, `bumps`, `surfaces`, `ribbons`, `tgrid`, `offroad`, `segs`, `nodes`, `signals`.
   - `track.json`: array of 2D/3D polyline points sampled at ~2m spacing.
4. **Mobile Landscape & Touch Platform (`engine/platform/orient.js`, `engine/input/input.js`):**
   - Portrait coarse-pointer devices are rotated into landscape via CSS (`body.rot`, `body.flip`), with pointer coordinates transparently unrotated by `pt()`/`rect()`.
   - Three touch steering modes (`drag`, `buttons`, `tilt`) + swipe-up wheelie on gas pedal + iOS `DeviceOrientationEvent.requestPermission()` user-gesture flow.

---

## 3. Algorithms That Should Be Preserved (Before Upgrading)

- **Vehicle longitudinal & gearbox model (`engine/vehicle/vehicle.js`):** 6-speed auto `GEAR_TOP = [0.36, 0.52, 0.66, 0.79, 0.9, 1.0] * top`, torque curve `tq(r) = 0.74 + 0.26*sin(π*clamp(r)*0.95)`, top-speed-calibrated quadratic drag, 0.14s upshift cut, reverse engage after 0.45s brake hold at `v < 0.3`.
- **Motorcycle lean & wheelie dynamics (`engine/vehicle/vehicle.js`):** Second-order damped lean spring (`ζ = 0.95`), speed-blended kinematic-to-lean yaw rate (`smooth(2, 7, vs)`), rear-contact-pivot wheelie torque/assist PD controller (`aEq = G*bT/hT`, loop-out threshold `pitch > thB + 0.1`), ATV (`quad`) lateral-G cap (`0.78*G`) and outward roll.
- **Exact `tgrid` height interpolation (`engine/world/world.js`):** Binary-searched axis arrays matching Blender's exact quad-to-triangle diagonal split (`u + v <= 1` vs `> 1`) so ground contact matches rendered terrain meshes to sub-millimeter precision.
- **Spatial hashing (`RectGrid`, `ribbons`):** 24m (`CELL=24`) hash grid with `gx*73856 + gz` keys for rounded-rectangle collision, plus 20m hash for road ribbons.
- **Traffic IDM & deterministic spawning (`engine/world/traffic.js`):** Mulberry32 PRNG (seed `42`), standard IDM (`a=1.8, b=3.0, s0=2.2, T=1.25`) and aggressive `maganda` profile (`a=3.0, b=4.0, s0=1.2, T=0.6`), fixed signal phase timings (`8.0s / 2.5s / 1.5s`).
- **Verlet ragdoll solvers (`engine/physics/body.js`, `engine/physics/ragdoll.js`):** 15-joint `Body` with 22 sticks + 7 min-distance push constraints + 10-capsule ray intersection; 19-bone skinned `Rider_Armature` ragdoll with `1/120s` substepping and torso twist reconstruction.

---

## 4. Architectural Weaknesses & Performance Bottlenecks

| Category | Observed Weakness in Inspected Source | Impact |
|---|---|---|
| **Simulation Determinism** | `app.js` runs variable `dt = Math.min(0.05, ...)` directly into `Vehicle`, `Traffic`, `Crowd`, `Body` (only `Ragdoll` uses a `1/120s` accumulator). `vehicle.js` calls `Math.random()` in rev limiter and `dent()`. | Physics behavior drifts across 30/60/120/144 Hz displays; non-reproducible replays. |
| **Shader Fragility** | `textures.js`, `grass.js`, and `dirt.js` inject custom GLSL via string-replacement `Material.onBeforeCompile` hooks into Three.js internal shader chunks. | Breaks silently across Three.js versions; cannot share PBR/shadow/post pipelines cleanly; high shader recompile cost on first view. |
| **Shadows & Lighting** | Single orthographic `PCFShadowMap` (`14m` radius around `sunTarget`, 1024/2048px) in `app.js`; no cascades. | Distant buildings/trees have no shadows; close-up shadows shimmer on slope changes. |
| **Post-Processing Coupling** | `EffectComposer` + `GTAOPass` + `UnrealBloomPass` runs full Three.js scene re-renders for normal/depth prepass and conflicts with depth-cleared foreground passes (e.g. first-person viewmodels). | Heavy GPU bandwidth on integrated/mobile GPUs; fragile multi-pass compositing. |
| **CPU Procedural Texture Startup** | `textures.js` (1013 LOC) synthesizes 21+ PBR texture pairs + 4 facades + 16 storefronts synchronously on CPU JS arrays/2D canvases at startup. | Noticeable main-thread stall on page load, especially on mobile. |
| **AI & Crowd Scaling** | `traffic.js` and `crowd.js` perform linear scans across active cars/pedestrians for leader/obstacle/hit queries (`O(N²)` / `O(N)` per step) and update `InstancedMesh` matrices in JS loops every frame. | Limits maximum simultaneous traffic and crowd density in large open cities. |
| **Vehicle Physics Fidelity** | Single-point vehicle chassis without wheel raycast/contact suspension, tire slip ratio/angle curves, longitudinal/lateral weight transfer, or airborne pitch/landing impulse dynamics. | Vehicles snap to ground height; jumps, curbs, and off-camber surfaces lack physical suspension feel. |
| **Tooling & Editor** | No scene editor, no visual hierarchy/inspector, no live physics debug draw, no static build/packaging pipeline; world authoring relies purely on hand-edited JSON and headless Blender scripts. | High iteration cost for designing levels, tuning vehicles, and debugging colliders. |
| **Third-Party License Leak** | `vendor/three/addons/libs/draco/` ships **Apache License 2.0** decoder binaries inside an MIT repository. | Violates the strict MIT-only policy for the new Rust runtime (must remain isolated in `legacy/` and excluded from the Rust engine). |

---

## 5. Browser APIs Requiring Rust/JS Interoperability

| Capability | Existing JS Usage | Target Rust/WASM Interop Strategy |
|---|---|---|
| Rendering Surface | `<canvas>` + WebGL2 | `web-sys::HtmlCanvasElement` → `wgpu` WebGPU surface (primary) + MIT-pure `WebGl2RenderingContext` fallback |
| Frame Loop & Clock | `renderer.setAnimationLoop`, `performance.now()` | `window.requestAnimationFrame` closure + `Performance::now()` feeding fixed-timestep accumulator |
| Viewport & Orientation | `orient.js` (`visualViewport`, `matchMedia`, `deviceorientation`) | Preserve CSS forced-landscape host shell; feed unrotated viewport/pointer/tilt events into WASM |
| Input | `keydown`/`keyup`, pointer/touch events | Thin DOM event listeners translating into bitflags + normalized axes inside `p3ge-web` |
| Audio | `AudioContext`, `OscillatorNode`, `AudioWorklet`/Script, `speechSynthesis` | User-gesture unlock in `p3ge-web`; WebAudio graph/worklet driven by Rust synth parameters |
| Asset Fetching | `fetch()`, `GLTFLoader` | Async `fetch` → `Uint8Array` into WASM memory → Rust `gltf` / `serde_json` parsers |
| Storage | `localStorage` | `web-sys::Storage` wrapper for settings, editor workspace state, save data |

---

## 6. Migration Risks & Mitigations

1. **License Purity in Rust Ecosystem:** Several popular Rust graphics/UI crates (`wgpu`'s `webgl`/`naga` path via `codespan-reporting` = `Apache-2.0`, `egui 0.38` via `self_cell` = `Apache-2.0 OR GPL-2.0-only` and `unicode-general-category` = `Apache-2.0`) pull non-MIT transitive dependencies. **Mitigation:** Enforce automated transitive license checks on `wasm32-unknown-unknown` in CI/tooling (see `LICENSE_POLICY.md`), use `wgpu` with WebGPU-only feature set (`default-features = false, features = ["std", "webgpu"]`) + internal MIT WebGL2 fallback, and resolve editor UI licensing before Phase 7.
2. **Behavioral Drift in Vehicle Handling:** Replacing `vehicle.js` equations outright risks breaking the tuned motorcycle/ATV feel of P3GE games (e.g., *Maganda: Motoriçe*, *PCG*). **Mitigation:** Port existing `vehicle.js` equations verbatim first in Phase 3 with automated JS-vs-Rust trajectory regression tests, then layer tire/suspension physics behind configurable vehicle profiles.
3. **Draco-Compressed Legacy GLBs:** `blender/p3ge/lib.py` defaults to `draco=False`, and `examples/drive/*.glb` are inspected to ensure non-Draco loading; any legacy Draco asset cannot use Apache-2.0 Draco in the MIT Rust runtime. **Mitigation:** Standardize on uncompressed or MIT-licensed mesh optimization in the Rust asset pipeline; keep Draco strictly inside `legacy/threejs/`.
4. **WASM Bundle Size:** Monolithic crates or bundled shader compilers/font shapers can inflate WASM payloads to 4–10 MB. **Mitigation:** Keep `wgpu` on native WebGPU (avoiding `naga` in WASM), compile with `opt-level = "s"` / LTO, track gzipped WASM size at every milestone.
