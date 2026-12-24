//! Code Mods 0.4 root motion through the player's step (`codemod_p4a::RootMotionOverride`).

use super::{step, Lunge, MoveIntent, MoveSpeeds, NoClip, Player, Status};
use crate::codemod_p4a::RootMotionOverride;
use crate::phys::PhysState;
use bevy::prelude::*;
use std::time::Duration;

const NPC: u32 = 0x801;

/// A flat exterior cell with the player standing in it, stepped by `player::step`.
fn walk_scene(root_motion: Option<[f32; 2]>) -> App {
    walk_scene_with(RootMotionOverride {
        player: root_motion,
        ..Default::default()
    })
}

fn walk_scene_with(root_motion: RootMotionOverride) -> App {
    use crate::phys::{cells::PhysCell, LoadedCell};
    let mut phys = PhysState::default();
    phys.cells.insert(
        PhysCell::Exterior(0, 0),
        LoadedCell {
            refs: Vec::new(),
            surface: None,
        },
    );
    phys.world
        .add_terrain((0, 0), &vec![0.0; fnv_world::land::SIDE.pow(2)]);
    let feet = phys.arrive_player([2048.0, 2048.0, 0.0]).feet;
    assert!(phys.add_npc(NPC, [1024.0, 1024.0, 0.0]));
    let player = Player {
        heading: 0.0,
        pitch: 0.0,
        eye_height: 120.0,
        feet,
        body_eye: None,
        body_view: None,
        placed: None,
    };
    let mut app = App::new();
    app.insert_resource(State::new(crate::PlayState::Playing))
        .insert_resource(crate::script_draw::tests::play_over(&[]))
        .insert_resource(MoveSpeeds {
            walk: 77.0,
            run: 308.0,
        })
        .insert_resource(player)
        .insert_resource(phys)
        .insert_resource(root_motion)
        .init_resource::<Time>()
        .init_resource::<MoveIntent>()
        .init_resource::<Status>()
        .init_resource::<crate::furniture::PlayerSeat>()
        .init_resource::<NoClip>()
        .init_resource::<Lunge>()
        .init_resource::<crate::inertia::MovementInertia>()
        .add_message::<crate::rumble::Landed>()
        .add_message::<crate::falls::Fell>()
        .add_message::<super::jump_event::JumpStarted>()
        .add_systems(Update, step);
    app
}

fn walk(app: &mut App, ticks: usize) -> [f32; 3] {
    for _ in 0..ticks {
        let dt = app.world().resource::<PhysState>().world.params.dt;
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(dt));
        app.update();
    }
    app.world()
        .resource::<PhysState>()
        .player
        .as_ref()
        .unwrap()
        .feet
}

#[test]
fn root_motion_moves_the_player_on_the_ground() {
    let mut still = walk_scene(None);
    let start = walk(&mut still, 5);
    let after = walk(&mut still, 30);
    assert!(
        (after[0] - start[0]).abs() < 1.0,
        "no keys, no root motion: {start:?} {after:?}"
    );

    let mut driven = walk_scene(Some([150.0, 0.0]));
    let start = walk(&mut driven, 5);
    let dt = driven.world().resource::<PhysState>().world.params.dt;
    let after = walk(&mut driven, 30);
    let expected = 150.0 * dt * 30.0;
    let moved = after[0] - start[0];
    assert!(
        (moved - expected).abs() < expected * 0.1,
        "moved {moved}, expected about {expected}"
    );
    assert!((after[1] - start[1]).abs() < 1.0);
}

fn npc_feet(app: &App) -> [f32; 3] {
    app.world().resource::<PhysState>().npcs[&NPC].ch.feet
}

#[test]
fn root_motion_moves_a_walked_actor() {
    let mut npcs = std::collections::HashMap::new();
    npcs.insert(NPC, [0.0, 120.0]);
    let mut app = walk_scene_with(RootMotionOverride { player: None, npcs, ..Default::default() });
    walk(&mut app, 5);
    let start = npc_feet(&app);
    let dt = app.world().resource::<PhysState>().world.params.dt;
    walk(&mut app, 30);
    let moved = npc_feet(&app)[1] - start[1];
    let expected = 120.0 * dt * 30.0;
    assert!(
        (moved - expected).abs() < expected * 0.1,
        "moved {moved}, expected about {expected}"
    );
}

#[test]
fn a_pass_through_lifts_the_player_as_given_and_holds_them_up() {
    // 2 units up and 1 ahead a tick: up a ledge.
    let mut app = walk_scene_with(RootMotionOverride {
        player_pass: Some([1.0, 0.0, 2.0]),
        ..Default::default()
    });
    let start = walk(&mut app, 1);
    let after = walk(&mut app, 20);
    assert!((after[2] - start[2] - 40.0).abs() < 1.0, "rose {} of 40", after[2] - start[2]);
    assert!((after[0] - start[0] - 20.0).abs() < 1.0, "went {} of 20", after[0] - start[0]);
    // Left up there by the pass: the game's own movement takes over (and falls)
    // only once the mod stops asking.
    app.world_mut().resource_mut::<RootMotionOverride>().player_pass = Some([0.0; 3]);
    let held = walk(&mut app, 10);
    assert!((held[2] - after[2]).abs() < 0.5, "held at {} from {}", held[2], after[2]);
    app.world_mut().resource_mut::<RootMotionOverride>().player_pass = None;
    let fell = walk(&mut app, 60);
    assert!(fell[2] < after[2] - 20.0, "back to the game: falls from {} to {}", after[2], fell[2]);
}

fn heading(app: &App) -> f32 {
    app.world().resource::<Player>().heading
}

#[test]
fn a_mod_moving_the_player_whole_turns_them_by_its_facing() {
    // `mod-velocity` (`motion-out.facing` with a full movement): the step turns the player.
    let mut app = walk_scene_with(RootMotionOverride {
        player_full: Some([1.0, 0.0, 0.0]),
        player_facing: Some(1.25),
        ..Default::default()
    });
    assert_eq!(heading(&app), 0.0);
    walk(&mut app, 1);
    assert!((heading(&app) - 1.25).abs() < 1e-6, "turned to {}", heading(&app));
    // Each frame's facing is the heading that frame ends at.
    app.world_mut().resource_mut::<RootMotionOverride>().player_facing = Some(-0.5);
    walk(&mut app, 1);
    assert!((heading(&app) + 0.5).abs() < 1e-6, "turned to {}", heading(&app));
    // No facing given: the heading stays where it was.
    app.world_mut().resource_mut::<RootMotionOverride>().player_facing = None;
    walk(&mut app, 3);
    assert!((heading(&app) + 0.5).abs() < 1e-6, "kept {}", heading(&app));
}

/// `SetActorVelocity` under a mod's whole movement (#8370): the player's is dropped, an
/// actor's acts for one stepped frame, and neither is left to fire later.
#[test]
fn a_script_velocity_under_a_whole_movement_claim_lasts_one_frame() {
    let mut app = walk_scene_with(RootMotionOverride {
        player_full: Some([0.0; 3]),
        ..Default::default()
    });
    let start = walk(&mut app, 5);
    let npc_start = npc_feet(&app);
    {
        let mut phys = app.world_mut().resource_mut::<PhysState>();
        assert!(phys.apply_script_velocity(fnv_sim::FormId::PLAYER_REF.0, [Some(300.0), None, Some(300.0)]));
        assert!(phys.apply_script_velocity(NPC, [Some(300.0), None, None]));
    }
    let dt = app.world().resource::<PhysState>().world.params.dt;
    let after = walk(&mut app, 1);
    assert!((0..3).all(|i| (after[i] - start[i]).abs() < 0.5), "the mod moves the player: {start:?} {after:?}");
    let npc_after = npc_feet(&app);
    let gone = npc_after[0] - npc_start[0];
    assert!((gone - 300.0 * dt).abs() < 300.0 * dt * 0.2, "one frame of it: {gone}");
    {
        let phys = app.world().resource::<PhysState>();
        assert!(phys.player_script_vel.is_empty() && phys.npcs[&NPC].script_vel.is_empty(), "neither stays pending");
    }
    // The claim over: the game's own movement does not find the old velocity.
    app.world_mut().resource_mut::<RootMotionOverride>().player_full = None;
    let later = walk(&mut app, 10);
    assert!((later[0] - start[0]).abs() < 1.0, "thrown late: {start:?} {later:?}");
    assert!((npc_feet(&app)[0] - npc_after[0]).abs() < 1.0, "the actor stopped");
}

/// A cell not loaded yet holds the player under the claim, and drops what is pending.
#[test]
fn a_script_velocity_waiting_for_a_cell_under_the_claim_is_dropped() {
    let mut app = walk_scene_with(RootMotionOverride {
        player_full: Some([0.0; 3]),
        ..Default::default()
    });
    walk(&mut app, 2);
    {
        let mut phys = app.world_mut().resource_mut::<PhysState>();
        phys.cells.clear();
        assert!(phys.apply_script_velocity(fnv_sim::FormId::PLAYER_REF.0, [Some(300.0), None, None]));
        assert!(phys.apply_script_velocity(NPC, [Some(300.0), None, None]));
    }
    walk(&mut app, 1);
    assert_eq!(app.world().resource::<Status>().waiting_frames, 1);
    let phys = app.world().resource::<PhysState>();
    assert!(phys.player_script_vel.is_empty() && phys.npcs[&NPC].script_vel.is_empty());
}

/// The scene with actors in each other's way, the actor `ahead` units east of the player.
fn block_scene(ahead: f32, root: RootMotionOverride) -> App {
    let mut app = walk_scene_with(root);
    app.init_resource::<crate::blocking::ActorBlocks>();
    let mut phys = app.world_mut().resource_mut::<PhysState>();
    let feet = phys.player.as_ref().unwrap().feet;
    phys.remove_npc(NPC);
    assert!(phys.add_npc(NPC, [feet[0] + ahead, feet[1], feet[2]]));
    app
}

/// One frame of `secs`.
fn frame(app: &mut App, secs: f32) {
    app.world_mut().resource_mut::<Time>().advance_by(Duration::from_secs_f32(secs));
    app.update();
}

fn apart(app: &App) -> f32 {
    let p = app.world().resource::<PhysState>().player.as_ref().unwrap().feet;
    npc_feet(app)[0] - p[0]
}

/// Under the claim an actor stands in the player's way, on frames with a physics step and
/// on those without; a mod that means to go through asks for the pass-through.
#[test]
fn a_whole_movement_stops_at_an_actor_unless_it_passes_through() {
    for share in [1.0, 0.5] {
        let full = RootMotionOverride { player_full: Some([4.0, 0.0, 0.0]), player_whole: true, ..Default::default() };
        let mut app = block_scene(150.0, full);
        let dt = app.world().resource::<PhysState>().world.params.dt;
        for _ in 0..100 {
            frame(&mut app, dt * share);
        }
        let near = apart(&app);
        assert!(near > 10.0 && near < 100.0, "up to the actor and no further, {share} of a step a frame: {near}");
        assert!(app.world().resource::<crate::blocking::ActorBlocks>().steps_blocked > 0);
        app.insert_resource(RootMotionOverride { player_pass: Some([4.0, 0.0, 0.0]), player_whole: true, ..Default::default() });
        for _ in 0..50 {
            frame(&mut app, dt * share);
        }
        assert!(apart(&app) < -50.0, "through, when asked: {}", apart(&app));
    }
}

/// And the player stands in theirs, whether the actor's own system or a mod walks it.
#[test]
fn an_actor_stops_at_a_player_a_mod_moves_whole() {
    for by_mod in [false, true] {
        let mut full = RootMotionOverride { player_full: Some([0.0; 3]), player_whole: true, ..Default::default() };
        if by_mod {
            full.npcs.insert(NPC, [-150.0, 0.0]);
        }
        let mut app = block_scene(150.0, full);
        let start = walk(&mut app, 1);
        if !by_mod {
            app.world_mut().resource_mut::<PhysState>().npcs.get_mut(&NPC).unwrap().velocity = [-150.0, 0.0];
        }
        let end = walk(&mut app, 120);
        let near = apart(&app);
        assert!(near > 10.0 && near < 100.0, "up to the player and no further (by a mod: {by_mod}): {near}");
        assert!((end[0] - start[0]).abs() < 0.5, "nor is the player pushed: {start:?} {end:?}");
    }
}

/// VATS holds the player along the ground (#8919); the mod's fall goes on.
#[test]
fn vats_holds_a_player_a_mod_moves_whole() {
    use crate::vats_mode::{Phase, VatsMode};
    let mut app = walk_scene_with(RootMotionOverride { player_full: Some([3.0, 2.0, 1.0]), player_whole: true, ..Default::default() });
    let start = walk(&mut app, 5);
    app.insert_resource(VatsMode::for_test_classic(Phase::Firing, None));
    let held = walk(&mut app, 10);
    assert!((held[0] - start[0]).hypot(held[1] - start[1]) < 0.01, "{start:?} {held:?}");
    assert!((held[2] - start[2] - 10.0).abs() < 0.5, "height is the mod's");
    app.world_mut().remove_resource::<VatsMode>();
    assert!(walk(&mut app, 10)[0] - held[0] > 25.0, "and on, once VATS closes");
}

/// A player under the world is put back on the ground under the claim too.
#[test]
fn a_player_a_mod_moved_under_the_world_is_put_back() {
    let mut app = walk_scene_with(RootMotionOverride { player_full: Some([0.0; 3]), player_whole: true, ..Default::default() });
    let start = walk(&mut app, 2);
    {
        let mut phys = app.world_mut().resource_mut::<PhysState>();
        let p = &mut *phys;
        p.placed_at = Some(start);
        let flat = fnv_world::land_surface::Surface::stored(&vec![0.0; fnv_world::land::SIDE.pow(2)]);
        p.cells.get_mut(&crate::phys::cells::PhysCell::Exterior(0, 0)).unwrap().surface = Some(flat);
        p.world.place_character(p.player.as_mut().unwrap(), [start[0], start[1], -5000.0]);
    }
    let back = walk(&mut app, 2);
    assert!((back[2] - start[2]).abs() < 10.0, "{start:?} {back:?}");
}

/// The sneaking player's collider follows the setting under the claim.
#[test]
fn sneaking_lowers_the_collider_under_a_whole_movement() {
    let mut app = walk_scene_with(RootMotionOverride { player_full: Some([0.0; 3]), player_whole: true, ..Default::default() });
    app.world_mut().resource_mut::<PhysState>().sneak_bounding_box_fix = true;
    let height = |app: &App| app.world().resource::<PhysState>().player.as_ref().unwrap().params.height;
    walk(&mut app, 2);
    let tall = height(&app);
    app.world_mut().resource_mut::<MoveIntent>().sneak = true;
    walk(&mut app, 2);
    assert!(height(&app) < tall * 0.95, "{} of {tall}", height(&app));
}

/// A steady movement is drawn steadily at any frame rate, also into and out of a
/// pass-through, and so carries the player at its speed when the claim ends.
#[test]
fn a_whole_movement_is_drawn_evenly_above_the_physics_rate() {
    for fps in [100.0, 120.0, 144.0, 60.0, 45.0] {
        let step = 300.0 / fps;
        let full = RootMotionOverride { player_full: Some([step, 0.0, 0.0]), player_whole: true, ..Default::default() };
        let mut app = walk_scene_with(full.clone());
        let mut last = app.world().resource::<Player>().feet[0];
        for i in 0..60 {
            if i == 30 {
                app.insert_resource(RootMotionOverride { player_pass: Some([step, 0.0, 0.0]), player_whole: true, ..Default::default() });
            } else if i == 40 {
                app.insert_resource(full.clone());
            }
            frame(&mut app, 1.0 / fps);
            let now = app.world().resource::<Player>().feet[0];
            assert!((now - last - step).abs() < step * 0.05, "{fps} fps, frame {i}: drawn {} of {step}", now - last);
            last = now;
        }
        let v = app.world().resource::<PhysState>().player.as_ref().unwrap().velocity[0];
        assert!((v - 300.0).abs() < 15.0, "{fps} fps: carries {v}");
    }
}
