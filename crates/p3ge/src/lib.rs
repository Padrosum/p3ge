//! Umbrella crate for **P3GE (Padros' 3D Game Engine)** — small, strict-MIT Rust + WASM game toolkit.
//!
//! Depend on `p3ge` and `use p3ge::prelude::*;` to access input, fixed-timestep loop, math,
//! scene graph, cameras, physics (`RigidWorld`, ragdolls, triggers), animation, audio, and rendering.

pub use p3ge_ai as ai;
pub use p3ge_animation as animation;
pub use p3ge_assets as assets;
pub use p3ge_audio as audio;
pub use p3ge_core as core;
pub use p3ge_math as math;
pub use p3ge_physics as physics;
pub use p3ge_renderer as renderer;
pub use p3ge_scene as scene;
pub use p3ge_vehicle as vehicle;
pub use p3ge_world as world;

#[cfg(target_arch = "wasm32")]
pub use p3ge_web as web;

pub mod prelude {
    pub use p3ge_animation::{AnimationStateMachine, CpuSkinner, CutscenePlayer, RiderAnimator, SpringVec3};
    pub use p3ge_assets::{load_glb_bytes, LoadedGlb};
    pub use p3ge_audio::{AudioEngine, ListenerPose, SpatialParams};
    pub use p3ge_core::{
        ActionMap, Cooldown, FixedTimestep, FrameMetrics, GameFlow, GameState, InputState,
        Mulberry32, RuntimeStatus, ScoreTracker, Timer, ENGINE_VERSION,
    };
    pub use p3ge_math::{Mat4, Quat, Vec3};
    pub use p3ge_physics::{
        Body, CharacterConfig, CharacterController, CharacterInput, RigidBody, RigidHit, RigidShape,
        RigidWorld, RiderRagdoll, SpatialHashGrid, TriggerEvent, TriggerVolume,
    };
    pub use p3ge_renderer::quality::QualityTier;
    pub use p3ge_renderer::{
        AtmosphereConfig, ExtraDraw, ExtraShape, MeshHandle, RenderFrameExtras, SceneInstance,
        SceneViewState, TextureHandle, WeatherKind,
    };
    #[cfg(target_arch = "wasm32")]
    pub use p3ge_renderer::SceneRenderer;
    pub use p3ge_scene::{
        CameraMode, CameraRig, CameraRigMode, CameraTarget, ChaseCamera, EntityKind, ProjectManifest,
        SceneDocument, SceneEntity, SceneGraph, Transform,
    };
    pub use p3ge_world::{Track, World, WorldData};

    #[cfg(target_arch = "wasm32")]
    pub use p3ge_web::{run_p3ge_game, upload_glb_textures, GameContext, HudOverlay, P3geGame, SaveStore};
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    #[test]
    fn prelude_exposes_core_and_input_primitives() {
        let mut inp = InputState::new();
        let map = ActionMap::default_game();
        inp.on_key_down("Space");
        assert!(map.is_just_pressed(&inp, "jump"));
        assert_eq!(ENGINE_VERSION, p3ge_core::ENGINE_VERSION);
    }
}
