//! P3GE Phase 6 Simulation AI (`p3ge-ai`):
//! - [`traffic`]: IDM traffic simulation, traffic light signals, and aggressive `maganda` lane-changers
//! - [`crowd`]: Articulated pedestrian crowd with panic scattering, speech bubbles, and ragdoll knockdowns
//! - [`autopilot`]: Pure-pursuit track autopilot with curvature speed limits and traffic obstacle avoidance

pub mod autopilot;
pub mod crowd;
pub mod traffic;

pub use autopilot::Autopilot;
pub use crowd::{Crowd, PedState, Pedestrian};
pub use traffic::{CarKind, ObstacleAhead, SignalState, Traffic, TrafficCar, TrafficEvent};
