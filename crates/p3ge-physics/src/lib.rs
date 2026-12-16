//! P3GE physics subsystem: dynamic spatial hash, collision events, debug overlays,
//! 15-joint articulated [`Body`], and 19-bone `120 Hz` skinned [`RiderRagdoll`].

pub mod body;
pub mod character;
pub mod ragdoll;
pub mod rigidbody;
pub mod spatial;

pub use body::{Body, BodyColors, BodyHit, BodyLimbDraw, BodyPart, BodyPoseParams, Joint, JOINT_COUNT};
pub use character::{CharacterConfig, CharacterController, CharacterInput};
pub use ragdoll::RiderRagdoll;
pub use rigidbody::{
    RigidBody, RigidHit, RigidShape, RigidWorld, TriggerEvent, TriggerVolume, VehicleRigidFeedback,
};
pub use spatial::{
    ray_capsule, CollisionEvent, DebugDrawItem, DebugShape, PhysicsDebugDraw, SpatialHashGrid,
    DYNAMIC_CELL_SIZE,
};

#[cfg(test)]
mod tests {
    use super::*;
    use p3ge_assets::load_glb_bytes;
    use p3ge_math::{Quat, Vec3};
    use p3ge_scene::SceneGraph;
    use p3ge_world::{RoundedRect, World, WorldData};
    use std::path::PathBuf;

    #[test]
    fn spatial_hash_finds_overlapping_dynamic_bodies() {
        let mut grid = SpatialHashGrid::default();
        grid.insert(1, 0.0, 0.0, 1.0);
        grid.insert(2, 1.5, 0.2, 1.0);
        grid.insert(3, 45.0, -30.0, 1.0);

        let mut hits = Vec::new();
        grid.query(0.5, 0.0, 0.8, &mut hits);
        assert!(hits.contains(&1));
        assert!(hits.contains(&2));
        assert!(!hits.contains(&3));
    }

    #[test]
    fn body_raycast_and_verlet_ragdoll_settle_cleanly() {
        let mut world = World::from_data(WorldData {
            walls: vec![RoundedRect::from_bounds(-10.0, -10.0, 10.0, -5.0)],
            ..Default::default()
        });
        let mut body = Body::new(BodyColors::default());
        body.pose(&BodyPoseParams::default());
        body.place(0.0, 0.0, 0.0, 0.0);

        // Head raycast hits head
        let head = body.joint(Joint::Head);
        let hit = body
            .hit(Vec3::new(0.0, head.y, 4.0), Vec3::NEG_Z, 10.0)
            .expect("ray should hit standing head");
        assert_eq!(hit.part, BodyPart::Head);

        // Launch toward wall at z = -5
        body.to_ragdoll(Vec3::new(0.0, 3.0, -12.0), 1.0 / 60.0);
        body.impulse(Joint::Pelvis, Vec3::new(0.0, 0.3, -1.0).normalize(), 6.0, 1.0 / 60.0);

        for _ in 0..360 {
            body.step(1.0 / 60.0, &mut world);
        }
        assert!(body.sleeping, "ragdoll body should come to rest within 6s");
        // Must not tunnel past wall at z = -5
        for j in 0..JOINT_COUNT {
            assert!(
                body.p[j].z >= -5.05,
                "joint {j} tunneled into wall: {:?}",
                body.p[j]
            );
            assert!(body.p[j].y >= 0.0, "joint {j} fell below ground");
        }
        let mut draws = Vec::new();
        body.limb_draws(&mut draws);
        assert_eq!(draws.len(), 13); // 9 boxes + head + hair + 2 shoes
    }

    #[test]
    fn rider_ragdoll_detaches_chopper_19_bone_skeleton_and_reattaches() {
        let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        p.push("../../examples/drive/assets/chopper.glb");
        let bytes = std::fs::read(&p).expect("read chopper.glb");
        let glb = load_glb_bytes("chopper.glb", &bytes).expect("parse chopper.glb");
        let mut graph = SceneGraph::from_glb(&glb);

        let mut world = World::default();
        let mut ragdoll = RiderRagdoll::new();
        let ok = ragdoll.start(&mut graph, &glb, Vec3::new(0.0, 2.0, -14.0), 1.0);
        assert!(ok, "Rider_Armature must detach into ragdoll");
        assert_eq!(ragdoll.particle_count(), 24); // 19 bones + 5 tips

        let start_hips = ragdoll.hips().expect("hips");
        for _ in 0..240 {
            ragdoll.update(1.0 / 60.0, &mut world, &mut graph);
        }
        let end_hips = ragdoll.hips().expect("hips after flight");
        assert!(
            end_hips.z < start_hips.z - 2.0,
            "rider must fly forward on crash: start={start_hips:?} end={end_hips:?}"
        );
        assert!(end_hips.y >= 0.05 && end_hips.y < 1.5, "rider settles on ground: {end_hips:?}");
        assert!(ragdoll.settled(), "rider ragdoll should settle within 4s");

        // Stop must reattach Rider_Armature cleanly
        ragdoll.stop(&mut graph);
        assert!(!ragdoll.active);
        let arm = graph.find_by_name("Rider_Armature").unwrap();
        assert!(!graph.get(arm).unwrap().detached);
    }

    #[test]
    fn rigid_world_handles_vehicle_impact_raycast_and_triggers() {
        let mut world = World::default();
        let mut rw = RigidWorld::default();
        rw.add_body(RigidBody::new_box(
            1,
            Vec3::new(0.0, 0.5, -3.0),
            Quat::IDENTITY,
            Vec3::splat(0.5),
            12.0,
        ));
        rw.add_body(RigidBody::new_sphere(2, Vec3::new(0.0, 0.5, -5.0), 0.5, 8.0));
        rw.add_trigger(TriggerVolume {
            id: 99,
            pos: Vec3::new(0.0, 0.5, -3.0),
            half_extents: Vec3::splat(1.5),
            is_sphere: false,
            inside: false,
        });

        // Raycast hits crate #1 first
        let hit = rw.raycast(Vec3::new(0.0, 0.5, 2.0), Vec3::NEG_Z, 20.0).unwrap();
        assert_eq!(hit.id, 1);

        // Vehicle drives into crate #1
        let fb = rw.collide_vehicle(0.0, 0.0, -2.1, 0.9, 0.0, -18.0);
        assert_eq!(fb.hit_count, 1);
        assert!(fb.speed_scale < 1.0);
        assert!(!rw.get(1).unwrap().sleeping);

        // Step physics -> crate #1 hits sphere #2 and both eventually settle
        for _ in 0..300 {
            rw.step(1.0 / 60.0, &mut world);
        }
        assert!(rw.get(1).unwrap().pos.z < -3.3, "crate should have moved forward");
        assert!(rw.get(2).unwrap().pos.z < -5.1, "sphere should have been knocked forward");
        assert!(rw.get(1).unwrap().sleeping);

        // Trigger enter -> stay -> exit
        let mut evs = Vec::new();
        rw.step_triggers(Vec3::new(0.0, 0.5, -3.0), 0.5, &mut evs);
        assert_eq!(evs, vec![TriggerEvent::Enter(99)]);
        rw.step_triggers(Vec3::new(0.0, 0.5, -3.0), 0.5, &mut evs);
        assert_eq!(evs, vec![TriggerEvent::Stay(99)]);
        rw.step_triggers(Vec3::new(10.0, 0.5, 10.0), 0.5, &mut evs);
        assert_eq!(evs, vec![TriggerEvent::Exit(99)]);
    }
}
