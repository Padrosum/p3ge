//! Phase 8/9/T1 Runtime Project Loader (`start_p3ge_project`) built cleanly on `run_p3ge_game` & `InputState`.

use crate::app_runner::{run_p3ge_game, GameContext, P3geGame};
use p3ge_animation::{CpuSkinner, RiderAnimator, SkinnedVertex};
use p3ge_assets::{load_glb_bytes, validate_vehicle_asset, LoadedGlb};
use p3ge_math::{Quat, Vec3};
use p3ge_physics::{RigidBody, RigidWorld, TriggerVolume};
use p3ge_renderer::environment::{GpuPointLight, GrassSystem};
use p3ge_renderer::quality::QualityTier;
use p3ge_renderer::scene_mesh::{
    append_glb_to_packed_buffer, build_drive_circuit_buffer, build_world_data_buffer, MeshVertex,
};
use p3ge_renderer::{ExtraDraw, ExtraShape, RenderFrameExtras, SceneViewState};
use p3ge_scene::{
    CameraMode, CameraTarget, ChaseCamera, EntityKind, ProjectManifest, SceneEntity, SceneGraph,
};
use p3ge_vehicle::{GroundSample, PhysicsModel, Vehicle, VehicleInput, VehicleRigHandles, VehicleSpec};
use p3ge_world::{build_drive_oval_circuit, Track, TrackData, World, WorldData};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{future_to_promise, JsFuture};
use web_sys::{Response, Window};

struct ProjectApp {
    camera: ChaseCamera,
    world: World,
    track: Track,
    glb: LoadedGlb,
    vehicle: Vehicle,
    graph: SceneGraph,
    rig: VehicleRigHandles,
    rider_anim: Option<RiderAnimator>,
    skinner: CpuSkinner,
    skin_scratch: Vec<SkinnedVertex>,
    vert_scratch: Vec<MeshVertex>,
    grass: GrassSystem,
    extra_scratch: Vec<ExtraDraw>,
    lights_scratch: Vec<GpuPointLight>,
    rigid_world: RigidWorld,
    manifest: ProjectManifest,
    spawn_pos: [f32; 3],
    spawn_yaw_deg: f32,
    input_override: Option<VehicleInput>,
    snap_camera: bool,
}

impl ProjectApp {
    fn reset_to_spawn(&mut self) {
        let sy = self
            .world
            .ground_at(self.spawn_pos[0] as f64, self.spawn_pos[2] as f64);
        self.vehicle.place(
            self.spawn_pos[0] as f64,
            sy,
            self.spawn_pos[2] as f64,
            self.spawn_yaw_deg.to_radians() as f64,
        );
        self.vehicle.apply_to_scene_graph(&mut self.graph, &self.rig, 1.0);
        if let Some(anim) = &mut self.rider_anim {
            let w = self.vehicle.rider_weights;
            anim.update(0.0, 0.0, &w, &mut self.graph);
        }
        self.rebuild_rigid_world();
        self.camera.reset();
        self.snap_camera = true;
    }

    fn rebuild_rigid_world(&mut self) {
        self.rigid_world.clear();
        for ent in &self.manifest.startup_scene.entities {
            if !ent.visible {
                continue;
            }
            match ent.kind {
                EntityKind::PropBox => {
                    let r = Quat::from_rotation_y(ent.rotation_deg[1].to_radians())
                        * Quat::from_rotation_x(ent.rotation_deg[0].to_radians())
                        * Quat::from_rotation_z(ent.rotation_deg[2].to_radians());
                    let he = Vec3::new(
                        (ent.scale[0].abs() * 0.5).max(0.1),
                        (ent.scale[1].abs() * 0.5).max(0.1),
                        (ent.scale[2].abs() * 0.5).max(0.1),
                    );
                    self.rigid_world.add_body(RigidBody::new_box(
                        ent.id,
                        Vec3::from_array(ent.position),
                        r,
                        he,
                        18.0,
                    ));
                }
                EntityKind::PropSphere => {
                    let rad = (ent.scale[0].max(ent.scale[1]).max(ent.scale[2]) * 0.5).max(0.1);
                    self.rigid_world.add_body(RigidBody::new_sphere(
                        ent.id,
                        Vec3::from_array(ent.position),
                        rad,
                        12.0,
                    ));
                }
                EntityKind::TriggerVolume => {
                    let he = Vec3::new(
                        (ent.scale[0].abs() * 0.5).max(0.25),
                        (ent.scale[1].abs() * 0.5).max(0.25),
                        (ent.scale[2].abs() * 0.5).max(0.25),
                    );
                    self.rigid_world.add_trigger(TriggerVolume {
                        id: ent.id,
                        pos: Vec3::from_array(ent.position),
                        half_extents: he,
                        is_sphere: false,
                        inside: false,
                    });
                }
                _ => {}
            }
        }
    }

    fn upload_skinned_meshes(&mut self, ctx: &mut GameContext) {
        if !self.skinner.has_skinned_meshes() {
            return;
        }
        let n_targets = self.skinner.targets.len();
        for ti in 0..n_targets {
            if let Some((mi, pi)) =
                self.skinner
                    .skin_target(ti, &self.glb, &self.graph, &mut self.skin_scratch)
            {
                self.vert_scratch.clear();
                self.vert_scratch.extend(self.skin_scratch.iter().map(|v| MeshVertex {
                    position: v.position,
                    normal: v.normal,
                    uv: v.uv,
                }));
                ctx.renderer
                    .update_asset_primitive_vertices(mi, pi, &self.vert_scratch);
            }
        }
    }

    fn build_scene_extras(&mut self) {
        self.extra_scratch.clear();
        self.lights_scratch.clear();
        for ent in &self.manifest.startup_scene.entities {
            if !ent.visible {
                continue;
            }
            match ent.kind {
                EntityKind::Vehicle
                | EntityKind::StaticMesh
                | EntityKind::TriggerVolume
                | EntityKind::SpawnPoint => {}
                EntityKind::PointLight => {
                    self.lights_scratch.push(GpuPointLight::new(
                        ent.position.into(),
                        ent.light_radius.max(1.0),
                        [ent.color[0], ent.color[1], ent.color[2]],
                        ent.light_intensity.max(0.0),
                    ));
                }
                EntityKind::PropSphere => {
                    let model = self
                        .rigid_world
                        .get(ent.id)
                        .map(|b| b.model_matrix())
                        .unwrap_or_else(|| ent.model_matrix());
                    self.extra_scratch.push(ExtraDraw {
                        shape: ExtraShape::Sphere,
                        model,
                        color: ent.color,
                        roughness: ent.roughness,
                        emissive: ent.emissive,
                    });
                }
                EntityKind::PropBox | EntityKind::ColliderWall | EntityKind::ColliderCurb => {
                    let model = if ent.kind == EntityKind::PropBox {
                        self.rigid_world
                            .get(ent.id)
                            .map(|b| b.model_matrix())
                            .unwrap_or_else(|| ent.model_matrix())
                    } else {
                        ent.model_matrix()
                    };
                    self.extra_scratch.push(ExtraDraw {
                        shape: ExtraShape::Box,
                        model,
                        color: ent.color,
                        roughness: ent.roughness,
                        emissive: ent.emissive,
                    });
                }
            }
        }
    }
}

impl P3geGame for ProjectApp {
    fn fixed_update(&mut self, ctx: &mut GameContext, dt: f64) {
        if ctx.actions.is_just_pressed(&ctx.input, "reset") {
            self.reset_to_spawn();
            self.upload_skinned_meshes(ctx);
            return;
        }

        let inp = self.input_override.unwrap_or_else(|| VehicleInput {
            gas: if ctx.actions.is_down(&ctx.input, "move_forward") { 1.0 } else { 0.0 },
            brake: if ctx.actions.is_down(&ctx.input, "move_back") { 1.0 } else { 0.0 },
            steer: f64::from(ctx.actions.axis(&ctx.input, "move_right", "move_left")),
            lift: if ctx.actions.is_down(&ctx.input, "jump") { 1.0 } else { 0.0 },
            no_reverse: false,
        });

        let world_ref = &self.world;
        self.vehicle.step(dt, inp, |gx, gz| {
            let s = world_ref.ground_sample(gx, gz);
            GroundSample {
                height: s.height,
                grade: 0.0,
                roughness: s.roughness,
                grip: s.grip,
            }
        });
        if let Some(hit) = self
            .world
            .collide_bike(self.vehicle.x, self.vehicle.z, self.vehicle.spec.collide_r)
        {
            self.vehicle.x = hit.x;
            self.vehicle.z = hit.z;
            self.vehicle.hit_wall(-hit.nz, hit.nx);
        }

        for ent in &self.manifest.startup_scene.entities {
            if !ent.visible || !matches!(ent.kind, EntityKind::ColliderWall | EntityKind::ColliderCurb) {
                continue;
            }
            let hx = (ent.scale[0].abs() * 0.5).max(0.25) as f64;
            let hz = (ent.scale[2].abs() * 0.5).max(0.25) as f64;
            let dx = self.vehicle.x - ent.position[0] as f64;
            let dz = self.vehicle.z - ent.position[2] as f64;
            let r = self.vehicle.spec.collide_r;
            let cx = dx.clamp(-hx, hx);
            let cz = dz.clamp(-hz, hz);
            let ox = dx - cx;
            let oz = dz - cz;
            let dist2 = ox * ox + oz * oz;
            if dist2 < r * r {
                let dist = dist2.sqrt().max(1e-5);
                let nx = ox / dist;
                let nz = oz / dist;
                let push = r - dist;
                self.vehicle.x += nx * push;
                self.vehicle.z += nz * push;
                self.vehicle.hit_wall(-nz, nx);
            }
        }

        let v_vx = -self.vehicle.yaw.sin() * self.vehicle.speed;
        let v_vz = -self.vehicle.yaw.cos() * self.vehicle.speed;
        let fb = self.rigid_world.collide_vehicle(
            self.vehicle.x,
            self.vehicle.y,
            self.vehicle.z,
            self.vehicle.spec.collide_r,
            v_vx,
            v_vz,
        );
        if fb.hit_count > 0 {
            self.vehicle.x += fb.push_x;
            self.vehicle.z += fb.push_z;
            self.vehicle.speed *= fb.speed_scale;
        }
        self.rigid_world.step(dt as f32, &mut self.world);
    }

    fn render(&mut self, ctx: &mut GameContext, alpha: f64) {
        if ctx.input.is_mouse_down(1)
            && (ctx.input.pointer_delta[0] != 0.0 || ctx.input.pointer_delta[1] != 0.0)
        {
            self.camera.on_drag(
                ctx.input.pointer_delta[0],
                ctx.input.pointer_delta[1],
                ctx.min_dim(),
            );
        }
        if ctx.input.wheel_delta != 0.0 {
            self.camera.on_zoom_wheel(ctx.input.wheel_delta);
        }

        self.vehicle
            .apply_to_scene_graph(&mut self.graph, &self.rig, alpha);
        if let Some(anim) = &mut self.rider_anim {
            let weights = self.vehicle.rider_weights;
            anim.update(
                ctx.metrics.frame_time_ms.max(1.0) * 0.001,
                self.vehicle.speed as f32,
                &weights,
                &mut self.graph,
            );
        }
        self.upload_skinned_meshes(ctx);

        let aspect = ctx.aspect();
        let target = CameraTarget {
            position: Vec3::new(
                self.vehicle.x as f32,
                self.vehicle.y as f32,
                self.vehicle.z as f32,
            ),
            yaw: self.vehicle.yaw as f32,
            speed: self.vehicle.speed as f32,
            pitch: 0.0,
            is_car: self.vehicle.spec.quad,
        };
        let snap = ctx.metrics.frame_count == 0 || self.snap_camera;
        self.snap_camera = false;
        let w_ref = &self.world;
        let frame_dt = (ctx.metrics.frame_time_ms * 0.001).clamp(1.0 / 120.0, 0.05);
        let cam_frame = self.camera.update(
            frame_dt,
            target,
            aspect,
            snap,
            |gx, gz| w_ref.ground_at(f64::from(gx), f64::from(gz)) as f32,
            None::<fn(f32, f32, f32, f32, f32) -> f32>,
        );

        let q = ctx.renderer.quality_settings();
        self.grass.update(
            &self.world,
            Some(&self.track),
            [cam_frame.eye.x, cam_frame.eye.z],
            q.grass_radius,
            q.grass_density,
            q.grass_max_instances,
        );
        if self.grass.take_dirty() {
            ctx.renderer.upload_grass_instances(self.grass.instances());
        }

        self.build_scene_extras();
        let view = SceneViewState {
            eye: cam_frame.eye,
            target: cam_frame.target,
            fov_y_rad: cam_frame.fov_y_rad,
            aspect,
            time_sec: ctx.metrics.uptime_sec as f32,
        };
        let extras = RenderFrameExtras {
            extra_draws: &self.extra_scratch,
            point_lights: &self.lights_scratch,
            grass_push: [self.vehicle.x as f32, self.vehicle.y as f32, self.vehicle.z as f32, 1.8],
            speed_kmh: self.vehicle.kmh() as f32,
            ..Default::default()
        };

        let render_stats = ctx.renderer.render_frame(&view, Some(&self.graph), &extras);
        ctx.status.draw_calls = render_stats.draw_calls;
        ctx.status.culled_draws = render_stats.culled_draws;
        ctx.status.triangles = render_stats.triangles;
    }

    fn status_extras(&self, obj: &js_sys::Object) {
        let set = |k: &str, v: JsValue| {
            let _ = js_sys::Reflect::set(obj, &JsValue::from_str(k), &v);
        };
        set("projectName", JsValue::from_str(&self.manifest.project_name));
        set("sceneName", JsValue::from_str(&self.manifest.startup_scene.name));
        set("worldPreset", JsValue::from_str(&self.manifest.startup_scene.world_preset));
        set("qualityTier", JsValue::from_str(&self.manifest.startup_scene.quality_tier));
        set("entityCount", JsValue::from_f64(self.manifest.startup_scene.entities.len() as f64));
        set("kmh", JsValue::from_f64(self.vehicle.kmh()));
        set("gear", JsValue::from_f64(self.vehicle.gear as f64));
        set("posX", JsValue::from_f64(self.vehicle.x));
        set("posY", JsValue::from_f64(self.vehicle.y));
        set("posZ", JsValue::from_f64(self.vehicle.z));
    }

    fn on_set_input(&mut self, gas: f64, brake: f64, steer: f64, lift: f64) {
        self.input_override = Some(VehicleInput {
            gas,
            brake,
            steer,
            lift,
            no_reverse: false,
        });
    }

    fn on_reset(&mut self) {
        self.reset_to_spawn();
    }

    fn on_quality_tier(&mut self, _ctx: &mut GameContext, tier: &str) {
        self.manifest.startup_scene.quality_tier = tier.to_string();
    }
}

async fn fetch_text(window: &Window, url: &str) -> Result<String, JsValue> {
    let resp_val = JsFuture::from(window.fetch_with_str(url)).await?;
    let resp: Response = resp_val.dyn_into()?;
    if !resp.ok() {
        return Err(JsValue::from_str(&format!("HTTP {} for {}", resp.status(), url)));
    }
    let text_val = JsFuture::from(resp.text()?).await?;
    Ok(text_val.as_string().unwrap_or_default())
}

async fn fetch_bytes(window: &Window, url: &str) -> Result<Vec<u8>, JsValue> {
    let resp_val = JsFuture::from(window.fetch_with_str(url)).await?;
    let resp: Response = resp_val.dyn_into()?;
    if !resp.ok() {
        return Err(JsValue::from_str(&format!("HTTP {} for {}", resp.status(), url)));
    }
    let buf_val = JsFuture::from(resp.array_buffer()?).await?;
    Ok(js_sys::Uint8Array::new(&buf_val).to_vec())
}

#[wasm_bindgen]
pub fn start_p3ge_project(canvas_id: &str, project_url: &str) -> js_sys::Promise {
    let cid = canvas_id.to_string();
    let purl = if project_url.is_empty() {
        String::from("./p3ge.project.json")
    } else {
        project_url.to_string()
    };

    future_to_promise(async move {
        let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
        let raw_json = fetch_text(&window, &purl).await?;
        let manifest = ProjectManifest::from_json(&raw_json)
            .map_err(|e| JsValue::from_str(&format!("Invalid project JSON: {e}")))?;

        let vehicle_ent: Option<SceneEntity> = manifest
            .startup_scene
            .entities
            .iter()
            .find(|e| e.kind == EntityKind::Vehicle)
            .cloned();
        let vehicle_id = vehicle_ent
            .as_ref()
            .map(|e| e.vehicle_id.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| String::from("chopper"));

        let glb_bytes = fetch_bytes(&window, &format!("./assets/{vehicle_id}.glb")).await?;
        let glb = load_glb_bytes(&vehicle_id, &glb_bytes)
            .map_err(|e| JsValue::from_str(&format!("GLB load failed: {e}")))?;
        let report = validate_vehicle_asset(&glb);

        let (mut env_mesh, world, track) = if let Some(wpath) = &manifest.startup_scene.world_json {
            let url = if wpath.starts_with("./") || wpath.starts_with('/') {
                wpath.clone()
            } else {
                format!("./{wpath}")
            };
            let w_raw = fetch_text(&window, &url).await?;
            let w_data: WorldData = serde_json::from_str(&w_raw)
                .map_err(|e| JsValue::from_str(&format!("Invalid world.json: {e}")))?;
            let buf = build_world_data_buffer(&w_data);
            let empty_track = TrackData {
                points: Vec::new(),
                half_width: 0.0,
                asphalt: None,
                barrier: None,
                length: 0.0,
                spawn: None,
            };
            (buf, World::from_data(w_data), Track::from_data(empty_track))
        } else if manifest.startup_scene.world_preset == "flat" {
            let w_data = WorldData::default();
            let buf = build_world_data_buffer(&w_data);
            let empty_track = TrackData {
                points: Vec::new(),
                half_width: 0.0,
                asphalt: None,
                barrier: None,
                length: 0.0,
                spawn: None,
            };
            (buf, World::from_data(w_data), Track::from_data(empty_track))
        } else {
            let (world_data, track_data) = build_drive_oval_circuit(false);
            let buf = build_drive_circuit_buffer(&world_data, &track_data);
            (buf, World::from_data(world_data), Track::from_data(track_data))
        };

        let mut static_glb_cache: Vec<(String, LoadedGlb)> = Vec::new();
        for ent in &manifest.startup_scene.entities {
            if !ent.visible || ent.kind != EntityKind::StaticMesh || ent.mesh_asset.is_empty() {
                continue;
            }
            if let Some((_, cached)) = static_glb_cache.iter().find(|(p, _)| p == &ent.mesh_asset) {
                append_glb_to_packed_buffer(&mut env_mesh, cached, ent.model_matrix());
                continue;
            }
            let url = if ent.mesh_asset.starts_with("./") || ent.mesh_asset.starts_with('/') {
                ent.mesh_asset.clone()
            } else {
                format!("./{}", ent.mesh_asset)
            };
            let bytes = fetch_bytes(&window, &url).await?;
            let static_glb = load_glb_bytes(&ent.mesh_asset, &bytes)
                .map_err(|e| JsValue::from_str(&format!("Static GLB load failed: {e}")))?;
            append_glb_to_packed_buffer(&mut env_mesh, &static_glb, ent.model_matrix());
            static_glb_cache.push((ent.mesh_asset.clone(), static_glb));
        }

        run_p3ge_game(&cid, env_mesh, move |ctx| {
            let tier = match manifest.startup_scene.quality_tier.as_str() {
                "low" => QualityTier::Low,
                "med" => QualityTier::Med,
                _ => QualityTier::High,
            };
            ctx.renderer.set_quality_tier(tier);
            ctx.renderer.set_glb(&glb);
            ctx.status.asset_name = glb.name.clone();
            ctx.status.asset_valid = report.errors.is_empty();

            let mut spec = if vehicle_id == "atv" {
                VehicleSpec::atv()
            } else {
                VehicleSpec::chopper()
            };
            if let Some(ex) = &glb.vehicle_extras {
                spec.apply_glb_extras(ex);
            }
            let mut vehicle = Vehicle::new(spec.clone());
            if let Some(ve) = &vehicle_ent {
                let model =
                    PhysicsModel::from_name(&ve.physics_model).unwrap_or(PhysicsModel::LegacyCompat);
                vehicle.set_physics_model(model);
            }
            let spawn_pos = vehicle_ent.as_ref().map(|e| e.position).unwrap_or([125.0, 0.0, 0.0]);
            let spawn_yaw_deg = vehicle_ent.as_ref().map(|e| e.rotation_deg[1]).unwrap_or(180.0);

            let graph = SceneGraph::from_glb(&glb);
            let rig = VehicleRigHandles::bind(&graph, spec.quad);
            let rider_anim = RiderAnimator::from_glb(&glb);
            let skinner = CpuSkinner::from_glb(&glb);

            let mut app = ProjectApp {
                camera: ChaseCamera::new(CameraMode::Chase, false),
                world,
                track,
                glb,
                vehicle,
                graph,
                rig,
                rider_anim,
                skinner,
                skin_scratch: Vec::new(),
                vert_scratch: Vec::new(),
                grass: GrassSystem::default(),
                extra_scratch: Vec::with_capacity(64),
                lights_scratch: Vec::with_capacity(8),
                rigid_world: RigidWorld::default(),
                manifest,
                spawn_pos,
                spawn_yaw_deg,
                input_override: None,
                snap_camera: true,
            };
            app.reset_to_spawn();
            app.upload_skinned_meshes(ctx);
            Ok(app)
        })
        .await
    })
}
