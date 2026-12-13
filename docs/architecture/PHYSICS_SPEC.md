# Physics System Specification — P3GE

Physics is the heart of P3GE's gameplay identity. Rather than swapping in an opaque third-party rigid-body engine that flattens motorcycle feel, P3GE builds a **modular, deterministic Rust physics engine** (`p3ge-physics` + `p3ge-vehicle` + `p3ge-world`) that first reproduces existing P3GE behavior to verified tolerances and then upgrades tire, suspension, contact, and ragdoll fidelity.

---

## 1. Simulation Loop Architecture (`p3ge-core`)

Legacy `app.js` passed variable frame `dt` (`<= 0.05s`) directly into `Vehicle`, `Traffic`, `Crowd`, and `Body`, causing refresh-rate dependence. The Rust engine replaces this with a strict fixed-timestep loop:

```text
frame_dt = min(now - prev_now, 0.05)         // spiral-of-death cap matching legacy app.js
accumulator += frame_dt
steps = 0
while accumulator >= fixed_dt && steps < max_substeps:
    prev_state = curr_state
    step_simulation(fixed_dt, input_snapshot)
    accumulator -= fixed_dt
    steps += 1
alpha = accumulator / fixed_dt               // [0, 1) render interpolation factor
render_state = lerp(prev_state, curr_state, alpha)
```

- **Default Frequencies:** `60 Hz` (`fixed_dt = 1/60`) for vehicle, world collision, and AI; `120 Hz` (`2×` substep, `H = 1/120`, matching legacy `ragdoll.js`) for Verlet ragdoll and high-speed contact resolution. Both rates are configurable per project.
- **Deterministic PRNG:** `Mulberry32` (exact 32-bit state transition from `engine/world/traffic.js`) replaces all `Math.random()` calls (including rev-limiter jitter and mesh denting noise) so identical seed + input tape yields reproducible trajectories across desktop, mobile, and CI.
- **Render Interpolation:** Position uses linear interpolation; orientation (`yaw`, `lean`, `pitch`, quaternions) uses shortest-arc SLERP / wrapped angle interpolation so 120–240 Hz displays render butter-smooth motion from a 60 Hz simulation.
- **Debug Visualization Hooks:** `p3ge-physics` emits optional lightweight debug primitives (wireframe AABBs/OBBs, rounded-rect colliders, ray hits, contact normals, wheel suspension lines, ragdoll sticks/capsules) consumed by the editor and physics debugger without allocating in production mode.

---

## 2. World Collision & Terrain Queries (`p3ge-world`, `p3ge-physics`)

### 2.1 Spatial Partitioning & Broad/Narrow Phase
- **Static World Grid (`RectGrid`):** Preserves the `24m` spatial hash grid (`key = (gx, gz)`) indexing rounded rectangles `[x0, z0, x1, z1, r0, r1, r2, r3]` for `solids`, `solid_curb`, `walls`, `parks`, circular `trees`, and `lots`, plus a `20m` spatial hash for road `ribbons`.
- **Dynamic Spatial Grid:** Uniform cell grid (`16m` cells) updated every fixed step for dynamic vehicles, traffic cars, pedestrians, and active ragdolls — eliminating legacy `O(N²)` scans in `traffic.js` and `crowd.js`.
- **Narrow-Phase Primitives:**
  - Circle vs. Rounded Rectangle (exact corner-arc signed distance, preserving `CURB = 0.15m` margin and 2-pass depenetration from `world.js`).
  - Circle/Capsule vs. Wall segment and OBB (traffic vehicles, preserving pushout normal & penetration depth).
  - Ray vs. Rounded Rect / AABB (camera occlusion clamp + weapon line-of-sight).
  - Ray vs. 10-Capsule skeleton (preserving `Body.hit(o, d, maxT)`).
- **Contact Events:** Emits typed `CollisionEvent { body_a, body_b, point, normal, penetration, impulse, surface_material }` for crash triggers, vehicle denting, spark/dust particles, tire audio, and gore/ragdoll impulse transfer.

### 2.2 Ground Height, Slope & Surface Material
`Ground::sample(x, z)` returns `GroundSample { y, normal, slope, surface, offroad, rail_push }`:
1. **`flat` / `views` / `pads` / `bumps`:** Exact height overrides matching `world.js`.
2. **`ribbons`:** Spatial-hashed road ribbon interpolation (`20m` cells).
3. **`tgrid` (Terrain Grid):** Binary-searched `(xs, zs)` grid sampling using the **exact same quad triangle diagonal** (`u + v <= 1` vs `u + v > 1`) as `world.js` and Blender's mesh exporter so wheels never float or sink on sloped terrain.
4. **Surface Friction & Rolling Resistance Table:** Material-dependent lookup (`Asphalt`, `Sidewalk`, `Cobble`, `Lot_Gravel`, `Dirt_Road`, `Grass`, `Terrain_Rock`, `Terrain_Shore`, `Wash_Pad`, `Pier_Wood`, `Bridge_Concrete`) feeding both longitudinal drag and lateral grip multipliers.
5. **Steep Slope & Rail Guard:** Preserves `STEEP = 0.8` pushback and stateful `#rail` side-tracking per vehicle/entity.

---

## 3. Vehicle Physics (`p3ge-vehicle`)

Vehicle migration is explicitly **two-layered** so existing P3GE games keep their tuned feel while gaining true physical depth.

### 3.1 Layer 1 — Legacy P3GE Compatibility Model (Phase 3 Baseline)
Exact Rust port of `engine/vehicle/vehicle.js` verified against JS traces:
- **6-Speed Auto Transmission:** `GEAR_TOP = [0.36, 0.52, 0.66, 0.79, 0.9, 1.0] * top`, torque curve `tq(r) = 0.74 + 0.26 * sin(π * clamp(r, 0, 1) * 0.95)`, upshift at `r > 0.97` with `0.14s` cut, downshift at `v < gear_top[g-1] * 0.62`, drive acceleration `gas * accel * tq(r) * (gear_top[0] / gear_top[g]).powf(0.75)`.
- **Aerodynamic Drag:** Calibrated from top speed `drag = (accel * tq(0.97) * (gear_top[0]/gear_top[5]).powf(0.75) - 0.25) / top^2`, plus engine braking and surface/gradient forces.
- **Reverse:** Triggered after `0.45s` brake hold (`brake > 0.5`) while `v < 0.3`; capped at `2.0 m/s` (motorcycle) or `4.5 m/s` (ATV `quad`).
- **Motorcycle Lean & Steering:** Damped spring `lean_acc = w² * (target - lean) - 2 * 0.95 * w * lean_vel`; `yaw_rate` smoothly blended via `smoothstep(2.0, 7.0, vs)` between kinematic `vs * tan(steer) / wheelbase` and lean equilibrium `G * tan(lean) / max(vs, 1.0)`, clamped to `±2.4 rad/s`.
- **Wheelie & Pitch Dynamics:** Rear-contact pivot (`+wheelbase/2`), `b = cg_b * (1 - 0.12 * lift)`, balance angle `th_b = atan2(b, h)`, `h_t = b*sin(pitch) + h*cos(pitch)`, `b_t = b*cos(pitch) - h*sin(pitch)`, equilibrium accel `a_eq = G * b_t / h_t`, clutch pop `4.2 * lift * max(0, 1 - pitch/0.35)`, assist PD controller `a_eq + 16*(hold - pitch) - 5*pitch_vel`, pitch inertia `(b² + h²) * 1.15`, loop-out crash at `pitch > th_b + 0.1`.
- **ATV (`quad`) Profile:** Speed-attenuated steering `d_eff = steer * steer_max / (1 + vs / 16)`, lateral grip cap `0.78 * G`, outward chassis roll `-lat_g * 0.08`.
- **Crash & Denting:** Impact impulse threshold triggers crash state, detaches skinned rider into Verlet ragdoll, and applies deterministic localized vertex denting (`R = 0.8`) with clean `repair()` restoration.

### 3.2 Layer 2 — Enhanced Tire, Suspension & Airborne Model (Phase 3.5 / Phase 4)
Configurable per `VehicleProfile` (`ArcadeLegacy` vs `DynamicSim`, selectable in JSON & Editor Inspector):
- **Wheel Contact Queries:** Per-wheel vertical/ray ground queries (`2` wheels for moto, `4` wheels for ATV/car) returning contact height, normal, and surface material.
- **Spring-Damper Suspension:** Compression `x = rest_len - dist`, asymmetric bump/rebound damping (`F_susp = k*x + c_bump/rebound * dx/dt`), bottom-out bump stop impulse, visual wheel travel output.
- **Weight Transfer:** Longitudinal load shift from acceleration/braking (`ΔFz_long = m * a_x * h_cg / wheelbase`) and lateral load shift for 4-wheel vehicles (`ΔFz_lat = m * a_y * h_cg / track_width`).
- **Wheel Angular Velocity & Tire Forces:**
  - Wheel spin integration `I_w * dω/dt = τ_drive - τ_brake - F_x * r_wheel` with configurable front/rear brake bias (e.g., 70/30 moto, 60/40 ATV/car).
  - Longitudinal slip ratio `κ = (ω * r - v_x) / max(|v_x|, v_min)` and lateral slip angle `α = atan2(v_y, max(|v_x|, v_min))`.
  - Smooth Pacejka-inspired / rational grip curves bounded by a combined friction ellipse (`(F_x/F_xmax)² + (F_y/F_ymax)² <= 1`) scaled by surface friction and load sensitivity.
- **Airborne Dynamics & Landings:** When wheels lose contact (`compression <= 0`), chassis integrates free-flight ballistic velocity + angular momentum (pitch/roll damping from rider weight shift) and resolves landing impulse through suspension compression + crash threshold check.

---

## 4. Ragdoll & Articulated Body Solver (`p3ge-physics`)

- **Pedestrian / NPC `Body`:** Preserves the 15-joint topology, 22 distance constraints, 7 minimum-distance anti-collapse push constraints, 10-iteration Gauss-Seidel Verlet relaxation, ground friction (`0.45`), restitution (`0.2`), wall depenetration, sleep detection, and 10-capsule ray hit queries.
- **Skinned Rider `Ragdoll`:** Runs at fixed `120 Hz` (`H = 1/120`) for the 19-bone `Rider_Armature`, adds configurable angular cone/hinge joint limits (elbows, knees, neck, spine) to prevent hyper-extension, stabilizes resting contacts against jitter, and reconstructs bone transforms cleanly while supporting `stop()` reattachment.
- **Vehicle-to-Character Coupling:** Impact velocity, vehicle mass, and contact point transfer deterministic momentum impulses into both `Body` and `Ragdoll` particles and emit collision events for audio/FX.

---

## 5. JS-vs-Rust Regression Testing & Tolerances

Before switching any game to the Rust vehicle model, a deterministic test suite (`crates/p3ge-vehicle/tests/regression.rs` + headless Node/Chrome JS runner) feeds identical fixed-step (`60 Hz`) input tapes (launch, 0→top acceleration, cornering lean, hard braking, reverse engage, wheelie hold & loop-out, ATV slalom, curb/wall crash) to both `engine/vehicle/vehicle.js` and `p3ge-vehicle`:

| Metric | Target Tolerance (over 10s fixed-step tape) |
|---|---|
| Speed (`m/s`) | `<= 0.05 m/s` |
| Position `(x, z)` | `<= 0.10 m` |
| Heading `yaw` | `<= 0.01 rad` |
| Lean & Pitch angles | `<= 0.01 rad` |
| Normalized RPM | `<= 0.015` |
| Gear transition timing | `<= 1` fixed step (`±16.7 ms`) |
| Crash & wheelie loop-out trigger | Exact state match within `±1` fixed step |

Floating-point differences between JS `f64` and Rust `f32`/`f64` are bounded explicitly (simulation core uses `f64` for world positions/accumulators where precision matters and `f32` for GPU transforms).
