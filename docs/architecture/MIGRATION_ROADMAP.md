# Migration Roadmap — P3GE Rust Engine

P3GE evolves incrementally across **9 phases (Phase 0 through Phase 8)**. Every phase ends with a runnable, verified deliverable and preserves existing legacy functionality until parity is achieved.

---

## Phase Overview

| Phase | Name | Key Deliverables | Exit Criteria |
|---|---|---|---|
| **Phase 0** | **Audit & Specifications** | All 8 architecture docs in `docs/architecture/`, crate & transitive MIT license audit, legacy repo backup | All 8 docs grounded in real source inspection; zero unverified dependency assumptions |
| **Phase 1** | **Rust Foundation & Minimal 3D Browser App (Milestone 1)** | Cargo workspace (`p3ge-core`, `p3ge-math`, `p3ge-renderer`, `p3ge-web`), `deny.toml`, `THIRD_PARTY_LICENSES.md`, `tools/audit_licenses.py`, `tools/build_wasm.py`, `shaders/basic3d.wgsl`, `examples/scene/index.html` | `cargo test` passes; `wasm32` release builds; license audit = 0 violations; headless Chrome loads `examples/scene/`, initializes renderer (WebGPU or WebGL2 fallback), renders lit 3D scene visibly, reports live runtime status, 0 console errors; legacy `tools/smoke.py` still passes |
| **Phase 2** | **Scene Graph, Camera & GLB Loader** | `p3ge-scene`, `p3ge-assets`, interactive `ChaseCamera` (`chase`/`orbit`/`target`), glTF/GLB mesh + hierarchy + material + `p3ge`/`pmg` extras loader + Blender asset validator | Renders `examples/drive/chopper.glb` & `atv.glb` accurately in browser with interactive orbit/chase camera; asset compatibility unit tests pass |
| **Phase 3** | **Vehicle Physics Migration** | `p3ge-vehicle`, `examples/vehicle/`, Legacy compatibility vehicle model (moto lean, gearbox, wheelie, ATV, reverse, crash, denting), JS-vs-Rust regression test harness, then optional Layer 2 tire/suspension/weight-transfer model | Automated JS-vs-Rust fixed-step trajectory regression within documented tolerances (`speed <= 0.05 m/s`, `pos <= 0.10 m`, `yaw/lean/pitch <= 0.01 rad`, exact gear/crash timing); playable vehicle in browser |
| **Phase 4** | **World, Physics & Skeletal Ragdoll** | `p3ge-world`, `p3ge-physics`, `p3ge-animation`, `world.json` & `track.json` compatibility, exact `tgrid` triangle sampling, `RectGrid` + dynamic spatial hash, 15-joint `Body` & 19-bone skinned `Ragdoll` (`120 Hz`), rider additive clips (`Ride` + 7 layers), `Cutscene` | Full `examples/drive/` world loads in Rust runtime; rider animates & detaches into ragdoll on crash; terrain/collision/JSON unit & browser tests pass |
| **Phase 5** | **Advanced PBR Rendering & Environment** | `shaders/{pbr,sky,grass,particles,postprocess}.wgsl`, HDR + ACESFilmic, GPU IBL, Cascaded Shadow Maps, triplanar surface & facade materials (`textures.js` parity), vehicle `dirt`, chunked instanced grass, pooled FX/skids/gore, bloom/AO/fog, frustum culling, LOD, dynamic quality tiers | Visual validation suite passes across `low`/`med`/`high` tiers; desktop `60 FPS` / mobile `30–60 FPS` targets benchmarked; no depth-clear AO conflict |
| **Phase 6** | **Simulation AI, Audio & Mobile HUD Parity** | `p3ge-ai` (`Traffic` IDM + signals + `maganda`, `Crowd` + panic + bubbles, `Autopilot`), `p3ge-audio` (WebAudio engine wavetable, SFX, Radio FM, TTS), `examples/traffic/`, mobile forced-landscape + 3 touch steering modes + Minimap/BigMap | Open-world traffic & crowd stress benchmark passes; deterministic Mulberry32 spawn verified; desktop + mobile portrait (`390×844` rotated) browser smoke suite passes; legacy JS archived to `legacy/threejs/` |
| **Phase 7** | **Browser-Native Visual Editor** | `editor/p3ge-editor` (MIT-pure UI architecture confirmed at Phase 7 gate), all 7 panels (Scene Viewport + gizmos/picking/play-pause-stop, Hierarchy, Inspector, Asset Browser, Console, Performance Monitor, Physics Debugger), OPFS project persistence, Undo/Redo | Author a scene from scratch in browser (place world/lights/vehicle, tweak inspector values, inspect physics debug overlays, press Play & drive, Stop to restore) with 0 runtime bloat |
| **Phase 8** | **Static Web Game Exporter** | One-click static bundle / `.zip` export from Editor (runtime-only WASM + `index.html` + `p3ge.project.json` + assets + `THIRD_PARTY_LICENSES.md`), automated export smoke test | Exported game runs unmodified on any static HTTP server with zero editor code linked, verified on desktop & mobile Chrome |

---

## Cross-Cutting Verification Gates (Every Phase)

1. **Automated License Gate:** `python3 tools/audit_licenses.py` exits `0` (`0` Apache-2.0-only, `0` GPL/AGPL, `THIRD_PARTY_LICENSES.md` up to date).
2. **Host Tests:** `cargo test --workspace` exits `0`.
3. **WASM Build & Size Tracking:** Release `wasm32-unknown-unknown` binary size (raw and gzipped) recorded per phase; investigate regressions `>15%`.
4. **Real Browser Verification:** Headless Chrome (`tools/cdp.py`) loads the phase demo over HTTP, verifies `0` console/page errors, inspects `window.p3geRust.status()`, and captures visual screenshots reviewed manually.
5. **No Legacy Regression:** Existing `python3 tools/smoke.py` continues passing until legacy Three.js moves to `legacy/threejs/` at Phase 6 completion.

---

## Immediate Milestone 1 Scope (Executed Now)

Per Section 19 of the development charter, immediately following Phase 0 specifications we implement **only Milestone 1**:
- Workspace manifest (`Cargo.toml`), strict MIT `deny.toml`, automated `tools/audit_licenses.py`, `THIRD_PARTY_LICENSES.md`, `tools/build_wasm.py`.
- Minimal justified crates: `p3ge-core`, `p3ge-math`, `p3ge-renderer`, `p3ge-web`.
- Native WGSL shader (`shaders/basic3d.wgsl`) executed via `wgpu 31.0.1` (`webgpu`), with an internal MIT-pure `WebGl2RenderingContext` fallback.
- Browser demo (`examples/scene/index.html`) displaying a lit 3D scene (golden-hour sky, ground grid, rotating 3D landmark/chassis showcase with live camera orbit) and reporting structured runtime status both visually and on `window.p3geRust.status()`.
