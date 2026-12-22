//! Machine-readable game-state stream (JSONL) for diagnosing portal/seam behaviour
//! from data instead of screenshots: one JSON object per line, appended to the file
//! named by `NVF_STATE_JSON`, plus the same object overwritten into `<path>.last.json`
//! each emit for quick reads. Unset `NVF_STATE_JSON` = disabled (one cached check,
//! no allocation, no file). Open failure warns once and then disables silently.
//! Relative paths resolve against the process cwd; parent dirs are created. When
//! the file exceeds 64 MiB at an emit it is renamed to `<path>.1` (replacing) and
//! a fresh file opened.
//!
//! Cadence: every 30 frames while playing (`PlayState::Playing` when that state
//! exists; menus/paused frames do not advance the counter). `time_s` is the game's
//! clock (`Game::time`, seconds of unpaused play) when the script runtime is up,
//! else played-frame count / 60. `frame_ms` is `Time<Real>`'s last delta in ms
//! (0.0 without it).
//!
//! Schema v2: every v1 key keeps its name and type; v2 adds keys and the
//! `version` becomes 2. `events` are DERIVED HERE by diffing the previous emitted
//! snapshot against this one (documented derivation, not engine events):
//! `walk_through{door}` (player.world changed; door = previous staged_door, may be
//! null), `hand_over{from_door,to_door}` (staged_door changed to another door
//! while seam.active in both samples), `stage{door}` (staged_door null→door),
//! `release{door}` (door→null), `band_change{actorid,from,to}` (an actor's band
//! differs from its previous sample; actors leaving the sample do not fire).
//! Door identity for stage/release/hand_over is the STAGED door only.
//!
//! Field sources: `player.world` = current `Streamer::world` (fallback
//! `WorldData::world`); `player.cell` = the sim's player ref cell (`SimState`
//! `peek(PLAYER_REF).cell`, fallback `Streamer::interior` or 0); `player.pos` =
//! `Player::feet`; heading/pitch = `Player::{heading,pitch}` in degrees.
//! `camera` = the main camera (`fly::WorldCamera`, not a `portal::PortalCamera`,
//! as portal.rs queries it): pos via `world::bevy_to_game`, heading/pitch from
//! its forward vector in game space (compass heading, pitch negative down —
//! `Player::pitch`'s sign). `seam.active` = `PlaceSlots::seam` (fallback: a
//! staged/view link of kind `WorldGate`); doors = `Staged::place.link.door` and
//! `SeamViewLink.0.door`; slots = `PlaceSlots` ("A"/"B"/"C"); `seam.portal` =
//! `portal::PortalStates` (portal.rs writes each portal slot's camera-active
//! state and door); `seam.{staged,view}_plane` = that link's `near` `DoorFrame`
//! (origin/normal in the door's own world game coords, as stored), `WorldGate`
//! links only, else null. `streamers.*` = each streamer's `loaded`/`spawning`
//! counts. LOD entries = `LodState` / `StagedLod.0` / `ViewLod.0`: centre =
//! `chosen_centre()`, pinned = `centre_override.is_some()`, rebuilds =
//! `terrain_rebuilds`. `sky` = `SkyState` (weather/climate FormIDs, hour,
//! seam_hold). `shadow` = `shadow_rate::SharedShadowTargets` (falling back to
//! the legacy `MirrorShadowShare` pair): donor/target camera entity ids
//! (`Entity::to_bits`) and, per view present in the sun light's
//! `CascadesVisibleEntities`, caster counts summed over cascades as of the last
//! visibility pass. `build` = `crate::build_commit()` (the startup stamp's
//! mechanism), the `seamless-doors`/`seamless-locations` rows' resources
//! (`SeamlessSettings::on`, `SeamSettings::on` — what the rows' get closures
//! read), and `SkyState::shadows` (the sun currently casting shadows, the
//! in-force effect of the Sun shadows row). `drawn_actors` = all drawn
//! `ActorRig`s this frame.
//!
//! Actors: drawn `ActorRig`+`GlobalTransform` bodies whose game-space position
//! (converted with `world::bevy_to_game`, i.e. already in the current place's
//! frame) is within `fnv_sim::seam::SEAM_REACH` of an open seam opening
//! (`DoorLink::near` of a `WorldGate` staged/view link, frame-local XY distance,
//! as `npc_combat::seam_near` measures), capped at 64 by id; `root` from the
//! `StagedActors`/`ViewActors` sets `world::staged_actors` / `world::view_actors`
//! maintain (else "current"); `space` = that root's streamer world; `heading_deg`
//! = `dialogue_look::heading_deg` of the rig's global rotation (compass heading
//! of the facing, [0,360)); `band` = the actor's awareness state name lowered
//! ("normal"/"alert"/"combat"/"lost", "unknown" without a game or entry);
//! `target` = awareness combat target FormID if any; `fighter` =
//! `Fighters::is_fighter` (the fighters map); `engage` = membership in
//! `Game::awareness.engage`; `phys` = a physics body for the ref in the current
//! or staged `PhysState` (`has_collision`). No seam opening open ⇒ `actors`
//! is empty (see `drawn_actors` for scale).

use bevy::camera::visibility::CascadesVisibleEntities;
use bevy::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;

use crate::limbs::ActorRig;
use crate::npc_combat::Fighters;
use crate::place_layers::PlaceSlots;
use crate::portal::PortalStates;
use crate::shadow_rate::{MirrorShadowShare, SharedShadowTargets};
use crate::sky::SkyState;
use crate::world::{self, Streamer};

/// Emit every this many played frames.
const EVERY: u64 = 30;
/// Actors reported at most (contract cap).
const MAX_ACTORS: usize = 64;
/// Rotate the JSONL past this size (checked per emit).
const ROTATE_BYTES: u64 = 64 * 1024 * 1024;

pub struct StateJsonPlugin;

impl Plugin for StateJsonPlugin {
    fn build(&self, app: &mut App) {
        // PostUpdate, unordered against `world::staged_actors`/`view_actors` and
        // transform propagation (as those are registered in world.rs): the actor
        // sets and drawn transforms read here can be the previous frame's, which
        // at a 30-frame emit cadence does not matter for diagnosis.
        app.add_systems(
            PostUpdate,
            emit,
        );
    }
}

/// `<path>` with `suffix` appended (`state.jsonl` + `.last.json` / `.1`).
fn suffixed(path: &std::path::Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// The previous emitted sample, for the derived `events`.
#[derive(Default)]
struct Prev {
    initialized: bool,
    world: u32,
    staged_door: Option<u32>,
    active: bool,
    bands: HashMap<u32, String>,
}

/// The env-gated sink: opened once, on first use.
#[derive(Default)]
struct Sink {
    tried: bool,
    path: Option<PathBuf>,
    last: PathBuf,
    file: Option<std::fs::File>,
    dead: bool,
    seq: u64,
    played_frames: u64,
    prev: Prev,
}

impl Sink {
    /// Open the stream (once): `None` path disables silently; a failed open warns
    /// once and disables.
    fn open(&mut self) {
        self.tried = true;
        let Some(raw) = std::env::var_os("NVF_STATE_JSON").filter(|v| !v.is_empty()) else {
            return;
        };
        let path = PathBuf::from(raw);
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            if let Err(e) = std::fs::create_dir_all(parent) {
                warn!("state_json: cannot create {} ({e}); stream disabled", parent.display());
                self.dead = true;
                return;
            }
        }
        match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            Ok(file) => {
                self.last = suffixed(&path, ".last.json");
                self.path = Some(path);
                self.file = Some(file);
            }
            Err(e) => {
                warn!("state_json: cannot open {} ({e}); stream disabled", path.display());
                self.dead = true;
            }
        }
    }

    fn enabled(&self) -> bool {
        self.file.is_some() && !self.dead
    }

    /// Past the rotation size: rename to `<path>.1` (replacing) and reopen fresh.
    /// A failed rotation warns once and disables (the stream keeps its bounds).
    fn rotate_if_big(&mut self) {
        let (Some(path), true) = (&self.path, self.file.is_some()) else { return };
        let big = std::fs::metadata(path).is_ok_and(|m| m.len() > ROTATE_BYTES);
        if !big {
            return;
        }
        let archive = suffixed(path, ".1");
        self.file = None;
        let _ = std::fs::remove_file(&archive);
        if let Err(e) = std::fs::rename(path, &archive) {
            warn!("state_json: cannot rotate {} ({e}); stream disabled", path.display());
            self.dead = true;
            return;
        }
        match std::fs::OpenOptions::new().create(true).append(true).open(path) {
            Ok(file) => self.file = Some(file),
            Err(e) => {
                warn!("state_json: cannot reopen {} after rotation ({e}); stream disabled", path.display());
                self.dead = true;
            }
        }
    }

    /// Append one line and refresh the snapshot; any write error warns once and
    /// disables the stream for the rest of the run.
    fn write(&mut self, line: &str) {
        self.rotate_if_big();
        let mut failed: Option<std::io::Error> = None;
        if let Some(file) = self.file.as_mut() {
            if let Err(e) = writeln!(file, "{line}").and_then(|()| file.flush()) {
                failed = Some(e);
            }
        }
        if failed.is_none() {
            if let Err(e) = std::fs::write(&self.last, line) {
                failed = Some(e);
            }
        }
        if let Some(e) = failed {
            let where_ = self.path.as_ref().map_or_else(|| "?".to_string(), |p| p.display().to_string());
            warn!("state_json: write to {where_} failed ({e}); stream disabled");
            self.file = None;
            self.dead = true;
        }
    }
}

#[derive(Serialize)]
struct Snapshot {
    version: u32,
    seq: u64,
    time_s: f64,
    frame_ms: f32,
    build: BuildSnap,
    events: Vec<serde_json::Value>,
    drawn_actors: u64,
    player: PlayerSnap,
    camera: CameraSnap,
    seam: SeamSnap,
    streamers: StreamersSnap,
    lod: LodAllSnap,
    sky: SkySnap,
    shadow: ShadowSnap,
    actors: Vec<ActorSnap>,
}

#[derive(Serialize)]
struct BuildSnap {
    commit: String,
    seamless_doors: bool,
    seamless_locations: bool,
    sun_shadows: bool,
}

#[derive(Serialize)]
struct PlayerSnap {
    world: u32,
    cell: u32,
    pos: [f32; 3],
    heading_deg: f32,
    pitch_deg: f32,
}

#[derive(Serialize)]
struct CameraSnap {
    pos: [f32; 3],
    heading_deg: f32,
    pitch_deg: f32,
}

#[derive(Serialize)]
struct SeamSnap {
    active: bool,
    staged_door: Option<u32>,
    view_door: Option<u32>,
    slots: SlotsSnap,
    portal: Vec<PortalSnap>,
    staged_plane: Option<PlaneSnap>,
    view_plane: Option<PlaneSnap>,
}

#[derive(Serialize)]
struct PortalSnap {
    slot: u32,
    door: Option<u32>,
    on: bool,
}

#[derive(Serialize)]
struct PlaneSnap {
    origin: [f32; 3],
    normal: [f32; 2],
    half_width: f32,
    height: f32,
}

#[derive(Serialize)]
struct SlotsSnap {
    current: String,
    staged: Option<String>,
    view: Option<String>,
    seam: bool,
}

#[derive(Serialize, Default)]
struct CountsSnap {
    loaded: u64,
    spawning: u64,
}

#[derive(Serialize)]
struct StreamersSnap {
    current: CountsSnap,
    staged: CountsSnap,
    view: CountsSnap,
}

#[derive(Serialize)]
struct LodAllSnap {
    current: LodSnap,
    staged: Option<LodSnap>,
    view: Option<LodSnap>,
}

#[derive(Serialize)]
struct LodSnap {
    centre: Option<[i32; 2]>,
    pinned: bool,
    terrain_rebuilds: u64,
}

#[derive(Serialize, Default)]
struct SkySnap {
    weather: u32,
    climate: u32,
    hour: f32,
    seam_hold: bool,
}

#[derive(Serialize, Default)]
struct ShadowSnap {
    donor: Option<u64>,
    views: Vec<ShadowViewSnap>,
}

#[derive(Serialize)]
struct ShadowViewSnap {
    entity: u64,
    casters: u64,
}

#[derive(Serialize)]
struct ActorSnap {
    id: u32,
    space: u32,
    pos: [f32; 3],
    heading_deg: f32,
    root: &'static str,
    fighter: bool,
    engage: bool,
    band: String,
    target: Option<u32>,
    phys: bool,
}

fn slot_name(slot: crate::place_layers::Slot) -> &'static str {
    match slot {
        crate::place_layers::Slot::A => "A",
        crate::place_layers::Slot::B => "B",
        crate::place_layers::Slot::C => "C",
    }
}

fn lod_snap(state: &crate::lod::LodState) -> LodSnap {
    LodSnap {
        centre: state.chosen_centre().map(|c| [c.0, c.1]),
        pinned: state.centre_override.is_some(),
        terrain_rebuilds: state.terrain_rebuilds as u64,
    }
}

fn counts_snap(streamer: &Streamer) -> CountsSnap {
    CountsSnap { loaded: streamer.loaded.len() as u64, spawning: streamer.spawning.len() as u64 }
}

fn plane_snap(link: Option<nvf_play::seamless::DoorLink>) -> Option<PlaneSnap> {
    let link = link.filter(|l| l.kind == fnv_sim::refs::LinkKind::WorldGate)?;
    Some(PlaneSnap {
        origin: link.near.origin,
        normal: link.near.n,
        half_width: link.near.half_width,
        height: link.near.height,
    })
}

/// An actor's awareness band (lowered state name; "unknown" without a game or
/// entry) and combat target, from `Game::awareness`.
fn band_of(game: Option<&fnv_game::Game<'_>>, id: u32) -> (String, Option<u32>) {
    let Some(game) = game else { return ("unknown".into(), None) };
    let Some(aware) = game.awareness.get(fnv_sim::FormId(id)) else {
        return ("unknown".into(), None);
    };
    let band = match aware.state {
        fnv_game::awareness::State::Normal => "normal",
        fnv_game::awareness::State::Alert => "alert",
        fnv_game::awareness::State::Combat => "combat",
        fnv_game::awareness::State::Lost => "lost",
    }
    .to_string();
    (band, aware.combat_target().map(|(t, _)| t.0))
}

/// Transition events derived by diffing the previous emitted sample (see module
/// doc); also seeds `prev` for the next emit from this sample.
fn derive_events(prev: &mut Prev, world: u32, staged_door: Option<u32>, active: bool, actors: &[ActorSnap]) -> Vec<serde_json::Value> {
    let mut events = Vec::new();
    if prev.initialized {
        if prev.world != world {
            events.push(serde_json::json!({"kind": "walk_through", "door": prev.staged_door}));
        }
        match (prev.staged_door, staged_door) {
            (None, Some(door)) => events.push(serde_json::json!({"kind": "stage", "door": door})),
            (Some(door), None) => events.push(serde_json::json!({"kind": "release", "door": door})),
            (Some(from), Some(to)) if from != to && prev.active && active => {
                events.push(serde_json::json!({"kind": "hand_over", "from_door": from, "to_door": to}));
            }
            _ => {}
        }
        for actor in actors {
            if let Some(from) = prev.bands.get(&actor.id) {
                if *from != actor.band {
                    events.push(serde_json::json!({"kind": "band_change", "actorid": actor.id, "from": from, "to": actor.band}));
                }
            }
        }
    }
    prev.initialized = true;
    prev.world = world;
    prev.staged_door = staged_door;
    prev.active = active;
    prev.bands = actors.iter().map(|a| (a.id, a.band.clone())).collect();
    events
}

/// The player/seam inputs, grouped so the system stays under Bevy's param limits.
type SeamInputs<'w> = (
    Option<Res<'w, nvf_play::player::Player>>,
    Option<Res<'w, Streamer>>,
    Option<Res<'w, world::WorldData>>,
    Option<Res<'w, PlaceSlots>>,
    Option<Res<'w, nvf_play::seamless::Staged>>,
    Option<Res<'w, nvf_play::seamless::stage::SeamViewLink>>,
    Option<Res<'w, State<nvf_play::PlayState>>>,
    Option<Res<'w, nvf_play::script::ScriptState>>,
    Option<Res<'w, nvf_play::sim::SimState>>,
);

/// The place/actor inputs.
type PlaceInputs<'w> = (
    Option<Res<'w, crate::lod::LodState>>,
    Option<Res<'w, crate::lod::StagedLod>>,
    Option<Res<'w, world::ViewLod>>,
    Option<Res<'w, world::StagedStreamer>>,
    Option<Res<'w, world::ViewStreamer>>,
    Option<Res<'w, nvf_play::seamless::StagedActors>>,
    Option<Res<'w, nvf_play::seamless::stage::ViewActors>>,
    Option<Res<'w, Fighters>>,
    Option<Res<'w, nvf_play::phys::PhysState>>,
    Option<Res<'w, nvf_play::phys::StagedPhys>>,
);

/// The environment inputs (sky, rows, shadow sharing, portals, clock).
type EnvInputs<'w> = (
    Option<Res<'w, SkyState>>,
    Option<Res<'w, nvf_play::seamless::SeamlessSettings>>,
    Option<Res<'w, nvf_play::seamless::seam::SeamSettings>>,
    Option<Res<'w, SharedShadowTargets>>,
    Option<Res<'w, MirrorShadowShare>>,
    Option<Res<'w, PortalStates>>,
    Option<Res<'w, Time<bevy::time::Real>>>,
);

fn emit(
    mut sink: Local<Sink>,
    seam_inputs: SeamInputs,
    place_inputs: PlaceInputs,
    env_inputs: EnvInputs,
    actors_q: Query<(&ActorRig, &GlobalTransform)>,
    camera_q: Query<(&Camera, &GlobalTransform), (crate::fly::WorldCamera, Without<crate::portal::PortalCamera>)>,
    cascades_q: Query<&CascadesVisibleEntities, With<DirectionalLight>>,
) {
    if !sink.tried {
        sink.open();
    }
    if !sink.enabled() {
        return;
    }
    let (player, streamer, world_data, slots, staged, view_link, play_state, script, sim) = seam_inputs;
    let (lod, staged_lod, view_lod, staged_streamer, view_streamer, staged_actors, view_actors, fighters, phys_state, staged_phys) = place_inputs;
    let (sky, seamless_settings, seam_settings, shadow_targets, mirror_share, portal_states, time_real) = env_inputs;

    // Menus/paused frames neither count nor emit (cheap when the state exists).
    if play_state.as_ref().is_some_and(|s| *s.get() != nvf_play::PlayState::Playing) {
        return;
    }
    sink.played_frames += 1;
    if !sink.played_frames.is_multiple_of(EVERY) {
        return;
    }

    let game = script.as_deref().and_then(|s| s.rt.as_ref()).map(|rt| &rt.game);
    let time_s = game.map_or(sink.played_frames as f64 / 60.0, |g| g.time);
    let frame_ms = time_real.as_ref().map_or(0.0, |t| t.delta_secs() * 1000.0);
    let streamer_world = streamer.as_ref().map_or(0, |s| s.world);
    let world = if streamer_world != 0 { streamer_world } else { world_data.as_ref().map_or(0, |w| w.world) };
    let cell = sim
        .as_ref()
        .and_then(|s| s.world.peek(fnv_sim::FormId::PLAYER_REF))
        .and_then(|r| r.cell)
        .map_or_else(|| streamer.as_ref().and_then(|s| s.interior).unwrap_or(0), |c| c.0);
    let (pos, heading_deg, pitch_deg) = player.as_ref().map_or(([0.0; 3], 0.0, 0.0), |p| {
        (p.feet, p.heading.to_degrees(), p.pitch.to_degrees())
    });

    let (cam_pos, cam_heading, cam_pitch) = camera_q.iter().next().map_or(([0.0; 3], 0.0, 0.0), |(_, gt)| {
        let f = gt.rotation() * Vec3::NEG_Z;
        let g = Vec3::new(f.x, -f.z, f.y).normalize_or_zero();
        (
            world::bevy_to_game(gt.translation()).to_array(),
            g.x.atan2(g.y).to_degrees().rem_euclid(360.0),
            g.z.clamp(-1.0, 1.0).asin().to_degrees(),
        )
    });

    let staged_link = staged.as_ref().and_then(|s| s.place.as_ref()).map(|p| p.link);
    let view = view_link.as_ref().and_then(|v| v.0);
    let is_gate = |link: Option<nvf_play::seamless::DoorLink>| link.is_some_and(|l| l.kind == fnv_sim::refs::LinkKind::WorldGate);
    let active = slots.as_ref().map_or_else(|| is_gate(staged_link) || is_gate(view), |s| s.seam);
    let slots_snap = match slots.as_ref() {
        Some(s) => SlotsSnap {
            current: slot_name(s.current).into(),
            staged: s.staged.map(|v| slot_name(v).into()),
            view: s.view.map(|v| slot_name(v).into()),
            seam: s.seam,
        },
        None => SlotsSnap { current: "A".into(), staged: None, view: None, seam: false },
    };
    let portal_default = [(false, None), (false, None)];
    let portal_states_arr = portal_states.as_ref().map_or(portal_default, |p| p.0);
    let portal_snaps: Vec<PortalSnap> = portal_states_arr
        .iter()
        .enumerate()
        .map(|(slot, &(on, door))| PortalSnap { slot: slot as u32, door, on })
        .collect();

    let drawn_actors = actors_q.iter().count() as u64;
    let mut openings: Vec<fnv_world::doorway::DoorFrame> = Vec::new();
    if is_gate(staged_link) {
        openings.push(staged_link.expect("checked").near);
    }
    if is_gate(view) {
        openings.push(view.expect("checked").near);
    }
    let mut actors: Vec<ActorSnap> = Vec::new();
    if !openings.is_empty() {
        for (rig, global) in &actors_q {
            let feet = world::bevy_to_game(global.translation()).to_array();
            let near = openings.iter().any(|f| {
                let l = f.local(feet);
                l[0].hypot(l[1]) <= fnv_sim::seam::SEAM_REACH
            });
            if !near {
                continue;
            }
            let id = rig.reference;
            let (root, space_streamer_world) = if view_actors.as_ref().is_some_and(|v| v.0.contains(&id)) {
                ("view", view_streamer.as_ref().map_or(0, |s| s.0.world))
            } else if staged_actors.as_ref().is_some_and(|s| s.0.contains(&id)) {
                ("staged", staged_streamer.as_ref().map_or(0, |s| s.0.world))
            } else {
                ("current", streamer_world)
            };
            let (band, target) = band_of(game, id);
            actors.push(ActorSnap {
                id,
                space: space_streamer_world,
                pos: feet,
                heading_deg: crate::dialogue_look::heading_deg(global.rotation()),
                root,
                fighter: fighters.as_ref().is_some_and(|f| f.is_fighter(id)),
                engage: game.is_some_and(|g| g.awareness.engage.contains_key(&fnv_sim::FormId(id))),
                band,
                target,
                phys: phys_state.as_ref().is_some_and(|p| p.has_collision(id))
                    || staged_phys
                        .as_ref()
                        .and_then(|s| s.0.as_deref())
                        .is_some_and(|p| p.has_collision(id)),
            });
        }
        actors.sort_by_key(|a| a.id);
        actors.dedup_by(|a, b| a.id == b.id);
        actors.truncate(MAX_ACTORS);
    }

    // Shadow sharing: donor/targets held by shadow_rate, caster counts from the
    // sun light's last visibility pass (summed over cascades).
    let mirror = mirror_share.as_ref().and_then(|m| m.0);
    let (donor, mut shadow_views_wanted): (Option<Entity>, Vec<Entity>) = match shadow_targets.as_deref().filter(|s| !s.is_empty()) {
        Some(shared) => {
            let mut wanted: Vec<Entity> = shared.donor.into_iter().collect();
            wanted.extend(shared.targets.iter().flatten());
            (shared.donor, wanted)
        }
        None => match mirror {
            Some((main, mirror_cam)) => (Some(main), vec![main, mirror_cam]),
            None => (None, Vec::new()),
        },
    };
    shadow_views_wanted.dedup();
    let mut shadow_views: Vec<ShadowViewSnap> = Vec::new();
    if let Some(visible) = cascades_q.iter().next() {
        for entity in shadow_views_wanted {
            if let Some(lists) = visible.entities.get(&entity) {
                let casters: u64 = lists.iter().map(|c| c.entities.len() as u64).sum();
                shadow_views.push(ShadowViewSnap { entity: entity.to_bits(), casters });
            }
        }
    }

    sink.seq = sink.seq.saturating_add(1);
    let staged_door = staged_link.map(|l| l.door);
    let events = derive_events(&mut sink.prev, world, staged_door, active, &actors);
    let snapshot = Snapshot {
        version: 2,
        seq: sink.seq,
        time_s,
        frame_ms,
        build: BuildSnap {
            commit: crate::build_commit().unwrap_or("unknown").to_string(),
            seamless_doors: seamless_settings.as_ref().is_some_and(|s| s.on),
            seamless_locations: seam_settings.as_ref().is_some_and(|s| s.on),
            sun_shadows: sky.as_ref().is_some_and(|s| s.shadows),
        },
        events,
        drawn_actors,
        player: PlayerSnap { world, cell, pos, heading_deg, pitch_deg },
        camera: CameraSnap { pos: cam_pos, heading_deg: cam_heading, pitch_deg: cam_pitch },
        seam: SeamSnap {
            active,
            staged_door,
            view_door: view.map(|l| l.door),
            slots: slots_snap,
            portal: portal_snaps,
            staged_plane: plane_snap(staged_link),
            view_plane: plane_snap(view),
        },
        streamers: StreamersSnap {
            current: streamer.as_ref().map_or_default(|s| counts_snap(s)),
            staged: staged_streamer.as_ref().map_or_default(|s| counts_snap(&s.0)),
            view: view_streamer.as_ref().map_or_default(|s| counts_snap(&s.0)),
        },
        lod: LodAllSnap {
            current: lod.as_ref().map_or(
                LodSnap { centre: None, pinned: false, terrain_rebuilds: 0 },
                |l| lod_snap(l),
            ),
            staged: staged_lod.as_ref().and_then(|s| s.0.as_ref()).map(lod_snap),
            view: view_lod.as_ref().and_then(|v| v.0.as_ref()).map(lod_snap),
        },
        sky: sky.as_ref().map_or_default(|s| SkySnap {
            weather: s.weather.form_id,
            climate: s.climate.form_id,
            hour: s.hour,
            seam_hold: s.seam_hold,
        }),
        shadow: ShadowSnap { donor: donor.map(|e| e.to_bits()), views: shadow_views },
        actors,
    };
    match serde_json::to_string(&snapshot) {
        Ok(line) => sink.write(&line),
        Err(e) => {
            warn!("state_json: cannot serialise snapshot ({e}); stream disabled");
            sink.file = None;
            sink.dead = true;
        }
    }
}
