use super::*;
use crate::blocking::{ActorBlocks, Block};
use crate::phys::NpcBody;
use bevy::camera::{CameraProjection, PerspectiveProjection};
use bevy::ecs::system::SystemState;
use fnv_game::awareness::State as Awareness;

const ID: u32 = 7;
const DT: f32 = 1.0 / 60.0;
const FAR: [f32; 3] = [4000.0, 0.0, 0.0];
const V: [f32; 2] = [60.0, 0.0];

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-6, "{a} vs {b}");
}

fn npc(phys: &mut PhysState, feet: [f32; 3]) -> NpcBody {
    let mut ch = phys
        .world
        .add_character(ID, crate::phys::npc_params(None), feet);
    ch.grounded = true;
    NpcBody {
        prev_feet: ch.feet,
        standing_height: ch.params.height,
        ch,
        velocity: V,
        jump: false,
        sink: 0.0,
        lift: Default::default(),
        sneak_crouch: false,
    }
}

#[test]
fn three_ticks_spend_the_sum_of_their_displacements() {
    let mut cadence = NpcSweepCadence::default();
    assert!(cadence.due(ID, FAR, V, DT, true, false).is_none());
    assert!(cadence
        .due(ID, FAR, [120.0, -60.0], DT, true, false)
        .is_none());
    let step = cadence.due(ID, FAR, [180.0, 0.0], DT, true, false).unwrap();
    close(step.seconds, 0.050);
    close(step.velocity[0] * step.seconds, 6.0);
    close(step.velocity[1] * step.seconds, -1.0);
    assert!(step.split_after.is_none());
    assert!(cadence.pending.is_empty());
}

#[test]
fn promotion_spends_queued_motion_on_the_next_tick_including_when_stopping() {
    for velocity in [[180.0, 0.0], [0.0; 2]] {
        let mut cadence = NpcSweepCadence::default();
        assert!(cadence.due(ID, FAR, V, DT, true, false).is_none());
        let step = cadence
            .due(ID, FAR, velocity, DT, velocity == [0.0; 2], false)
            .unwrap();
        close(step.seconds, DT * 2.0);
        close(step.velocity[0] * step.seconds, (V[0] + velocity[0]) * DT);
        let step = cadence.due(ID, FAR, velocity, DT, false, false).unwrap();
        assert_eq!((step.velocity, step.seconds), (velocity, DT));
        assert!(cadence.pending.is_empty());
    }
}

#[test]
fn promotion_places_a_jump_at_the_current_tick_and_splits_a_rate_overrun() {
    for (dt, jump) in [(DT, true), (2.0 * DT, false)] {
        let mut cadence = NpcSweepCadence::default();
        for _ in 0..2 {
            assert!(cadence.due(ID, FAR, V, DT, true, false).is_none());
        }
        let step = cadence.due(ID, FAR, V, dt, !jump, jump).unwrap();
        close(step.split_after.unwrap(), 2.0 * DT);
        close(step.seconds - step.split_after.unwrap(), dt);
        close(step.velocity[0] * step.seconds, V[0] * (2.0 * DT + dt));
        assert!(cadence.pending.is_empty());
    }
}

#[test]
fn moving_the_feet_discards_the_old_displacement_and_idle_queues_nothing() {
    let mut cadence = NpcSweepCadence::default();
    assert!(cadence.due(ID, FAR, V, DT, true, false).is_none());
    let placed = [4400.0, 0.0, 1.0];
    let step = cadence.due(ID, placed, [0.0; 2], DT, true, false).unwrap();
    assert_eq!((step.velocity, step.seconds), ([0.0; 2], DT));
    assert!(cadence.pending.is_empty());
}

#[test]
fn distance_footing_jump_and_interaction_states_control_deferral() {
    let mut game = crate::script::ScriptState::over_no_plugins()
        .rt
        .unwrap()
        .game;
    let mut npc = npc(&mut PhysState::default(), FAR);
    fn can_defer(game: &fnv_game::Game<'_>, npc: &NpcBody) -> bool {
        NpcSweepView {
            eye: Vec3::ZERO,
            frusta: vec![],
            game,
        }
        .can_defer(ID, npc)
    }
    assert!(can_defer(&game, &npc));
    npc.ch.feet = [3500.0, 0.0, 0.0];
    assert!(!can_defer(&game, &npc));
    npc.ch.feet = FAR;
    npc.jump = true;
    assert!(!can_defer(&game, &npc));
    npc.jump = false;
    npc.ch.grounded = false;
    assert!(!can_defer(&game, &npc));
    npc.ch.grounded = true;
    npc.ch.swimming = true;
    assert!(!can_defer(&game, &npc));
    npc.ch.swimming = false;
    for state in [Awareness::Alert, Awareness::Combat, Awareness::Lost] {
        game.awareness.actors.entry(FormId(ID)).or_default().state = state;
        assert!(!can_defer(&game, &npc), "{state:?}");
    }
    game.awareness.actors.clear();
    game.extra.entry(FormId(ID)).or_default().alerted = true;
    assert!(!can_defer(&game, &npc));
    game.extra.entry(FormId(ID)).or_default().alerted = false;
    game.walk_up_greets.insert(FormId(ID), None);
    assert!(!can_defer(&game, &npc));
    game.walk_up_greets.clear();
    assert!(can_defer(&game, &npc));
}

#[test]
fn active_world_camera_promotes_even_outside_the_player_view() {
    let game = crate::script::ScriptState::over_no_plugins()
        .rt
        .unwrap()
        .game;
    let npc = npc(&mut PhysState::default(), FAR);
    let mut world = World::new();
    let mut system: SystemState<NpcSweepCameras> = SystemState::new(&mut world);
    let projection = PerspectiveProjection {
        far: 10_000.0,
        ..Default::default()
    };
    let main_view = GlobalTransform::IDENTITY;
    world.spawn((
        Camera3d::default(),
        crate::PlayerCamera,
        main_view,
        projection.compute_frustum(&main_view),
    ));
    let scope_view = GlobalTransform::from(Transform::IDENTITY.looking_to(Vec3::X, Vec3::Y));
    let scope = world
        .spawn((
            Camera3d::default(),
            scope_view,
            projection.compute_frustum(&scope_view),
            RenderLayers::layer(1),
        ))
        .id();
    let can_defer = |system: &mut SystemState<NpcSweepCameras>, world: &World| {
        let cameras = system.get(world).unwrap();
        NpcSweepView::from_cameras(&cameras, &game)
            .unwrap()
            .can_defer(ID, &npc)
    };
    let mut cadence = NpcSweepCadence::default();
    assert!(can_defer(&mut system, &world));
    assert!(cadence.due(ID, FAR, V, DT, true, false).is_none());
    world.entity_mut(scope).insert(RenderLayers::layer(0));
    let defer = can_defer(&mut system, &world);
    assert!(!defer);
    let promoted = cadence.due(ID, FAR, V, DT, defer, false).unwrap();
    close(promoted.seconds, 2.0 * DT);
    close(promoted.velocity[0] * promoted.seconds, 2.0);
    world.get_mut::<Camera>(scope).unwrap().is_active = false;
    assert!(can_defer(&mut system, &world));
    world.get_mut::<Camera>(scope).unwrap().is_active = true;
    world.entity_mut(scope).remove::<Frustum>();
    let cameras = system.get(&world).unwrap();
    assert!(NpcSweepView::from_cameras(&cameras, &game).is_none());
}

#[test]
fn skipped_npc_keeps_its_pose_and_due_sweep_clips_the_entire_path_against_actors() {
    let game = crate::script::ScriptState::over_no_plugins()
        .rt
        .unwrap()
        .game;
    let view = NpcSweepView {
        eye: Vec3::ZERO,
        frusta: vec![],
        game: &game,
    };
    let mut phys = PhysState::default();
    let mut npc = npc(&mut phys, FAR);
    npc.prev_feet = [0.0; 3];
    npc.velocity = [1000.0, 0.0];
    let reach = npc.ch.params.radius + 22.0;
    phys.npcs.insert(ID, npc);
    let mut blocks = ActorBlocks::default();
    let mut all = [Block::character(
        ID + 1,
        [FAR[0] + reach + 30.0, 0.0, 0.0],
        22.0,
        120.0,
        false,
    )];
    let mut pushes = Vec::new();
    for _ in 0..2 {
        assert!(phys
            .npc_sweeps
            .steps(&mut phys.npcs, Some(&view), Some(&blocks), DT)[0]
            .is_none());
        assert_eq!(phys.npcs[&ID].prev_feet, FAR);
        assert!(pushes.is_empty());
    }
    let mut steps = phys
        .npc_sweeps
        .steps(&mut phys.npcs, Some(&view), Some(&blocks), DT);
    clip_npc_steps(
        &mut steps,
        &phys.npcs,
        &phys.actor_block_radii,
        &mut blocks,
        &mut all,
        &mut pushes,
    );
    let step = steps[0].unwrap();
    assert!((step.velocity[0] * step.seconds - 30.0).abs() < 0.01);
    assert!(pushes.is_empty());
    assert_eq!(blocks.steps_actor_blocked, 1);
}

#[test]
fn despawn_and_reset_clear_pending_sweeps() {
    let mut phys = PhysState::default();
    let npc = npc(&mut phys, FAR);
    phys.npcs.insert(ID, npc);
    assert!(phys.npc_sweeps.due(ID, FAR, V, DT, true, false).is_none());
    assert!(phys.place_npc(ID, FAR));
    assert!(phys.npc_sweeps.pending.is_empty());

    assert!(phys.npc_sweeps.due(ID, FAR, V, DT, true, false).is_none());
    phys.npcs.remove(&ID);
    assert!(phys
        .npc_sweeps
        .steps(&mut phys.npcs, None, None, DT)
        .is_empty());
    assert!(phys.npc_sweeps.pending.is_empty());

    assert!(phys.npc_sweeps.due(ID, FAR, V, DT, true, false).is_none());
    phys.reset(Space::Exterior);
    assert!(phys.npc_sweeps.pending.is_empty());
}
