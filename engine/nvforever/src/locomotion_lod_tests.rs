use super::*;

#[test]
fn lod_rates_follow_distance_in_every_direction() {
    let rate = |units| lod_sample_rate(Vec3::Y * units, 1.0);
    assert_eq!(rate(1200.0), None);
    assert_eq!(rate(1500.0), Some(30.0));
    assert_eq!(rate(2200.0), Some(30.0));
    assert_eq!(rate(2500.0), Some(15.0));
    // A nearby actor can cast a visible shadow even from behind the camera.
    assert_eq!(rate(-500.0), None);
    assert_eq!(rate(-1500.0), Some(30.0));
}

#[test]
fn lod_scales_distance_thresholds_by_field_of_view() {
    let default_scale = lod_fov_scale(nvf_play::free_cam::vertical_fov(75.0));
    assert!((default_scale - 1.0).abs() < 1e-5);
    let scope_scale = lod_fov_scale(12.5_f32.to_radians());
    assert!(scope_scale > 3.5, "scope FOV magnifies distance thresholds: {scope_scale}");
    for units in [2500.0, 4000.0] {
        assert_eq!(lod_sample_rate(Vec3::Y * units, default_scale), Some(15.0));
        assert_eq!(lod_sample_rate(Vec3::Y * units, scope_scale), None);
    }
}

#[test]
fn lod_time_slots_are_staggered_and_exempt_the_initial_pose() {
    let frame = Some(LodFrame {
        camera: Vec3::ZERO, fov_scale: 1.0, previous_secs: 0.0, now_secs: 0.005,
    });
    let far = Some(Vec3::Y * 3000.0);
    assert!(should_skip_lod_sample(true, false, frame, far, 0));
    assert!(!should_skip_lod_sample(true, false, frame, far, 31));
    assert!(!should_skip_lod_sample(false, false, frame, far, 0));
    assert!(!should_skip_lod_sample(true, true, frame, far, 0));
    assert!(!should_skip_lod_sample(true, false, None, far, 0));
    assert!(!should_skip_lod_sample(true, false, frame, None, 0));
}

#[test]
fn changing_tiers_cannot_miss_a_slow_slot() {
    let mid = Some(Vec3::Y * 2199.0);
    let far = Some(Vec3::Y * 2201.0);
    for actor in [0, 15, 31] {
        let mut slow_slots = 0;
        for tick in 1..=144 {
            let frame = Some(LodFrame {
                camera: Vec3::ZERO, fov_scale: 1.0,
                previous_secs: f64::from(tick - 1) / 144.0,
                now_secs: f64::from(tick) / 144.0,
            });
            if !should_skip_lod_sample(true, false, frame, far, actor) {
                slow_slots += 1;
                assert!(!should_skip_lod_sample(true, false, frame, mid, actor));
            }
        }
        assert_eq!(slow_slots, 15);
    }
}

fn sampled_frames(lod: ActorAnimationLod, distance: f32, fps: u32, alerted: bool) -> u64 {
    use std::time::Duration;

    let mut world = World::new();
    world.init_resource::<Time>();
    world.init_resource::<ActorAnimCost>();
    world.insert_resource(lod);
    world.spawn((
        crate::fly::FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 },
        GlobalTransform::IDENTITY,
    ));
    let bone = world.spawn(Transform::IDENTITY).id();
    let player = BlendPlayer::new(vec![bone], Arc::new(vec![Transform::IDENTITY]));
    let mut motion = Locomotion::new(Arc::new(ClipSet::default()), 0.0);
    motion.alerted = alerted;
    world.spawn((motion, player, GlobalTransform::from(Transform::from_xyz(0.0, 0.0, distance))));
    let drive = world.register_system(drive);
    world.run_system(drive).unwrap();
    assert_eq!(world.resource::<ActorAnimCost>().actor_frames, 1, "always sample the first pose");

    for _ in 0..fps {
        world.resource_mut::<Time>().advance_by(Duration::from_secs_f64(1.0 / f64::from(fps)));
        world.run_system(drive).unwrap();
    }
    let cost = world.resource::<ActorAnimCost>();
    assert_eq!(cost.actor_frames + cost.lod_skipped_frames, u64::from(fps) + 1);
    if alerted {
        assert_eq!(cost.lod_combat_sampled_frames, u64::from(fps) + 1);
        assert_eq!(cost.lod_combat_frames, cost.lod_combat_sampled_frames);
    }
    cost.actor_frames - 1
}

#[test]
fn default_off_and_alerted_actors_sample_every_frame() {
    assert_eq!(sampled_frames(ActorAnimationLod::default(), 3000.0, 120, false), 120);
    assert_eq!(sampled_frames(ActorAnimationLod(true), 3000.0, 120, true), 120);
    assert_eq!(sampled_frames(ActorAnimationLod(true), 500.0, 120, false), 120);
}

#[test]
fn opt_in_lod_samples_at_the_same_rate_across_refresh_rates() {
    for fps in [30, 60, 120, 144] {
        assert_eq!(sampled_frames(ActorAnimationLod(true), 1500.0, fps, false), 30, "{fps} FPS");
        assert_eq!(sampled_frames(ActorAnimationLod(true), 3000.0, fps, false), 15, "{fps} FPS");
    }
}
