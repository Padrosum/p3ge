# Web-Only Visual Editor Specification — P3GE Editor

P3GE Editor is an integrated, **100% browser-based** Unity/Godot-inspired visual authoring environment (`editor/p3ge-editor`). It runs entirely in modern desktop browsers without any native desktop binary, shares the exact runtime renderer and simulation engine, and exports playable games as optimized static web applications.

---

## 1. Architectural Separation (Editor vs. Runtime)

```text
┌─────────────────────────────────────────────────────────────────────────┐
│                         P3GE Browser Editor                             │
│  ┌─────────────┐  ┌──────────────────────────────┐  ┌────────────────┐  │
│  │  Hierarchy  │  │       Scene Viewport         │  │   Inspector    │  │
│  │  & Layers   │  │  (Live p3ge-renderer canvas  │  │  (Transform,   │  │
│  │             │  │   + Gizmos + Grid + Outline  │  │   Mesh, PBR,   │  │
│  │             │  │   + Play / Pause / Stop)     │  │   Vehicle, AI) │  │
│  ├─────────────┴──┴──────────────────────────────┴──┴────────────────┤  │
│  │  Asset Browser | Console | Performance Monitor | Physics Debugger │  │
│  └───────────────────────────────────────────────────────────────────┘  │
│                                  │                                      │
│                     Typed Command & Snapshot Bridge                     │
│                                  ▼                                      │
│           Shared Runtime Crates (p3ge-core/scene/renderer/...)          │
│      (Runtime crates NEVER import or depend on editor/p3ge-editor)      │
└─────────────────────────────────────────────────────────────────────────┘
```

- **Zero Runtime Contamination:** Editor gizmos, selection picking buffers, undo/redo command history, asset importers, and project serializers live strictly inside `editor/p3ge-editor`.
- **Same Simulation, Same Pixels:** Pressing **Play** forks/clones the editable `SceneDocument` into a live runtime world inside the same viewport; **Stop** discards runtime mutations and restores the pre-play snapshot cleanly.

---

## 2. CRITICAL LICENSE AUDIT FINDING & UI ARCHITECTURE DECISION (Section 7 Compliance)

Before locking the editor UI framework, we audited the transitive `wasm32-unknown-unknown` dependency graph of the preferred candidates (`egui 0.38.0` and `egui_dock 0.23.0`) via `cargo tree`:

- `egui 0.38.0` (`MIT OR Apache-2.0`) and `egui_dock 0.23.0` (`MIT`) are MIT-compatible directly, **HOWEVER** `egui 0.38.0` → `epaint 0.38.0` unconditionally pulls TWO transitive crates that **violate P3GE's strict MIT license policy**:
  1. **`self_cell v1.3.0`** — licensed **`Apache-2.0 OR GPL-2.0-only`** (no MIT option; contains GPL-2.0 and Apache-2.0 only).
  2. **`unicode-general-category v1.1.0`** — licensed **`Apache-2.0` ONLY** (violates *"Do not introduce Apache-2.0-only dependencies"*).
  3. Additionally, `epaint 0.38.0` pulls `harfrust`/`skrifa`/`yoke` (`Unicode-3.0`) and bundles a software font rasterizer (`vello_cpu`/`glifo`), substantially increasing WASM payload size.

### Proposed MIT-Pure Alternatives (Decision Gate Before Phase 7)

Per Section 7 & Section 18 (*"If a technology choice conflicts with the MIT policy or browser target, stop and propose alternatives"*), P3GE defines two concrete paths before Phase 7 implementation starts:

| Option | Architecture | License Purity | Browser UX & Bundle Size | Recommendation |
|---|---|---|---|---|
| **Option A: MIT-Pure Web-Native Editor Shell + Rust/WASM Core** | Thin, zero-framework (or MIT-only) browser-native docking panel shell (HTML/CSS Grid + splitters + Canvas/DOM widgets) communicating with Rust `p3ge-editor` (which owns SceneDocument, Undo/Redo, Viewport Gizmos, Picking, Physics Debug, Exporter) via typed `wasm-bindgen` commands. | **100% Strict MIT** (0 Apache-2.0-only, 0 GPL, 0 external UI bloat) | Crisp native browser text/HiDPI, native copy/paste/IME/Turkish keyboard input, accessible scroll/forms, `<50 KB` UI shell overhead, instant File System Access API & drag-drop integration. | **Recommended** |
| **Option B: Pure-Rust Immediate-Mode Canvas UI** | Either (b1) build a focused internal MIT immediate-mode panel/docking layer on `wgpu`, OR (b2) re-audit `egui` / `egui_dock` at Phase 7 start to verify whether upstream `epaint` replaced `self_cell` & `unicode-general-category` with MIT-compatible crates. | Strict MIT (b1) / Pending upstream (b2) | Single-canvas rendering; heavier text shaping & clipboard/IME complexity on web. | Fallback if upstream `egui` becomes MIT-clean |

*Phase 0–6 runtime work has zero dependency on editor UI crates; the final Option A vs. Option B sign-off occurs at the Phase 7 entry gate.*

---

## 3. Initial Seven Editor Panels

1. **Scene Viewport:**
   - Fly/orbit/pan editor camera (`RMB + WASD`, `MMB` pan, `Alt+LMB` orbit, `F` frame selection, `Scroll` zoom).
   - Click & marquee object selection (GPU object-ID picking pass + bounding-volume raycast fallback).
   - Transform gizmos rendered in `p3ge-renderer` overlay pass: **Translate (`W`)**, **Rotate (`E`)**, **Scale (`R`)**, local/world space toggle, grid/angle snap.
   - Infinite horizon ground grid, RGB world axes indicator, crisp selection outline.
   - Transport controls: **Play**, **Pause**, **Step Frame (`1/60s`)**, **Stop**, plus quality tier & camera mode selector.
2. **Hierarchy:**
   - Tree view of scene nodes, prefabs, world regions (`solids`, `walls`, `pads`, `ribbons`, `signals`), vehicles, lights, and cameras.
   - Create/duplicate/delete/reparent, visibility & lock toggles, search/filter.
3. **Inspector:**
   - Context-sensitive property editor with Undo/Redo command dispatch:
     - Transform (Position, Euler/Quaternion Rotation, Scale).
     - Mesh & Material (GLB source, PBR base color, metallic, roughness, clearcoat, normal scale, triplanar preset).
     - Lighting (Sun azimuth/elevation, shadow cascades/bias, hemisphere, point/spot color/range).
     - Physics (Collider shape, rounded-rect corner radii, surface friction material, ragdoll limits).
     - Vehicle (`VehicleProfile` Legacy vs. DynamicSim, wheelbase, top speed, accel, suspension stiffness/damping, tire grip, brake bias, rider rig bindings).
     - AI (Traffic segment/speed/signal timing, IDM parameters, `maganda` ratio, crowd density & bubble lines).
4. **Asset Browser:**
   - Visual grid/list for project assets: `.glb`/`.gltf` models (with P3GE vehicle/rider contract validator showing green/yellow/red badges for `Wheel_*`, `Steer`, `Ride`, `p3ge` extras), textures, materials, audio clips, `world.json`, `track.json`.
   - Drag-and-drop import from local files (File API / File System Access API) into in-browser project storage (`OPFS` / `IndexedDB`).
5. **Console:**
   - Structured engine log viewer (`Info`, `Warn`, `Error`, `Physics`, `Renderer`, `Assets`) with filter, clear, timestamp, and click-to-focus entity.
6. **Performance Monitor:**
   - Live sparklines & numeric readout from `RuntimeStatus`: FPS, frame time (`ms`), fixed simulation time (`ms`), active backend (`WebGPU`/`WebGL2`), draw calls, triangle count, instanced counts, WASM linear memory, asset load timings.
7. **Physics Debugger:**
   - Toggleable viewport overlays: `RectGrid` cells & rounded-rect colliders, `tgrid` heightfield triangles & normals, road `ribbons` & `Track` polyline, vehicle wheel rays / suspension compression / slip vectors, IDM traffic sightlines & signal phases, `Body`/`Ragdoll` Verlet joints & hit capsules.

---

## 4. Project Format & Static Web Game Export (Phase 8)

- **Project Manifest (`p3ge.project.json`):** Human-readable JSON referencing scenes, `world.json`, `track.json`, vehicle profiles, asset registry, startup scene, graphics defaults, and input/orientation config. Stored in browser **OPFS** (Origin Private File System) with import/export to local folders or `.zip` archives.
- **One-Click Static Web Export:**
  - Bundles pre-compiled runtime-only WASM (`p3ge-web` — zero editor code), minimal `index.html` boot shell (preserving mobile landscape orientation & loading screen), `p3ge.project.json`, referenced GLBs/JSON/textures/audio, and license notices into a self-contained static directory or downloadable `.zip`.
  - Runs on any static host (`python3 tools/serve.py`, GitHub Pages, Cloudflare Pages, Netlify) with zero build toolchain required for end users.
