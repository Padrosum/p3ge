# P3GE v2 Roadmap — Full Game Readiness & PCG (Maganda: Kaos) Migration

Phase 0–8 established P3GE's strict-MIT Rust + WASM + `wgpu`/WebGL2 core, 7-panel browser editor, and zero-bloat `.zip` static web exporter.  
This roadmap (**Phase 9 – Phase 13**) bridges the remaining gap from *vehicle/sandbox engine* to *full open-world/arcade game production* and enables migrating **`~/Projects/pcg` (Maganda: Kaos)** from legacy Three.js (`5,276` LOC JS + `14 MB` Blender city/vehicle assets) onto P3GE Rust.

---

## Phase Overview

| Phase | Name | Key Deliverables | Exit Criteria |
|---|---|---|---|
| **Phase 9** | **Done** | **Universal World & Static GLB Scene Loading** | Decouple `start_p3ge_project` from hardcoded `build_drive_oval_circuit`; load custom `world.json` + static environment GLBs (`city.glb`, `props.glb`, `tekel.glb`) via `ProjectManifest`; add `--no-draco` export option to `blender/` scripts (strict-MIT compliance); custom `.glb` / `world.json` import in Editor Asset Browser | Exported `.zip` runs both the default oval circuit and a custom `world.json` + multi-GLB scene on WebGPU (`21.6 km/h`, `7` entities) & WebGL2 (`20.9 km/h`) + mobile (`390×844`) with `0` console errors |
| **Phase 10** | **On-Foot Character Controller, FPS/TPS Camera & Hijack** | Capsule ground/slope/curb walker (`walk`/`sprint`/`jump`); seamless `F` mount/dismount + `CityCar` arcade car profile (`cars.glb`) + driver hijack cutscene/ragdoll; FPS/TPS camera modes in `ChaseCamera`; `AnimationStateMachine` locomotion on 15-joint `Body` | Player walks, enters/exits chopper/ATV/car, hijacks a moving `Traffic` car, and transitions smoothly between FPS & vehicle chase cameras |
| **Phase 11** | **Unified Raycast Combat, Weapons & Destruction** | Unified fast raycast across `World` grid + `SpatialHashGrid` + `RigidWorld::raycast` + `Body::hit`; hitscan weapons & parabolic grenades/rockets with `SpringVec3` recoil/ADS; player/NPC health & armor; exploding vehicles spawning dynamic `RigidBody` hulls + `FxSystem` fire/gore | Firing hits walls, knocks down pedestrians (`Body`), dents/explodes cars into dynamic debris, and updates HUD health/ammo at 60 FPS |
| **Phase 12** | **Game Loop, Checkpoints & Wanted Police AI** | `TriggerVolume`-backed checkpoint/lap/delivery loop & configurable game HUD overlay; `0–5★` `Wanted` system + `Police` AI (A* on `Track`/lane graph, foot cops, PIT-maneuver patrol cars, roadblocks); `p3ge-audio` procedural siren, gunshot & explosion synth | Completing a checkpoint race or surviving a 3★ police chase works end-to-end on desktop and mobile (`390×844` landscape) |
| **Phase 13** | **PCG (Maganda: Kaos) Rust+WASM Port & Showcase Games** | Port `~/Projects/pcg` gameplay loop onto P3GE Rust crates (`city.glb` 6-district metropolis, 26 vehicles, 55 traffic, 85 crowd, 0–5★ police, radio, minimap) + ship a compact checkpoint stunt racer demo in `examples/` | Playable Rust+WASM `PCG` build passes desktop WebGPU/WebGL2 + mobile smoke tests at `<1 MB` core WASM |

---

## Immediate Engineering Notes (Grounded in Current Inspection)

1. **Draco Constraint for `pcg/assets/city.glb`:** `p3ge-assets` strictly rejects `KHR_draco_mesh_compression` to preserve 0 Apache-2.0/GPL dependencies. `pcg/blender/build_city.py` must export uncompressed (or quantized) GLBs for Rust loading; HTTP gzip/brotli on static hosts compensates for wire size.
2. **RigidBody & Animation Foundations Ready:** Phase 8.5 (`5f5b449`) already added `RigidWorld` (impulses, `raycast`, `TriggerVolume`) in `p3ge-physics` and `AnimationStateMachine` + `SpringVec3` in `p3ge-animation`, giving Phases 10–12 their core building blocks.
