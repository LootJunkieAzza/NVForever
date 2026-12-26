//! Loading a save while playing without starting NVForever again (opt-in: `NVF_INPLACE_LOAD=1`).
//!
//! The default is still the hand-over to a new run (`handoff.rs`, docs/design/save-load.md "Loading while
//! playing"): a save always lands in a world built fresh from the plugins. This module does the load in the
//! run that is playing, by the steps the pilot batch already takes between its chains
//! (`nvf_play::save::reload_for_pilot`, `pilot/batch.rs`): the residents are built again, the script runtime
//! and the simulation are given the save, the engine's resources are put back to their start, the sky takes
//! the saved weather and hour, and a covered travel leads to the save's place.
//!
//! What it does not do, and leaves to the hand-over (log: `load: not done in this run`): a save made with
//! another load order than the one running, a save that cannot be read, any load asked from the main
//! menu, and every load while a co-op lobby is open or joined (the peers and the world they share are
//! not reset here). State no system here resets stays as the run left it; that is what this first version finds out.

use crate::sky::{self, SkyState};
use bevy::prelude::*;
use nvf_play::{
    loading::{Loading, StartCover, TravelRequest},
    save::{LoadRequest, PendingLoad, SaveWrites},
    PlayData, Travel,
};
use std::path::{Path, PathBuf};

/// Whether this run loads in place (`NVF_INPLACE_LOAD=1`).
pub fn enabled() -> bool {
    std::env::var("NVF_INPLACE_LOAD").is_ok_and(|v| v == "1")
}

#[derive(Resource)]
pub struct InPlace {
    /// The game's start, for what a save does not say (the plugins, the test aids).
    play: PlayData,
    /// The sky as the run started, before any save.
    initial_sky: SkyState,
    residents: Vec<String>,
    walk_speed: f32,
    keep_apart: bool,
    /// Game hours of NPC time per real second when the sky does not run (`--npc-timescale`).
    npc_timescale: f32,
    /// A load asked for and not yet done.
    queued: Option<PathBuf>,
    /// A load this run could not do: the hand-over takes it.
    fallback: Option<PathBuf>,
}

impl InPlace {
    /// This load is ours, not the hand-over's.
    pub fn holds(&self, path: &Path) -> bool {
        self.queued.as_deref() == Some(path)
    }
}

pub fn install(app: &mut App, play: PlayData, sky: &SkyState, args: &crate::Args, residents: &[String]) {
    if !enabled() {
        return;
    }
    info!("load: loads are done in this run (NVF_INPLACE_LOAD=1), not by starting NVForever again");
    app.insert_resource(InPlace {
        play,
        initial_sky: sky.clone(),
        residents: residents.to_vec(),
        walk_speed: args.npc_speed,
        keep_apart: !args.actors_pass_through,
        npc_timescale: args.npc_timescale,
        queued: None,
        fallback: None,
    })
    .add_systems(Update, take.before(crate::handoff::leave))
    .add_systems(Last, perform);
}

fn take(mut asked: MessageReader<LoadRequest>, mut inplace: ResMut<InPlace>, menu: Option<Res<nvf_play::main_menu::MainMenuStart>>, coop: Option<Res<crate::coop::Coop>>) {
    // With a co-op link up, the peers and the world they share are not reset here: the hand-over loads.
    let linked = coop.is_some_and(|c| c.linked());
    for request in asked.read() {
        if inplace.fallback.as_ref() == Some(&request.path) {
            inplace.fallback = None;
            continue;
        }
        if menu.is_some() || linked {
            continue;
        }
        inplace.queued = Some(request.path.clone());
    }
}

fn perform(world: &mut World) {
    let Some(path) = world.resource::<InPlace>().queued.clone() else { return };
    // a save not yet on disk is waited for, and so is a screen still up
    if world.resource::<SaveWrites>().busy() || world.resource::<Loading>().active() {
        return;
    }
    match load(world, &path) {
        Ok(()) => world.resource_mut::<InPlace>().queued = None,
        Err(why) => {
            warn!("load: not done in this run ({why}); starting NVForever again for {}", path.display());
            let mut inplace = world.resource_mut::<InPlace>();
            inplace.queued = None;
            inplace.fallback = Some(path.clone());
            world.write_message(LoadRequest { path });
        }
    }
}

fn reset<T: Resource<Mutability = bevy::ecs::component::Mutable> + Default>(world: &mut World) {
    if let Some(mut value) = world.get_resource_mut::<T>() {
        *value = T::default();
    }
}

fn load(world: &mut World, path: &Path) -> Result<(), String> {
    let t0 = std::time::Instant::now();
    let play = world.resource::<InPlace>().play;
    let plugins: Vec<fnv_save::PluginEntry> = play.lo.plugins.iter().map(|p| fnv_save::PluginEntry { name: p.name.clone(), size: p.file_size }).collect();
    let (header, body, order) = nvf_play::save::read_for_load(path, &plugins)?;
    if order.is_some() {
        return Err("the save was made with another load order".to_string());
    }
    let place = &header.place;
    let start = PlayData {
        world: place.world.unwrap_or(play.world),
        interior: place.interior,
        eye: [place.feet[0], place.feet[1], place.feet[2] + nvf_play::player::EYE_HEIGHT],
        heading_deg: place.heading_deg,
        pitch_deg: place.pitch_deg,
        auto_walk: 0.0,
        start_at_cell_spot: false,
        ..play
    };
    let saved_sky = body.engine.extra.get(sky::SAVE_HOOK.key).cloned();
    let pending = PendingLoad { path: path.to_path_buf(), body, order, code_mod_versions: header.codemods.clone() };

    if world.contains_resource::<crate::residents::Residents>() {
        let (names, speed, keep, npc_timescale) = {
            let i = world.resource::<InPlace>();
            (i.residents.clone(), i.walk_speed, i.keep_apart, i.npc_timescale)
        };
        let time_scale = world.resource::<SkyState>().time_scale;
        let rate = if time_scale > 0.0 { time_scale as f64 } else { npc_timescale.max(0.0) as f64 / 3600.0 };
        let clock = crate::residents::Clock { hour: Some(header.game_hour), days_passed: header.game_days_passed, rate };
        let refs = world.resource::<nvf_play::sim::SimState>().refs;
        let mut fresh = crate::residents::Residents::build_with_refs(world.resource::<crate::world::WorldData>(), &names, clock, speed, true, refs)?;
        fresh.set_keep_apart(keep);
        // the new ones are built first: a build that fails leaves the run's own residents as they were
        if let Some(mut current) = world.remove_resource::<crate::residents::Residents>() {
            current.clear_pilot_draws(world);
        }
        world.insert_resource(fresh);
    }

    nvf_play::save::reload_for_pilot(world, pending, start)?;

    let mut initial = world.resource::<InPlace>().initial_sky.clone();
    initial.hour = header.game_hour;
    if let Some(days) = header.game_days_passed {
        initial.days_passed = days;
    }
    if let Some(name) = header.weather.as_deref() {
        initial.start_on_saved_weather(world.resource::<crate::world::WorldData>(), name);
    }
    world.resource_scope(|_, mut sky: Mut<SkyState>| sky.restore_pilot_start(&initial, saved_sky.as_ref()));

    reset::<crate::npc_combat::Fighters>(world);
    reset::<crate::door_fade::DoorFades>(world);
    reset::<crate::attack_anims::AttackTravel>(world);
    reset::<crate::idles::IdleHolds>(world);
    reset::<crate::idles::PlayerIdles>(world);
    // The blood on the screen and the hits not yet shown are the run before's, not the save's.
    if let Some(mut splatter) = world.get_resource_mut::<nvf_play::screen_splatter::ScreenSplatter>() {
        if !splatter.splats.is_empty() {
            info!("load: {} splats of the run before cleared from the screen", splatter.splats.len());
        }
        splatter.splats.clear();
    }
    if let Some(mut feedback) = world.get_resource_mut::<nvf_play::combat::HitFeedback>() {
        feedback.player_hurt.clear();
        feedback.player_hits.clear();
    }
    let fading = world.query_filtered::<Entity, With<crate::door_fade::DoorFade>>().iter(world).collect::<Vec<_>>();
    for entity in fading {
        world.despawn(entity);
    }
    world.resource_mut::<Loading>().arriving = false;
    world.insert_resource(StartCover);
    world.write_message(TravelRequest(Travel {
        world: Some(start.world),
        interior: start.interior,
        feet: [start.eye[0], start.eye[1], start.eye[2] - nvf_play::player::EYE_HEIGHT],
        heading_deg: start.heading_deg,
        pitch_deg: Some(start.pitch_deg),
    }));
    info!("load: {} put back in this run in {:.2} s; travelling to its place", path.display(), t0.elapsed().as_secs_f64());
    Ok(())
}
