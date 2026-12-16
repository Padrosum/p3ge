#!/usr/bin/env python3
"""Scaffold a standalone P3GE game repository outside the P3GE engine tree (Faz T9).

Games live in their own repositories and depend on `p3ge` via git or local path.

Usage:
  python3 tools/new_game.py my-game --out ~/Projects/my-game
  python3 tools/new_game.py my-game --out /tmp/my-game --p3ge-path ~/Projects/p3ge
"""
import argparse
import os
import re
import stat
import sys


def slugify(name: str) -> str:
    slug = re.sub(r"[^a-zA-Z0-9_-]+", "-", name.strip()).strip("-_").lower()
    if not slug or not slug[0].isalpha():
        slug = f"game-{slug or 'starter'}"
    return slug


def write_text(path: str, content: str, executable: bool = False):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(content)
    if executable:
        st = os.stat(path)
        os.chmod(path, st.st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


def scaffold(name: str, out_dir: str, p3ge_path: str | None):
    slug = slugify(name)
    crate = slug.replace("-", "_")
    export_fn = f"start_{crate}"

    if p3ge_path:
        p3ge_dep = f'p3ge = {{ path = "{os.path.abspath(os.path.expanduser(p3ge_path))}/crates/p3ge" }}'
    else:
        p3ge_dep = 'p3ge = { git = "https://github.com/Padrosum/p3ge", branch = "main" }'

    cargo_toml = f"""[package]
name = "{slug}"
version = "0.1.0"
edition = "2021"
license = "MIT"

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
{p3ge_dep}

[target.'cfg(target_arch = "wasm32")'.dependencies]
wasm-bindgen = "0.2.130"
wasm-bindgen-futures = "0.4.80"
js-sys = "0.3.107"

[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
panic = "abort"
"""

    lib_rs = f"""//! Standalone P3GE starter game (`{slug}`) — CameraRig + CharacterController + Atmosphere + GameFlow + SaveStore.

#[cfg(target_arch = "wasm32")]
mod game {{
    use p3ge::math::Mat4;
    use p3ge::prelude::*;
    use p3ge::renderer::scene_mesh::build_world_data_buffer;
    use p3ge::world::RoundedRect;
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::future_to_promise;

    struct StarterGame {{
        world: World,
        rigid: RigidWorld,
        player: CharacterController,
        cam: CameraRig,
        atmo: AtmosphereConfig,
        flow: GameFlow,
        scores: ScoreTracker,
        store: SaveStore,
        extras: Vec<ExtraDraw>,
        trigger_events: Vec<TriggerEvent>,
        goal_pos: Vec3,
        rng: Mulberry32,
        snap_cam: bool,
    }}

    impl StarterGame {{
        fn new(world: World) -> Self {{
            let store = SaveStore::new("{slug}");
            let saved_hi = store.load_json::<u64>("high_score").unwrap_or(0);
            let mut rigid = RigidWorld::default();
            let goal_pos = Vec3::new(0.0, 0.9, -10.0);
            rigid.add_trigger(TriggerVolume {{
                id: 1,
                pos: goal_pos,
                half_extents: Vec3::splat(1.3),
                is_sphere: true,
                inside: false,
            }});
            let mut flow = GameFlow::new(GameState::Playing);
            flow.start();
            Self {{
                world,
                rigid,
                player: CharacterController::new(Vec3::new(0.0, 0.0, 2.0), CharacterConfig::default()),
                cam: CameraRig::new(CameraRigMode::Tps),
                atmo: AtmosphereConfig::golden_hour(),
                flow,
                scores: ScoreTracker::new(saved_hi),
                store,
                extras: Vec::with_capacity(16),
                trigger_events: Vec::new(),
                goal_pos,
                rng: Mulberry32::new(42),
                snap_cam: true,
            }}
        }}

        fn relocate_goal(&mut self) {{
            let x = self.rng.next_range(-16.0, 16.0);
            let z = self.rng.next_range(-16.0, 16.0);
            self.goal_pos = Vec3::new(x, 0.9, z);
            self.rigid.clear();
            self.rigid.add_trigger(TriggerVolume {{
                id: 1,
                pos: self.goal_pos,
                half_extents: Vec3::splat(1.3),
                is_sphere: true,
                inside: false,
            }});
        }}
    }}

    impl P3geGame for StarterGame {{
        fn fixed_update(&mut self, ctx: &mut GameContext, dt: f64) {{
            let dtf = dt as f32;
            if ctx.input.is_key_just_pressed("Tab") {{
                let next = match self.cam.mode {{
                    CameraRigMode::Tps => CameraRigMode::Fps,
                    _ => CameraRigMode::Tps,
                }};
                self.cam.set_mode(next);
            }}
            if ctx.input.is_key_just_pressed("KeyT") {{
                self.atmo.advance_time(3.0);
            }}
            if ctx.actions.is_just_pressed(&ctx.input, "pause") {{
                self.flow.toggle_pause();
            }}
            if ctx.actions.is_just_pressed(&ctx.input, "reset") {{
                self.on_reset();
                return;
            }}

            self.flow.tick(dt);
            if !self.flow.state.is_playing() {{
                return;
            }}

            let mv = ctx.actions.move_2d(&ctx.input);
            let fwd = self.cam.forward_xz();
            let rgt = self.cam.right_xz();
            let move_dir = fwd * mv[1] + rgt * mv[0];

            self.player.step(
                dtf,
                CharacterInput {{
                    move_dir,
                    jump_pressed: ctx.actions.is_just_pressed(&ctx.input, "jump"),
                    sprint: ctx.actions.is_down(&ctx.input, "sprint"),
                }},
                &mut self.world,
                Some(&mut self.rigid),
            );
            self.rigid.step(dtf, &mut self.world);

            self.rigid
                .step_triggers(self.player.center_position(), self.player.cfg.radius, &mut self.trigger_events);
            if self.trigger_events.contains(&TriggerEvent::Enter(1)) {{
                if self.scores.add(100) {{
                    self.store.save_json("high_score", &self.scores.high_score);
                }}
                self.relocate_goal();
            }}

            HudOverlay::set_text(
                "hud-stats",
                &format!(
                    "Score: {{}} | Best: {{}} | Cam: {{}} | Hour: {{:.1}}h",
                    self.scores.score,
                    self.scores.high_score,
                    self.cam.mode.as_str(),
                    self.atmo.time_of_day
                ),
            );
        }}

        fn render(&mut self, ctx: &mut GameContext, _alpha: f64) {{
            if ctx.input.pointer_locked || ctx.input.is_mouse_down(1) {{
                let [dx, dy] = ctx.input.pointer_delta;
                if dx != 0.0 || dy != 0.0 {{
                    self.cam.on_look(dx, dy, 0.0035);
                }}
            }}
            if ctx.input.wheel_delta.abs() > 0.1 {{
                self.cam.on_zoom(ctx.input.wheel_delta);
            }}

            let world_ref = &self.world;
            let frame = self.cam.update(
                1.0 / 60.0,
                self.player.pos,
                self.snap_cam,
                |x, z| world_ref.ground_at(x as f64, z as f64) as f32,
                Some(|ax, az, bx, bz, y| world_ref.clamp_camera(ax as f64, az as f64, bx as f64, bz as f64, y as f64) as f32),
            );
            self.snap_cam = false;

            self.extras.clear();
            // Player capsule visual (hidden in FPS mode)
            if self.cam.mode != CameraRigMode::Fps {{
                let body_mat = Mat4::from_translation(self.player.center_position())
                    * Mat4::from_rotation_y(self.player.yaw)
                    * Mat4::from_scale(Vec3::new(0.65, self.player.cfg.height, 0.55));
                self.extras.push(ExtraDraw {{
                    shape: ExtraShape::Box,
                    model: body_mat,
                    color: [0.18, 0.68, 0.94, 1.0],
                    roughness: 0.4,
                    emissive: [0.02, 0.08, 0.14],
                }});
            }}
            // Glowing beacon target
            self.extras.push(ExtraDraw {{
                shape: ExtraShape::Sphere,
                model: Mat4::from_translation(self.goal_pos) * Mat4::from_scale(Vec3::splat(0.7)),
                color: [0.98, 0.78, 0.22, 1.0],
                roughness: 0.2,
                emissive: [1.4, 0.95, 0.18],
            }});

            let view = SceneViewState {{
                eye: frame.eye,
                target: frame.target,
                fov_y_rad: frame.fov_y_rad,
                aspect: ctx.aspect(),
                time_sec: ctx.metrics.uptime_sec as f32,
            }};
            let rx = RenderFrameExtras {{
                extra_draws: &self.extras,
                atmosphere: Some(self.atmo),
                ..Default::default()
            }};
            let stats = ctx.renderer.render_frame(&view, None, &rx);
            ctx.status.draw_calls = stats.draw_calls;
            ctx.status.culled_draws = stats.culled_draws;
            ctx.status.triangles = stats.triangles;
            ctx.status.camera_mode = self.cam.mode.as_str().to_string();
        }}

        fn on_reset(&mut self) {{
            self.player.reset(Vec3::new(0.0, 0.0, 2.0), 0.0);
            self.scores.reset_run();
            self.flow.start();
            self.snap_cam = true;
        }}
    }}

    #[wasm_bindgen]
    pub fn {export_fn}(canvas_id: String) -> js_sys::Promise {{
        future_to_promise(async move {{
            let wd = WorldData {{
                bounds: Some([-40.0, -40.0, 40.0, 40.0]),
                solids: vec![RoundedRect::from_bounds(-12.0, -14.0, -4.0, -6.0)],
                solid_curb: vec![true],
                walls: vec![RoundedRect::from_bounds(8.0, -16.0, 14.0, -10.0)],
                ..Default::default()
            }};
            let env_mesh = build_world_data_buffer(&wd);
            let world = World::from_data(wd);
            run_p3ge_game(&canvas_id, env_mesh, move |_ctx| Ok(StarterGame::new(world))).await
        }})
    }}
}}
"""

    index_html = f"""<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <title>{name} — Powered by P3GE</title>
  <link rel="stylesheet" href="./style.css">
</head>
<body>
  <canvas id="game-canvas"></canvas>
  <div id="hud">
    <div id="hud-stats">Loading P3GE...</div>
    <div class="hint">WASD move · Shift sprint · Space jump · Drag/Click look · Tab TPS/FPS · T time of day · R reset</div>
  </div>
  <script type="module" src="./main.js"></script>
</body>
</html>
"""

    style_css = """* { box-sizing: border-box; margin: 0; padding: 0; }
html, body { width: 100%; height: 100%; overflow: hidden; background: #10141c; font-family: system-ui, sans-serif; color: #eef2f8; }
#game-canvas { width: 100%; height: 100%; display: block; }
#hud { position: fixed; top: 14px; left: 14px; background: rgba(12, 16, 24, 0.72); backdrop-filter: blur(8px); padding: 10px 14px; border-radius: 10px; border: 1px solid rgba(255,255,255,0.12); pointer-events: none; }
#hud-stats { font-weight: 700; font-size: 14px; letter-spacing: 0.02em; }
.hint { margin-top: 4px; font-size: 12px; opacity: 0.78; }
"""

    main_js = f"""import init, {{ {export_fn} }} from "./pkg/{crate}.js";

async function boot() {{
  await init();
  await {export_fn}("game-canvas");
}}

boot().catch((err) => {{
  const el = document.getElementById("hud-stats");
  if (el) el.textContent = `Boot failed: ${{err}}`;
  console.error(err);
}});
"""

    build_py = f"""#!/usr/bin/env python3
import os, subprocess, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
debug = "--debug" in sys.argv
profile = "debug" if debug else "release"
cmd = ["cargo", "build", "--target", "wasm32-unknown-unknown"]
if not debug:
    cmd.append("--release")
subprocess.run(cmd, cwd=ROOT, check=True)
wasm = os.path.join(ROOT, "target", "wasm32-unknown-unknown", profile, "{crate}.wasm")
out_dir = os.path.join(ROOT, "web", "pkg")
os.makedirs(out_dir, exist_ok=True)
subprocess.run(["wasm-bindgen", "--target", "web", "--no-typescript", "--out-dir", out_dir, wasm], cwd=ROOT, check=True)
print("Built ->", out_dir)
"""

    gitignore = """/target
/web/pkg
"""

    readme = f"""# {name}

Standalone 3D web game powered by **P3GE (Padros' 3D Game Engine)**.

## Build & Run

```bash
python3 tools/build_wasm.py
python3 -m http.server 8080 --directory web
```

Open `http://127.0.0.1:8080/`.
"""

    write_text(os.path.join(out_dir, "Cargo.toml"), cargo_toml)
    write_text(os.path.join(out_dir, "src", "lib.rs"), lib_rs)
    write_text(os.path.join(out_dir, "web", "index.html"), index_html)
    write_text(os.path.join(out_dir, "web", "style.css"), style_css)
    write_text(os.path.join(out_dir, "web", "main.js"), main_js)
    write_text(os.path.join(out_dir, "tools", "build_wasm.py"), build_py, executable=True)
    write_text(os.path.join(out_dir, ".gitignore"), gitignore)
    write_text(os.path.join(out_dir, "README.md"), readme)


def main():
    parser = argparse.ArgumentParser(description="Scaffold a standalone P3GE game repository.")
    parser.add_argument("name", help="Game name (e.g. my-arena)")
    parser.add_argument("--out", help="Output directory (default: ./<slug>)")
    parser.add_argument("--p3ge-path", help="Use a local P3GE checkout path instead of git dependency")
    args = parser.parse_args()

    slug = slugify(args.name)
    out_dir = os.path.abspath(os.path.expanduser(args.out or slug))
    if os.path.exists(out_dir) and os.listdir(out_dir):
        print(f"error: output directory already exists and is not empty: {out_dir}", file=sys.stderr)
        sys.exit(1)

    scaffold(args.name, out_dir, args.p3ge_path)
    print(f"Scaffolded standalone P3GE game '{args.name}' -> {out_dir}")
    print(f"Next: cd {out_dir} && python3 tools/build_wasm.py")


if __name__ == "__main__":
    main()
