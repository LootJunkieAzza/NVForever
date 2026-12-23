//! Machine-readable game-state stream (JSONL) for diagnosing portal/seam behaviour
//! from data instead of screenshots: one JSON object per line, appended to the file
//! named by `NVF_STATE_JSON`; each normal line is also written over `<path>.last.json`
//! for quick reads. Unset `NVF_STATE_JSON` = disabled: no system, no file, and
//! [`note`] reads one flag. Open failure warns once and then disables silently.
//! Relative paths resolve against the process cwd; parent dirs are created. When
//! the file exceeds 64 MiB at a write it is renamed to `<path>.1` (replacing) and
//! a fresh file opened.
//!
//! Schema v5: every v2-v4 key keeps its name and type; v3-v5 add keys (v5: per-actor cell
//! and fade, the rig's own ranges, `first_drawn_frame`, the named parked actors, fade
//! levels per cell, `blocks_fading`).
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
//! `spawning` and `fades` cells (`fading_cells`: coords only), `fade_levels` (the same
//! cells with `Streamer::fades`' level 0..1, its dither step 0..16 and `dir`: "in" or
//! "out"), `waiting_actors` (the count of `Streamer::waiting`, the placed actors parked
//! until their parts are read) and `waiting_list` (those actors, nearest the seam
//! opening or the player first, at most [`MAX_WAITING`]; see below). LOD entries =
//! `LodState` / `StagedLod.0` /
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
//!
//! Fade fields (schema 5). Per listed actor: `cell` = the grid cell whose entity the rig
//! hangs under (found among the three streamers' `loaded` and `spawning` cells; null for
//! an interior, `cell_interior` true, or when none is found), `cell_state` ("loaded",
//! "spawning" or "none"), `cell_level` = what `Streamer::cell_level` reads (1 without a
//! `fades` entry; 0 while the cell spawns; null without a cell) and `cell_fade` = that
//! cell's `fade::CellFade` {level, step, dir} or null (no entry: fully drawn). `rig` =
//! the rig's OWN ranges, read from the `VisibilityRange` of its descendant meshes (what
//! the dither follows, not the cell's level): `meshes`, `ranged` (with a range), `step_min`
//! / `step_max` (the lowest and highest fade step 0..16 of `fade::drawn` ranges; a
//! draw-distance range counts as 16; null with none), `complement` (ranges of the
//! LOD's fading-out kind). Without a range a mesh is fully drawn, so a rig spawned
//! mid-fade shows `ranged` 0 until `fade::step_fades` next changes its cell's step.
//! The other fade is a script's (`nvf_play::fade`: Enable/Disable with fade,
//! MoveToMarkerWithFade): `presence` = the lowest see-through factor 0..1 on any of the
//! rig's meshes (null: none is fading), `script_hidden` = meshes a fade out has hidden
//! while the reference is still present (waiting for its move).
//! `first_drawn_frame` = the frame this body (entity) was first seen drawn; a body
//! already there at the stream's first sample reports that sample's frame (a lower
//! bound). A restaged or re-drawn actor is a new body with a new first frame.
//!
//! Parked actors (`waiting_list`, one per `Streamer::waiting` entry): `id` (reference),
//! `base`, `creature`, `hidden`, `space` (that streamer's world), the cell fields above
//! for the cell entity it waits on, `pos` (its placed position, plus the place root's
//! offset when the cell's root is found, so in the current place's frame) and `dist`
//! (from the opening or player as for `actors`; null when no root was found),
//! `since_frame` (first frame seen parked in this streamer) and `waited_frames`, and
//! `why`: "cell_spawning" (its cell is still being spawned, hidden), "parts_or_budget"
//! (its cell is loaded: `readahead::ready_to_draw` said no, or `draw_waiting_actors`'
//! spawn slice ran out; the list cannot tell the two apart) or "cell_gone" (dropped at
//! the next `draw_waiting_actors`). LOD entries add `blocks_fading` = object blocks with
//! a per-cell part mid-crossfade (`LodState::blocks_fading`, step 1..15); the terrain
//! chunks keep no fade state of their own (they are pushed behind the loaded terrain).
//!
//! Residents (`waiting_residents`, same entry shape, per streamer by the root its place
//! is drawn under): an actor the AI runs is drawn by `residents` (`nav::show_actor`) under
//! the place root, not parked in `Streamer::waiting` and not a child of its cell. Listed
//! are the present ones standing in a cell drawn now with no body yet
//! (`Residents::undrawn_in_cells`); `why` "resident_parts_or_budget" (parts still being
//! read, or the frame's spawn budget) or "resident_failed". Such a body has `cell` null /
//! `cell_state` "none" among `actors` and no range of its own: the cell fade never
//! reaches it (`fade::step_fades` re-ranges the cell's descendants only).

use bevy::app::AppExit;
use bevy::camera::visibility::{CascadesVisibleEntities, VisibilityRange};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::view::screenshot::Screenshot;
use nvf_play::bindings::Binding;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::fade;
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
/// Parked actors listed per streamer at most.
const MAX_WAITING: usize = 128;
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
    /// Bodies seen drawn: first and last frame seen, by entity ([`see`]).
    first_seen: HashMap<Entity, (u32, u32)>,
    /// Parked actors seen: first and last frame seen, by (streamer 0 current, 1 staged, 2
    /// view; reference).
    parked: HashMap<(u8, u32), (u32, u32)>,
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
    fade_levels: Vec<FadeCellSnap>,
    waiting_actors: u64,
    waiting_list: Vec<WaitingSnap>,
    waiting_residents: Vec<WaitingSnap>,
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
    blocks_fading: u64,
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
    #[serde(flatten)]
    cell: CellSnap,
    rig: RigSnap,
    first_drawn_frame: u32,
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
        blocks_fading: state.blocks_fading() as u64,
    }
}

fn cell_list<'a>(cells: impl Iterator<Item = &'a (i32, i32)>) -> Vec<[i32; 2]> {
    let mut list: Vec<[i32; 2]> = cells.map(|&(x, y)| [x, y]).collect();
    list.sort_unstable();
    list
}

fn counts_snap(streamer: &Streamer, (waiting_list, waiting_residents): (Vec<WaitingSnap>, Vec<WaitingSnap>)) -> CountsSnap {
    let mut fade_levels: Vec<FadeCellSnap> = streamer.fades.iter().map(|(&(x, y), f)| FadeCellSnap { cell: [x, y], fade: fade_snap(f) }).collect();
    fade_levels.sort_unstable_by_key(|f| f.cell);
    CountsSnap {
        loaded: streamer.loaded.len() as u64,
        spawning: streamer.spawning.len() as u64,
        loaded_cells: cell_list(streamer.loaded.keys()),
        spawning_cells: cell_list(streamer.spawning.keys()),
        fading_cells: cell_list(streamer.fades.keys()),
        fade_levels,
        waiting_actors: streamer.waiting.len() as u64,
        waiting_list,
        waiting_residents,
    }
}

/// A cell's fade: level 0..1, its dither step 0..16 and the direction.
#[derive(Debug, Clone, Copy, Serialize)]
struct FadeSnap {
    level: f32,
    step: u8,
    dir: &'static str,
}

fn fade_snap(f: &fade::CellFade) -> FadeSnap {
    FadeSnap { level: f.level, step: f.step(), dir: if f.leaving { "out" } else { "in" } }
}

#[derive(Serialize)]
struct FadeCellSnap {
    cell: [i32; 2],
    #[serde(flatten)]
    fade: FadeSnap,
}

/// The cell a body or parked actor belongs to and how drawn it is (module notes).
#[derive(Debug, Clone, Copy, Serialize)]
struct CellSnap {
    cell: Option<[i32; 2]>,
    cell_interior: bool,
    cell_state: &'static str,
    cell_level: Option<f32>,
    cell_fade: Option<FadeSnap>,
}

impl Default for CellSnap {
    fn default() -> Self {
        CellSnap { cell: None, cell_interior: false, cell_state: "none", cell_level: None, cell_fade: None }
    }
}

/// A rig's own `VisibilityRange`s (module notes).
#[derive(Debug, Default, PartialEq, Serialize)]
struct RigSnap {
    meshes: u32,
    ranged: u32,
    step_min: Option<u8>,
    step_max: Option<u8>,
    complement: u32,
    presence: Option<f32>,
    script_hidden: u32,
}

/// A parked actor (module notes).
#[derive(Default, Serialize)]
struct WaitingSnap {
    id: u32,
    base: u32,
    creature: bool,
    hidden: bool,
    space: u32,
    #[serde(flatten)]
    cell: CellSnap,
    why: &'static str,
    pos: [f32; 3],
    dist: Option<f32>,
    since_frame: u32,
    waited_frames: u32,
}

/// Cell entities of the three streamers (0 current, 1 staged, 2 view): their grid key and
/// whether the cell is still spawning.
type CellIndex = HashMap<Entity, (usize, (i32, i32), bool)>;
/// Each streamer's `fades`.
type Fades<'a> = [Option<&'a HashMap<(i32, i32), fade::CellFade>>; 3];

fn cell_index(streamers: &[Option<&Streamer>; 3]) -> CellIndex {
    let mut index = CellIndex::new();
    for (i, s) in streamers.iter().enumerate() {
        let Some(s) = s else { continue };
        index.extend(s.loaded.iter().map(|(&key, &e)| (e, (i, key, false))));
        index.extend(s.spawning.iter().map(|(&key, spawn)| (spawn.entity, (i, key, true))));
    }
    index
}

/// What `entity` (a cell's) is: its key, state and fade.
fn cell_snap(entity: Entity, index: &CellIndex, fades: &Fades) -> CellSnap {
    let Some(&(i, key, spawning)) = index.get(&entity) else { return CellSnap::default() };
    let interior = key == world::INTERIOR_KEY;
    let cell_fade = (!spawning && !interior).then(|| fades[i].and_then(|f| f.get(&key))).flatten().map(fade_snap);
    CellSnap {
        cell: (!interior).then_some([key.0, key.1]),
        cell_interior: interior,
        cell_state: if spawning { "spawning" } else { "loaded" },
        // As `Streamer::cell_level`: no entry, drawn; a spawning cell is hidden.
        cell_level: Some(if spawning { 0.0 } else { cell_fade.map_or(1.0, |f| f.level) }),
        cell_fade,
    }
}

/// The cell `start` hangs under.
fn cell_of_rig(start: Entity, parents: &Query<&ChildOf>, index: &CellIndex, fades: &Fades) -> CellSnap {
    let mut e = start;
    for _ in 0..32 {
        if index.contains_key(&e) {
            return cell_snap(e, index, fades);
        }
        let Ok(parent) = parents.get(e) else { break };
        e = parent.parent();
    }
    CellSnap::default()
}

/// The step a range was given by `fade::drawn` (`false`) or `fade::complement` (`true`);
/// a draw-distance range (`fade::drawn_within`) reads as fully drawn.
fn range_step(r: &VisibilityRange) -> Option<(u8, bool)> {
    (0..=fade::STEPS)
        .find(|&k| fade::drawn(k).start_margin == r.start_margin)
        .map(|k| (k, false))
        .or_else(|| (0..=fade::STEPS).find(|&k| fade::complement(k).start_margin == r.start_margin).map(|k| (k, true)))
}

/// One mesh of a rig, as the snapshot reads it.
#[derive(Default, Clone, Copy)]
struct MeshFade<'a> {
    range: Option<&'a VisibilityRange>,
    presence: Option<f32>,
    script_hidden: bool,
}

/// What a rig's meshes are drawn with (module notes).
fn rig_snap<'a>(meshes: impl Iterator<Item = MeshFade<'a>>) -> RigSnap {
    let mut rig = RigSnap::default();
    for mesh in meshes {
        rig.meshes += 1;
        rig.script_hidden += u32::from(mesh.script_hidden);
        if let Some(p) = mesh.presence {
            rig.presence = Some(rig.presence.map_or(p, |m| m.min(p)));
        }
        let Some(range) = mesh.range else { continue };
        rig.ranged += 1;
        match range_step(range) {
            Some((k, false)) => {
                rig.step_min = Some(rig.step_min.map_or(k, |m| m.min(k)));
                rig.step_max = Some(rig.step_max.map_or(k, |m| m.max(k)));
            }
            Some((_, true)) => rig.complement += 1,
            None => {}
        }
    }
    rig
}

/// Note `key` seen at `frame`; the frame it was first seen.
fn see<K: Eq + std::hash::Hash>(seen: &mut HashMap<K, (u32, u32)>, key: K, frame: u32) -> u32 {
    let entry = seen.entry(key).or_insert((frame, frame));
    entry.1 = frame;
    entry.0
}

/// Forget what was not seen at `frame`.
fn sweep<K>(seen: &mut HashMap<K, (u32, u32)>, frame: u32) {
    seen.retain(|_, v| v.1 == frame);
}

fn waiting_why(cell_state: &str) -> &'static str {
    match cell_state {
        "spawning" => "cell_spawning",
        "loaded" => "parts_or_budget",
        _ => "cell_gone",
    }
}

/// The nearest [`MAX_WAITING`] parked actors of `found` (each with its distance), nearest first.
fn nearest_waiting(mut found: Vec<(f32, WaitingSnap)>) -> Vec<WaitingSnap> {
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.truncate(MAX_WAITING);
    found.into_iter().map(|(_, w)| w).collect()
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

/// The meshes of actor rigs: their fade ranges and the script fade on them.
type RigMeshes<'w, 's> = Query<'w, 's, (Option<&'static VisibilityRange>, Option<&'static nvf_play::fade::Fading>, Has<nvf_play::fade::FadeHidden>), With<Mesh3d>>;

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
    rig_parts: (Query<&Children>, RigMeshes),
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
        let reach_of = |feet: [f32; 3]| -> f32 {
            // From the nearest open seam opening, or from the player with none open.
            if any_opening {
                openings.iter().flatten().map(|f| {
                    let l = f.local(feet);
                    l[0].hypot(l[1])
                }).fold(f32::INFINITY, f32::min)
            } else {
                (feet[0] - centre[0]).hypot(feet[1] - centre[1])
            }
        };
        let streamers_now = [streamer.as_deref(), staged_streamer.as_ref().map(|s| &s.0), view_streamer.as_ref().map(|s| &s.0)];
        let fades_now: Fades = streamers_now.map(|s| s.map(|s| &s.fades));
        let cells = cell_index(&streamers_now);
        let (rig_children, rig_ranges) = &rig_parts;
        let mut found: Vec<(f32, ActorSnap)> = Vec::new();
        {
            let Sink { delay, first_seen, .. } = &mut *sink;
            let previous = delay.held.back().map(|(h, _)| h);
            let days = sim.as_ref().and_then(|s| s.world.calendar().ok()).map_or(0.0, |c| c.days_passed);
            for (entity, rig, global) in &actors_q {
                let first_drawn_frame = see(first_seen, entity, frame);
                let feet = world::bevy_to_game(global.translation()).to_array();
                let reach = reach_of(feet);
                if reach > fnv_sim::seam::SEAM_REACH {
                    continue;
                }
                let id = rig.reference;
                let form = fnv_sim::FormId(id);
                let under = under_root(entity, &parents, &root_kinds, &transforms);
                let cell = cell_of_rig(entity, &parents, &cells, &fades_now);
                let rig_ranges_of = rig_snap(rig_children.iter_descendants(entity).filter_map(|d| rig_ranges.get(d).ok()).map(|(range, fading, hidden)| MeshFade {
                    range,
                    presence: fading.and_then(nvf_play::fade::Fading::presence),
                    script_hidden: hidden,
                }));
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
                    cell,
                    rig: rig_ranges_of,
                    first_drawn_frame,
                }));
            }
            sweep(first_seen, frame);
        }
        let actors = nearest_by_id(found);
        let mut waiting_lists: [Vec<WaitingSnap>; 3] = Default::default();
        for (i, s) in streamers_now.iter().enumerate() {
            let Some(s) = s else { continue };
            let mut parked = Vec::with_capacity(s.waiting.len());
            for w in &s.waiting {
                let since_frame = see(&mut sink.parked, (i as u8, w.reference), frame);
                let at = w.at.to_array();
                let offset = under_root(w.cell, &parents, &root_kinds, &transforms).map(|u| u.1);
                let pos = offset.map_or(at, |o| std::array::from_fn(|k| at[k] + o[k]));
                let reach = if offset.is_some() { reach_of(pos) } else { f32::INFINITY };
                let cell = cell_snap(w.cell, &cells, &fades_now);
                parked.push((reach, WaitingSnap {
                    id: w.reference,
                    base: w.base,
                    creature: w.creature,
                    hidden: w.hidden,
                    space: s.world,
                    why: waiting_why(cell.cell_state),
                    cell,
                    pos,
                    dist: reach.is_finite().then_some(reach),
                    since_frame,
                    waited_frames: frame.saturating_sub(since_frame),
                }));
            }
            waiting_lists[i] = nearest_waiting(parked);
        }
        // Residents (drawn by `residents`, not parked in `Streamer::waiting`): in a drawn cell
        // and not drawn yet.
        let mut resident_found: [Vec<(f32, WaitingSnap)>; 3] = Default::default();
        if let (Some(res), Some(world)) = (residents.as_ref(), world_data.as_ref()) {
            if let Some(current) = streamers_now[0] {
                for crate::residents::Undrawn { reference: id, base, creature, root, feet, failed } in res.undrawn_in_cells(world, current, streamers_now[1], streamers_now[2]) {
                    let i = match root {
                        "staged" => 1,
                        "view" => 2,
                        _ => 0,
                    };
                    let Some(s) = streamers_now[i] else { continue };
                    let entity = s.loaded.get(&fnv_world::cell_of(feet[0], feet[1])).copied();
                    let cell = entity.map_or_else(CellSnap::default, |e| cell_snap(e, &cells, &fades_now));
                    let offset = entity.and_then(|e| under_root(e, &parents, &root_kinds, &transforms)).map(|u| u.1);
                    let pos = offset.map_or(feet, |o| std::array::from_fn(|k| feet[k] + o[k]));
                    let reach = if offset.is_some() { reach_of(pos) } else { f32::INFINITY };
                    let since_frame = see(&mut sink.parked, (3 + i as u8, id), frame);
                    resident_found[i].push((reach, WaitingSnap {
                        id,
                        base,
                        creature,
                        hidden: false,
                        space: s.world,
                        why: if failed { "resident_failed" } else { "resident_parts_or_budget" },
                        cell,
                        pos,
                        dist: reach.is_finite().then_some(reach),
                        since_frame,
                        waited_frames: frame.saturating_sub(since_frame),
                    }));
                }
            }
        }
        sweep(&mut sink.parked, frame);
        let [waiting_current, waiting_staged, waiting_view] = waiting_lists;
        let [resident_current, resident_staged, resident_view] = resident_found.map(nearest_waiting);
        let (waiting_current, waiting_staged, waiting_view) = ((waiting_current, resident_current), (waiting_staged, resident_staged), (waiting_view, resident_view));

        let snap = Snapshot {
            version: 5,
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
                current: streamer.as_ref().map_or_default(|s| counts_snap(s, waiting_current)),
                staged: staged_streamer.as_ref().map_or_default(|s| counts_snap(&s.0, waiting_staged)),
                view: view_streamer.as_ref().map_or_default(|s| counts_snap(&s.0, waiting_view)),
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

    #[test]
    fn a_rigs_range_reads_back_as_the_fade_step_it_was_given() {
        for k in 0..=fade::STEPS {
            assert_eq!(range_step(&fade::drawn(k)), Some((k, false)));
            assert_eq!(range_step(&fade::complement(k)), Some((k, true)));
        }
        assert_eq!(range_step(&fade::drawn_within(Some(5000.0), 0.2)), Some((fade::STEPS, false)), "a draw-distance range is fully drawn");
        assert_eq!(range_step(&VisibilityRange { start_margin: 1.0..2.0, end_margin: 3.0..4.0, use_aabb: false }), None);
    }

    #[test]
    fn a_rig_without_ranges_is_told_from_one_mid_fade() {
        let (low, high, out) = (fade::drawn(5), fade::drawn(9), fade::complement(3));
        let ranged = |r| MeshFade { range: Some(r), ..default() };
        assert_eq!(rig_snap([MeshFade::default(); 2].into_iter()), RigSnap { meshes: 2, ..default() }, "no range: fully drawn");
        assert_eq!(
            rig_snap([ranged(&low), MeshFade::default(), ranged(&high), ranged(&out)].into_iter()),
            RigSnap { meshes: 4, ranged: 3, step_min: Some(5), step_max: Some(9), complement: 1, ..default() }
        );
        assert_eq!(rig_snap(std::iter::empty()), RigSnap::default());
        // A script's fade: the faintest mesh's factor, and the meshes a fade out hid.
        let faint = MeshFade { presence: Some(0.25), ..default() };
        let fainter = MeshFade { presence: Some(0.1), script_hidden: true, ..default() };
        assert_eq!(rig_snap([faint, fainter, MeshFade::default()].into_iter()), RigSnap { meshes: 3, presence: Some(0.1), script_hidden: 1, ..default() });
    }

    #[test]
    fn a_cells_fade_direction_level_and_state_are_read_from_its_streamer() {
        let e = |n: u32| Entity::from_raw_u32(n).unwrap();
        let current = HashMap::from([((1, 2), fade::CellFade::new(0.5, false)), ((3, 4), fade::CellFade::new(0.25, true))]);
        let staged = HashMap::new();
        let fades: Fades = [Some(&current), Some(&staged), None];
        let mut index = CellIndex::new();
        index.insert(e(1), (0, (1, 2), false));
        index.insert(e(2), (0, (5, 6), false));
        index.insert(e(3), (0, (3, 4), false));
        index.insert(e(4), (1, (7, 8), true));
        index.insert(e(5), (1, world::INTERIOR_KEY, false));

        let fading_in = cell_snap(e(1), &index, &fades);
        assert_eq!((fading_in.cell, fading_in.cell_state, fading_in.cell_level), (Some([1, 2]), "loaded", Some(0.5)));
        let f = fading_in.cell_fade.expect("fade");
        assert_eq!((f.step, f.dir), (8, "in"));
        let out = cell_snap(e(3), &index, &fades).cell_fade.expect("fade");
        assert_eq!((out.step, out.dir), (4, "out"));
        let drawn = cell_snap(e(2), &index, &fades);
        assert!(drawn.cell_fade.is_none() && drawn.cell_level == Some(1.0), "no entry: fully drawn");
        let spawning = cell_snap(e(4), &index, &fades);
        assert_eq!((spawning.cell_state, spawning.cell_level, spawning.cell_fade.is_none()), ("spawning", Some(0.0), true));
        let interior = cell_snap(e(5), &index, &fades);
        assert!(interior.cell.is_none() && interior.cell_interior && interior.cell_level == Some(1.0));
        let gone = cell_snap(e(9), &index, &fades);
        assert_eq!((gone.cell_state, gone.cell_level), ("none", None));
        assert_eq!((waiting_why("spawning"), waiting_why("loaded"), waiting_why("none")), ("cell_spawning", "parts_or_budget", "cell_gone"));
    }

    #[test]
    fn a_body_keeps_its_first_frame_until_it_is_missed_for_a_sampled_frame() {
        let mut seen: HashMap<u32, (u32, u32)> = HashMap::new();
        assert_eq!(see(&mut seen, 7, 10), 10);
        sweep(&mut seen, 10);
        assert_eq!((see(&mut seen, 7, 11), see(&mut seen, 8, 11)), (10, 11));
        sweep(&mut seen, 11);
        // Neither seen at 12: both are forgotten, a body drawn again is a new one.
        sweep(&mut seen, 12);
        assert!(seen.is_empty());
        assert_eq!(see(&mut seen, 7, 13), 13);
    }

    #[test]
    fn past_the_cap_the_nearest_parked_actors_are_kept_nearest_first() {
        let found = (0..200u32).map(|i| (200.0 - i as f32, WaitingSnap { id: i, ..default() })).collect();
        let ids: Vec<u32> = nearest_waiting(found).iter().map(|w| w.id).collect();
        assert_eq!(ids.len(), MAX_WAITING);
        assert_eq!((ids[0], ids[MAX_WAITING - 1]), (199, 72));
        let unknown = vec![(f32::INFINITY, WaitingSnap { id: 1, ..default() }), (3.0, WaitingSnap { id: 2, ..default() })];
        assert_eq!(nearest_waiting(unknown).iter().map(|w| w.id).collect::<Vec<_>>(), [2, 1], "no known distance last");
    }

    #[test]
    fn the_new_keys_are_written_beside_the_old_ones() {
        let fading = fade::CellFade::new(0.5, false);
        let snap = Snapshot {
            version: 5,
            streamers: StreamersSnap {
                current: CountsSnap {
                    fading_cells: vec![[1, 2]],
                    fade_levels: vec![FadeCellSnap { cell: [1, 2], fade: fade_snap(&fading) }],
                    waiting_actors: 1,
                    waiting_list: vec![WaitingSnap { id: 9, why: "cell_spawning", dist: Some(12.0), since_frame: 3, ..default() }],
                    ..default()
                },
                ..default()
            },
            lod: LodAllSnap { current: LodSnap { blocks_fading: 3, ..default() }, ..default() },
            actors: vec![ActorSnap {
                id: 5,
                first_drawn_frame: 40,
                cell: CellSnap { cell: Some([1, 2]), cell_state: "loaded", cell_level: Some(0.5), cell_fade: Some(fade_snap(&fading)), ..default() },
                rig: RigSnap { meshes: 2, ranged: 2, step_min: Some(16), step_max: Some(16), ..default() },
                ..default()
            }],
            ..default()
        };
        let v = serde_json::to_value(&snap).expect("json");
        let current = &v["streamers"]["current"];
        assert_eq!(current["fading_cells"], serde_json::json!([[1, 2]]), "the old key stays");
        assert_eq!(current["fade_levels"], serde_json::json!([{"cell": [1, 2], "level": 0.5, "step": 8, "dir": "in"}]));
        assert_eq!(current["waiting_actors"], 1);
        assert_eq!((&current["waiting_list"][0]["id"], &current["waiting_list"][0]["why"], &current["waiting_list"][0]["since_frame"]), (&serde_json::json!(9), &serde_json::json!("cell_spawning"), &serde_json::json!(3)));
        assert!(current["waiting_residents"].as_array().is_some_and(Vec::is_empty), "the residents' list is there, empty");
        assert_eq!(v["lod"]["current"]["blocks_fading"], 3);
        let actor = &v["actors"][0];
        assert_eq!((&actor["cell"], &actor["cell_state"], &actor["cell_level"], &actor["first_drawn_frame"]), (&serde_json::json!([1, 2]), &serde_json::json!("loaded"), &serde_json::json!(0.5), &serde_json::json!(40)));
        assert_eq!(actor["cell_fade"]["dir"], "in");
        assert_eq!((&actor["rig"]["step_min"], &actor["rig"]["ranged"]), (&serde_json::json!(16), &serde_json::json!(2)));
        let idle = serde_json::to_value(ActorSnap::default()).expect("json");
        assert!(idle["cell"].is_null() && idle["cell_fade"].is_null() && idle["cell_level"].is_null(), "no cell: null");
    }
}
