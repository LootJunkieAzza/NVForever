//! Seamless doors: which door's far side is staged (#5771, docs/design/seamless-doors.md).
//!
//! Five times a second ([`SELECT_PERIOD`]), with the `seamless-doors` row on, no loading
//! screen up, the renderer settled around the player (`Loading::render_busy` false), the
//! game being played and no co-op session ([`coop_session`]), the load doors of the current
//! place (`compass::doors_of`, cached for the place) are weighed:
//! - a door is a candidate when its link is seamless and mutual (`RefTable::door_link`) and
//!   does not lead outdoors into another worldspace than the one played (nvforever draws one
//!   exterior at a time), both doors are in the world (enabled, not deleted) and the eye
//!   stands in front of it ([`score`]: frame-local `n` in (0, [`STAGE_NEAR`]],
//!   `|u| <= n + half width`), with nothing more than [`RAY_SLACK`] before the opening on the
//!   ray from the eye to its centre (`PhysState::ray`; the door itself, actors and dynamic
//!   bodies left out);
//! - the nearest candidate is staged; one that is [`NEARER`] of the staged door's distance or
//!   less for [`DWELL`] seconds takes its place ([`choose`]), and one into the place staged
//!   already (a building's second door) at once: nothing new loads;
//! - the staged place is released when the eye has been past [`STAGE_FAR`] of its door for
//!   [`RELEASE_AFTER`] seconds ([`away`]).
//!
//! A door's frame comes from its DOOR record's bounds (OBND) and its placement
//! (`fnv_world::doorway::door_frame`), the arrival marker of each side being the other
//! door's XTEL. A door with no upright frame (a hatch, no bounds) is weighed by an opening at
//! its position facing its arrival marker ([`marker_frame`]); it goes through behind the fade.
//! The pair's class is provisional at staging (the DOOR records alone, no sequences known)
//! and final once the staged place is ready: each door by its model as nvforever drew it
//! ([`drawn_kind`], `StagedRender::near_model`/`far_model`: a load door its cell drew static
//! before the row was on is drawn again with its rig first); a door drawn without a rig on
//! the door clock (`crate::doors::Doors`) counts as Instant. Then both doors' collision is
//! built to open (one whose cell loaded before the row was on is built again,
//! `PhysState::rebuild_door_to_open`), and a Walk pair's leaves get their swings
//! (`super::pair::choose_swing`).
//!
//! The staged place is ready ([`Phase::Ready`]) once nvforever reports it settled for this
//! destination with both doors' models read ([`StagedRender`]) and its physics world has
//! streamed around the arrival (`phys::staged_ready`).
//!
//! Released at once, but not while a crossing is under way (it finishes first: a fade, or the
//! player standing in an open doorway's passage): the row turned off, a co-op session, either
//! door disabled or deleted (`RefChanged`). Released
//! whatever: any travel behind a loading screen ([`travel_releases`], before physics and the
//! renderer take it). A released pair's doors shut (`super::release`).
//!
//! Every rule and constant here is NVForever's own [design, #5771].

use super::{release, DoorLink, FarModel, PairSwing, Phase, SeamlessSettings, StageEvent, Staged, StagedPlace, StagedRender};
use crate::activate::outcome::heading_deg;
use crate::doors::Doors;
use crate::loading::Loading;
use crate::lobby::{Hosting, Joining, LobbyState};
use crate::phys::{LoadCtx, PhysState, StagedPhys};
use crate::player::Player;
use crate::script::ScriptState;
use crate::sim::SimState;
use crate::{Location, PlayData, PlaySet, PlayState, PlayWorld, RefChanged, Travel};
use nvf_assets::GameData;
use bevy::prelude::*;
use fnv_phys::{Filter, Key};
use fnv_sim::refs::PlacedRef;
use fnv_sim::FormId;
use fnv_world::doorway::{classify, classify_played, door_frame, pair_class, DoorFrame, DoorInputs, DoorKind, PairClass, PairTransform};
use std::collections::HashMap;

/// Seconds between selections (5 Hz) [design, #5771].
pub const SELECT_PERIOD: f32 = 0.2;
/// A door is a candidate while the eye is in front of its opening by at most this (frame-local
/// `n`, game units) [design, #5771].
pub const STAGE_NEAR: f32 = 800.0;
/// Past this from the staged door's opening (game units) for [`RELEASE_AFTER`] seconds, the
/// staged place is released [design, #5771].
pub const STAGE_FAR: f32 = 1200.0;
pub const RELEASE_AFTER: f32 = 3.0;
/// A door replaces the staged one when its distance is this share of the staged door's or
/// less (a quarter nearer) for [`DWELL`] seconds [design, #5771].
pub const NEARER: f32 = 0.75;
pub const DWELL: f32 = 0.5;
/// The ray from the eye to the opening's centre may stop this much before it (the door's
/// frame, a step, the leaf's own thickness) [design, #5771].
pub const RAY_SLACK: f32 = 64.0;
/// Doors further than this from the eye (game units, to the door's position) are not weighed:
/// no opening of theirs can be within [`STAGE_NEAR`] [design, #5771].
const REACH: f32 = STAGE_NEAR + 256.0;
/// The opening [`marker_frame`] gives a door with no upright frame [design, #5771].
const MARKER_HALF_WIDTH: f32 = 48.0;
const MARKER_HEIGHT: f32 = 192.0;

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, travel_releases.in_set(PlaySet::Physics).before(crate::phys::PhysSystems))
        .add_systems(Update, stage.in_set(PlaySet::Physics).after(crate::control::place_camera));
}

/// The eye's distance to the opening's centre, when the door is a candidate for it: in front
/// of the opening within [`STAGE_NEAR`] and inside the wedge the opening widens
/// (`|u| <= n + half width`).
pub fn score(f: &DoorFrame, eye: [f32; 3]) -> Option<f32> {
    let [u, n, _] = f.local(eye);
    (n > 0.0 && n <= STAGE_NEAR && u.abs() <= n + f.half_width).then(|| distance(f, eye))
}

/// The eye's distance to the centre of the opening.
pub fn distance(f: &DoorFrame, eye: [f32; 3]) -> f32 {
    let c = f.centre();
    ((eye[0] - c[0]).powi(2) + (eye[1] - c[1]).powi(2) + (eye[2] - c[2]).powi(2)).sqrt()
}

/// Whether a door at `nearer` replaces the staged one at `staged` ([`NEARER`]).
pub fn replaces(staged: f32, nearer: f32) -> bool {
    nearer <= NEARER * staged
}

/// Whether the ray to the opening, `to_opening` long, hit something (at `hit`) more than
/// [`RAY_SLACK`] before it.
pub fn blocked(hit: Option<f32>, to_opening: f32) -> bool {
    hit.is_some_and(|h| h < to_opening - RAY_SLACK)
}

/// What a selection does: stage the best candidate (`best`: door, distance) when nothing is
/// staged; replace the staged door (`staged`: door, distance) with it at once when it leads
/// into the place staged (`same_place`: nothing new loads), else once it has been [`NEARER`]
/// or less for [`DWELL`] seconds (`dwell`: such a door and since when). The door to stage,
/// if any.
fn choose(staged: Option<(u32, f32)>, best: Option<(u32, f32)>, same_place: bool, dwell: &mut Option<(u32, f32)>, now: f32) -> Option<u32> {
    let Some((door, d)) = best else {
        *dwell = None;
        return None;
    };
    let Some((have, d_have)) = staged else {
        *dwell = None;
        return Some(door);
    };
    if door == have || !(same_place || replaces(d_have, d)) {
        *dwell = None;
        return None;
    }
    if same_place {
        *dwell = None;
        return Some(door);
    }
    match *dwell {
        Some((w, since)) if w == door => (now - since >= DWELL).then(|| {
            *dwell = None;
            door
        }),
        _ => {
            *dwell = Some((door, now));
            None
        }
    }
}

/// The release rule's clock: whether the eye, `distance` from the staged door, has been past
/// [`STAGE_FAR`] for [`RELEASE_AFTER`] seconds (`away_since`: since when; reset when nearer).
fn away(distance: f32, away_since: &mut Option<f32>, now: f32) -> bool {
    if distance <= STAGE_FAR {
        *away_since = None;
        return false;
    }
    now - *away_since.get_or_insert(now) >= RELEASE_AFTER
}

/// A door's kind once the renderer has drawn it (`StagedRender`): by its DOOR record
/// (`record`) and its model's sequences and leaves as nvforever read them (`model`), a door
/// whose Open sequence slides, lifts, rolls or tips a piece by `classify_played` (it plays its
/// own Open and Close: `DoorKind::Played`); Instant without a rig on the door clock (a load
/// door drawn static, its redraw taking none). A door whose drawn shapes show nothing is an
/// opening, rig or none (`super::opening::kind`).
pub fn drawn_kind(record: DoorInputs, model: FarModel) -> DoorKind {
    if model.opening {
        return super::opening::kind(&record);
    }
    if !model.rig {
        return DoorKind::Instant;
    }
    let inputs = DoorInputs { open_close: model.open_close, other_sequences: model.other_sequences, two_leaves: model.two_leaves, ..record };
    if model.plays {
        classify_played(&inputs).0
    } else {
        classify(&inputs).0
    }
}

/// [design, #5771] `record` with the frame taken from the door's drawn shapes' bounds
/// (`FarModel::bounds`) and its placement (`placed`: position, rotation, scale), its
/// thickness then the drawn shapes' too: when its DOOR record gives it no frame (an empty
/// OBND, `fnv_world::door_shape`: woodshackdooralt.nif, the office doors drawn static, the
/// cloth flaps), and when it plays its own Open and Close (`FarModel::plays`, drawn with a rig),
/// whose record's bounds can take in shapes its model hides: UtlDoor01's reach two hidden
/// shapes past its right side, 249 wide with its middle 55 off where it is drawn 138 wide
/// [observed: `utldoor01.nif`, `door_temp10` and `Object281` flagged hidden]. The pair's map
/// lines the two frames up, so a frame off its opening puts the far one beside its hole. Any
/// other door, one with no drawn shapes, or one not upright keeps `record`'s.
pub fn drawn_frame(door: u32, record: DoorInputs, model: FarModel, placed: Option<([f32; 3], [f32; 3], f32)>) -> DoorInputs {
    let wanted = record.frame.is_none() || (model.plays && model.rig);
    let framed = match (wanted, model.bounds, placed, record.marker) {
        (true, Some(bounds), Some((pos, rot, scale)), Some(marker)) => door_frame(pos, rot, scale, bounds, marker).map(|f| (f, bounds, scale)),
        _ => None,
    };
    let Some((f, (lo, hi), scale)) = framed.filter(|(f, ..)| record.frame != Some(*f)) else { return record };
    let was = record.frame.map_or_else(|| "none".to_string(), |r| format!("{:.0} wide, {:.0} high", 2.0 * r.half_width, r.height));
    info!("seamless: door 0x{door:08X} is framed by its drawn shapes: {:.0} wide, {:.0} high (by its record's bounds: {was})", 2.0 * f.half_width, f.height);
    DoorInputs { frame: Some(f), thickness: (hi[0] - lo[0]).min(hi[1] - lo[1]) * scale, ..record }
}

/// A co-op session, which keeps classic doors [owner 2026-12-04]: a co-op game
/// (`Game::coop_game`), a lobby hosted, joined or being joined, or split screen.
pub fn coop_session(coop_game: bool, lobby: Option<&LobbyState>) -> bool {
    coop_game || lobby.is_some_and(|l| l.hosting != Hosting::Off || l.guest || l.split || matches!(l.joining, Joining::Finding | Joining::Found))
}

/// An opening for a door with no upright frame (a hatch, a trapdoor, a model without bounds),
/// to be weighed by: at `pos` (its position, or the middle of its collision: [`at_collision`]),
/// facing its arrival `marker` (else the way it faces). Such a door is Instant, so nothing but
/// selection reads this frame.
fn marker_frame(pos: [f32; 3], rot: [f32; 3], marker: [f32; 3]) -> DoorFrame {
    let (dx, dy) = (marker[0] - pos[0], marker[1] - pos[1]);
    let len = dx.hypot(dy);
    let n = if len > 1.0 { [dx / len, dy / len] } else { [rot[2].sin(), rot[2].cos()] };
    DoorFrame { origin: [pos[0], pos[1], pos[2] - MARKER_HEIGHT * 0.5], n, half_width: MARKER_HALF_WIDTH, height: MARKER_HEIGHT }
}

/// [design, #5771] The frame a door with no upright frame (`inputs` without one) is weighed
/// by, [`marker_frame`]'s (`frame`): at the middle of its collision (`middle`,
/// `PhysWorld::ref_collision_middle`) once it has some, else at its origin. Such a door can
/// reach far from its origin: the black curtain 0x0013D55B (`blackdoor.nif` at scale 3,
/// placed leaning away from its arrivals) has its origin 147 units under the tunnel floor
/// before it; from where its arrivals stand, the ray to that origin meets the floor at 134 of
/// its 320 units, while the curtain itself is seen 283 units off, some 140 behind its
/// origin's plane, so a player within E's reach of it stands behind a frame at its origin
/// [observed: `fnvtool phys cell` rays, 2026-12-05]. Any other door keeps `frame`.
fn at_collision(inputs: &DoorInputs, frame: DoorFrame, middle: Option<[f32; 3]>) -> DoorFrame {
    match (inputs.frame, middle, inputs.marker) {
        (None, Some(m), Some(marker)) => marker_frame(m, [0.0, 0.0, frame.n[0].atan2(frame.n[1])], marker),
        _ => frame,
    }
}

/// A placed door's classify inputs from its DOOR record and its placement, `marker` where its
/// arrivals stand; the model's sequences are not known here (as `fnvtool sim seamless-doors`).
/// A record whose bounds measure nothing (an empty or flat OBND, `fnv_world::door_shape`)
/// gives no frame here: its drawn shapes frame it once drawn ([`drawn_frame`]).
fn door_inputs(d: &PlayData, r: &PlacedRef, marker: [f32; 3]) -> DoorInputs {
    let rec = fnv_world::placed::door_record(d.lo, d.schema, r.base.0);
    let scale = r.scale.unwrap_or(1.0);
    let bounds = rec.as_ref().and_then(|rec| rec.bounds).filter(|&b| fnv_world::door_shape::measures(b));
    DoorInputs {
        frame: bounds.and_then(|b| door_frame(r.pos, r.rot, scale, b, marker)),
        flags: rec.as_ref().map_or(0, |rec| rec.flags),
        open_close: false,
        other_sequences: false,
        thickness: bounds.map_or(0.0, |(lo, hi)| (hi[0] - lo[0]).min(hi[1] - lo[1]) * scale),
        marker: Some(marker),
        two_leaves: false,
        model_fade: rec.and_then(|rec| rec.model).as_deref().and_then(fnv_world::door_shape::model_fade_exception),
    }
}

/// A seamless door of the current place as staging needs it.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    /// Its link, with the provisional class.
    link: DoorLink,
    /// Both doors' classify inputs from their records, for [`drawn_kind`].
    near: DoorInputs,
    far: DoorInputs,
}

/// `door` of the place `here` as a candidate: `None` when its link is not seamless and mutual,
/// a door of the pair is not placed, or it leads outdoors into another worldspace than the
/// one played (an interior between two worldspaces): nvforever draws one exterior at a time,
/// so such a door keeps its loading screen.
fn candidate(sim: &SimState, d: &PlayData, here: Location, door: u32) -> Option<Candidate> {
    let refs = sim.refs;
    let l = refs.door_link(FormId(door)).filter(|l| l.kind.seamless() && l.mutual)?;
    // As `Travel::destination`: into an interior the worldspace stays the one left.
    let dest = match refs.world_of(l.to_cell) {
        Some(w) if w.0 != here.world => return None,
        Some(w) => Location { world: w.0, interior: None },
        None => Location { world: here.world, interior: Some(l.to_cell.0) },
    };
    let (p, q) = (refs.get(l.door)?, refs.get(l.to_door)?);
    // This door's XTEL lands in front of the partner, the partner's in front of this door.
    let (there, back) = (p.teleport?, q.teleport?);
    let (near_in, far_in) = (door_inputs(d, p, back.pos), door_inputs(d, q, there.pos));
    let near = near_in.frame.unwrap_or_else(|| marker_frame(p.pos, p.rot, back.pos));
    let far = far_in.frame.unwrap_or_else(|| marker_frame(q.pos, q.rot, there.pos));
    let link = DoorLink {
        door,
        partner: l.to_door.0,
        kind: l.kind,
        class: pair_class(classify(&near_in).0, classify(&far_in).0),
        near,
        far,
        map: PairTransform::between(&near, &far),
        dest,
        cell: l.to_cell.0,
        arrival: (there.pos, heading_deg(there.rot)),
    };
    Some(Candidate { link, near: near_in, far: far_in })
}

/// Whether the eye sees the opening: nothing but the door itself, actors and moving bodies
/// more than [`RAY_SLACK`] before its centre.
fn sees_opening(phys: &mut PhysState, eye: [f32; 3], f: &DoorFrame, door: u32) -> bool {
    let c = f.centre();
    let to = [c[0] - eye[0], c[1] - eye[1], c[2] - eye[2]];
    let len = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
    if len <= RAY_SLACK {
        return true;
    }
    let filter = Filter { exclude: vec![Key::Ref(door)], no_actors: true, no_dynamic: true, ..Default::default() };
    !blocked(phys.ray(eye, [to[0] / len, to[1] / len, to[2] / len], len, filter).map(|h| h.distance), len)
}

/// Start staging `link`'s far side.
fn begin(staged: &mut Staged, events: &mut MessageWriter<StageEvent>, link: DoorLink, now: f32) {
    info!("seamless: staging {:?} for door 0x{:08X} ({:?})", link.dest, link.door, link.class);
    let frame = |f: &fnv_world::doorway::DoorFrame| {
        let c = f.centre();
        format!("centre ({:.0}, {:.0}, {:.0}) facing {:.1}, {:.0} wide, {:.0} high", c[0], c[1], c[2], f.n[0].atan2(f.n[1]).to_degrees().rem_euclid(360.0), 2.0 * f.half_width, f.height)
    };
    info!("seamless: door 0x{:08X} opening {}; partner 0x{:08X} opening {}", link.door, frame(&link.near), link.partner, frame(&link.far));
    staged.0 = Some(StagedPlace { link, phase: Phase::Loading, since: now, away_since: None, swing: PairSwing::default() });
    events.write(StageEvent::Stage(link));
}

/// A place's load doors and their positions (`compass::doors_of`).
type PlaceDoors = Vec<(u32, [f32; 3])>;

/// What the selection keeps between frames.
#[derive(Default)]
pub struct Selector {
    /// The next selection (`Time::elapsed_secs`).
    next: f32,
    /// The place the doors below were weighed in.
    at: Option<Location>,
    /// Each place's load doors (`compass::doors_of`), by worldspace and interior, kept for the
    /// session: an exterior's take a walk over every one of its cells.
    doors: HashMap<(u32, Option<u32>), PlaceDoors>,
    /// Each door of the place weighed so far (`None`: not a seamless door).
    built: HashMap<u32, Option<Candidate>>,
    /// A door nearer than the staged one, and since when ([`choose`]).
    dwell: Option<(u32, f32)>,
    /// The staged door as a candidate, for its class once ready.
    pending: Option<Candidate>,
    /// Either door of the staged pair changed (`RefChanged`): looked at once no crossing is
    /// under way.
    recheck: bool,
    /// The candidates of a selection, nearest first (kept for its allocation).
    scored: Vec<(f32, u32)>,
    /// Why each door within reach was last passed over (or "weighed"), logged at debug level
    /// when it changes: `seamless: selection: door 0x… <verdict>`.
    verdicts: HashMap<u32, &'static str>,
}

/// Log at debug level why `door` within reach was passed over, when that changed since the
/// last selection (`verdicts`).
fn tell(verdicts: &mut HashMap<u32, &'static str>, door: u32, verdict: &'static str) {
    if verdicts.insert(door, verdict) != Some(verdict) {
        debug!("seamless: selection: door 0x{door:08X} {verdict}");
    }
}

/// Any travel behind a loading screen leaves the staged place behind: released before physics
/// and the renderer take the travel (its pair's doors shut).
pub fn travel_releases(mut travels: MessageReader<Travel>, mut staged: ResMut<Staged>, mut events: MessageWriter<StageEvent>, mut clock: Option<ResMut<Doors>>) {
    if travels.read().count() > 0 && staged.0.is_some() {
        release(&mut staged, &mut events, clock.as_deref_mut(), "a travel behind a loading screen");
    }
}

/// The release rules, readiness and the selection (module notes).
#[allow(clippy::too_many_arguments, clippy::type_complexity)] // a Bevy system: its parameters
pub fn stage(
    time: Res<Time>,
    (settings, state, loading, d): (Res<SeamlessSettings>, Res<State<PlayState>>, Option<Res<Loading>>, Res<PlayWorld>),
    (player, location, sim, mut phys, data): (Option<Res<Player>>, Option<Res<Location>>, Res<SimState>, ResMut<PhysState>, Option<Res<GameData>>),
    (mut staged_phys, render, script, lobby, mut clock): (Option<ResMut<StagedPhys>>, Res<StagedRender>, Option<Res<ScriptState>>, Option<Res<LobbyState>>, Option<ResMut<Doors>>),
    mut changed: MessageReader<RefChanged>,
    (mut staged, mut events): (ResMut<Staged>, MessageWriter<StageEvent>),
    mut st: Local<Selector>,
) {
    let now = time.elapsed_secs();
    let pair = staged.0.as_ref().map(|s| (s.link.door, s.link.partner));
    match pair {
        Some((door, partner)) => st.recheck |= changed.read().fold(false, |hit, c| hit || c.form_id == door || c.form_id == partner),
        None => {
            changed.clear();
            st.recheck = false;
        }
    }
    // A fade, or the player in an open doorway's passage (`super::doorway`): a crossing under
    // way, which finishes first.
    let crossing = staged.crossing() || phys.player.as_ref().is_some_and(|c| c.doorway.is_some());
    let coop = coop_session(script.as_deref().and_then(|s| s.rt.as_ref()).is_some_and(|rt| rt.game.coop_game), lobby.as_deref());
    if let (Some((door, partner)), false) = (pair, crossing) {
        let why = if !settings.on {
            Some("the row is off")
        } else if coop {
            Some("a co-op session keeps classic doors")
        } else if std::mem::take(&mut st.recheck) && !(sim.present(door) && sim.present(partner)) {
            Some("a door of the pair is disabled or deleted")
        } else {
            None
        };
        if let Some(why) = why {
            release(&mut staged, &mut events, clock.as_deref_mut(), why);
            (st.pending, st.dwell, st.recheck) = (None, None, false);
        }
    }
    // Ready: rendered and settled for this destination, both doors' models read, and the
    // staged physics world streamed around the arrival. Both doors' collision is built to
    // open first; the class is final now, and a Walk pair's leaves get their swings.
    if let Some(s) = staged.0.as_ref().filter(|s| s.phase == Phase::Loading) {
        let mut link = s.link;
        let streamed = staged_phys.as_deref().is_some_and(|p| crate::phys::staged_ready(p, link.arrival.0));
        if let (true, Some(near_model), Some(far_model)) = (render.settled && render.dest == Some(link.dest) && streamed, render.near_model, render.far_model) {
            let ctx = LoadCtx { d: &d, sim: &sim, data: data.as_deref() };
            phys.rebuild_door_to_open(&ctx, link.door);
            if let Some(p) = staged_phys.as_deref_mut().and_then(|p| p.0.as_deref_mut()) {
                p.rebuild_door_to_open(&ctx, link.partner);
            }
            let (class, swing) = match st.pending.filter(|c| c.link.door == link.door) {
                Some(c) => {
                    // A door that plays its own sequences is framed as drawn, and the pair's
                    // map with it (`drawn_frame`).
                    let placed = |door: u32| sim.refs.get(FormId(door)).map(|p| (p.pos, p.rot, p.scale.unwrap_or(1.0)));
                    let (near_in, far_in) = (drawn_frame(link.door, c.near, near_model, placed(link.door)), drawn_frame(link.partner, c.far, far_model, placed(link.partner)));
                    // Openings are framed at their drawn boxes' front faces, fitted to each
                    // other (`super::opening::framed_pair`).
                    let (near_in, far_in) = super::opening::framed_pair((link.door, near_in, near_model, placed(link.door)), (link.partner, far_in, far_model, placed(link.partner)));
                    if let (Some(n), Some(f), true) = (near_in.frame, far_in.frame, (near_in.frame, far_in.frame) != (c.near.frame, c.far.frame)) {
                        (link.near, link.far, link.map) = (n, f, PairTransform::between(&n, &f));
                    }
                    let (mut near, mut far) = (drawn_kind(near_in, near_model), drawn_kind(far_in, far_model));
                    // A double door with no sequence swings its two leaves only when its
                    // collision split there too (`PhysState::door_leaves_split`): a drawing in
                    // two leaves over one slab of collision stays a door that fades.
                    let staged_world = staged_phys.as_deref().and_then(|p| p.0.as_deref());
                    for (kind, model, door, world) in [(&mut near, near_model, link.door, Some(&*phys)), (&mut far, far_model, link.partner, staged_world)] {
                        if *kind == DoorKind::Double && model.parts.is_none() && !world.is_some_and(|w| w.door_leaves_split(door)) {
                            info!("seamless: door 0x{door:08X} is drawn as two leaves but its collision is one piece across its middle: it stays a door that fades");
                            *kind = DoorKind::Instant;
                        }
                    }
                    match pair_class(near, far) {
                        // A Walk pair whose leaves swing free on neither side goes through
                        // behind the fade (`super::pair::choose_swing`).
                        PairClass::Walk => {
                            let there = staged_phys.as_deref_mut().and_then(|p| p.0.as_deref_mut()).map(|p| &mut p.world);
                            // A double door's leaves may stand narrower than its record's bounds
                            // (`offdoorbig01.nif`'s: 216 of 270, the rest its frame's posts): the
                            // room their swing needs is looked for where they stand.
                            let leaves = |f: DoorFrame, kind: DoorKind, model: FarModel, door: u32| match (kind, model.parts) {
                                (DoorKind::Double, Some(super::PartsSwing::Turned((lo, hi)))) => {
                                    let w = usize::from(hi[0] - lo[0] <= hi[1] - lo[1]);
                                    let scale = placed(door).map_or(1.0, |p| p.2);
                                    DoorFrame { half_width: (0.5 * (hi[w] - lo[w]) * scale).min(f.half_width), ..f }
                                }
                                _ => f,
                            };
                            let swung = DoorLink { near: leaves(link.near, near, near_model, link.door), far: leaves(link.far, far, far_model, link.partner), ..link };
                            super::pair::choose_swing(&swung, (near, c.near.thickness, near_model.parts), (far, c.far.thickness, far_model.parts), &mut phys.world, there)
                                .map_or((PairClass::Instant, PairSwing::default()), |swing| (PairClass::Walk, swing))
                        }
                        class => (class, PairSwing::default()),
                    }
                }
                None => (link.class, PairSwing::default()),
            };
            let ms = ((now - s.since) * 1000.0).round() as u32;
            let s = staged.0.as_mut().expect("staged");
            (s.link, s.phase, s.since, s.swing) = (DoorLink { class, ..link }, Phase::Ready, now, swing);
            info!("seamless: staged {:?} ready in {ms} ms ({class:?})", link.dest);
            for (door, leaf) in [(link.door, swing.near), (link.partner, swing.far)] {
                if let Some(l) = leaf {
                    let what = match l.parts {
                        None if l.two_leaves => "its two leaves, split at its middle",
                        None => "its leaf",
                        Some(super::PartsSwing::Turned(_)) if l.two_leaves => "the two leaves its Open sequence moves",
                        Some(super::PartsSwing::Turned(_)) => "what its Open sequence moves",
                        Some(super::PartsSwing::Played(_)) => "its Open sequence played to a quarter turn",
                    };
                    let side = if l.opens > 0.0 { "front" } else { "back" };
                    if l.two_leaves {
                        info!("seamless: door 0x{door:08X} swings both leaves to its {side}, each on its outer end: {what}");
                    } else {
                        info!("seamless: door 0x{door:08X} swings to its {side} on its {} end: {what}", if l.hinge > 0.0 { "+u" } else { "-u" });
                    }
                }
            }
        }
    }
    if !settings.on || coop || crossing || now < st.next {
        return;
    }
    st.next = now + SELECT_PERIOD;
    let (Some(player), Some(here)) = (player.as_deref(), location.as_deref().copied()) else { return };
    if *state.get() != PlayState::Playing {
        return;
    }
    let eye = player.eye();
    // Opening or open (phase 3): the pair is in use, nothing replaces or releases it.
    let mut have = None;
    if let Some(s) = staged.0.as_ref() {
        if !matches!(s.phase, Phase::Loading | Phase::Ready) {
            return;
        }
        let dist = distance(&s.link.near, eye);
        let mut away_since = s.away_since;
        if away(dist, &mut away_since, now) {
            release(&mut staged, &mut events, clock.as_deref_mut(), "the player went away from the door");
            (st.pending, st.dwell) = (None, None);
        } else {
            if away_since != s.away_since {
                staged.0.as_mut().expect("staged").away_since = away_since;
            }
            have = staged.0.as_ref().map(|s| (s.link.door, dist));
        }
    }
    if loading.as_deref().is_some_and(|l| l.active() || l.render_busy) {
        return;
    }
    if st.at != Some(here) {
        st.at = Some(here);
        st.built.clear();
        st.dwell = None;
        st.verdicts.clear();
        debug!("seamless: selection: weighing the load doors of {here:?}");
    }
    let Selector { doors, built, dwell, pending, scored, verdicts, .. } = &mut *st;
    let doors = doors.entry((here.world, here.interior)).or_insert_with(|| crate::compass::doors_of(sim.refs, &here));
    scored.clear();
    for &(door, pos) in doors.iter() {
        if (pos[0] - eye[0]).powi(2) + (pos[1] - eye[1]).powi(2) + (pos[2] - eye[2]).powi(2) > REACH * REACH {
            continue;
        }
        let Some(c) = built.entry(door).or_insert_with(|| candidate(&sim, &d, here, door)) else {
            tell(verdicts, door, "is no candidate: its link is not seamless and mutual, a door of the pair is not placed, or it leads into another worldspace");
            continue;
        };
        // A door with no upright frame is weighed where its collision is (`at_collision`),
        // from the first selection after its cell's collision is built.
        let near = at_collision(&c.near, c.link.near, phys.world.ref_collision_middle(door));
        if near != c.link.near {
            (c.link.near, c.link.map) = (near, PairTransform::between(&near, &c.link.far));
        }
        if !(sim.present(door) && sim.present(c.link.partner)) {
            tell(verdicts, door, "is passed over: a door of the pair is disabled or deleted");
            continue;
        }
        match score(&c.link.near, eye) {
            Some(s) => scored.push((s, door)),
            None => tell(verdicts, door, "is passed over: the eye is not in front of its opening, within reach"),
        }
    }
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best = None;
    for &(dist, door) in scored.iter() {
        if built[&door].as_ref().is_some_and(|c| sees_opening(&mut phys, eye, &c.link.near, door)) {
            tell(verdicts, door, "is weighed");
            best = Some((dist, door));
            break;
        }
        tell(verdicts, door, "is passed over: something stands between the eye and its opening");
    }
    let same_place = best.and_then(|(_, door)| built[&door].as_ref()).is_some_and(|c| staged.0.as_ref().is_some_and(|s| s.link.dest == c.link.dest));
    let Some(door) = choose(have, best.map(|(dist, door)| (door, dist)), same_place, dwell, now) else { return };
    let Some(c) = built.get(&door).copied().flatten() else { return };
    if same_place {
        // What is drawn and built of the place stays (`StageEvent::Stage` of the place staged).
        info!("seamless: door 0x{door:08X} leads into the place staged: it takes the staging over");
    } else if staged.0.is_some() {
        release(&mut staged, &mut events, clock.as_deref_mut(), "a nearer door");
    }
    begin(&mut staged, &mut events, c.link, now);
    *pending = Some(c);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(origin: [f32; 3], heading: f32) -> DoorFrame {
        DoorFrame { origin, n: [heading.sin(), heading.cos()], half_width: 45.0, height: 140.0 }
    }

    /// #5771: a door is weighed while the eye stands in front of it, within reach and inside
    /// the wedge its opening widens, by the eye's distance to the opening's centre; a wall
    /// before the opening keeps it out, the door's own frame does not. A hatch is weighed
    /// from where its arrivals stand.
    #[test]
    fn a_door_is_weighed_from_in_front_within_reach() {
        let f = frame([0.0; 3], 0.0);
        let eye = |x: f32, y: f32| [x, y, 112.0];
        let d = score(&f, eye(0.0, 300.0)).unwrap();
        assert!((d - 300.0f32.hypot(112.0 - 70.0)).abs() < 1e-3, "{d}");
        assert!(score(&f, eye(0.0, -10.0)).is_none(), "behind");
        assert!(score(&f, eye(0.0, 0.0)).is_none(), "in the opening's plane");
        assert!(score(&f, eye(0.0, STAGE_NEAR)).is_some() && score(&f, eye(0.0, STAGE_NEAR + 1.0)).is_none(), "reach");
        assert!(score(&f, eye(144.0, 100.0)).is_some() && score(&f, eye(146.0, 100.0)).is_none(), "the wedge, |u| <= n + half width");
        assert!(score(&f, eye(-144.0, 100.0)).is_some() && score(&f, eye(-146.0, 100.0)).is_none(), "both sides");
        assert!(!blocked(None, 300.0));
        assert!(!blocked(Some(300.0 - RAY_SLACK + 1.0), 300.0), "the door's frame");
        assert!(blocked(Some(300.0 - RAY_SLACK - 1.0), 300.0), "a wall before the opening");
        let hatch = marker_frame([10.0, 20.0, 0.0], [std::f32::consts::FRAC_PI_2, 0.0, 0.0], [10.0, 120.0, -60.0]);
        assert!(score(&hatch, [10.0, 170.0, 50.0]).is_some() && score(&hatch, [10.0, -130.0, 50.0]).is_none());
    }

    /// #5771: the nearest door is staged at once; another replaces it only after being a
    /// quarter nearer or more for the dwell, which starts again for another door. The staged
    /// place goes once the eye has been far from its door for the release time.
    #[test]
    fn a_nearer_door_replaces_the_staged_one_after_the_dwell() {
        let mut dwell = None;
        assert_eq!(choose(None, Some((7, 500.0)), false, &mut dwell, 0.0), Some(7), "nothing staged");
        assert_eq!(choose(Some((7, 400.0)), None, false, &mut dwell, 0.0), None);
        assert_eq!(choose(Some((7, 400.0)), Some((7, 100.0)), false, &mut dwell, 0.0), None, "the staged door itself");
        assert_eq!(choose(Some((7, 400.0)), Some((8, 301.0)), false, &mut dwell, 0.0), None, "not a quarter nearer");
        assert_eq!(dwell, None);
        assert_eq!(choose(Some((7, 400.0)), Some((8, 300.0)), false, &mut dwell, 1.0), None, "the dwell starts");
        assert_eq!(choose(Some((7, 400.0)), Some((8, 280.0)), false, &mut dwell, 1.25), None);
        assert_eq!(choose(Some((7, 400.0)), Some((9, 200.0)), false, &mut dwell, 1.5), None, "another door starts it again");
        assert_eq!(choose(Some((7, 400.0)), Some((9, 200.0)), false, &mut dwell, 1.75), None);
        assert_eq!(choose(Some((7, 400.0)), Some((9, 200.0)), false, &mut dwell, 1.5 + DWELL), Some(9));
        assert_eq!(dwell, None);
        // A second door into the place staged takes over at once, nearer or not.
        assert_eq!(choose(Some((7, 400.0)), Some((8, 390.0)), true, &mut dwell, 2.0), Some(8), "the place staged already");
        assert_eq!(dwell, None);
        let mut away_since = None;
        assert!(!away(STAGE_FAR + 1.0, &mut away_since, 10.0));
        assert!(!away(STAGE_FAR - 1.0, &mut away_since, 11.0));
        assert_eq!(away_since, None, "back near: the clock starts again");
        assert!(!away(STAGE_FAR + 1.0, &mut away_since, 12.0));
        assert!(!away(STAGE_FAR + 1.0, &mut away_since, 14.0));
        assert!(away(STAGE_FAR + 1.0, &mut away_since, 12.0 + RELEASE_AFTER));
    }

    /// #5771: the doors as drawn settle the class: a door with Open and Close sequences, or
    /// none on a single leaf, walks, and so does a wide one whose model splits into two
    /// leaves, and one whose Open sequence slides or lifts its panels (it plays its own,
    /// flagged Sliding or not, two leaves or not); other sequences, a door drawn without a
    /// rig on the clock, a leaf too thick, or a wide door that does not split go through
    /// behind the fade; Open and Close make a door too thick for a leaf a sequenced one.
    #[test]
    fn the_doors_as_drawn_settle_the_class() {
        let f = frame([0.0; 3], 0.0);
        let thin = DoorInputs { frame: Some(f), flags: 0, open_close: false, other_sequences: false, thickness: 10.0, marker: Some(f.world([0.0, 80.0, 0.0])), two_leaves: false, model_fade: None };
        let thick = DoorInputs { thickness: 30.0, ..thin };
        let wide = DoorInputs { frame: Some(DoorFrame { half_width: 108.0, ..f }), ..thin };
        let model = |open_close, other_sequences, rig| FarModel { open_close, other_sequences, rig, ..FarModel::default() };
        let split = |open_close| FarModel { two_leaves: true, ..model(open_close, false, true) };
        assert_eq!(drawn_kind(thin, model(false, false, true)), DoorKind::Leaf, "a single leaf swings");
        assert_eq!(drawn_kind(thin, model(true, false, true)), DoorKind::Sequenced);
        assert_eq!(drawn_kind(thick, model(true, false, true)), DoorKind::Sequenced, "its Open and Close");
        assert_eq!(drawn_kind(thick, model(false, false, true)), DoorKind::Instant, "too thick for a leaf");
        assert_eq!(drawn_kind(thin, model(true, true, true)), DoorKind::Instant, "other sequences");
        assert_eq!(drawn_kind(thin, model(true, false, false)), DoorKind::Instant, "drawn without a rig");
        assert_eq!(drawn_kind(wide, model(false, false, true)), DoorKind::Instant, "wide, not split");
        assert_eq!(drawn_kind(wide, split(false)), DoorKind::Double, "wide, its shapes split");
        assert_eq!(drawn_kind(wide, split(true)), DoorKind::Double, "wide, two leaves on its sequences");
        assert_eq!(drawn_kind(wide, FarModel { rig: false, ..split(true) }), DoorKind::Instant, "split but drawn without a rig");
        // A vault's sliding door: 226 wide, 40 thick, flagged Sliding; its panels lift apart.
        let vault = DoorInputs { flags: fnv_world::placed::door_flags::SLIDING, thickness: 40.0, frame: Some(DoorFrame { half_width: 113.0, height: 192.0, ..f }), ..thin };
        let played = FarModel { plays: true, ..model(true, false, true) };
        assert_eq!(drawn_kind(vault, model(true, false, true)), DoorKind::Instant, "read as a door that swings: its flag");
        assert_eq!(drawn_kind(vault, played), DoorKind::Played, "its own sequence");
        assert_eq!(drawn_kind(vault, FarModel { two_leaves: true, ..played }), DoorKind::Played, "two panels sliding apart: still its own sequence");
        assert_eq!(drawn_kind(vault, FarModel { rig: false, ..played }), DoorKind::Instant, "drawn without a rig");
        assert_eq!(pair_class(drawn_kind(thin, model(true, false, true)), drawn_kind(thin, model(false, false, true))), PairClass::Walk);
        assert_eq!(pair_class(drawn_kind(wide, split(false)), drawn_kind(wide, split(true))), PairClass::Walk);
        assert_eq!(pair_class(drawn_kind(vault, played), drawn_kind(vault, played)), PairClass::Walk);
        assert_eq!(pair_class(drawn_kind(thin, model(false, false, false)), DoorKind::Leaf), PairClass::Instant);
    }

    /// #5771: a door that plays its own sequences is framed by its drawn shapes, not by its
    /// record's bounds, which take in shapes its model hides (UtlDoor01's: -69..180 wide by
    /// its record, -69..69 drawn): its opening is the drawn one, its middle on the door's own,
    /// and the pair's map then takes the one door's middle onto the other's (by the records'
    /// bounds, 111 beside it). A door that swings, or one drawn with no shapes, keeps its
    /// record's frame.
    #[test]
    fn a_door_that_plays_its_sequences_is_framed_as_drawn() {
        let (by_record, drawn) = (([-69.0, -7.0, -5.0], [180.0, 7.0, 183.0]), ([-69.0, -7.2, -5.0], [69.0, 7.2, 183.8]));
        // Door A at the origin with its arrivals at +y, door B half a turn round 1000 along x
        // with its arrivals at -y.
        let (a, b) = (([0.0; 3], [0.0; 3], 1.0), ([1000.0, 0.0, 0.0], [0.0, 0.0, std::f32::consts::PI], 1.0));
        let record = |(pos, rot, scale): ([f32; 3], [f32; 3], f32), marker: [f32; 3]| DoorInputs {
            frame: door_frame(pos, rot, scale, by_record, marker),
            flags: fnv_world::placed::door_flags::SLIDING,
            open_close: true,
            other_sequences: false,
            thickness: 14.0,
            marker: Some(marker),
            two_leaves: false,
            model_fade: None,
        };
        let (rec_a, rec_b) = (record(a, [0.0, 100.0, 0.0]), record(b, [1000.0, -100.0, 0.0]));
        let played = FarModel { open_close: true, rig: true, plays: true, bounds: Some(drawn), ..FarModel::default() };
        let (near, far) = (drawn_frame(1, rec_a, played, Some(a)), drawn_frame(2, rec_b, played, Some(b)));
        let (n, f) = (near.frame.expect("framed"), far.frame.expect("framed"));
        assert!((n.half_width - 69.0).abs() < 1e-3 && n.origin[0].abs() < 1e-3, "the drawn opening, its middle on the door's: {n:?}");
        assert!((f.origin[0] - 1000.0).abs() < 1e-3, "{f:?}");
        assert_eq!((drawn_kind(near, played), drawn_kind(far, played)), (DoorKind::Played, DoorKind::Played));
        let middle = PairTransform::between(&n, &f).point([0.0, 0.0, -5.0]);
        assert!((middle[0] - 1000.0).abs() < 1e-2 && middle[1].abs() < 1e-2, "one door's middle onto the other's: {middle:?}");
        let off = PairTransform::between(&rec_a.frame.unwrap(), &rec_b.frame.unwrap()).point([0.0, 0.0, -5.0]);
        assert!((off[0] - 889.0).abs() < 1e-2, "by the records' bounds, 111 beside it: {off:?}");
        assert_eq!(drawn_frame(1, rec_a, FarModel { plays: false, ..played }, Some(a)), rec_a, "a door that swings");
        assert_eq!(drawn_frame(1, rec_a, FarModel { bounds: None, ..played }, Some(a)), rec_a, "no drawn shapes");
        assert_eq!(drawn_frame(1, rec_a, FarModel { rig: false, ..played }, Some(a)), rec_a, "drawn without a rig");
    }

    /// #5771: a door whose record has an empty OBND (no frame, no thickness: the office doors
    /// drawn static, offdoormetalframestatic.nif's drawing 16 by 128 by 176) is framed and
    /// measured by its drawn shapes, and so swings as a leaf; a flat cloth flap
    /// (wastelandmarqueedoor01.nif, drawn as one plane) too. One placed leaning has no frame
    /// either way.
    #[test]
    fn a_door_with_no_bounds_of_its_own_is_framed_and_measured_as_drawn() {
        let empty = DoorInputs { frame: None, flags: 0, open_close: false, other_sequences: false, thickness: 0.0, marker: Some([100.0, 0.0, 0.0]), two_leaves: false, model_fade: None };
        let leaf = FarModel { rig: true, bounds: Some(([-8.0, -64.0, 0.0], [8.0, 64.0, 176.0])), ..FarModel::default() };
        let placed = Some(([0.0; 3], [0.0; 3], 1.0));
        let door = drawn_frame(1, empty, leaf, placed);
        let f = door.frame.expect("framed as drawn");
        assert!((f.half_width - 64.0).abs() < 1e-3 && (f.height - 176.0).abs() < 1e-3 && (door.thickness - 16.0).abs() < 1e-3, "{door:?}");
        assert_eq!(drawn_kind(door, leaf), DoorKind::Leaf);
        assert_eq!(drawn_kind(empty, leaf), DoorKind::Instant, "by its record alone");
        // The flap's model stands on its middle (-80..80): its arrivals stand at its foot.
        let flap = FarModel { bounds: Some(([0.0, -52.0, -80.0], [0.0, 52.0, 80.0])), ..leaf };
        let flap_door = drawn_frame(1, DoorInputs { marker: Some([100.0, 0.0, -80.0]), ..empty }, flap, placed);
        assert!(flap_door.frame.is_some() && flap_door.thickness == 0.0, "{flap_door:?}");
        assert_eq!(drawn_kind(flap_door, flap), DoorKind::Leaf);
        let leaning = Some(([0.0; 3], [0.4, 0.0, 0.0], 1.0));
        assert_eq!(drawn_frame(1, empty, leaf, leaning), empty, "leaning: no frame");
    }

    /// #5771: a door with no upright frame is weighed at the middle of its collision once it
    /// has some: a curtain leaning away from its arrivals, its origin under the floor before
    /// it, is weighed from in front of the curtain, where a frame at its origin has the eye
    /// behind it. Without collision it is weighed at its origin; an upright frame stays.
    #[test]
    fn a_door_with_no_upright_frame_is_weighed_where_its_collision_is() {
        let marker = [0.0, 110.0, 186.0];
        let inputs = DoorInputs { frame: None, flags: 0, open_close: false, other_sequences: false, thickness: 0.0, marker: Some(marker), two_leaves: false, model_fade: None };
        let at_origin = marker_frame([0.0; 3], [0.0; 3], marker);
        let (middle, eye) = ([0.0, -140.0, 180.0], [0.0, -40.0, 290.0]);
        assert!(score(&at_origin, eye).is_none(), "behind a frame at its origin");
        let f = at_collision(&inputs, at_origin, Some(middle));
        assert!(score(&f, eye).is_some() && score(&f, [0.0, 110.0, 300.0]).is_some(), "in front of the curtain, and where its arrivals stand");
        assert_eq!(f.centre(), middle);
        assert_eq!(at_collision(&inputs, f, Some(middle)), f, "weighed again: the same frame");
        assert_eq!(at_collision(&inputs, at_origin, None), at_origin, "no collision yet: its origin");
        let upright = frame([0.0; 3], 0.0);
        assert_eq!(at_collision(&DoorInputs { frame: Some(upright), ..inputs }, upright, Some(middle)), upright, "an upright frame stays");
    }

    /// #5771: co-op keeps classic doors: a co-op game, a lobby hosted, joined or being
    /// joined, split screen; a failed join or no lobby is single player.
    #[test]
    fn co_op_sessions_keep_classic_doors() {
        assert!(!coop_session(false, None));
        assert!(!coop_session(false, Some(&LobbyState::default())));
        assert!(!coop_session(false, Some(&LobbyState { joining: Joining::Failed("no answer".into()), ..default() })));
        assert!(coop_session(true, None));
        let sessions = [
            LobbyState { hosting: Hosting::Open { code: "K7Q-M2X".into(), note: None }, ..default() },
            LobbyState { guest: true, ..default() },
            LobbyState { joining: Joining::Finding, ..default() },
            LobbyState { split: true, ..default() },
        ];
        for l in &sessions {
            assert!(coop_session(false, Some(l)), "{l:?}");
        }
    }
}
