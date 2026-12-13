# Migration Roadmap — P3GE Rust Engine

P3GE evolves incrementally across **9 phases (Phase 0 through Phase 8)**. Every phase ends with a runnable, verified deliverable and preserves existing legacy functionality until parity is achieved.

---

## Phase Overview

| Phase | Status | Name | Key Deliverables | Exit Criteria |
|---|---|---|---|---|
| **Phase 0** | **Done** | **Audit & Specifications** | All 8 architecture docs in `docs/architecture/`, crate & transitive MIT license audit, legacy repo backup | All 8 docs grounded in real source inspection; zero unverified dependency assumptions |
| **Phase 1** | **Done** | **Rust Foundation & Minimal 3D Browser App (Milestone 1)** | Cargo workspace (`p3ge-core`, `p3ge-math`, `p3ge-renderer`, `p3ge-web`), `deny.toml`, `THIRD_PARTY_LICENSES.md`, `tools/audit_licenses.py`, `tools/build_wasm.py`, `shaders/basic3d.wgsl`, `examples/scene/index.html` | `cargo test` passes; `wasm32` release builds; license audit = 0 violations; headless Chrome loads `examples/scene/`, initializes renderer (WebGPU or WebGL2 fallback), renders lit 3D scene visibly, reports live runtime status, 0 console errors; legacy `tools/smoke.py` still passes |
| **Phase 2** | **Done** | **Scene Graph, Camera & GLB Loader** | `p3ge-scene`, `p3ge-assets`, `shaders/scene_pbr.wgsl`, interactive `ChaseCamera` (`chase`/`orbit`/`target`), glTF/GLB mesh + hierarchy + PBR/clearcoat/emissive + `p3ge`/`pmg` extras loader + Blender asset validator + frustum culling | Renders `examples/drive/assets/chopper.glb` & `atv.glb` accurately in browser across WebGPU & WebGL2 with interactive orbit/chase/target camera; `20/20` unit & GLB compatibility tests + `65`-crate strict MIT audit pass |
| **Phase 3** | **Done** | **Vehicle Physics Migration** | `p3ge-vehicle` (`LegacyCompat` + `DynamicSim` tire/suspension/weight-transfer/airborne + `DentableBody`), `examples/vehicle/` proving ground sandbox, `tools/verify_vehicle_parity.py` JS-vs-Rust regression harness | Automated JS-vs-Rust fixed-step trajectory regression passes all 6 scenarios (`dSpeed <= 4.44e-16`, `dPos <= 3.55e-14`, `dYaw <= 3.33e-16`, exact gear/crash/reverse timing); playable Chopper & ATV verified across WebGPU & WebGL2 |
| **Phase 4** | Planned | **World, Physics & Skeletal Ragdoll** | `p3ge-world`, `p3ge-physics`, `p3ge-animation`, `world.json` & `track.json` compatibility, exact `tgrid` triangle sampling, `RectGrid` + dynamic spatial hash, 15-joint `Body` & 19-bone skinned `Ragdoll` (`120 Hz`), rider additive clips (`Ride` + 7 layers), `Cutscene` | Full `examples/drive/` world loads in Rust runtime; rider animates & detaches into ragdoll on crash; terrain/collision/JSON unit & browser tests pass |
| **Phase 5** | Planned | **Advanced PBR Rendering & Environment** | `shaders/{pbr,sky,grass,particles,postprocess}.wgsl`, HDR + ACESFilmic, GPU IBL, Cascaded Shadow Maps, triplanar surface & facade materials (`textures.js` parity), vehicle `dirt`, chunked instanced grass, pooled FX/skids/gore, bloom/AO/fog, frustum culling, LOD, dynamic quality tiers | Visual validation suite passes across `low`/`med`/`high` tiers; desktop `60 FPS` / mobile `30–60 FPS` targets benchmarked; no depth-clear AO conflict |
| **Phase 6** | Planned | **Simulation AI, Audio & Mobile HUD Parity** | `p3ge-ai` (`Traffic` IDM + signals + `maganda`, `Crowd` + panic + bubbles, `Autopilot`), `p3ge-audio` (WebAudio engine wavetable, SFX, Radio FM, TTS), `examples/traffic/`, mobile forced-landscape + 3 touch steering modes + Minimap/BigMap | Open-world traffic & crowd stress benchmark passes; deterministic Mulberry32 spawn verified; desktop + mobile portrait (`390×844` rotated) browser smoke suite passes; legacy JS archived to `legacy/threejs/` |
| **Phase 7** | Planned | **Browser-Native Visual Editor** | `editor/p3ge-editor` (MIT-pure UI architecture confirmed at Phase 7 gate), all 7 panels (Scene Viewport + gizmos/picking/play-pause-stop, Hierarchy, Inspector, Asset Browser, Console, Performance Monitor, Physics Debugger), OPFS project persistence, Undo/Redo | Author a scene from scratch in browser (place world/lights/vehicle, tweak inspector values, inspect physics debug overlays, press Play & drive, Stop to restore) with 0 runtime bloat |
| **Phase 8** | Planned | **Static Web Game Exporter** | One-click static bundle / `.zip` export from Editor (runtime-only WASM + `index.html` + `p3ge.project.json` + assets + `THIRD_PARTY_LICENSES.md`), automated export smoke test | Exported game runs unmodified on any static HTTP server with zero editor code linked, verified on desktop & mobile Chrome |

---

## Cross-Cutting Verification Gates (Every Phase)

1. **Automated License Gate:** `python3 tools/audit_licenses.py` exits `0` (`0` Apache-2.0-only, `0` GPL/AGPL, `THIRD_PARTY_LICENSES.md` up to date).
2. **Host Tests:** `cargo test --workspace` exits `0`.
3. **WASM Build & Size Tracking:** Release `wasm32-unknown-unknown` binary size (raw and gzipped) recorded per phase; investigate regressions `>15%`.
4. **Real Browser Verification:** Headless Chrome (`tools/cdp.py`) loads the phase demo over HTTP, verifies `0` console/page errors, inspects `window.p3geRust.status()`, and captures visual screenshots reviewed manually.
5. **No Legacy Regression:** Existing `python3 tools/smoke.py` continues passing until legacy Three.js moves to `legacy/threejs/` at Phase 6 completion.

---

## Progress Log

- **Phase 0 (Done, `5eca0d5`):** Full JS/Blender repository audit, 8 architecture specs in `docs/architecture/`, strict MIT transitive license policy.
- **Phase 1 (Done, `5eca0d5`):** Cargo workspace (`p3ge-core`, `p3ge-math`, `p3ge-renderer`, `p3ge-web`), `shaders/basic3d.wgsl`, WebGPU + MIT WebGL2 fallback, fixed-timestep loop, `121.2 KiB` gzipped WASM, `51` crates audited (`0` violations).
- **Phase 2 (Done, `cd805a0`):** `p3ge-assets` (glTF/GLB parser, `p3ge`/`pmg` extras, Blender vehicle & rider contract validator), `p3ge-scene` (`SceneGraph`, 6-plane `Frustum`, `ChaseCamera` orbit/chase/target), `shaders/scene_pbr.wgsl` (Cook-Torrance GGX PBR + clearcoat + emissive + dynamic 256-byte draw uniform slab), live `chopper.glb` & `atv.glb` loading/switching in `examples/scene/`, `265.8 KiB` gzipped WASM, `65` crates audited (`0` violations), `20/20` unit & GLB compatibility tests + WebGPU/WebGL2 headless Chrome verified.
- **Phase 3 (Done):** `p3ge-vehicle` (`LegacyCompat` exact `f64` port of `engine/vehicle/vehicle.js` + `DynamicSim` Layer 2 with 2/4-wheel contact, asymmetric bump/rebound suspension, longitudinal/lateral weight transfer, brake bias, 8x sub-stepped wheel-spin Pacejka slip curves + traction ellipse, ballistic airborne launch/landing impulses + `DentableBody`), `examples/vehicle/` playable proving ground with bumps & 2.1m jump ramp, `tools/verify_vehicle_parity.py` (`6/6` JS-vs-Rust scenarios `<= 3.55e-14`), `24/24` workspace tests, `292.8 KiB` gzipped WASM, `65` crates (`0` license violations), WebGPU (`60+ FPS`) & WebGL2 driving/jump/ATV smoke tests + legacy `smoke.py` verified.
