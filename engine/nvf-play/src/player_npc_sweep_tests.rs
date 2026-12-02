use super::*;
use crate::blocking::{ActorBlocks, Block};
use crate::phys::NpcBody;
use bevy::camera::{CameraProjection, PerspectiveProjection, RenderTargetInfo};
use bevy::ecs::system::SystemState;
use fnv_collide::{CollisionObject, Iso, Motion, Shape};
use fnv_game::awareness::State as Awareness;
use std::f32::consts::FRAC_PI_2;

const ID: u32 = 7;
const DT: f32 = 1.0 / 60.0;
const FAR: [f32; 3] = [4500.0, 0.0, 0.5];
const V: [f32; 2] = [60.0, 0.0];
const WINDOW_SIZE: UVec2 = UVec2::splat(600);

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
    let projection = PerspectiveProjection { far: 10_000.0, aspect_ratio: 1.0, ..Default::default() };
    let mut view = Camera { is_active: active, ..default() };
    view.computed.target_info = Some(RenderTargetInfo { physical_size: WINDOW_SIZE, scale_factor: 1.0 });
    let mut camera = app.world_mut().spawn((
        Camera3d::default(), view, transform, global,
        projection.compute_frustum(&global), Projection::Perspective(projection),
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
        .configure_sets(Update, (PlaySet::Physics, PlaySet::Sync).chain())
        .add_systems(Update, (step, crate::control::place_camera).chain().in_set(PlaySet::Physics))
        .add_systems(Update, npc_sweep_promotion());
    app.world_mut().spawn((Window { resolution: bevy::window::WindowResolution::new(WINDOW_SIZE.x, WINDOW_SIZE.y), ..default() }, PrimaryWindow));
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

fn drawn_actor(app: &mut App) -> Entity {
    let actor = app.world_mut().spawn(Transform::from_translation(Vec3::from_array(FAR))).id();
    app.add_systems(Update, (move |phys: Res<PhysState>, mut transforms: Query<&mut Transform>| {
        transforms.get_mut(actor).unwrap().translation = Vec3::from_array(phys.npc_drawn_feet(ID).unwrap());
    }).after(NpcSweepPromotion));
    actor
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
fn env_off_switch_keeps_eligible_npc_at_fixed_cadence() {
    // Set the process environment before the child starts, without mutating it
    // while other tests and Bevy workers are running.
    if std::env::var(NO_OFFSCREEN_NPC_SWEEP_BATCH).as_deref() != Ok("1") {
        let module = module_path!().split_once("::").unwrap().1;
        let test = format!("{module}::env_off_switch_keeps_eligible_npc_at_fixed_cadence");
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test, "--nocapture"])
            .env(NO_OFFSCREEN_NPC_SWEEP_BATCH, "1")
            .output().unwrap();
        let output = String::from_utf8_lossy(&result.stdout);
        assert!(result.status.success() && output.contains("1 passed"),
            "{output}\n{}", String::from_utf8_lossy(&result.stderr));
        return;
    }
    let mut app = physics_app();
    assert!(!physics(&app).npc_sweeps.enabled);
    for tick in 1..=3 {
        advance(&mut app, DT);
        assert_walked(&app, tick as f32);
    }
}

#[test]
fn certified_fixed_vs_batched_pose_and_arrival() {
    for (surface, z) in [("box", 0.5), ("terrain", fnv_phys::TERRAIN_SHELL)] {
        let start = Vec3::new(FAR[0], 500.0, z);
        let mut world = fnv_phys::PhysWorld::new(fnv_phys::PhysParams::default());
        if surface == "terrain" {
            let side = fnv_world::land::SIDE;
            world.add_terrain((1, 0), &vec![0.0; side * side]);
        } else {
            add_box(&mut world, 100, [start.x, start.y, -50.0], [1000.0, 1000.0, 50.0]);
        }
        let mut actor = world.add_character(ID, crate::phys::npc_params(None), start.to_array());
        actor.grounded = true;
        world.update_queries();

        let mut max_boundary = 0.0f32;
        let mut max_between = 0.0f32;
        let mm = |units| units * 1000.0 / world.params.units_per_metre;
        for velocity in [Vec2::new(77.0, 0.0), Vec2::new(77.0, 13.0), Vec2::new(120.0, -45.0)] {
            // Start each trial from the same grounded pose. The certification only
            // covers this interval, and every trial must pass it.
            let mut fixed = actor.clone();
            let mut batched = actor.clone();
            let (batch, _) = world.plan_walk_batch(&mut batched, velocity.to_array(), NPC_SWEEP_SECONDS)
                .expect("the 50 ms walk must have certified support");
            let input = CharacterInput { velocity: velocity.to_array(), ..Default::default() };
            for tick in 1..=3 {
                let (plan, _) = world.plan_fixed_slice(&mut fixed, input, DT);
                assert!(plan.grounded);
                if tick < 3 {
                    max_between = max_between.max(start.distance(Vec3::from_array(plan.feet)));
                }
            }
            assert!(batch.grounded);
            let goal = start + (velocity * NPC_SWEEP_SECONDS).extend(0.0);
            let fixed_feet = Vec3::from_array(fixed.feet);
            let batch_feet = Vec3::from_array(batch.feet);
            let delta = fixed_feet.distance(batch_feet);
            let fixed_arrival = fixed_feet.distance(goal);
            let batch_arrival = batch_feet.distance(goal);
            max_boundary = max_boundary.max(delta);
            println!("{surface} velocity={velocity:?}: fixed={fixed_feet:?} batch={batch_feet:?} goal={goal:?} \
                final_delta_units={delta:.9} fixed_arrival_units={fixed_arrival:.9} batch_arrival_units={batch_arrival:.9}");
            let initial_distance = start.distance(goal);
            assert!(fixed_arrival < initial_distance, "{surface} fixed walk {velocity}");
            assert!(batch_arrival < initial_distance, "{surface} batched walk {velocity}");
        }
        println!("{surface}: max_boundary_units={max_boundary:.9} max_boundary_mm={:.9} \
            max_between_units={max_between:.9} max_between_mm={:.9}", mm(max_boundary), mm(max_between));
    }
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
fn a_turn_flushes_feet_and_actor_pose_on_the_first_visible_frame_without_a_fixed_tick() {
    let mut app = physics_app();
    let actor = drawn_actor(&mut app);
    advance(&mut app, DT);
    assert!(physics(&app).npc_sweeps.pending.contains_key(&ID));
    assert_eq!(app.world().get::<Transform>(actor).unwrap().translation.x, FAR[0]);

    let steps = physics(&app).world.steps();
    app.world_mut().resource_mut::<Player>().heading = FRAC_PI_2;
    advance(&mut app, 0.0);

    assert_walked(&app, 1.0);
    assert_eq!(physics(&app).world.steps(), steps);
    let drawn = app.world().get::<Transform>(actor).unwrap().translation;
    assert_eq!(drawn.to_array(), physics(&app).npc_drawn_feet(ID).unwrap());
    assert_eq!(drawn.x, physics(&app).npcs[&ID].ch.feet[0]);
}

#[test]
fn a_secondary_view_activating_in_sync_promotes_without_a_fixed_tick() {
    let mut app = physics_app();
    let scope = camera(&mut app, space::look_rotation(FRAC_PI_2, 0.0), false, false);
    app.add_systems(Update, (move |mut cameras: Query<&mut Camera>, mut frame: Local<u8>| {
        *frame += 1;
        if *frame == 2 {
            cameras.get_mut(scope).unwrap().is_active = true;
        }
    }).in_set(PlaySet::Sync));
    advance(&mut app, DT);
    assert!(physics(&app).npc_sweeps.pending.contains_key(&ID));
    let steps = physics(&app).world.steps();
    advance(&mut app, 0.0);
    assert_walked(&app, 1.0);
    assert_eq!(physics(&app).world.steps(), steps);
}

#[test]
fn a_wider_window_flushes_the_first_visible_pose_without_a_fixed_tick() {
    use bevy::render::{camera::camera_system, texture::ManualTextureViews};
    use bevy::window::{WindowCreated, WindowResized, WindowScaleFactorChanged};

    let mut app = physics_app();
    let actor = drawn_actor(&mut app);
    app.add_message::<WindowResized>()
        .add_message::<WindowCreated>()
        .add_message::<WindowScaleFactorChanged>()
        .add_message::<AssetEvent<Image>>()
        .init_resource::<Assets<Image>>()
        .init_resource::<ManualTextureViews>()
        .add_systems(PostUpdate, camera_system);
    let heading = 45.0f32.to_radians();
    let world = app.world_mut();
    world.resource_mut::<Player>().heading = heading;
    let window = world.query_filtered::<Entity, With<PrimaryWindow>>().single(world).unwrap();
    let camera = world.query_filtered::<Entity, With<crate::PlayerCamera>>().single(world).unwrap();
    let pose = Transform::from_rotation(space::look_rotation(heading, 0.0)).with_translation(Vec3::Y * 120.0);
    world.entity_mut(camera).insert((pose, GlobalTransform::from(pose)));

    advance(&mut app, DT);
    assert!(physics(&app).npc_sweeps.pending.contains_key(&ID));
    assert_eq!(app.world().get::<Transform>(actor).unwrap().translation.x, FAR[0]);
    let steps = physics(&app).world.steps();
    let world = app.world_mut();
    world.get_mut::<Window>(window).unwrap().resolution.set_physical_resolution(1800, 600);
    world.write_message(WindowResized { window, width: 1800.0, height: 600.0 });

    advance(&mut app, 0.0);

    let Some(Projection::Perspective(projection)) = app.world().get::<Projection>(camera) else { panic!("perspective camera") };
    assert_eq!(projection.aspect_ratio, 3.0);
    let frustum = projection.compute_frustum(&GlobalTransform::from(*app.world().get::<Transform>(camera).unwrap()));
    let feet = physics(&app).npcs[&ID].ch.feet;
    assert!(frustum.intersects_sphere(&Sphere { center: space::to_bevy(feet).into(), radius: 1.0 }, true));
    assert_eq!(physics(&app).world.steps(), steps);
    assert_walked(&app, 1.0);
    assert_eq!(app.world().get::<Transform>(actor).unwrap().translation.to_array(), feet);
}

#[test]
fn releasing_aim_zoom_keeps_actors_inside_the_base_fov_at_full_rate() {
    use crate::aim_zoom::{AimZoom, AimZoomPlugin, ZOOM_SECONDS};

    let mut app = physics_app();
    let actor = drawn_actor(&mut app);
    app.add_plugins(AimZoomPlugin).init_resource::<crate::combat::WeaponAnim>();
    let mut time = Time::<Real>::default();
    time.advance_by(std::time::Duration::from_secs_f32(ZOOM_SECONDS));
    app.insert_resource(time);

    let base = FRAC_PI_2;
    let sight = 20.0f32.to_radians();
    let heading = 60.0f32.to_radians();
    app.insert_resource(AimZoom::down_the_sights(base, sight));
    app.world_mut().resource_mut::<Player>().heading = heading;
    let world = app.world_mut();
    let camera = world.query_filtered::<Entity, With<crate::PlayerCamera>>().single(world).unwrap();
    let pose = Transform::from_rotation(space::look_rotation(heading, 0.0)).with_translation(Vec3::Y * 120.0);
    let global = GlobalTransform::from(pose);
    let projection = PerspectiveProjection { fov: sight, aspect_ratio: 1.0, far: 10_000.0, ..default() };
    let zoomed = projection.compute_frustum(&global);
    let unzoomed = PerspectiveProjection { fov: base, ..projection.clone() }.compute_frustum(&global);
    let body = &world.resource::<PhysState>().npcs[&ID].ch;
    let bounds = Sphere {
        center: (space::to_bevy(FAR) + Vec3::Y * (body.params.height * 0.5)).into(),
        radius: body.params.height.max(body.params.radius) + 256.0,
    };
    assert!(!zoomed.intersects_sphere(&bounds, true));
    assert!(unzoomed.intersects_sphere(&bounds, true));
    world.entity_mut(camera).insert((pose, global, zoomed, Projection::Perspective(projection)));
    // Start at the batch boundary with two earned ticks still pending.
    for _ in 0..2 {
        assert!(world.resource_mut::<PhysState>().npc_sweeps.due(ID, FAR, V, DT, true, false).is_none());
    }

    advance(&mut app, DT * 1.5);

    assert_eq!(app.world().resource::<AimZoom>().blend, 0.0);
    assert!(matches!(app.world().get::<Projection>(camera), Some(Projection::Perspective(p)) if p.fov == base));
    assert_walked(&app, 3.0);
    let npc = &physics(&app).npcs[&ID];
    assert!((npc.prev_feet[0] - FAR[0] - 2.0).abs() < 0.01, "queued ticks must be replayed before the current tick");
    let drawn = app.world().get::<Transform>(actor).unwrap().translation;
    assert!((drawn.x - FAR[0] - 2.5).abs() < 0.01, "first unzoomed pose: {drawn:?}");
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
    let mut system: SystemState<NpcSweepViews> = SystemState::new(app.world_mut());
    let mut n = npc(&mut PhysState::default());
    let projection = PerspectiveProjection { far: 10_000.0, fov: FRAC_PI_2, aspect_ratio: 1.0, ..Default::default() };
    let pose = GlobalTransform::IDENTITY;
    let frustum = projection.compute_frustum(&pose);
    n.ch.feet = [4200.0, 4000.0, 0.0];
    let center = (space::to_bevy(n.ch.feet) + Vec3::Y * (n.ch.params.height * 0.5)).into();
    assert!(!frustum.intersects_sphere(&Sphere { center, radius: n.ch.params.radius }, true));
    let world = app.world_mut();
    let entity = world.query_filtered::<Entity, With<crate::PlayerCamera>>().single(world).unwrap();
    world.entity_mut(entity).insert((Transform::IDENTITY, Projection::Perspective(projection)));
    let game = crate::script::ScriptState::over_no_plugins().rt.unwrap().game;
    let cameras = system.get(app.world()).unwrap();
    let view = NpcSweepView::current(&cameras, &game);
    assert!(!view.can_defer(ID, &n));
    n.ch.feet[0] += 1200.0;
    assert!(view.can_defer(ID, &n));
}

#[test]
fn distance_footing_jump_and_awareness_control_deferral() {
    let mut game = crate::script::ScriptState::over_no_plugins().rt.unwrap().game;
    let mut n = npc(&mut PhysState::default());
    fn can_defer(game: &fnv_game::Game<'_>, npc: &NpcBody) -> bool {
        let frustum = PerspectiveProjection { far: 10_000.0, ..default() }.compute_frustum(&GlobalTransform::IDENTITY);
        NpcSweepView { view: Some((Vec3::ZERO, frustum)), game }.can_defer(ID, npc)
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
