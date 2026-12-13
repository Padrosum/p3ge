# Rendering Pipeline Specification — P3GE

This specification defines P3GE's modern, browser-native 3D rendering architecture (`p3ge-renderer` + `shaders/*.wgsl`), designed around **`wgpu` + WGSL** as the primary graphics stack with a **strict-MIT internal WebGL2 fallback**.

---

## 1. Graphics Backend Strategy

### Primary Backend: `wgpu 31.0.1` (WebGPU + WGSL)
- Compiled with `default-features = false, features = ["std", "webgpu", "wgsl"]`.
- Executes WGSL shaders natively through the browser's WebGPU implementation (Chrome/Edge Dawn, Firefox wgpu, Safari WebGPU).
- **Zero bundled shader transpiler (`naga`) in WASM**, keeping initial WASM download size minimal and maintaining 100% compliance with P3GE's strict MIT license policy (avoids `naga`'s Apache-2.0-only `codespan-reporting` dependency — see `LICENSE_POLICY.md`).

### Automatic Fallback Backend: MIT-Pure WebGL2 (`web-sys::WebGl2RenderingContext`)
- Activated automatically when `navigator.gpu` is unavailable (non-WebGPU browsers, insecure origins, older mobile WebViews, or software-only CI environments).
- Implemented directly on `web-sys` (`MIT OR Apache-2.0`) using paired GLSL ES 3.00 shaders matching the WGSL uniform buffer layouts and visual output.
- Reports active backend and adapter clearly via `RuntimeStatus` (`"WebGPU (wgpu)"` vs `"WebGL2 (fallback)"`).
- *Re-evaluation note:* If upstream `naga` removes or feature-gates `codespan-reporting` (or relabels it MIT-compatible), `wgpu`'s built-in `"webgl"` feature can be re-evaluated for unified single-shader fallback without violating `LICENSE_POLICY.md`.

---

## 2. Progressive Rendering Architecture (Do Not Build Effects Before Foundation)

### Stage A — Milestone 1 Foundation (`shaders/basic3d.wgsl`)
- Single depth-buffered forward pass (`Depth24Plus` / `Depth32Float` on WebGPU, `DEPTH_COMPONENT24` on WebGL2).
- Procedural golden-hour atmospheric sky clear/backdrop + perspective right-handed camera (`+Y` up, `-Z` forward).
- Directional sun + hemisphere ambient lighting + procedural ground grid and lit 3D reference scene geometry (verifying depth testing, backface culling, uniform updates, resize/DPR handling, and draw/triangle telemetry).

### Stage B — Phase 2 Core Mesh & glTF Pipeline
- Indexed vertex buffers (`position`, `normal`, `tangent`, `uv0`, optional `color` / `dirt_mask`, optional `joints_0` + `weights_0` for skeletal skinning).
- Texture uploader (`Rgba8UnormSrgb` for albedo/emissive, `Rgba8Unorm` for normal/metallic-roughness/AO) with mipmap generation and sampler cache.
- Node hierarchy traversal and matrix palette skinning supporting all P3GE Blender GLB contracts (`Wheel_Front`/`Rear`/`FL`/`FR`, `Steer`, `Knuckle_L`/`R`, `Rider_Armature`).

### Stage C — Phase 5 Full PBR, Lighting, Shadows & Environment
1. **HDR Linear Pipeline (`Rgba16Float` render target):**
   - Full Cook-Torrance GGX metallic-roughness PBR (`shaders/pbr.wgsl`).
   - Tangent-space normal mapping (MikkTSpace-compatible glTF tangents with analytic derivative fallback when tangents are absent).
   - Directional sun light + punctual light cluster/list (point + spot lights for headlights, street lamps, taillights, underglow).
   - Split-sum Image-Based Lighting (IBL) prefiltered environment cubemap generated on GPU from the procedural sky (replacing Three.js `PMREMGenerator` scene hack).
   - Clearcoat layer (preserving vehicle paint and rider helmet coat from `blender/p3ge/rider.py` and `vehicle/dirt.js`).
2. **Cascaded Shadow Maps (CSM):**
   - Replaces legacy `app.js` single 14m orthographic shadow map.
   - Configurable 3 cascades on `high` (`0–18m`, `18–65m`, `65–220m`), 2 cascades on `med`, 1 cascade on `low`/mobile; shadow resolution `2048` / `1024` / `512` per tier.
   - Texel-snapped cascade frusta (eliminating shadow swimming on slopes), normal-offset + slope-scale depth bias, 4×4 PCF / Poisson soft filtering, smooth cascade blend band.
3. **P3GE Native Material Extensions (Replacing `onBeforeCompile`):**
   - **Triplanar World Materials (`textures.js` parity):** Native WGSL triplanar detail + height/puddle/tint blending (`TP_ANTI`, `TP_TOP`, `TP_TINT`, `TP_PUDDLE`) plus procedural storefront ground-floor band (`y < 3.35m`) and 21 named material classes, moved off main-thread synchronous startup stalls via async/GPU procedural texture generation.
   - **Vehicle Dirt (`dirt.js` parity):** Native vertex attribute `a_dirt: vec3<f32> (mud, foam, wet)` in `pbr.wgsl` modifying base color, roughness, metalness, and clearcoat directly without shader string injection.
4. **Environment, Grass & Particles:**
   - **Procedural Sky (`shaders/sky.wgsl`):** Full-screen triangle ray-march/analytic sky dome with golden-hour sun halo (`pow(s, 900) + pow(s, 10)` legacy aesthetic preserved and physically refined) + distance atmospheric haze/fog.
   - **Procedural Grass (`shaders/grass.wgsl`):** 12m spatial chunks streamed within a per-frame budget, instanced 4–5 blade clumps, GPU wind wave + vehicle/character `u_push` bend vector, distance density fade (8k mobile / 34k+ desktop).
   - **Particles, Skids & Gore (`shaders/particles.wgsl`):** Instanced billboard pools for soft (smoke/dust/tire) and additive glow (flame/sparks) particles, ring-buffer road skid decals, and instanced blood drops/splats/pools.
5. **Post-Processing (`shaders/postprocess.wgsl`):**
   - Implemented progressively and toggleable per quality tier:
     1. Exposure control + ACESFilmic tone mapping + sRGB encoding (always active in HDR path).
     2. Distance fog / atmospheric scattering.
     3. Dual-Kawase half-res Bloom (replacing heavy `UnrealBloomPass`).
     4. Screen-space Ambient Occlusion (GTAO/HBAO) executed **strictly before** any foreground/viewmodel depth-cleared pass (fixing the Three.js `GTAOPass` depth-clear conflict discovered in PCG).
     5. Subtle color grading LUT / vignette / high-speed radial speed lines (`>95 km/h`).
     6. Optional Depth of Field / velocity motion blur on `high` tier when justified by benchmarks.

---

## 3. Performance, Culling & Quality Tiers

- **Frustum Culling:** Sphere/AABB tests against the 6 camera frustum planes (and per-cascade frusta for shadow casters) in `p3ge-scene` before command encoding.
- **Instancing & Batching:** Traffic (`Car_<type>`, `CarLOD_<type>`), pedestrians (7-part body), trees, street props, grass chunks, and particles use GPU instanced draw calls sorted by `(pipeline, material, mesh)`.
- **LOD:** Distance-switched mesh LODs (preserving `CarLOD_*` naming convention) + traffic/pedestrian simulation LOD.
- **Buffer & Resource Management:** Ring-buffered dynamic uniform/instance slabs per frame (zero per-frame GPU buffer allocations in hot loops); persistent bind-group cache keyed by material ID; Web-compatible compressed textures (`KTX2` / Basis UASTC→BC7/ASTC/ETC2 evaluated under MIT compliance in Phase 5).
- **Dynamic Quality Tiers (`low`, `med`, `high`):** Automatic frame-time EMA controller (preserving `app.js` adaptive downshift concept) scaling render resolution (`0.75×`–`1.0×` DPR), shadow cascade count/resolution, grass density, bloom, and AO to hold `60 FPS` desktop / `30–60 FPS` mobile.
