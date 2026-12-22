//! Machine-readable game-state stream (JSONL) for diagnosing portal/seam behaviour
//! from data instead of screenshots: one JSON object per line, appended to the file
//! named by `NVF_STATE_JSON`; each normal line is also written over `<path>.last.json`
//! for quick reads. Unset `NVF_STATE_JSON` = disabled: no system, no file, and
//! [`note`] reads one flag. Open failure warns once and then disables silently.
//! Relative paths resolve against the process cwd; parent dirs are created. When
//! the file exceeds 64 MiB at a write it is renamed to `<path>.1` (replacing) and
//! a fresh file opened.
//!
//! Schema v3: every v2 key keeps its name and type; v3 adds keys.
//!
//! Lines: every played frame is sampled (`PlayState::Playing` when that state
//! exists; menus/paused frames are not), and a sample is written [`BURST`] played
//! frames later, so a walk-through or mark can still claim the frames before it. Every
//! `n`th sample is a normal line (`burst: false`); `n` is `NVF_STATE_JSON_EVERY`
//! (default [`EVERY`], 1 = every frame), read at start-up. A walk-through or a mark
//! makes the [`BURST`] samples before it, its own and the [`BURST`] after it burst
//! lines (`burst: true`); a frame that is both is written twice. Lines are in `frame`
//! order and `seq` rises by one per line. At exit everything held is written.
//!
//! Mark: F11 (`NVF_STATE_JSON_MARK_KEY`, a key name as in the bindings) records
//! `mark{n}`, makes the burst above, logs `state_json: mark <n> at frame <f>` and
//! saves the window as `<path>.mark-<n>.png`.
//!
//! `time_s` is the game's clock (`Game::time`, seconds of unpaused play) when the
//! script runtime is up, else played-frame count / 60. `frame_ms` is `Time<Real>`'s
//! last delta in ms (0.0 without it): the cadence of the renderer's instants, which
//! under pipelined rendering reaches a frame late and splits a long frame's time
//! unevenly over the rows after it (a short one, then a long one) [observed: the six
//! seam walk-throughs of 2026-12-21 against the log's wall-clock stamps]. `main_ms` is
//! the main thread's own time since the previous frame's sample (`Instant`, taken every
//! `Update`, 0.0 for the first): the frame a row belongs to, as the stress sampler times
//! it (`stress_sample.rs`).
//!
//! Events: noted where the engine logs them ([`note`]), so one that starts and ends
//! between two normal lines is kept. `events[]` is filled on normal lines only (those
//! since the previous normal line, in order), each with its `frame` and `t`
//! (`time_s`'s clock): `walk_through{door,partner,offset}` (a seam walk-through,
//! `world::apply_place_swap`; `offset` carries the left world's positions into the
//! entered one), `hand_over{from_door,to_door}` (`world::promote_view` traded two
//! gates' copies), `stage{door,seam}` / `release{door,seam}` (`world::stage_events`;
//! `seam` false for a seamless door), `band_change{actorid,from,to,target}` (the
//! `alert:` log's changes; `target` is whom the change is about: the one detected or
//! the alarm's owner).
//!
//! Field sources: `player.world` = current `Streamer::world` (fallback
//! `WorldData::world`); `player.cell` = the sim's player ref cell (`SimState`
//! `peek(PLAYER_REF).cell`, fallback `Streamer::interior` or 0); `player.pos` =
//! `Player::feet`; heading/pitch = `Player::{heading,pitch}` in degrees; `weapon` =
//! `Combat::player_weapon` (the Fists when unarmed); `weapon_out` =
//! `PlayerControl::weapon_out`; `shots` = `CombatStats::shots` (one per shot);
//! `reloads` = `WeaponAnim::reloads` (one per reload started); `magazine` =
//! `Combat::player_magazine` rounds loaded (null without a gun).
//! `camera` = the main camera (`fly::WorldCamera`, not a `portal::PortalCamera`,
//! as portal.rs queries it): pos via `world::bevy_to_game`, heading/pitch from
//! its forward vector in game space (compass heading, pitch negative down —
//! `Player::pitch`'s sign). `seam.active` = `PlaceSlots::seam` (fallback: a
//! staged/view link of kind `WorldGate`); doors = `Staged::place.link.door` and
//! `SeamViewLink.0.door`; slots = `PlaceSlots` ("A"/"B"/"C"); `seam.portal`,
//! `portal_parity`, `portal_full_view` = `portal::PortalStates`;
//! `seam.{staged,view}_plane` = that link's `near` `DoorFrame` (origin/normal in
//! the door's own world game coords, as stored), `WorldGate` links only, else null.
//! `streamers.*` = each streamer's `loaded`/`spawning` counts, its `loaded`,
//! `spawning` and `fades` cells, and `waiting_actors`: its placed actors parked until
//! their parts are read (`Streamer::waiting`). LOD entries = `LodState` / `StagedLod.0` /
//! `ViewLod.0`: centre = `chosen_centre()`, pinned = `centre_override.is_some()`,
//! rebuilds = `terrain_rebuilds`, `blocks_*` = `block_stats`. `sky` = `SkyState`
//! (weather/climate FormIDs, hour, seam_hold). `shadow.donor`/`views` =
//! `shadow_rate::SharedShadowTargets` (falling back to the legacy
//! `MirrorShadowShare` pair): donor/target camera entity ids (`Entity::to_bits`)
//! and, per view present in the sun light's `CascadesVisibleEntities`, caster
//! counts summed over cascades; `shadow.mode`/`detail` = `shadow_rate::ShadowDebug`.
//! `build` = `crate::build_commit()` (the startup stamp's mechanism), the
//! `seamless-doors`/`seamless-locations` rows' resources (`SeamlessSettings::on`,
//! `SeamSettings::on` — what the rows' get closures read), and `SkyState::shadows`
//! (the sun currently casting shadows, the in-force effect of the Sun shadows row).
//! `drawn_actors` = all drawn `ActorRig`s this frame.
//!
//! Actors: drawn `ActorRig`+`GlobalTransform` bodies whose game-space position
//! (converted with `world::bevy_to_game`, i.e. already in the current place's
//! frame) is within `fnv_sim::seam::SEAM_REACH` of an open seam opening
//! (`DoorLink::near` of a `WorldGate` staged/view link, frame-local XY distance,
//! as `npc_combat::seam_near` measures) or, with no opening open, of the player's
//! feet (XY; the camera's place without a player); the nearest [`MAX_ACTORS`] by
//! that distance, listed by id; `root` from the
//! `StagedActors`/`ViewActors` sets `world::staged_actors` / `world::view_actors`
//! maintain (else "current"); `space` = that root's streamer world. `heading_deg`
//! = compass facing [0,360) the simulation has (the reference's Z rotation, else
//! the placed reference's; the drawn one without either); `drawn_heading_deg` =
//! the drawn body's. `world_root_offset` = the translation (game axes) of the parent of
//! the place root the body hangs under (`WorldRoot`/`StagedRoot`/`ViewRoot`, found by
//! walking its parents), [0,0,0] for the current place. `velocity` = drawn feet's
//! units/s since the previous sample; null on an actor's first sample and whenever the
//! place root it hangs under, or that root's offset, differs from the previous sample's
//! (a walk-through, a hand-over, a re-stage: its position then moves with the frame, not
//! the actor). `band` = the
//! awareness state name lowered ("normal"/"alert"/"combat"/"lost"; an actor without
//! an entry is "normal", as `Awarenesses::state` reads it; "unknown" without a game);
//! `target` = awareness combat target FormID if any;
//! `fighter` = `Fighters::is_fighter`; `engage` = membership in
//! `Game::awareness.engage`; `package` = `RefExtra::current_package`; `activity` =
//! the AI's (null when `residents` does not run it); `stuck` = its stuck rule found
//! it stuck and it has not got past; `no_path` = a package set aside as out of
//! reach (GetTargetUnreachable) or a combat target out of reach; `phys_current` /
//! `phys_staged` = a body in that physics world: a character (`PhysState::npcs`, what
//! `residents` walks) or a reference body (`phys` = either). Schema 4 lists actors with
//! no seam open too (3 left `actors` empty then; see `drawn_actors` for scale).

use bevy::app::AppExit;
use bevy::camera::visibility::CascadesVisibleEntities;
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::view::screenshot::Screenshot;
use nvf_play::bindings::Binding;
use serde::Serialize;
use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::limbs::ActorRig;
use crate::npc_combat::Fighters;
use crate::place_layers::PlaceSlots;
use crate::portal::PortalStates;
use crate::shadow_rate::{MirrorShadowShare, ShadowDebug, ShadowViewDebug, SharedShadowTargets};
use crate::sky::SkyState;
use crate::world::{self, Streamer};

/// Names the stream's file; unset or empty, no stream.
const ENV: &str = "NVF_STATE_JSON";
/// Every this many played frames a normal line.
const EVERY: u64 = 30;
/// Played frames before and after a walk-through written as burst lines.
const BURST: usize = 15;
/// Sets [`EVERY`] for a run.
const EVERY_ENV: &str = "NVF_STATE_JSON_EVERY";
/// The key that marks a moment, and what overrides it. F11 has no default binding and no
/// dev tool's use.
const MARK_KEY: KeyCode = KeyCode::F11;
const MARK_ENV: &str = "NVF_STATE_JSON_MARK_KEY";
/// Actors reported at most (contract cap).
const MAX_ACTORS: usize = 64;
/// Rotate the JSONL past this size (checked per write).
const ROTATE_BYTES: u64 = 64 * 1024 * 1024;

/// Something the engine did, noted where it logs it (module notes).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum StateEvent {
    WalkThrough { door: u32, partner: u32, offset: [f32; 3] },
    HandOver { from_door: u32, to_door: u32 },
    Stage { door: u32, seam: bool },
    Release { door: Option<u32>, seam: bool },
    BandChange { actorid: u32, from: &'static str, to: &'static str, target: Option<u32> },
    Mark { n: u32 },
}

impl StateEvent {
    pub(crate) fn band_change(change: &fnv_game::awareness::Change) -> Self {
        StateEvent::BandChange { actorid: change.actor.0, from: band_name(change.from), to: band_name(change.to), target: change.about.map(|t| t.0) }
    }
}

fn band_name(state: fnv_game::awareness::State) -> &'static str {
    use fnv_game::awareness::State;
    match state {
        State::Normal => "normal",
        State::Alert => "alert",
        State::Combat => "combat",
        State::Lost => "lost",
    }
}

#[derive(Debug, Serialize)]
struct Stamped {
    frame: u32,
    t: f64,
    #[serde(flatten)]
    event: StateEvent,
}

/// Events noted since the stream last took them.
struct EventQueue {
    on: AtomicBool,
    pending: Mutex<Vec<StateEvent>>,
}

impl EventQueue {
    const fn new() -> Self {
        EventQueue { on: AtomicBool::new(false), pending: Mutex::new(Vec::new()) }
    }

    fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }

    fn push(&self, event: StateEvent) {
        if self.on.load(Ordering::Relaxed) {
            self.pending.lock().unwrap_or_else(PoisonError::into_inner).push(event);
        }
    }

    fn take(&self) -> Vec<StateEvent> {
        std::mem::take(&mut *self.pending.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

static EVENTS: EventQueue = EventQueue::new();

/// Record `event` for the stream; without `NVF_STATE_JSON` it is dropped.
pub(crate) fn note(event: StateEvent) {
    EVENTS.push(event);
}

pub struct StateJsonPlugin;

impl Plugin for StateJsonPlugin {
    fn build(&self, app: &mut App) {
        if std::env::var_os(ENV).is_none_or(|v| v.is_empty()) {
            return;
        }
        EVENTS.set_on(true);
        app.world_mut().get_resource_or_insert_with(ShadowDebug::default).on = true;
        // Last: after transform propagation, the visibility pass, the portal cameras and
        // the actor sets, so every value is this frame's; before the frame counter moves
        // on, so `frame` is the one the frame's log lines name.
        app.add_systems(Last, emit.before(bevy::diagnostic::update_frame_count));
    }
}

/// `<path>` with `suffix` appended (`state.jsonl` + `.last.json` / `.1`).
fn suffixed(path: &std::path::Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// The last [`BURST`] samples, held so a walk-through can still make them burst lines.
struct Delay<T> {
    /// Each with whether it is a burst line.
    held: VecDeque<(T, bool)>,
    /// Samples after the last walk-through still to be burst lines.
    after: usize,
}

impl<T> Default for Delay<T> {
    fn default() -> Self {
        Delay { held: VecDeque::new(), after: 0 }
    }
}

impl<T> Delay<T> {
    /// Hold this frame's `item` (`crossed`: the player walked through a seam in it) and
    /// give back the one that leaves the window.
    fn push(&mut self, item: T, crossed: bool) -> Option<(T, bool)> {
        self.held.push_back((item, false));
        if crossed {
            self.held.iter_mut().for_each(|h| h.1 = true);
            self.after = BURST;
        } else if self.after > 0 {
            self.after -= 1;
            if let Some(h) = self.held.back_mut() {
                h.1 = true;
            }
        }
        if self.held.len() > BURST { self.held.pop_front() } else { None }
    }
}

/// One sampled frame.
struct Held {
    snap: Snapshot,
    /// Virtual seconds at the sample (for velocities).
    at: f64,
    /// `Some`: also a normal line, with these events.
    normal: Option<Vec<Stamped>>,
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
    /// When [`emit`] last ran (`main_ms`).
    last_run: Option<std::time::Instant>,
    /// Events stamped since the last normal sample.
    events: Vec<Stamped>,
    /// A seam walk-through since the last sample.
    crossed: bool,
    /// A mark since the last sample.
    marked: bool,
    marks: u32,
    /// Set by [`Sink::open`]: played frames between normal lines, and the mark key.
    every: u64,
    mark_key: Option<KeyCode>,
    delay: Delay<Held>,
}

impl Drop for Sink {
    fn drop(&mut self) {
        self.flush();
    }
}

impl Sink {
    /// Open the stream (once): `None` path disables silently.
    fn open(&mut self) {
        self.tried = true;
        let Some(raw) = std::env::var_os(ENV).filter(|v| !v.is_empty()) else { return };
        self.every = std::env::var(EVERY_ENV).map_or(EVERY, |v| {
            v.parse::<u64>().ok().filter(|n| *n > 0).unwrap_or_else(|| {
                warn!("state_json: {EVERY_ENV}={v} is not a positive number; using {EVERY}");
                EVERY
            })
        });
        let key = std::env::var(MARK_ENV).map_or(MARK_KEY, |v| {
            Binding::parse(&v).ok().and_then(|b| b.key).unwrap_or_else(|| {
                warn!("state_json: {MARK_ENV}={v} is not a key; using {MARK_KEY:?}");
                MARK_KEY
            })
        });
        self.mark_key = Some(key);
        info!("state_json: a normal line every {} played frames; mark key {key:?}", self.every);
        self.open_at(PathBuf::from(raw));
    }

    /// A failed open warns once and disables.
    fn open_at(&mut self, path: PathBuf) {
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

    /// Stamp `events` with this frame and time.
    fn stamp(&mut self, events: Vec<StateEvent>, frame: u32, t: f64) {
        for event in events {
            self.crossed |= matches!(event, StateEvent::WalkThrough { .. });
            self.events.push(Stamped { frame, t, event });
        }
    }

    /// Record a mark and claim the samples held; the next sample counts as its frame.
    fn mark(&mut self, frame: u32, t: f64) -> u32 {
        self.marks += 1;
        self.marked = true;
        self.delay.held.iter_mut().for_each(|h| h.1 = true);
        self.events.push(Stamped { frame, t, event: StateEvent::Mark { n: self.marks } });
        self.marks
    }

    /// Hold this frame's sample (`normal`: a normal line's frame) and write the one that
    /// leaves the window.
    fn sample(&mut self, snap: Snapshot, at: f64, normal: bool) {
        let normal = normal.then(|| std::mem::take(&mut self.events));
        let crossed = std::mem::take(&mut self.crossed);
        let marked = std::mem::take(&mut self.marked);
        if let Some((held, burst)) = self.delay.push(Held { snap, at, normal }, crossed || marked) {
            self.write_held(held, burst);
        }
    }

    /// Write everything held; events since the last normal line go with the newest sample.
    fn flush(&mut self) {
        if !self.events.is_empty() {
            if let Some((newest, _)) = self.delay.held.back_mut() {
                newest.normal.get_or_insert_default().append(&mut self.events);
            }
        }
        while let Some((held, burst)) = self.delay.held.pop_front() {
            self.write_held(held, burst);
        }
    }

    fn write_held(&mut self, mut held: Held, burst: bool) {
        if burst {
            held.snap.burst = true;
            self.write_line(&mut held.snap, false);
        }
        if let Some(events) = held.normal.take() {
            held.snap.burst = false;
            held.snap.events = events;
            self.write_line(&mut held.snap, true);
        }
    }

    /// Number `snap` and append it; a `normal` line also refreshes `<path>.last.json`.
    fn write_line(&mut self, snap: &mut Snapshot, normal: bool) {
        if !self.enabled() {
            return;
        }
        self.seq = self.seq.saturating_add(1);
        snap.seq = self.seq;
        match serde_json::to_string(snap) {
            Ok(line) => self.write(&line, normal),
            Err(e) => {
                warn!("state_json: cannot serialise snapshot ({e}); stream disabled");
                self.file = None;
                self.dead = true;
            }
        }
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

    /// Append one line, refreshing the snapshot file when `last`; any write error warns
    /// once and disables the stream for the rest of the run.
    fn write(&mut self, line: &str, last: bool) {
        self.rotate_if_big();
        let mut failed: Option<std::io::Error> = None;
        if let Some(file) = self.file.as_mut() {
            if let Err(e) = writeln!(file, "{line}").and_then(|()| file.flush()) {
                failed = Some(e);
            }
        }
        if last && failed.is_none() {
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

#[derive(Default, Serialize)]
struct Snapshot {
    version: u32,
    seq: u64,
    frame: u32,
    burst: bool,
    time_s: f64,
    frame_ms: f32,
    main_ms: f32,
    build: BuildSnap,
    events: Vec<Stamped>,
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

#[derive(Default, Serialize)]
struct BuildSnap {
    commit: &'static str,
    seamless_doors: bool,
    seamless_locations: bool,
    sun_shadows: bool,
}

#[derive(Default, Serialize)]
struct PlayerSnap {
    world: u32,
    cell: u32,
    pos: [f32; 3],
    heading_deg: f32,
    pitch_deg: f32,
    weapon: Option<u32>,
    weapon_out: bool,
    shots: u32,
    reloads: u32,
    magazine: Option<u32>,
}

#[derive(Default, Serialize)]
struct CameraSnap {
    pos: [f32; 3],
    heading_deg: f32,
    pitch_deg: f32,
}

#[derive(Default, Serialize)]
struct SeamSnap {
    active: bool,
    staged_door: Option<u32>,
    view_door: Option<u32>,
    slots: SlotsSnap,
    portal: [PortalSnap; 2],
    portal_parity: bool,
    portal_full_view: bool,
    staged_plane: Option<PlaneSnap>,
    view_plane: Option<PlaneSnap>,
}

#[derive(Default, Serialize)]
struct PortalSnap {
    slot: u32,
    door: Option<u32>,
    on: bool,
    rect: Option<[u32; 4]>,
}

#[derive(Serialize)]
struct PlaneSnap {
    origin: [f32; 3],
    normal: [f32; 2],
    half_width: f32,
    height: f32,
}

#[derive(Default, Serialize)]
struct SlotsSnap {
    current: &'static str,
    staged: Option<&'static str>,
    view: Option<&'static str>,
    seam: bool,
}

#[derive(Default, Serialize)]
struct CountsSnap {
    loaded: u64,
    spawning: u64,
    loaded_cells: Vec<[i32; 2]>,
    spawning_cells: Vec<[i32; 2]>,
    fading_cells: Vec<[i32; 2]>,
    waiting_actors: u64,
}

#[derive(Default, Serialize)]
struct StreamersSnap {
    current: CountsSnap,
    staged: CountsSnap,
    view: CountsSnap,
}

#[derive(Default, Serialize)]
struct LodAllSnap {
    current: LodSnap,
    staged: Option<LodSnap>,
    view: Option<LodSnap>,
}

#[derive(Default, Serialize)]
struct LodSnap {
    centre: Option<[i32; 2]>,
    pinned: bool,
    terrain_rebuilds: u64,
    blocks_spawned: u64,
    blocks_rebuilt: u64,
}

#[derive(Default, Serialize)]
struct SkySnap {
    weather: u32,
    climate: u32,
    hour: f32,
    seam_hold: bool,
}

#[derive(Default, Serialize)]
struct ShadowSnap {
    donor: Option<u64>,
    views: Vec<ShadowViewSnap>,
    mode: &'static str,
    detail: Vec<ShadowDetail>,
}

#[derive(Serialize)]
struct ShadowViewSnap {
    entity: u64,
    casters: u64,
}

/// `shadow_rate::ShadowViewDebug`, field for field.
#[derive(Serialize)]
struct ShadowDetail {
    view: u64,
    portal: Option<u8>,
    own_maps: bool,
    casters_current: [u32; 4],
    casters_staged: [u32; 4],
    casters_view: [u32; 4],
    casters_shared: [u32; 4],
    redrawn: u8,
}

impl From<&ShadowViewDebug> for ShadowDetail {
    fn from(v: &ShadowViewDebug) -> Self {
        ShadowDetail {
            view: v.view,
            portal: v.portal,
            own_maps: v.own_maps,
            casters_current: v.casters_current,
            casters_staged: v.casters_staged,
            casters_view: v.casters_view,
            casters_shared: v.casters_shared,
            redrawn: v.redrawn,
        }
    }
}

#[derive(Default, Serialize)]
struct ActorSnap {
    id: u32,
    space: u32,
    pos: [f32; 3],
    heading_deg: f32,
    drawn_heading_deg: f32,
    velocity: Option<[f32; 3]>,
    root: &'static str,
    world_root_offset: [f32; 3],
    /// The place root's kind (0 current, 1 staged, 2 view) and offset, for [`velocity`].
    #[serde(skip)]
    under: Under,
    fighter: bool,
    engage: bool,
    band: &'static str,
    target: Option<u32>,
    package: Option<u32>,
    activity: Option<fnv_ai::Activity>,
    stuck: bool,
    no_path: bool,
    phys: bool,
    phys_current: bool,
    phys_staged: bool,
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
        blocks_spawned: state.block_stats.spawned as u64,
        blocks_rebuilt: state.block_stats.rebuilt as u64,
    }
}

fn cell_list<'a>(cells: impl Iterator<Item = &'a (i32, i32)>) -> Vec<[i32; 2]> {
    let mut list: Vec<[i32; 2]> = cells.map(|&(x, y)| [x, y]).collect();
    list.sort_unstable();
    list
}

fn counts_snap(streamer: &Streamer) -> CountsSnap {
    CountsSnap {
        loaded: streamer.loaded.len() as u64,
        spawning: streamer.spawning.len() as u64,
        loaded_cells: cell_list(streamer.loaded.keys()),
        spawning_cells: cell_list(streamer.spawning.keys()),
        fading_cells: cell_list(streamer.fades.keys()),
        waiting_actors: streamer.waiting.len() as u64,
    }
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

/// Shadow sharing: donor/targets held by shadow_rate, caster counts from the sun light's
/// last visibility pass (summed over cascades), and shadow_rate's per-view detail.
fn shadow_snap(shared: Option<&SharedShadowTargets>, mirror: Option<&MirrorShadowShare>, visible: Option<&CascadesVisibleEntities>, debug: Option<&ShadowDebug>) -> ShadowSnap {
    let (donor, mut wanted): (Option<Entity>, Vec<Entity>) = match shared.filter(|s| !s.is_empty()) {
        Some(shared) => {
            let mut wanted: Vec<Entity> = shared.donor.into_iter().collect();
            wanted.extend(shared.targets.iter().flatten());
            (shared.donor, wanted)
        }
        None => match mirror.and_then(|m| m.0) {
            Some((main, mirror_cam)) => (Some(main), vec![main, mirror_cam]),
            None => (None, Vec::new()),
        },
    };
    wanted.dedup();
    let views = visible.map_or_else(Vec::new, |visible| {
        wanted
            .into_iter()
            .filter_map(|entity| {
                let lists = visible.entities.get(&entity)?;
                Some(ShadowViewSnap { entity: entity.to_bits(), casters: lists.iter().map(|c| c.entities.len() as u64).sum() })
            })
            .collect()
    });
    ShadowSnap {
        donor: donor.map(|e| e.to_bits()),
        views,
        mode: debug.map_or("", |d| d.mode),
        detail: debug.map_or_else(Vec::new, |d| d.views.iter().map(ShadowDetail::from).collect()),
    }
}

/// An actor's awareness band and combat target, from `Game::awareness`: no entry is
/// Normal, as `Awarenesses::state` reads it; "unknown" without a game.
fn band_of(game: Option<&fnv_game::Game<'_>>, id: u32) -> (&'static str, Option<u32>) {
    let Some(game) = game else { return ("unknown", None) };
    let form = fnv_sim::FormId(id);
    (band_name(game.awareness.state(form)), game.awareness.get(form).and_then(|a| a.combat_target()).map(|(t, _)| t.0))
}

/// Whether physics world `p` holds a body of actor `id`: the character `residents`
/// walks, or a body of the reference itself.
fn has_body(p: &nvf_play::phys::PhysState, id: u32) -> bool {
    p.npcs.contains_key(&id) || p.has_collision(id)
}

/// The compass heading a drawn body faces: its global rotation carries the world root's
/// game-to-Bevy turn (`world::game_to_bevy`), which is taken off first.
fn drawn_heading_deg(global: Quat) -> f32 {
    crate::dialogue_look::heading_deg(world::game_to_bevy().rotation.inverse() * global)
}

/// The place root a body hangs under: its kind (0 current, 1 staged, 2 view) and the
/// translation its parent carries, game axes. `None` when no place root is above it.
type Under = Option<(u8, [f32; 3])>;

type RootKinds<'w, 's> = Query<'w, 's, (Option<&'static world::WorldRoot>, Option<&'static world::StagedRoot>, Option<&'static world::ViewRoot>)>;

fn under_root(start: Entity, parents: &Query<&ChildOf>, kinds: &RootKinds, transforms: &Query<&Transform>) -> Under {
    let mut e = start;
    for _ in 0..32 {
        if let Ok((w, s, v)) = kinds.get(e) {
            let kind = if w.is_some() { Some(0) } else if s.is_some() { Some(1) } else { v.map(|_| 2) };
            if let Some(kind) = kind {
                let parent = parents.get(e).ok()?.parent();
                return Some((kind, world::bevy_to_game(transforms.get(parent).ok()?.translation).to_array()));
            }
        }
        e = parents.get(e).ok()?.parent();
    }
    None
}

/// Units a second from `from` to `to`, `dt` seconds apart. `None` unless the body hung
/// under the same place root, at the same offset, in both samples: otherwise the frame
/// moved (a walk-through, a hand-over, a re-stage), not the actor.
fn velocity(from: [f32; 3], to: [f32; 3], from_under: Under, to_under: Under, dt: f64) -> Option<[f32; 3]> {
    (dt > 0.0 && from_under.is_some() && from_under == to_under).then(|| std::array::from_fn(|i| (f64::from(to[i] - from[i]) / dt) as f32))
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

/// The player's weapon inputs.
type WeaponInputs<'w> = (
    Option<Res<'w, nvf_play::combat::Combat>>,
    Option<Res<'w, nvf_play::combat::CombatStats>>,
    Option<Res<'w, nvf_play::combat::WeaponAnim>>,
    Option<Res<'w, nvf_play::control::PlayerControl>>,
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
    Option<Res<'w, crate::residents::Residents>>,
);

/// The environment inputs (sky, rows, shadows, portals, clocks).
type EnvInputs<'w> = (
    Option<Res<'w, SkyState>>,
    Option<Res<'w, nvf_play::seamless::SeamlessSettings>>,
    Option<Res<'w, nvf_play::seamless::seam::SeamSettings>>,
    Option<Res<'w, SharedShadowTargets>>,
    Option<Res<'w, MirrorShadowShare>>,
    Option<Res<'w, ShadowDebug>>,
    Option<Res<'w, PortalStates>>,
    Option<Res<'w, Time<bevy::time::Real>>>,
    Option<Res<'w, Time<bevy::time::Virtual>>>,
    Option<Res<'w, FrameCount>>,
);

#[allow(clippy::too_many_arguments)] // a Bevy system: its parameters
fn emit(
    mut sink: Local<Sink>,
    seam_inputs: SeamInputs,
    weapon_inputs: WeaponInputs,
    place_inputs: PlaceInputs,
    env_inputs: EnvInputs,
    mut exits: MessageReader<AppExit>,
    actors_q: Query<(Entity, &ActorRig, &GlobalTransform)>,
    camera_q: Query<(&Camera, &GlobalTransform), (crate::fly::WorldCamera, Without<crate::portal::PortalCamera>)>,
    cascades_q: Query<&CascadesVisibleEntities, With<DirectionalLight>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut commands: Commands,
    parents: Query<&ChildOf>,
    root_kinds: RootKinds,
    transforms: Query<&Transform>,
) {
    if !sink.tried {
        sink.open();
    }
    if !sink.enabled() {
        EVENTS.set_on(false);
        return;
    }
    let now = std::time::Instant::now();
    let main_ms = sink.last_run.replace(now).map_or(0.0, |t| (now - t).as_secs_f32() * 1000.0);
    let (player, streamer, world_data, slots, staged, view_link, play_state, script, sim) = seam_inputs;
    let (combat, combat_stats, weapon_anim, control) = weapon_inputs;
    let (lod, staged_lod, view_lod, staged_streamer, view_streamer, staged_actors, view_actors, fighters, phys_state, staged_phys, residents) = place_inputs;
    let (sky, seamless_settings, seam_settings, shadow_targets, mirror_share, shadow_debug, portal_states, time_real, time_virtual, frames) = env_inputs;

    // Menus/paused frames are not sampled; their events are still stamped.
    let playing = !play_state.as_ref().is_some_and(|s| *s.get() != nvf_play::PlayState::Playing);
    sink.played_frames += u64::from(playing);
    let game = script.as_deref().and_then(|s| s.rt.as_ref()).map(|rt| &rt.game);
    let time_s = game.map_or(sink.played_frames as f64 / 60.0, |g| g.time);
    let frame = frames.as_ref().map_or(0, |f| f.0);
    sink.stamp(EVENTS.take(), frame, time_s);
    if keys.zip(sink.mark_key).is_some_and(|(keys, key)| keys.just_pressed(key)) {
        let n = sink.mark(frame, time_s);
        info!("state_json: mark {n} at frame {frame}");
        if let Some(path) = &sink.path {
            let shot = suffixed(path, &format!(".mark-{n}.png"));
            commands.spawn(Screenshot::primary_window()).observe(nvf_play::window_shot::save_to_disk(shot));
        }
    }
    if playing {
        let at = time_virtual.as_ref().map_or(0.0, |t| t.elapsed_secs_f64());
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

        let camera = camera_q.iter().next().map_or_default(|(_, gt)| {
            let f = gt.rotation() * Vec3::NEG_Z;
            let g = Vec3::new(f.x, -f.z, f.y).normalize_or_zero();
            CameraSnap {
                pos: world::bevy_to_game(gt.translation()).to_array(),
                heading_deg: g.x.atan2(g.y).to_degrees().rem_euclid(360.0),
                pitch_deg: g.z.clamp(-1.0, 1.0).asin().to_degrees(),
            }
        });

        let staged_link = staged.as_ref().and_then(|s| s.place.as_ref()).map(|p| p.link);
        let view = view_link.as_ref().and_then(|v| v.0);
        let is_gate = |link: Option<nvf_play::seamless::DoorLink>| link.is_some_and(|l| l.kind == fnv_sim::refs::LinkKind::WorldGate);
        let active = slots.as_ref().map_or_else(|| is_gate(staged_link) || is_gate(view), |s| s.seam);
        let slots_snap = match slots.as_ref() {
            Some(s) => SlotsSnap { current: slot_name(s.current), staged: s.staged.map(slot_name), view: s.view.map(slot_name), seam: s.seam },
            None => SlotsSnap { current: "A", ..default() },
        };
        let portals = portal_states.as_deref();
        let portal = std::array::from_fn(|slot| {
            let p = portals.map_or_default(|s| s.slots[slot]);
            PortalSnap { slot: slot as u32, door: p.door, on: p.on, rect: p.rect }
        });

        let drawn_actors = actors_q.iter().count() as u64;
        let openings = [staged_link, view].map(|l| l.filter(|l| l.kind == fnv_sim::refs::LinkKind::WorldGate).map(|l| l.near));
        let any_opening = openings.iter().any(Option::is_some);
        let centre = player.as_ref().map_or(camera.pos, |p| p.feet);
        let mut found: Vec<(f32, ActorSnap)> = Vec::new();
        {
            let previous = sink.delay.held.back().map(|(h, _)| h);
            let days = sim.as_ref().and_then(|s| s.world.calendar().ok()).map_or(0.0, |c| c.days_passed);
            for (entity, rig, global) in &actors_q {
                let feet = world::bevy_to_game(global.translation()).to_array();
                // From the nearest open seam opening, or from the player with none open.
                let reach = if any_opening {
                    openings.iter().flatten().map(|f| {
                        let l = f.local(feet);
                        l[0].hypot(l[1])
                    }).fold(f32::INFINITY, f32::min)
                } else {
                    (feet[0] - centre[0]).hypot(feet[1] - centre[1])
                };
                if reach > fnv_sim::seam::SEAM_REACH {
                    continue;
                }
                let id = rig.reference;
                let form = fnv_sim::FormId(id);
                let under = under_root(entity, &parents, &root_kinds, &transforms);
                let (root, space) = if view_actors.as_ref().is_some_and(|v| v.0.contains(&id)) {
                    ("view", view_streamer.as_ref().map_or(0, |s| s.0.world))
                } else if staged_actors.as_ref().is_some_and(|s| s.0.contains(&id)) {
                    ("staged", staged_streamer.as_ref().map_or(0, |s| s.0.world))
                } else {
                    ("current", streamer_world)
                };
                let drawn = drawn_heading_deg(global.rotation());
                let facing = sim.as_ref().and_then(|s| s.world.peek(form).map(|r| r.rot[2]).or_else(|| s.world.placed.get(form).map(|p| p.rot[2])));
                let (band, target) = band_of(game, id);
                let extra = game.and_then(|g| g.extra.get(&form));
                let motion = residents.as_ref().and_then(|r| r.motion_state(id));
                let phys_current = phys_state.as_ref().is_some_and(|p| has_body(p, id));
                let phys_staged = staged_phys.as_ref().and_then(|s| s.0.as_deref()).is_some_and(|p| has_body(p, id));
                found.push((reach, ActorSnap {
                    id,
                    space,
                    pos: feet,
                    heading_deg: facing.map_or(drawn, |r| r.to_degrees().rem_euclid(360.0)),
                    drawn_heading_deg: drawn,
                    velocity: previous.and_then(|p| {
                        let i = p.snap.actors.binary_search_by_key(&id, |a| a.id).ok()?;
                        velocity(p.snap.actors[i].pos, feet, p.snap.actors[i].under, under, at - p.at)
                    }),
                    root,
                    world_root_offset: under.map_or([0.0; 3], |u| u.1),
                    under,
                    fighter: fighters.as_ref().is_some_and(|f| f.is_fighter(id)),
                    engage: game.is_some_and(|g| g.awareness.engage.contains_key(&form)),
                    band,
                    target,
                    package: extra.and_then(|e| e.current_package).map(|p| p.0),
                    activity: motion.map(|m| m.0),
                    stuck: motion.is_some_and(|m| m.1),
                    no_path: game.is_some_and(|g| g.awareness.tactics.out_of_reach.contains_key(&form))
                        || extra.is_some_and(|e| e.package_blocked.values().any(|&until| until > days)),
                    phys: phys_current || phys_staged,
                    phys_current,
                    phys_staged,
                }));
            }
        }
        let actors = nearest_by_id(found);

        let snap = Snapshot {
            version: 4,
            seq: 0,
            frame,
            burst: false,
            time_s,
            frame_ms: time_real.as_ref().map_or(0.0, |t| t.delta_secs() * 1000.0),
            main_ms,
            build: BuildSnap {
                commit: crate::build_commit().unwrap_or("unknown"),
                seamless_doors: seamless_settings.as_ref().is_some_and(|s| s.on),
                seamless_locations: seam_settings.as_ref().is_some_and(|s| s.on),
                sun_shadows: sky.as_ref().is_some_and(|s| s.shadows),
            },
            events: Vec::new(),
            drawn_actors,
            player: PlayerSnap {
                world,
                cell,
                pos,
                heading_deg,
                pitch_deg,
                weapon: combat.as_ref().and_then(|c| c.player_weapon()).map(|w| w.0),
                weapon_out: control.as_ref().is_some_and(|c| c.weapon_out),
                shots: combat_stats.as_ref().map_or(0, |s| s.shots),
                reloads: weapon_anim.as_ref().map_or(0, |a| a.reloads),
                magazine: combat.as_ref().zip(sim.as_ref()).and_then(|(c, s)| c.player_magazine(s)).map(|(loaded, ..)| loaded),
            },
            camera,
            seam: SeamSnap {
                active,
                staged_door: staged_link.map(|l| l.door),
                view_door: view.map(|l| l.door),
                slots: slots_snap,
                portal,
                portal_parity: portals.is_some_and(|p| p.parity),
                portal_full_view: portals.is_some_and(|p| p.full_view),
                staged_plane: plane_snap(staged_link),
                view_plane: plane_snap(view),
            },
            streamers: StreamersSnap {
                current: streamer.as_ref().map_or_default(|s| counts_snap(s)),
                staged: staged_streamer.as_ref().map_or_default(|s| counts_snap(&s.0)),
                view: view_streamer.as_ref().map_or_default(|s| counts_snap(&s.0)),
            },
            lod: LodAllSnap {
                current: lod.as_ref().map_or_default(|l| lod_snap(l)),
                staged: staged_lod.as_ref().and_then(|s| s.0.as_ref()).map(lod_snap),
                view: view_lod.as_ref().and_then(|v| v.0.as_ref()).map(lod_snap),
            },
            sky: sky.as_ref().map_or_default(|s| SkySnap {
                weather: s.weather.form_id,
                climate: s.climate.form_id,
                hour: s.hour,
                seam_hold: s.seam_hold,
            }),
            shadow: shadow_snap(shadow_targets.as_deref(), mirror_share.as_deref(), cascades_q.iter().next(), shadow_debug.as_deref()),
            actors,
        };
        let normal = sink.played_frames.is_multiple_of(sink.every);
        sink.sample(snap, at, normal);
    }
    if exits.read().next().is_some() {
        sink.flush();
    }
}

/// The nearest [`MAX_ACTORS`] of `found` (each with its distance from the reference
/// point), listed by id, one line per id (the previous sample's are looked up by id).
fn nearest_by_id(mut found: Vec<(f32, ActorSnap)>) -> Vec<ActorSnap> {
    if found.len() > MAX_ACTORS {
        found.select_nth_unstable_by(MAX_ACTORS, |a, b| a.0.total_cmp(&b.0));
        found.truncate(MAX_ACTORS);
    }
    let mut actors: Vec<ActorSnap> = found.into_iter().map(|(_, a)| a).collect();
    actors.sort_by_key(|a| a.id);
    actors.dedup_by_key(|a| a.id);
    actors
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: StateEvent = StateEvent::BandChange { actorid: 7, from: "normal", to: "alert", target: Some(20) };
    const DOWN: StateEvent = StateEvent::BandChange { actorid: 7, from: "alert", to: "normal", target: None };
    const CROSSING: StateEvent = StateEvent::WalkThrough { door: 1, partner: 2, offset: [1000.0, 0.0, 0.0] };

    #[test]
    fn noted_events_keep_their_order_and_nothing_is_recorded_when_off() {
        let queue = EventQueue::new();
        queue.push(CROSSING);
        assert!(queue.take().is_empty(), "off without the stream");
        queue.set_on(true);
        queue.push(UP);
        queue.push(DOWN);
        assert_eq!(queue.take(), [UP, DOWN]);
        assert!(queue.take().is_empty());
    }

    #[test]
    fn lines_keep_frame_order_with_a_burst_around_a_crossing_and_every_event_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("state.jsonl");
        let mut sink = Sink::default();
        sink.open_at(path.clone());
        for frame in 1..=70u32 {
            // Two opposite changes between two normal lines, a walk-through, and an event
            // after the last normal line.
            match frame {
                31 => sink.stamp(vec![UP], frame, 0.0),
                32 => sink.stamp(vec![DOWN], frame, 0.0),
                40 => sink.stamp(vec![CROSSING], frame, 0.0),
                65 => sink.stamp(vec![UP], frame, 0.0),
                _ => {}
            }
            sink.sample(Snapshot { frame, ..default() }, f64::from(frame), frame % 30 == 0);
        }
        sink.flush();
        let lines: Vec<serde_json::Value> = std::fs::read_to_string(&path)
            .expect("stream")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json line"))
            .collect();
        let num = |v: &serde_json::Value, key: &str| v[key].as_u64().expect("number");
        for pair in lines.windows(2) {
            assert!(num(&pair[0], "frame") <= num(&pair[1], "frame"), "frame order");
            assert_eq!(num(&pair[1], "seq"), num(&pair[0], "seq") + 1);
        }
        let frames = |burst: bool| lines.iter().filter(|l| l["burst"] == burst).map(|l| num(l, "frame")).collect::<Vec<_>>();
        assert_eq!(frames(true), (25..=55).collect::<Vec<u64>>());
        assert_eq!(frames(false), [30, 60, 70]);
        let events: Vec<(u64, &str)> = lines
            .iter()
            .flat_map(|l| l["events"].as_array().expect("events"))
            .map(|e| (num(e, "frame"), e["kind"].as_str().expect("kind")))
            .collect();
        assert_eq!(events, [(31, "band_change"), (32, "band_change"), (40, "walk_through"), (65, "band_change")]);
    }

    #[test]
    fn a_drawn_bodys_heading_leaves_out_the_world_roots_axis_turn() {
        for heading in [0.0f32, 45.0, 130.0, 200.0, 315.0] {
            // A body turned as `nav::show_actor` turns it, under a world root.
            let global = world::game_to_bevy().rotation * Quat::from_rotation_z(-heading.to_radians());
            let got = drawn_heading_deg(global);
            let off = (got - heading + 180.0).rem_euclid(360.0) - 180.0;
            assert!(off.abs() < 0.1, "heading {heading} read as {got}");
        }
    }

    #[test]
    fn a_restaged_or_retagged_body_has_no_velocity() {
        let (a, b) = ([100.0, 0.0, 0.0], [102.0, 4.0, 0.0]);
        let view = Some((2, [-5000.0, 0.0, 0.0]));
        assert_eq!(velocity(a, b, view, view, 0.5), Some([4.0, 8.0, 0.0]));
        // The view copy re-staged at another offset: its drawn position jumps by the offsets.
        assert_eq!(velocity(a, [90_000.0, -2.0, 0.0], view, Some((2, [-1000.0, 0.0, 0.0])), 0.5), None);
        // The root traded markers (a hand-over or walk-through), the offset the same or not.
        assert_eq!(velocity(a, b, view, Some((1, [-5000.0, 0.0, 0.0])), 0.5), None);
        assert_eq!(velocity(a, b, None, None, 0.5), None, "no root found");
        assert_eq!(velocity(a, b, view, view, 0.0), None, "no time passed");
    }

    #[test]
    fn every_frame_of_the_window_is_a_burst_line_once_even_on_a_normal_frame() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("state.jsonl");
        let mut sink = Sink::default();
        sink.open_at(path.clone());
        for frame in 1..=100u32 {
            if frame == 60 {
                sink.stamp(vec![CROSSING], frame, 0.0);
            }
            // 60 is a normal frame as well as the crossing's.
            sink.sample(Snapshot { frame, ..default() }, f64::from(frame), frame % 30 == 0);
        }
        sink.flush();
        let text = std::fs::read_to_string(&path).expect("stream");
        let frames: Vec<(u64, bool)> = text
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).expect("json"))
            .map(|l| (l["frame"].as_u64().expect("frame"), l["burst"].as_bool().expect("burst")))
            .collect();
        let burst: Vec<u64> = frames.iter().filter(|f| f.1).map(|f| f.0).collect();
        assert_eq!(burst, (45..=75).collect::<Vec<u64>>(), "31 frames, each once");
        assert_eq!(frames.iter().filter(|f| f.0 == 60).count(), 2, "burst and normal");
    }

    #[test]
    fn past_the_cap_the_nearest_actors_are_kept_and_listed_by_id() {
        // 100 actors in reach, the nearer the higher the id: the 64 nearest stay.
        let found = (0..100u32).map(|i| (i as f32 * 10.0, ActorSnap { id: 1000 - i, ..default() })).collect();
        let ids: Vec<u32> = nearest_by_id(found).iter().map(|a| a.id).collect();
        assert_eq!(ids, (937..=1000).collect::<Vec<u32>>());
        let twice = vec![(5.0, ActorSnap { id: 7, ..default() }), (1.0, ActorSnap { id: 7, ..default() }), (3.0, ActorSnap { id: 2, ..default() })];
        assert_eq!(nearest_by_id(twice).iter().map(|a| a.id).collect::<Vec<_>>(), [2, 7], "one line per id");
    }
}
