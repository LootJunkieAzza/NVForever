use super::*;
use crate::blocking::{ActorBlocks, Block};
use crate::phys::NpcBody;
use bevy::camera::{CameraProjection, PerspectiveProjection};
use bevy::ecs::system::SystemState;
use fnv_collide::{CollisionObject, Iso, Motion, Shape};
use fnv_game::awareness::State as Awareness;
use std::f32::consts::FRAC_PI_2;

const ID: u32 = 7;
const DT: f32 = 1.0 / 60.0;
const FAR: [f32; 3] = [4500.0, 0.0, 0.5];
const V: [f32; 2] = [60.0, 0.0];

fn npc(phys: &mut PhysState) -> NpcBody {
    let mut ch = phys.world.add_character(ID, crate::phys::npc_params(None), FAR);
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

fn add_box(world: &mut fnv_phys::PhysWorld, id: u32, at: [f32; 3], half: [f32; 3]) {
    world.add_ref(&fnv_phys::RefPose {
        form_id: id, position: at, rotation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], scale: 1.0,
    }, &[CollisionObject {
        node: None, node_block: 0, node_transform: Iso::IDENTITY, body_transform: Iso::IDENTITY,
        motion: Motion::Static, layer: 1, mass: 0.0, friction: 0.5, restitution: 0.0,
        shape: Shape::Box { half_extents: half }.into(), shell: 0.0, material: None, wind: false,
    }]);
}

fn camera(app: &mut App, rot: Quat, active: bool, primary: bool) -> Entity {
    let transform = Transform::from_rotation(rot).with_translation(Vec3::Y * 120.0);
    let global = GlobalTransform::from(transform);
    let projection = PerspectiveProjection { far: 10_000.0, ..Default::default() };
    let mut camera = app.world_mut().spawn((
        Camera3d::default(), Camera { is_active: active, ..default() }, transform, global,
        projection.compute_frustum(&global),
    ));
    if primary {
        camera.insert(crate::PlayerCamera);
    }
    camera.id()
}

fn physics_app() -> App {
    let mut app = App::new();
    let mut p = PhysState::default();
    p.world.params.dt = DT;
    p.player = Some(p.world.add_character(0, fnv_phys::CharacterParams::default(), [0.0; 3]));
    add_box(&mut p.world, 100, [FAR[0], 0.0, -50.0], [1000.0, 1000.0, 50.0]);
    let body = npc(&mut p);
    p.npcs.insert(ID, body);
    app.insert_resource(State::new(PlayState::Playing))
        .insert_resource(crate::script_draw::tests::play_over(&[]))
        .insert_resource(crate::script::ScriptState::over_no_plugins())
        .insert_resource(MoveSpeeds { walk: 77.0, run: 308.0 })
        .insert_resource(Player { heading: 0.0, pitch: 0.0, eye_height: 120.0, feet: [0.0; 3], body_eye: None, body_view: None, placed: None })
        .insert_resource(p)
        .insert_resource(NoClip(true))
        .init_resource::<Time>()
        .init_resource::<PlayerControl>()
        .init_resource::<crate::control::BodyView>()
        .init_resource::<MoveIntent>()
        .init_resource::<Status>()
        .init_resource::<crate::furniture::PlayerSeat>()
        .init_resource::<Lunge>()
        .init_resource::<ActorBlocks>()
        .init_resource::<crate::inertia::MovementInertia>()
        .add_message::<crate::rumble::Landed>()
        .add_message::<crate::falls::Fell>()
        .add_systems(Update, (step, crate::control::place_camera).chain())
        .add_systems(Last, promote_visible_npc_sweeps);
    camera(&mut app, Quat::IDENTITY, true, true);
    app
}

fn advance(app: &mut App, dt: f32) {
    app.world_mut().resource_mut::<Time>().advance_by(std::time::Duration::from_secs_f32(dt));
    app.update();
}

fn physics(app: &App) -> &PhysState {
    app.world().resource::<PhysState>()
}

fn displacement(app: &App) -> f32 {
    physics(app).npcs[&ID].ch.feet[0] - FAR[0]
}

fn assert_walked(app: &App, units: f32) {
    assert!((displacement(app) - units).abs() < 0.01, "feet: {:?}", physics(app).npcs[&ID].ch.feet);
    assert!(physics(app).npc_sweeps.pending.is_empty());
}

#[test]
fn uniform_dry_static_walk_combines_three_ticks() {
    let mut app = physics_app();
    for _ in 0..2 {
        advance(&mut app, DT);
        assert_eq!(displacement(&app), 0.0);
        assert_eq!(physics(&app).npcs[&ID].prev_feet, FAR);
        assert!(physics(&app).npc_sweeps.pending.contains_key(&ID));
    }
    advance(&mut app, DT);
    assert_walked(&app, 3.0);
}

#[test]
fn camera_turn_from_input_promotes_before_place_camera_on_the_same_frame() {
    let mut app = physics_app();
    app.add_systems(Update, (|mut player: ResMut<Player>, mut frame: Local<u8>| {
        *frame += 1;
        if *frame == 2 {
            player.heading = FRAC_PI_2;
        }
    }).before(step));
    app.add_systems(Update, (|phys: Res<PhysState>, mut frame: Local<u8>| {
        *frame += 1;
        if *frame == 2 {
            assert!(phys.npc_sweeps.pending.is_empty());
            assert!(phys.npcs[&ID].ch.feet[0] > FAR[0] + 1.99);
        }
    }).after(step).before(crate::control::place_camera));
    advance(&mut app, DT);
    assert!(physics(&app).npc_sweeps.pending.contains_key(&ID));
    advance(&mut app, DT);
    assert_walked(&app, 2.0);
}

#[test]
fn newly_active_world_camera_promotes_even_with_a_stale_frustum() {
    let mut app = physics_app();
    // Old frustum still points north. The same-frame camera writer aims east.
    let scope = camera(&mut app, Quat::IDENTITY, false, false);
    app.add_systems(Update, (move |mut cams: Query<(&mut Camera, &mut Transform)>, mut frame: Local<u8>| {
        *frame += 1;
        if *frame == 2 {
            let (mut camera, mut pose) = cams.get_mut(scope).unwrap();
            camera.is_active = true;
            pose.rotation = space::look_rotation(FRAC_PI_2, 0.0);
        }
    }).before(step));
    advance(&mut app, DT);
    assert!(physics(&app).npc_sweeps.pending.contains_key(&ID));
    advance(&mut app, DT);
    assert_walked(&app, 2.0);
}

#[test]
fn late_camera_activation_promotes_on_a_frame_with_no_fixed_tick() {
    let mut app = physics_app();
    let scope = camera(&mut app, space::look_rotation(FRAC_PI_2, 0.0), false, false);
    app.add_systems(PostUpdate, move |mut cameras: Query<&mut Camera>, mut frame: Local<u8>| {
        *frame += 1;
        if *frame == 2 {
            cameras.get_mut(scope).unwrap().is_active = true;
        }
    });
    advance(&mut app, DT);
    assert!(physics(&app).npc_sweeps.pending.contains_key(&ID));
    let steps = physics(&app).world.steps();
    advance(&mut app, 0.0);
    assert_walked(&app, 1.0);
    assert_eq!(physics(&app).world.steps(), steps);
}

#[test]
fn reversal_uses_the_current_velocity_for_the_jump_after_two_queued_ticks() {
    let mut app = physics_app();
    for _ in 0..2 {
        advance(&mut app, DT);
    }
    assert_eq!(physics(&app).npc_sweeps.pending[&ID].ticks.len(), 2);
    {
        let mut p = app.world_mut().resource_mut::<PhysState>();
        let npc = p.npcs.get_mut(&ID).unwrap();
        npc.ch.params.air_control = false;
        npc.velocity = [-180.0, 0.0];
        npc.jump = true;
    }
    advance(&mut app, DT);
    assert_walked(&app, -1.0);
    let ch = &physics(&app).npcs[&ID].ch;
    assert!(!ch.grounded && ch.vertical_speed > 0.0);
    assert!((ch.velocity[0] + 180.0).abs() < 0.1, "take-off velocity: {:?}", ch.velocity);
}

#[test]
fn queued_motion_changes_the_feet_used_to_clip_the_current_tick() {
    let mut app = physics_app();
    app.world_mut().resource_mut::<PhysState>().npcs.get_mut(&ID).unwrap().velocity = [600.0, 0.0];
    for _ in 0..2 {
        advance(&mut app, DT);
    }
    assert_eq!(physics(&app).npc_sweeps.pending[&ID].ticks.len(), 2);
    let radius = crate::blocking::walking_radius(physics(&app).npcs[&ID].ch.params.radius, None);
    // The queued eastward ticks reach the block's X. Only then is it directly
    // in front of the northward jump, which has four units of clearance.
    app.world_mut().resource_mut::<ActorBlocks>().list.push(Block::character(
        ID + 1, [FAR[0] + 20.0, radius + 22.0 + 4.0, 0.0], 22.0, 120.0, false,
    ));
    {
        let mut p = app.world_mut().resource_mut::<PhysState>();
        let npc = p.npcs.get_mut(&ID).unwrap();
        npc.ch.params.air_control = false;
        npc.velocity = [0.0, 600.0];
        npc.jump = true;
    }
    advance(&mut app, DT);
    assert_walked(&app, 20.0);
    assert!((physics(&app).npcs[&ID].ch.feet[1] - 4.0).abs() < 0.01);
    assert_eq!(app.world().resource::<ActorBlocks>().steps_actor_blocked, 1);
}

#[test]
fn imposed_stop_cancels_a_queued_walk_and_ordinary_rest_flushes_it() {
    for hard_stop in [false, true] {
        let mut app = physics_app();
        advance(&mut app, DT);
        assert!(physics(&app).npc_sweeps.pending.contains_key(&ID));
        {
            let mut p = app.world_mut().resource_mut::<PhysState>();
            if hard_stop {
                assert_eq!(p.stop_npc(ID), V[0]);
            } else {
                p.npcs.get_mut(&ID).unwrap().velocity = [0.0; 2];
            }
        }
        advance(&mut app, DT);
        assert_walked(&app, if hard_stop { 0.0 } else { 1.0 });
    }
}

#[test]
fn conversation_speaker_and_listener_hard_stop_unless_the_package_allows_movement() {
    for (speaker, moves) in [(true, false), (false, false), (true, true)] {
        let mut app = physics_app();
        advance(&mut app, DT);
        assert!(physics(&app).npc_sweeps.pending.contains_key(&ID));
        {
            let mut script = app.world_mut().resource_mut::<crate::script::ScriptState>();
            let game = &mut script.rt.as_mut().unwrap().game;
            let (from, to) = if speaker { (ID, ID + 1) } else { (ID + 1, ID) };
            game.speech.push(fnv_game::game::Speech {
                speaker: FormId(from), target: Some(FormId(to)), topic: FormId(0), info: FormId(0),
                remaining: 1.0, say_to: false, greeting: false, farewell: false, conversation: Some(1),
                earlier_topics: vec![], hello: false, look: Default::default(), response: 0,
                force_subtitles: false, two_d: false, end_ran: false, remote: false, leads_on: false, through: None,
            });
            if moves {
                game.moving_talkers.insert(FormId(ID));
            }
        }
        advance(&mut app, DT);
        assert_walked(&app, if moves { 2.0 } else { 0.0 });
    }
}

#[test]
fn attacks_and_carries_independently_promote_a_pending_walk() {
    for carried in [false, true] {
        let mut app = physics_app();
        advance(&mut app, DT);
        {
            assert!(physics(&app).npc_sweeps.pending.contains_key(&ID));
            let mut blocks = app.world_mut().resource_mut::<ActorBlocks>();
            if carried { &mut blocks.carried } else { &mut blocks.attacking }.insert(ID);
        }
        advance(&mut app, DT);
        assert_walked(&app, 2.0);
    }
}

#[test]
fn padded_frustum_protects_feet_outside_the_visible_edge() {
    let mut app = physics_app();
    let entity = camera(&mut app, Quat::IDENTITY, true, false);
    let mut system: SystemState<NpcSweepCameras> = SystemState::new(app.world_mut());
    let mut n = npc(&mut PhysState::default());
    let projection = PerspectiveProjection { far: 10_000.0, fov: FRAC_PI_2, aspect_ratio: 1.0, ..Default::default() };
    let pose = GlobalTransform::IDENTITY;
    let frustum = projection.compute_frustum(&pose);
    n.ch.feet = [4200.0, 4000.0, 0.0];
    let center = (space::to_bevy(n.ch.feet) + Vec3::Y * (n.ch.params.height * 0.5)).into();
    assert!(!frustum.intersects_sphere(&Sphere { center, radius: n.ch.params.radius }, true));
    app.world_mut().entity_mut(entity).insert(frustum);
    let game = crate::script::ScriptState::over_no_plugins().rt.unwrap().game;
    let cameras = system.get(app.world()).unwrap();
    let view = NpcSweepView::rendered(&cameras, &game);
    assert!(!view.can_defer(ID, &n));
    n.ch.feet[0] += 1200.0;
    assert!(view.can_defer(ID, &n));
}

#[test]
fn distance_footing_jump_and_awareness_control_deferral() {
    let mut game = crate::script::ScriptState::over_no_plugins().rt.unwrap().game;
    let mut n = npc(&mut PhysState::default());
    fn can_defer(game: &fnv_game::Game<'_>, npc: &NpcBody) -> bool {
        NpcSweepView { eye: Some(Vec3::ZERO), frusta: vec![], game }.can_defer(ID, npc)
    }
    assert!(can_defer(&game, &n));
    n.ch.feet[0] = 3500.0;
    n.ch.feet[2] = 0.0;
    assert!(!can_defer(&game, &n));
    n.ch.feet = FAR;
    n.jump = true;
    assert!(!can_defer(&game, &n));
    n.jump = false;
    n.ch.grounded = false;
    assert!(!can_defer(&game, &n));
    n.ch.grounded = true;
    n.ch.swimming = true;
    assert!(!can_defer(&game, &n));
    n.ch.swimming = false;
    for state in [Awareness::Alert, Awareness::Combat, Awareness::Lost] {
        game.awareness.actors.entry(FormId(ID)).or_default().state = state;
        assert!(!can_defer(&game, &n), "{state:?}");
    }
    game.awareness.actors.clear();
    game.extra.entry(FormId(ID)).or_default().alerted = true;
    assert!(!can_defer(&game, &n));
    game.extra.entry(FormId(ID)).or_default().alerted = false;
    game.walk_up_greets.insert(FormId(ID), None);
    assert!(!can_defer(&game, &n));
    game.walk_up_greets.clear();
    assert!(can_defer(&game, &n));
}

#[test]
fn rate_change_keeps_each_original_interval_and_displacement() {
    let mut cadence = NpcSweepCadence::default();
    for _ in 0..2 {
        assert!(cadence.due(ID, FAR, V, DT, true, false).is_none());
    }
    let step = cadence.due(ID, FAR, [-120.0, 0.0], DT * 2.0, true, false).unwrap();
    assert!(step.batch_seconds.is_none());
    assert_eq!(step.queued.len(), 2);
    for tick in step.queued {
        assert_eq!((tick.velocity, tick.seconds), (V, DT));
    }
    assert_eq!((step.current.velocity, step.current.seconds), ([-120.0, 0.0], DT * 2.0));
}

#[test]
fn placement_despawn_and_reset_clear_pending_sweeps() {
    let mut app = physics_app();
    let mut p = app.world_mut().resource_mut::<PhysState>();
    for reason in 0..3 {
        assert!(p.npc_sweeps.due(ID, FAR, V, DT, true, false).is_none());
        match reason {
            0 => assert!(p.place_npc(ID, FAR)),
            1 => p.remove_npc(ID),
            _ => p.reset(Space::Exterior),
        }
        assert!(p.npc_sweeps.pending.is_empty());
    }
}
