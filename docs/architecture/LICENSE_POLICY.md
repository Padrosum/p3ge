# License Policy & Dependency Audit — P3GE

**Project License:** MIT (`LICENSE`, Copyright 2026 Adrian Padros).  
**Policy Level:** Strict MIT-compatible policy across all direct **and transitive** Rust dependencies, JavaScript glue, shaders, fonts, textures, models, and bundled assets in the new P3GE Rust engine.

---

## 1. Strict License Rules

1. **Required Choice:** All first-party P3GE code and shaders are licensed under **MIT**.
2. **Permitted Third-Party Code Licenses (for `wasm32-unknown-unknown` & runtime crates):**
   - `MIT`
   - Dual/multi-licensed expressions offering an `MIT` option (e.g., `MIT OR Apache-2.0`, `Apache-2.0 OR MIT`, `Zlib OR Apache-2.0 OR MIT`, `BSD-2-Clause OR Apache-2.0 OR MIT`, `Unlicense OR MIT`). P3GE elects the **MIT** option.
   - Ultra-permissive MIT-compatible exceptions explicitly reviewed and documented:
     - `Zlib` (currently required transitively by `hashbrown` → `foldhash v0.2.0`; no patent termination clause, no copyleft, strictly permissive).
     - `Unicode-3.0` **only** where combined with `MIT` for Unicode identifier/data tables in compile-time proc-macros (`unicode-ident v1.0.27`: `(MIT OR Apache-2.0) AND Unicode-3.0`, used by `syn`/`proc-macro2` at build time — not linked into the WASM runtime binary).
3. **Explicitly Prohibited Licenses:**
   - **Apache-2.0-only** (`Apache-2.0` without an `MIT` alternative) — **FORBIDDEN**.
   - **Copyleft / Weak-Copyleft:** `GPL-*`, `AGPL-*`, `LGPL-*`, `MPL-*`, `EUPL-*`, `CC-BY-SA-*` — **FORBIDDEN**.
   - Unlicensed or proprietary crates/assets — **FORBIDDEN**.
4. **Bundled Assets (Fonts, Models, Textures, Audio):**
   - Procedural Blender models (`blender/`) and procedural textures/audio are first-party MIT.
   - Fonts must use MIT or SIL OFL 1.1 (`OFL.txt` retained and documented in `THIRD_PARTY_LICENSES.md`).

---

## 2. Existing Repository Audit (Legacy Assets & Vendor)

| Path | License | Status & Action |
|---|---|---|
| `LICENSE`, `engine/**`, `blender/**`, `tools/**`, `examples/drive/*.{html,js,json,glb}` | MIT (Adrian Padros) | First-party MIT; preserved. |
| `vendor/three/**` (Three.js r187) | MIT | Compatible; stays in legacy Three.js path until retirement. |
| **`vendor/three/addons/libs/draco/**`** | **Apache-2.0 ONLY** | **POLICY CONFLICT (Legacy only).** Must NOT be used by the Rust engine or copied into exported Rust games. Remains strictly isolated in `legacy/threejs/` when legacy JS is archived. Rust asset loader uses uncompressed glTF/GLB (matches `blender/p3ge/lib.py` default `draco=False`). |
| `examples/drive/fonts/BarlowCondensed-*.ttf` | SIL OFL 1.1 (`OFL.txt`) | Permissive font license; documented in `THIRD_PARTY_LICENSES.md`. |

---

## 3. Verified Crates.io & Transitive `wasm32-unknown-unknown` Audit

Audited directly against `crates.io` and `cargo tree --target wasm32-unknown-unknown` on **2026-12-13** (`rustc 1.100.1`):

### 3.1 Approved Crates (Zero Apache-2.0-only, Zero GPL)

| Crate | Verified Version | Crate License | Transitive `wasm32` Audit Result | Purpose |
|---|---:|---|---|---|
| `wgpu` | `31.0.1` (`default-features = false, features = ["std", "webgpu", "wgsl"]`) | `MIT OR Apache-2.0` | **PASS** — 0 Apache-2.0-only, 0 GPL; only MIT/MIT-dual + `foldhash` (`Zlib`) + build-time `unicode-ident` (`(MIT OR Apache-2.0) AND Unicode-3.0`) | Primary WebGPU + WGSL rendering abstraction |
| `glam` | `0.34.3` | `MIT OR Apache-2.0` | **PASS** — 0 non-MIT transitive deps | Vector/matrix/quaternion 3D math |
| `bytemuck` | `1.25.2` (`features = ["derive"]`) | `Zlib OR Apache-2.0 OR MIT` | **PASS** — only `bytemuck_derive` + proc-macro stack | Zero-copy GPU vertex/uniform casting |
| `wasm-bindgen` | `0.2.130` | `MIT OR Apache-2.0` | **PASS** | Rust ↔ JS WASM bindings |
| `wasm-bindgen-futures` | `0.4.80` | `MIT OR Apache-2.0` | **PASS** | Async `Promise` ↔ Rust `Future` bridge (WebGPU init, `fetch`) |
| `web-sys` | `0.3.107` | `MIT OR Apache-2.0` | **PASS** | Typed browser DOM, Canvas, `WebGl2RenderingContext`, Performance, Storage, WebAudio |
| `js-sys` | `0.3.107` | `MIT OR Apache-2.0` | **PASS** | Typed JS objects/arrays/functions |
| `serde` / `serde_json` | `1.0.230` / `1.0.157` | `MIT OR Apache-2.0` | **PASS** (Phase 2/4+) | `world.json`, `track.json`, project serialization |
| `gltf` | `1.4.1` (`default-features = false, features = ["names", "extras", "utils"]`) | `MIT OR Apache-2.0` | **PASS** (Phase 2+) | Blender GLB/glTF loading + `p3ge`/`pmg` extras |

### 3.2 Blocked / Flagged Configurations (Policy Violations Caught by Transitive Audit)

| Candidate | Blocking Transitive Crate(s) | Blocking License | Mitigation / Alternative |
|---|---|---|---|
| **`wgpu 31.0.1` with `features = ["webgl"]`** | `codespan-reporting v0.13.1` (`wgpu` → `wgpu-core`/`wgpu-hal` → `naga v31.0.1` → `codespan-reporting`) | **`Apache-2.0` ONLY** | **Do NOT enable `wgpu/webgl`.** Use `wgpu` strictly with `features = ["std", "webgpu", "wgsl"]` (native browser WebGPU + WGSL, zero `naga`) paired with an internal MIT-licensed `WebGl2RenderingContext` fallback in `p3ge-renderer`. |
| **`egui 0.38.0` + `egui_dock 0.23.0`** | `self_cell v1.3.0` (`epaint v0.38.0` → `self_cell`), `unicode-general-category v1.1.0` (`epaint v0.38.0` → `unicode-general-category`) | **`Apache-2.0 OR GPL-2.0-only`** and **`Apache-2.0` ONLY** | **Blocked until resolved.** Before Phase 7, either adopt Option A (MIT-pure Web-Native Editor Shell wrapping the Rust/WASM viewport — see `EDITOR_SPEC.md`) or verify whether a future `egui`/`epaint` release removes these dependencies. |

---

## 4. Automated Enforcement

1. **`deny.toml`:** Configured for `cargo-deny` with strict `[licenses]` allow-list (`MIT`, `Zlib`, `Unicode-3.0`), explicitly disallowing `Apache-2.0` alone and all GPL/copyleft families.
2. **`tools/audit_licenses.py`:** Zero-dependency Python auditor running directly on `cargo metadata --format-version 1 --filter-platform wasm32-unknown-unknown` (traversing only active resolved graph nodes for both `wasm32-unknown-unknown` and host targets):
   - Parses SPDX expressions cleanly (`OR` requires at least one allowed license; `AND` requires every conjunct to be satisfied).
   - Fails non-zero immediately if any direct or transitive crate lacks an approved license (specifically rejecting `Apache-2.0`-only and any copyleft).
   - Verifies or regenerates `THIRD_PARTY_LICENSES.md` so the inventory stays 100% synchronized with `Cargo.lock`.
3. **Rule for Every New Dependency:** No crate may be added to any `Cargo.toml` without running `python3 tools/audit_licenses.py` and updating `THIRD_PARTY_LICENSES.md` in the same change.
