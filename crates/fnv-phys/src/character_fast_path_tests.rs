use super::*;
use crate::{PhysParams, RefPose};
use fnv_collide::{CollisionObject, Iso, Motion, Shape};

fn static_box(half_extents: [f32; 3]) -> CollisionObject {
    CollisionObject {
        node: None,
        node_block: 0,
        node_transform: Iso::IDENTITY,
        body_transform: Iso::IDENTITY,
        motion: Motion::Static,
        layer: 1,
        mass: 0.0,
        friction: 0.5,
        restitution: 0.0,
        shape: Shape::Box { half_extents }.into(),
        shell: 0.0,
        material: None,
        wind: false,
    }
}

fn pose(id: u32, position: [f32; 3]) -> RefPose {
    RefPose { form_id: id, position, rotation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], scale: 1.0 }
}

#[test]
fn idle_static_npc_holds_on_fixed_floor_and_breaks_on_input_or_floor_removal() {
    let mut w = PhysWorld::new(PhysParams::default());
    w.add_ref(&pose(10, [0.0, 0.0, -50.0]), &[static_box([500.0, 500.0, 50.0])]);
    let mut npc = w.add_character(1, CharacterParams::default(), [0.0, 0.0, 1.0]);
    npc.hold_when_stuck = true;
    npc.hold_when_idle_static = true;

    // Settle onto the fixed floor.
    let mut last_step = CharacterStep { feet: npc.feet, grounded: false, sliding: false, landed_speed: None, gap: 0.0, swimming: false, touched: Vec::new() };
    for _ in 0..10 {
        last_step = w.move_character(&mut npc, CharacterInput::default());
    }
    assert!(npc.grounded);
    assert!(
        npc.held.as_ref().is_some_and(|h| h.idle_static),
        "stationary grounded NPC enters idle_static hold (feet={:?}, grounded={}, sliding={}, gap={:?}, vel={:?}, vz={}, landing={:?}, perch={:?}, held={:?})",
        npc.feet, npc.grounded, last_step.sliding, npc.ground_gap, npc.velocity, npc.vertical_speed, npc.since_landing, npc.perch_base, npc.held
    );
    assert_eq!(npc.held_steps, 0, "idle_static must not inflate stuck held_steps");

    // Staying idle keeps the hold without incrementing held_steps.
    w.move_character(&mut npc, CharacterInput::default());
    assert!(npc.held.as_ref().is_some_and(|h| h.idle_static));
    assert_eq!(npc.held_steps, 0);

    // Any movement input breaks out immediately and moves the NPC.
    let start_x = npc.feet[0];
    let step = w.move_character(&mut npc, CharacterInput { velocity: [200.0, 0.0], ..Default::default() });
    assert!(step.feet[0] > start_x + 1.0, "movement input must break idle_static immediately");
    assert!(npc.held.is_none());

    // Settle again, then remove the floor: idle_static must break immediately and start falling.
    for _ in 0..10 {
        w.move_character(&mut npc, CharacterInput::default());
    }
    assert!(npc.held.as_ref().is_some_and(|h| h.idle_static));
    w.remove_ref(10);
    let step = w.move_character(&mut npc, CharacterInput::default());
    assert!(!step.grounded, "removing fixed support must break idle_static hold immediately");
}

#[test]
fn player_same_input_hold_releases_immediately_on_turn() {
    let mut w = PhysWorld::new(PhysParams::default());
    // Floor + 90-degree corner at x=30, y=30.
    w.add_ref(&pose(10, [0.0, 0.0, -50.0]), &[static_box([500.0, 500.0, 50.0])]);
    w.add_ref(&pose(11, [80.0, 0.0, 100.0]), &[static_box([50.0, 500.0, 100.0])]);
    w.add_ref(&pose(12, [0.0, 80.0, 100.0]), &[static_box([500.0, 50.0, 100.0])]);
    let mut player = w.add_character(0, CharacterParams::default(), [0.0, 0.0, 1.0]);
    player.hold_when_stuck_same_input = true;

    // Settle onto the floor, then push diagonally into the corner until wedged and held.
    for _ in 0..5 {
        w.move_character(&mut player, CharacterInput::default());
    }
    let mut ever_held = false;
    for _ in 0..30 {
        w.move_character(&mut player, CharacterInput { velocity: [200.0, 200.0], ..Default::default() });
        if player.held.as_ref().is_some_and(|h| !h.idle_static && h.dir.is_some()) {
            ever_held = true;
            break;
        }
    }
    assert!(ever_held, "player wedged into corner should enter same-input hold (feet={:?}, grounded={}, held={:?})", player.feet, player.grounded, player.held);
    let corner_feet = player.feet;
    let held_before = player.held_steps;
    w.move_character(&mut player, CharacterInput { velocity: [200.0, 200.0], ..Default::default() });
    assert_eq!(player.held_steps, held_before + 1, "same direction stays held");

    // Turning away from the corner breaks out immediately on the very next step.
    let step = w.move_character(&mut player, CharacterInput { velocity: [-200.0, -200.0], ..Default::default() });
    assert!(step.feet[0] < corner_feet[0] - 0.5 && step.feet[1] < corner_feet[1] - 0.5, "turning away must break same-input hold immediately");
    assert!(player.held.is_none());
}

#[test]
fn explicit_default_slice_matches_plan_move() {
    let fixture = || {
        let mut w = PhysWorld::new(PhysParams::default());
        w.add_ref(&pose(10, [0.0, 0.0, -50.0]), &[static_box([500.0, 500.0, 50.0])]);
        let c = w.add_character(1, CharacterParams::default(), [0.0, 0.0, 1.0]);
        w.update_queries();
        (w, c)
    };
    let (a, mut baseline) = fixture();
    let (b, mut explicit) = fixture();
    let input = CharacterInput { velocity: [200.0, 50.0], ..Default::default() };
    let (baseline_step, baseline_push) = a.plan_move(&mut baseline, input);
    let (explicit_step, explicit_push) = b.plan_move_for_dt(&mut explicit, input, b.params.dt);
    assert_eq!(baseline_step.feet, explicit_step.feet);
    assert_eq!(baseline_step.grounded, explicit_step.grounded);
    assert_eq!(baseline_step.touched, explicit_step.touched);
    assert_eq!(baseline.velocity, explicit.velocity);
    assert_eq!(baseline.vertical_speed, explicit.vertical_speed);
    assert_eq!(baseline_push.dt, explicit_push.dt);
}

#[test]
fn long_sweep_requires_a_continuous_floor_with_no_obstacle() {
    for wall in [false, true] {
        let mut w = PhysWorld::new(PhysParams::default());
        w.add_ref(&pose(10, [300.0, 300.0, -50.0]), &[static_box([500.0, 500.0, 50.0])]);
        if wall {
            w.add_ref(&pose(11, [335.0, 300.0, 100.0]), &[static_box([1.0, 200.0, 100.0])]);
        }
        let mut c = w.add_character(1, CharacterParams::default(), [300.0, 300.0, 0.5]);
        c.grounded = true;
        w.update_queries();
        let dt = w.params.dt;
        let v = [700.0, 0.0];
        let mut fixed = c.clone();
        let batch = w.plan_walk_batch(&mut c, v, dt * 3.0);
        assert_eq!(batch.is_none(), wall);
        for _ in 0..3 {
            let (step, _) = w.plan_move(&mut fixed, CharacterInput { velocity: v, ..Default::default() });
            assert!(step.grounded);
        }
        if let Some((step, push)) = batch {
            assert!(step.grounded && step.landed_speed.is_none());
            assert_eq!(push.dt, dt * 3.0);
            assert!((c.feet[0] - fixed.feet[0]).abs() < 0.01, "{:?} vs {:?}", c.feet, fixed.feet);
            assert!((c.feet[2] - fixed.feet[2]).abs() < 0.01);
        } else {
            assert_eq!(c.feet, [300.0, 300.0, 0.5]);
            assert!(fixed.feet[0] < 315.0);
        }
    }
}

#[test]
fn flat_terrain_certifies_its_interior_but_not_the_cell_edge() {
    let mut w = PhysWorld::new(PhysParams::default());
    let side = fnv_world::land::SIDE;
    w.add_terrain((0, 0), &vec![0.0; side * side]);
    let mut c = w.add_character(1, CharacterParams::default(), [500.0, 500.0, TERRAIN_SHELL]);
    c.grounded = true;
    w.update_queries();
    let dt = w.params.dt * 3.0;
    let (step, _) = w.plan_walk_batch(&mut c, [600.0, 0.0], dt).expect("continuous flat terrain");
    assert!(step.grounded);
    assert!(step.landed_speed.is_none());
    assert!((step.feet[0] - 530.0).abs() < 0.01);
    c.feet[0] = fnv_world::CELL_SIZE - c.params.radius;
    assert!(!w.can_batch_walk(&c, [600.0, 0.0], dt));
}

#[derive(Clone, Copy, Debug)]
enum Transition {
    Step,
    Slope,
    Ledge,
    Water,
    MovingObstacle,
}

#[test]
fn unsupported_batches_replay_fixed_footing_landings_water_and_moving_obstacles() {
    for scene in [Transition::Step, Transition::Slope, Transition::Ledge, Transition::Water, Transition::MovingObstacle] {
        let run = |attempt_batch| {
            let mut w = PhysWorld::new(PhysParams::default());
            w.add_ref(&pose(10, [0.0, 500.0, -50.0]), &[static_box([800.0, 400.0, 50.0])]);
            let mut start = [-32.0, 500.0, 0.5];
            match scene {
                Transition::Step => {
                    w.add_ref(&pose(11, [160.0, 500.0, -38.0]), &[static_box([140.0, 300.0, 50.0])]);
                }
                Transition::Slope => {
                    let a = -0.25_f32;
                    let (s, c) = a.sin_cos();
                    let mut ramp = pose(11, [100.0, 500.0, 0.0]);
                    ramp.rotation = [c, 0.0, s, 0.0, 1.0, 0.0, -s, 0.0, c];
                    w.add_ref(&ramp, &[static_box([110.0, 200.0, 20.0])]);
                }
                Transition::Ledge => {
                    w.add_ref(&pose(11, [-200.0, 500.0, 20.0]), &[static_box([200.0, 200.0, 44.0])]);
                    start[2] = 64.5;
                }
                Transition::Water => {
                    start[0] = -14.0;
                    w.set_water(crate::WaterArea::Exterior(0, 0), Some(160.0));
                }
                Transition::MovingObstacle => {
                    let mut obstacle = static_box([5.0, 50.0, 50.0]);
                    obstacle.motion = Motion::Keyframed;
                    w.add_ref(&pose(11, [4.0, 500.0, 50.5]), &[obstacle]);
                }
            }
            let mut c = w.add_character(1, CharacterParams::default(), start);
            c.grounded = true;
            let input = CharacterInput { velocity: [450.0, 0.0], ..Default::default() };
            w.update_queries();
            if attempt_batch {
                let dt = w.params.dt * 3.0;
                assert!(w.plan_walk_batch(&mut c, input.velocity, dt).is_none(), "{scene:?}");
                assert_eq!(c.feet, start, "{scene:?}");
            }
            let mut trace = Vec::new();
            for tick in 0..50 {
                if matches!(scene, Transition::MovingObstacle) {
                    let x = 4.0 + (tick as f32 - 3.0).max(0.0) * 3.0;
                    assert!(w.pose_ref_object(&pose(11, [x, 500.0, 50.5]), 0, &Iso::IDENTITY, &Iso::IDENTITY));
                }
                let s = w.move_character(&mut c, input);
                trace.push((s.feet, s.grounded, s.swimming, s.landed_speed, s.touched));
                w.step();
            }
            trace
        };
        let fixed = run(false);
        assert_eq!(fixed, run(true), "{scene:?}");
        match scene {
            Transition::Step | Transition::Slope => assert!(fixed.iter().any(|s| s.0[2] > 4.0), "{scene:?}"),
            Transition::Ledge => {
                assert!(fixed.iter().any(|s| !s.1));
                assert!(fixed.iter().any(|s| s.3.is_some_and(|v| v > 30.0)));
            }
            Transition::Water => assert!(fixed.iter().any(|s| s.2)),
            Transition::MovingObstacle => {
                assert!(fixed[2].0[0] < -12.0);
                assert!(fixed[49].0[0] > fixed[2].0[0] + 10.0);
            }
        }
    }
}

#[test]
fn held_npc_accounts_for_the_explicit_slice() {
    let mut w = PhysWorld::new(PhysParams::default());
    w.add_ref(&pose(10, [0.0, 0.0, -50.0]), &[static_box([500.0, 500.0, 50.0])]);
    let mut c = w.add_character(1, CharacterParams::default(), [0.0, 0.0, 1.0]);
    c.hold_when_idle_static = true;
    for _ in 0..10 {
        w.move_character(&mut c, CharacterInput::default());
        w.step();
    }
    let before = c.held.as_ref().expect("held on the floor").secs;
    let dt = w.params.dt * 3.0;
    let (_, push) = w.plan_move_for_dt(&mut c, CharacterInput::default(), dt);
    assert_eq!(push.dt, dt);
    assert!((c.held.as_ref().expect("still held").secs - before - dt).abs() < 1e-6);
}
