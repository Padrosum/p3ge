# P3GE Toolkit Guide

**P3GE (Padros' 3D Game Engine)** is a strict-MIT, zero-bloat Rust + WebAssembly + WebGPU/WebGL2 3D game engine and toolkit.

> **Repository rule:** Games live in their own repositories and depend on P3GE via git or local path (`p3ge = { git = "https://github.com/Padrosum/p3ge" }`). Use `tools/new_game.py` to scaffold a clean external game project in one command.

---

## 1. Create a New Standalone Game

```bash
python3 tools/new_game.py my-arena --out ~/Projects/my-arena
# or against a local checkout:
python3 tools/new_game.py my-arena --out ~/Projects/my-arena --p3ge-path ~/Projects/p3ge
```

Then build & run inside the generated repo:

```bash
cd ~/Projects/my-arena
python3 tools/build_wasm.py
python3 -m http.server 8080 --directory web
```

---

## 2. Unified Game Loop & Input (`P3geGame` + `InputState` + `ActionMap`)

```rust
use p3ge::prelude::*;

impl P3geGame for MyGame {
    fn fixed_update(&mut self, ctx: &mut GameContext, dt: f64) {
        let [mx, my] = ctx.actions.move_2d(&ctx.input); // keyboard + touch + gamepad
        let jump = ctx.actions.is_just_pressed(&ctx.input, "jump");
        if ctx.input.is_key_just_pressed("KeyL") {
            ctx.request_pointer_lock();
        }
    }
    fn render(&mut self, ctx: &mut GameContext, _alpha: f64) { /* ... */ }
}
```

---

## 3. Universal Camera (`CameraRig`) & Capsule Character (`CharacterController`)

```rust
let mut cam = CameraRig::new(CameraRigMode::Tps); // Fps, Tps, TopDown, Orbit, FreeFly
let mut player = CharacterController::new(Vec3::ZERO, CharacterConfig::default());

let move_dir = cam.forward_xz() * my + cam.right_xz() * mx;
player.step(dt as f32, CharacterInput { move_dir, jump_pressed: jump, sprint }, &mut world, Some(&mut rigid));
let frame = cam.update(dt as f32, player.pos, false, |x, z| world.ground_at(x as f64, z as f64) as f32, None::<fn(f32,f32,f32,f32,f32)->f32>);
```

---

## 4. Multi-GLB Rendering & PBR Textures

```rust
// Register as many dynamic GLB models as needed
let hero_mesh: MeshHandle = ctx.renderer.register_glb(&hero_glb);
let npc_mesh: MeshHandle = ctx.renderer.register_glb(&npc_glb);

// Decode embedded PNG/JPEG/WebP textures via browser createImageBitmap (0 extra Rust crates)
upload_glb_textures(&mut ctx.renderer, hero_mesh, &hero_glb).await;

let instances = [
    SceneInstance { handle: hero_mesh, graph: &hero_graph, dirt: [0.0; 4] },
    SceneInstance { handle: npc_mesh, graph: &npc_graph, dirt: [0.0; 4] },
];
let extras = RenderFrameExtras { instances: &instances, ..Default::default() };
ctx.renderer.render_frame(&view, None, &extras);
```

---

## 5. Dynamic Atmosphere (Day/Night & Weather)

```rust
let mut atmo = AtmosphereConfig::golden_hour(); // or noon(), sunset(), midnight(), rainy()
atmo.advance_time(dt_hours);
// Or jump directly:
let stormy_dusk = AtmosphereConfig::from_time_of_day(19.0, WeatherKind::Rain);

let extras = RenderFrameExtras { atmosphere: Some(stormy_dusk), ..Default::default() };
```

---

## 6. Sample & 3D Spatial Audio (`AudioEngine`)

```rust
let mut audio = AudioEngine::new();
audio.unlock();
audio.decode_audio_bytes("explosion", &ogg_bytes).await?;
audio.set_listener(ListenerPose { pos: cam_eye.to_array(), forward: cam_fwd.to_array(), up: [0.0, 1.0, 0.0] });
audio.play_sample_at("explosion", SpatialParams { pos: [12.0, 1.0, -8.0], volume: 0.9, ..Default::default() });
```

---

## 7. Game Flow, Timers, Cooldowns, SaveStore & HUD

```rust
let mut flow = GameFlow::new(GameState::Menu);
flow.start();
let mut wave_timer = Timer::repeating(15.0);
let mut dash_cd = Cooldown::new(1.5);

let store = SaveStore::new("my-arena");
store.save_json("high_score", &scores.high_score);
let best: u64 = store.load_json("high_score").unwrap_or(0);
HudOverlay::set_text("hud-score", &format!("Best: {best}"));
```

---

## 8. Editor & Verification Commands

- Host unit tests: `cargo test --workspace`
- Strict MIT dependency audit (`0` Apache-2.0-only, `0` copyleft): `python3 tools/audit_licenses.py`
- Release WASM build (Runtime + Editor): `python3 tools/build_wasm.py`
- Full headless Chrome WebGL2/WebGPU/Mobile/Editor/Export verification: `python3 tools/smoke_rust.py`
