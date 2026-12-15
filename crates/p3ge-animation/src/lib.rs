//! P3GE skeletal animation, additive rider pose layers, CPU skinning, and GLB cutscenes.

pub mod clip;
pub mod cutscene;
pub mod skinning;
pub mod state_machine;

pub use clip::{apply_clip_to_graph, sample_channel, RiderAnimator, SampledValue};
pub use cutscene::{CutsceneCameraFrame, CutscenePlayer, CutsceneStepResult, SubtitleLine};
pub use skinning::{CpuSkinner, SkinnedPrimitiveRef, SkinnedVertex};
pub use state_machine::{AnimationState, AnimationStateMachine, SpringVec3};

#[cfg(test)]
mod tests {
    use super::*;
    use p3ge_assets::{
        load_glb_bytes, AnimationChannel, AnimationClipAsset, CameraAsset, ChannelValues,
        KeyInterpolation, LoadedGlb, NodeAsset,
    };
    use p3ge_math::{Quat, Vec3};
    use p3ge_scene::{SceneGraph, Transform};
    use p3ge_vehicle::RiderBlendWeights;
    use std::path::PathBuf;

    fn load_example(name: &str) -> LoadedGlb {
        let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        p.push("../../examples/drive/assets/");
        p.push(name);
        let bytes = std::fs::read(&p).expect("read example glb");
        load_glb_bytes(name, &bytes).expect("parse example glb")
    }

    #[test]
    fn rider_animator_and_skinning_work_on_real_chopper_and_atv() {
        for file in ["chopper.glb", "atv.glb"] {
            let glb = load_example(file);
            let mut graph = SceneGraph::from_glb(&glb);
            let mut anim = RiderAnimator::from_glb(&glb).expect("Ride clip present");
            assert_eq!(anim.active_layer_count(), 7, "{file} must bind all 7 additive layers");

            // Neutral Ride pose
            anim.update(1.0 / 60.0, 15.0, &RiderBlendWeights::default(), &mut graph);
            let mut skinner = CpuSkinner::from_glb(&glb);
            assert!(skinner.has_skinned_meshes(), "{file} must have skinned rider mesh");

            let mut verts_ride = Vec::new();
            skinner.skin_target(0, &glb, &graph, &mut verts_ride);
            assert!(!verts_ride.is_empty());
            assert!(verts_ride
                .iter()
                .all(|v| v.position.iter().all(|c| c.is_finite())));

            // Full Lean_L + Wheelie additive blend must deform rider vertices visibly
            let weights = RiderBlendWeights {
                lean_l: 1.0,
                wheelie: 0.85,
                ..Default::default()
            };
            anim.update(1.0 / 60.0, 22.0, &weights, &mut graph);
            let mut verts_lean = Vec::new();
            skinner.skin_target(0, &glb, &graph, &mut verts_lean);

            let max_delta = verts_ride
                .iter()
                .zip(verts_lean.iter())
                .map(|(a, b)| {
                    Vec3::from_array(a.position).distance(Vec3::from_array(b.position))
                })
                .fold(0.0_f32, f32::max);
            assert!(
                max_delta > 0.05,
                "{file} additive pose blend did not move skinned vertices: max_delta={max_delta}"
            );
        }
    }

    #[test]
    fn cutscene_player_tracks_camera_subtitles_and_restores_fov() {
        let asset = LoadedGlb {
            name: String::from("test_cutscene.glb"),
            meshes: Vec::new(),
            materials: Vec::new(),
            textures: Vec::new(),
            nodes: vec![NodeAsset {
                index: 0,
                name: String::from("CamNode"),
                translation: Vec3::new(0.0, 2.0, 5.0),
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
                children: Vec::new(),
                mesh: None,
                skin: None,
                extras_json: None,
            }],
            roots: vec![0],
            skins: Vec::new(),
            animations: Vec::new(),
            animation_clips: vec![AnimationClipAsset {
                name: String::from("SceneAnim"),
                duration_sec: 1.0,
                channels: vec![AnimationChannel {
                    target_node: 0,
                    interpolation: KeyInterpolation::Linear,
                    times: vec![0.0, 1.0],
                    values: ChannelValues::Translation(vec![
                        Vec3::new(0.0, 2.0, 5.0),
                        Vec3::new(0.0, 2.0, 10.0),
                    ]),
                }],
            }],
            cameras: vec![CameraAsset {
                node_index: 0,
                name: String::from("CutCam"),
                fov_y_rad: 30.0_f32.to_radians(),
                znear: 0.1,
                zfar: Some(200.0),
            }],
            vehicle_extras: None,
        };

        let mut player = CutscenePlayer::new();
        let orig_fov = 52.0_f32.to_radians();
        player.start(
            asset,
            Transform::default(),
            vec![
                SubtitleLine {
                    time_sec: 0.2,
                    speaker: String::from("Baskan"),
                    text: String::from("bir"),
                },
                SubtitleLine {
                    time_sec: 0.7,
                    speaker: String::from("Baskan"),
                    text: String::from("iki"),
                },
            ],
            0.3,
            orig_fov,
        );

        let s1 = player.update(0.5);
        assert!(s1.active);
        let cam = s1.camera.expect("cutscene camera frame");
        assert!((cam.position.z - 7.5).abs() < 1e-4);
        assert!((cam.fov_y_rad - 30.0_f32.to_radians()).abs() < 1e-5);
        assert_eq!(s1.triggered_subtitle.unwrap().text, "bir");

        let s2 = player.update(0.3);
        assert!(s2.active);
        assert_eq!(s2.triggered_subtitle.unwrap().text, "iki");

        let s3 = player.update(0.6);
        assert!(!s3.active);
        assert_eq!(s3.restore_fov_y_rad, Some(orig_fov));
    }

    #[test]
    fn state_machine_crossfades_and_spring_damper_settles() {
        let idle = AnimationClipAsset {
            name: String::from("Idle"),
            duration_sec: 1.0,
            channels: vec![AnimationChannel {
                target_node: 0,
                interpolation: KeyInterpolation::Linear,
                times: vec![0.0, 1.0],
                values: ChannelValues::Translation(vec![Vec3::ZERO, Vec3::ZERO]),
            }],
        };
        let run = AnimationClipAsset {
            name: String::from("Run"),
            duration_sec: 1.0,
            channels: vec![AnimationChannel {
                target_node: 0,
                interpolation: KeyInterpolation::Linear,
                times: vec![0.0, 1.0],
                values: ChannelValues::Translation(vec![Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 2.0, 0.0)]),
            }],
        };
        let asset = LoadedGlb {
            name: String::from("sm_test.glb"),
            meshes: Vec::new(),
            materials: Vec::new(),
            textures: Vec::new(),
            nodes: vec![NodeAsset {
                index: 0,
                name: String::from("Root"),
                translation: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
                children: Vec::new(),
                mesh: None,
                skin: None,
                extras_json: None,
            }],
            roots: vec![0],
            skins: Vec::new(),
            animations: Vec::new(),
            animation_clips: Vec::new(),
            cameras: Vec::new(),
            vehicle_extras: None,
        };
        let mut graph = SceneGraph::from_glb(&asset);
        let mut sm = AnimationStateMachine::new();
        sm.add_state("Idle", idle, true, 1.0);
        sm.add_state("Run", run, true, 1.0);
        assert_eq!(sm.current_state_name(), Some("Idle"));

        assert!(sm.play("Run", 0.4));
        assert!(sm.is_crossfading());
        sm.update(0.2, &mut graph);
        let mid_y = graph.get(p3ge_scene::NodeId(0)).unwrap().local.translation.y;
        assert!(mid_y > 0.5 && mid_y < 1.5, "expected midpoint crossfade ~1.0, got {mid_y}");

        sm.update(0.25, &mut graph);
        assert!(!sm.is_crossfading());
        let end_y = graph.get(p3ge_scene::NodeId(0)).unwrap().local.translation.y;
        assert!((end_y - 2.0).abs() < 1e-4, "expected full Run pose 2.0, got {end_y}");

        let mut spring = SpringVec3::new(Vec3::ZERO, 120.0, 18.0);
        for _ in 0..120 {
            spring.step(1.0 / 60.0, Vec3::new(1.0, -0.5, 0.0));
        }
        assert!(spring.value.distance(Vec3::new(1.0, -0.5, 0.0)) < 0.02);
    }
}
