//! Scene graph, frustum culling, and interactive camera controller for P3GE.

pub mod camera;
pub mod camera_rig;
pub mod frustum;
pub mod graph;
pub mod project;

pub use camera::{CameraFrame, CameraMode, CameraTarget, ChaseCamera};
pub use camera_rig::{CameraRig, CameraRigMode};
pub use frustum::{BoundingBox, BoundingSphere, Frustum};
pub use graph::{NodeId, SceneGraph, SceneNode, Transform};
pub use project::{EntityKind, ProjectManifest, SceneDocument, SceneEntity};
