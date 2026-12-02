use super::*;
use bevy::camera::RenderTargetInfo;
use bevy::window::{PrimaryWindow, WindowResolution};
use nvf_play::phys::{NpcBody, PhysState, npc_params};
use nvf_play::player::npc_sweep_fixtures::{install_promotion, queue_tick};
use nvf_play::tiles::modern_minimap::{ROOT, fixtures};
use nvf_play::{PlaySet, PlayState, PlayerCamera, script::ScriptState, tiles::runtime_images::RuntimeImages};

#[test]
fn a_new_minimap_request_flushes_npc_feet_before_the_first_capture() {
    const ID: u32 = 7;
    const FEET: [f32; 3] = [4500.0, 0.0, 0.5];
    let mut script = ScriptState::over_plugins(&[]);
    script.rt.as_mut().unwrap().game.ui_tree = fixtures::window("0", [4000.0, 0.0]);

    let mut phys = PhysState::default();
    phys.world.params.dt = 1.0 / 60.0;
    let mut ch = phys.world.add_character(ID, npc_params(None), FEET);
    ch.grounded = true;
    phys.npcs.insert(ID, NpcBody {
        standing_height: ch.params.height, ch, prev_feet: FEET, velocity: [60.0, 0.0],
        jump: false, sink: 0.0, lift: Default::default(), sneak_crouch: false,
    });
    let mut app = App::new();
    app.add_plugins(MinimapRenderPlugin)
        .init_resource::<Assets<Image>>()
        .init_resource::<RuntimeImages>()
        .insert_resource(State::new(PlayState::Playing))
        .insert_resource(script)
        .insert_resource(phys);
    install_promotion(&mut app);
    let world = app.world_mut();
    let actor = world.spawn(Transform::from_translation(nvf_play::space::to_bevy(FEET))).id();
    world.spawn((Window { resolution: WindowResolution::new(600, 600), ..default() }, PrimaryWindow));
    let mut camera = Camera::default();
    camera.computed.target_info = Some(RenderTargetInfo { physical_size: UVec2::splat(600), scale_factor: 1.0 });
    world.spawn((PlayerCamera, Camera3d::default(), camera,
        Projection::Perspective(PerspectiveProjection { aspect_ratio: 1.0, ..default() })));
    app.add_systems(Update, (move |phys: Res<PhysState>, mut transforms: Query<&mut Transform>| {
        // Read the same interpolated feet as the resident pose writer.
        transforms.get_mut(actor).unwrap().translation = nvf_play::space::to_bevy(phys.npc_drawn_feet(ID).unwrap());
    }).after(NpcSweepPromotion));
    app.update();
    let world = app.world_mut();
    let minimap = world.query_filtered::<Entity, With<MinimapCamera>>().single(world).unwrap();
    assert!(!world.get::<Camera>(minimap).unwrap().is_active);
    queue_tick(&mut world.resource_mut::<PhysState>(), ID, [60.0, 0.0]);
    app.update();
    assert!(!app.world().get::<Camera>(minimap).unwrap().is_active);
    assert_eq!(app.world().get::<Transform>(actor).unwrap().translation.x, FEET[0]);

    app.add_systems(Update, (|mut script: ResMut<ScriptState>| {
        let ui = &mut script.rt.as_mut().unwrap().game.ui_tree;
        ui.set_float(&format!("{ROOT}/_Render"), 1.0);
        ui.update();
    }).in_set(PlaySet::Sync));
    app.update();

    let world = app.world();
    let phys = world.resource::<PhysState>();
    assert_eq!(phys.world.steps(), 0);
    assert!((phys.npcs[&ID].ch.feet[0] - FEET[0] - 1.0).abs() < 0.01);
    assert_eq!(world.get::<Transform>(actor).unwrap().translation, nvf_play::space::to_bevy(phys.npcs[&ID].ch.feet));
    assert!(world.get::<Camera>(minimap).unwrap().is_active);
    assert_eq!(world.get::<Transform>(minimap).unwrap().translation.x, 4000.0);
}
