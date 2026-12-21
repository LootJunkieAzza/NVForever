//! Seamless doors: which door's far side is staged (#5771, docs/design/seamless-doors.md).
//!
//! Every frame [`stage`] writes [`Staged::on`]: the `seamless-doors` row on and no co-op
//! session ([`coop_session`]); and while the game is played with no loading screen up and no
//! crossing under way, it notes the current place as drawn in this run ([`Staged::seen`],
//! row on or off). With it on:
//! - a crossing's door whose far side is not the staged place is staged at once (E on a door
//!   nothing is staged for, or another door's place staged: [`Staged::stage`]);
//! - the staged place is ready ([`Phase::Ready`]) once nvforever reports it settled for this
//!   destination ([`StagedRender`]) and its physics world has streamed around the arrival
//!   (`phys::staged_ready`): [`not_ready`] names what is missing;
//! - five times a second ([`SELECT_PERIOD`]), with no loading screen up, the renderer settled
//!   around the player (`Loading::render_busy` false), the game being played and no crossing
//!   under way, the load doors of the current place (`compass::doors_of`, cached for the
//!   place) are weighed:
//!   - a door is a candidate when its far side can be staged ([`stageable`], [`stage_rule`]),
//!     both doors are in the world (enabled, not deleted), the player can open it (no lock
//!     against them, `World::locked_against`: a door that wants a key they lack, or that
//!     only picking opens, is staged once it is unlocked) and the eye stands in front of it
//!     ([`score`]: frame-local `n` in (0, [`STAGE_NEAR`]], `|u| <= n + half width`), with
//!     nothing more than [`RAY_SLACK`] before the opening on the ray from the eye to its
//!     centre (`PhysState::ray`; the door itself, actors and dynamic bodies left out);
//!   - the nearest candidate is staged; one that is [`NEARER`] of the staged door's distance
//!     or less for [`DWELL`] seconds takes its place ([`choose`]);
//!   - the staged place is released when the eye has been past [`STAGE_FAR`] of its door for
//!     [`RELEASE_AFTER`] seconds ([`away`]).
//!
//! A door's opening comes from its DOOR record's bounds (OBND) and its placement
//! (`fnv_world::doorway::door_frame`), the arrival marker of each side being the other door's
//! XTEL. A door with no upright frame (a hatch, no bounds) is weighed by an opening at its
//! position facing its arrival marker ([`marker_frame`]).
//!
//! Released at once, but not while a crossing is under way (it finishes first): the row
//! turned off, a co-op session, either door disabled or deleted (`RefChanged`). Released
//! whatever, a crossing with it: any travel, behind a loading screen or behind black
//! ([`travel_releases`], before physics and the renderer take it). A place nvforever does not
//! draw ahead ([`StagedRender::declined`]) is released, never staged again in the run, and a
//! crossing into it travels behind black ([`declined`]).
//!
//! Times are real seconds (`Time<Real>`), as the crossing's ([`super::fade`]): a held
//! crossing stops the game's clock.
//!
//! Every rule and constant here is NVForever's own [design, #5771].

use super::{DoorLink, Phase, SeamlessSettings, StageEvent, Staged, StagedArrivals, StagedRender};
use crate::activate::outcome::heading_deg;
use crate::loading::{Loading, TravelRequest};
use crate::lobby::{Hosting, Joining, LobbyState};
use crate::phys::{PhysState, StagedPhys};
use crate::player::Player;
use crate::script::{with_world, ScriptState};
use crate::sim::SimState;
use crate::{Location, PlayData, PlaySet, PlayState, PlayWorld, RefChanged, Travel};
use bevy::prelude::*;
use fnv_phys::{Filter, Key};
use fnv_sim::refs::{LinkKind, PlacedRef};
use fnv_sim::FormId;
use fnv_world::doorway::{door_frame, DoorFrame};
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
/// A seam door's far side is staged while the eye is within this of its opening centre
/// (game units) [design, #8713]. The reach is a gate's sightline across Freeside, not a
/// door's doorstep: the east and north gates stand about 14,000 units apart inside
/// Freeside [observed: their opening centres in FalloutNV.esm] and a gate is
/// down its street, so a seam is already staged — the far street drawn through its
/// opening — from anywhere the gate can be seen, and the nearest of the pair is the
/// staged one. Staging the far 5×5 cells takes about 0.5 s once (the staged-ready log),
/// and the cells then stay loaded at the far opening [observed: owner playtest
/// 2026-12-19, `staged .* ready in ~450-500 ms` per seam].
pub const SEAM_STAGE_REACH: f32 = 20_000.0;
/// A staged seam is released once the eye is beyond this of its opening (game units):
/// past any sightline to the gate, with hysteresis over [`SEAM_STAGE_REACH`] so walking
/// a street's length does not stage and release in turn [design, #8713].
pub const SEAM_RELEASE_REACH: f32 = 26_000.0;

/// The other seam in reach, drawn view-only (#8713 MultiSeam): while one seam is the
/// staged place (the nearest, the one interaction uses), the next seam of the current
/// world within [`SEAM_STAGE_REACH`] (the one being viewed a quarter-nearer away, kept
/// to [`SEAM_RELEASE_REACH`] once picked) is NVForever's to draw through its opening at
/// its own offset, so every open gate the player can see shows its far world. Written
/// by [`stage`] each frame it runs; `None` while seams are off, a crossing is under way
/// or no other seam is in reach. View-only: no physics staging, no walk-through, no
/// volumes ([`ViewActors`] keeps its actors out of them) [design, #8713].
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct SeamViewLink(pub Option<DoorLink>);

/// The placed actors drawn under the view-only seam copy's root (written by nvforever,
/// read by `crate::hitvol`): kept out of the current physics world's hit volumes and
/// blocks, theirs in the staged place's world included, as staged actors are
/// ([`StagedActors`]) — a view-only body is seen, never fought [design, #8713].
#[derive(Resource, Default, Debug, Clone)]
pub struct ViewActors(pub std::collections::HashSet<u32>);

pub(super) fn build(app: &mut App) {
    app.init_resource::<SeamViewLink>()
        .init_resource::<ViewActors>()
        .add_systems(Update, travel_releases.in_set(PlaySet::Physics).before(crate::phys::PhysSystems))
        .add_systems(Update, (stage, declined).chain().in_set(PlaySet::Physics).after(crate::control::place_camera).before(super::fade::run));
}

/// The view-only seam among `cands` (door, distance): the nearest that is not the
/// staged seam's door (`primary`). Reach and hysteresis are the caller's (it knows the
/// previously picked door) [design, #8713].
fn view_pick(primary: Option<u32>, cands: impl Iterator<Item = (u32, f32)>) -> Option<u32> {
    cands.filter(|&(door, _)| Some(door) != primary).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(door, _)| door)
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

/// The seam among `doors` (door, the eye's distance to its opening) nearest the eye, when one
/// is within [`SEAM_STAGE_REACH`] [design, #8713].
fn nearest_within(doors: impl Iterator<Item = (u32, f32)>) -> Option<(u32, f32)> {
    doors.filter(|&(_, d)| d <= SEAM_STAGE_REACH).min_by(|a, b| a.1.total_cmp(&b.1))
}

/// What a selection does: stage the best candidate (`best`: door, distance) when nothing is
/// staged; replace the staged door (`staged`: door, distance) with it once it has been
/// [`NEARER`] or less for [`DWELL`] seconds (`dwell`: such a door and since when). The door to
/// stage, if any.
fn choose(staged: Option<(u32, f32)>, best: Option<(u32, f32)>, dwell: &mut Option<(u32, f32)>, now: f32) -> Option<u32> {
    let Some((door, d)) = best else {
        *dwell = None;
        return None;
    };
    let Some((have, d_have)) = staged else {
        *dwell = None;
        return Some(door);
    };
    if door == have || !replaces(d_have, d) {
        *dwell = None;
        return None;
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

/// A co-op session, which keeps classic doors [owner 2026-12-04]: a co-op game
/// (`Game::coop_game`), a lobby hosted, joined or being joined, or split screen.
pub fn coop_session(coop_game: bool, lobby: Option<&LobbyState>) -> bool {
    coop_game || lobby.is_some_and(|l| l.hosting != Hosting::Off || l.guest || l.split || matches!(l.joining, Joining::Finding | Joining::Found))
}

/// An opening for a door with no upright frame (a hatch, a trapdoor, a model without bounds),
/// to be weighed by: at its position, facing its arrival `marker` (else the way it faces).
fn marker_frame(pos: [f32; 3], rot: [f32; 3], marker: [f32; 3]) -> DoorFrame {
    let (dx, dy) = (marker[0] - pos[0], marker[1] - pos[1]);
    let len = dx.hypot(dy);
    let n = if len > 1.0 { [dx / len, dy / len] } else { [rot[2].sin(), rot[2].cos()] };
    DoorFrame { origin: [pos[0], pos[1], pos[2] - MARKER_HEIGHT * 0.5], n, half_width: MARKER_HALF_WIDTH, height: MARKER_HEIGHT }
}

/// A placed door's opening from its DOOR record's bounds and its placement, facing `marker`
/// (where its arrivals stand); else one at the door facing the marker ([`marker_frame`]).
fn opening(d: &PlayData, r: &PlacedRef, marker: [f32; 3]) -> DoorFrame {
    let bounds = fnv_world::placed::door_record(d.lo, d.schema, r.base.0).and_then(|rec| rec.bounds);
    bounds.and_then(|b| door_frame(r.pos, r.rot, r.scale.unwrap_or(1.0), b, marker)).unwrap_or_else(|| marker_frame(r.pos, r.rot, marker))
}

/// A seam gate door's opening: its gate model's passage
/// (`super::seam::passage_frame`) when the gate reference stands, else
/// [`opening`], except that a door whose own bounds are degenerate takes its
/// partner's base bounds at its own scale: the Strip gate's outside door
/// 0x0013BB0D has an all-zero OBND [observed: fnvtool over FalloutNV.esm], and
/// a marker frame there (48 wide) would misplace the walk-through, the portal
/// and the shot split that read this link. The same preference and fallback
/// `seamless::seam::seam_frame` applies when building the seam table, so link
/// and table frames agree [design, #8713].
fn seam_opening(d: &PlayData, refs: &fnv_sim::RefTable, r: &PlacedRef, partner: &PlacedRef, marker: [f32; 3]) -> DoorFrame {
    if let Some(f) = super::seam::passage_frame(refs, r.id.0) {
        return f;
    }
    let bounds = |base: u32| fnv_world::placed::door_record(d.lo, d.schema, base).and_then(|rec| rec.bounds);
    let scale = r.scale.unwrap_or(1.0);
    bounds(r.base.0)
        .and_then(|b| door_frame(r.pos, r.rot, scale, b, marker))
        .or_else(|| bounds(partner.base.0).and_then(|b| door_frame(r.pos, r.rot, scale, b, marker)))
        .unwrap_or_else(|| marker_frame(r.pos, r.rot, marker))
}

/// Whether the far side of a door with link `kind`, whose partner leads back to it or not
/// (`mutual`), leading to `dest`, can be staged from `here`; else why the door travels behind
/// black. Only a place with an interior on one side of the door: two exteriors are never
/// drawn at once (a worldspace gate, a teleport within a worldspace). Only through a door its
/// partner leads back through: after a crossing the place left is staged behind that partner.
/// Not into the place the player is in, and outdoors only into the worldspace drawn
/// (nvforever draws one exterior at a time; inside an interior, the one last walked in)
/// [design, #5771].
pub fn stage_rule(kind: LinkKind, mutual: bool, dest: Location, here: Location, seam: bool) -> Result<(), &'static str> {
    match kind {
        LinkKind::WorldGate if !seam => Err("a worldspace gate"),
        // A seam gate (#8713): the far world is drawn staged under the staged root,
        // translated by the seam offset and masked to the opening, so two exteriors
        // are live together only through it [owner 2026-12-17].
        LinkKind::WorldGate if mutual => Ok(()),
        LinkKind::SameWorld => Err("a teleport within the worldspace"),
        _ if !mutual => Err("its partner leads elsewhere"),
        _ if dest == here => Err("a teleport within the place"),
        _ if dest.interior.is_none() && dest.world != here.world => Err("outdoors in another worldspace than the one drawn"),
        _ => Ok(()),
    }
}

/// `door` of the place `here`: `None` when it is not a load door (no teleport, or its
/// partner is not placed); its [`DoorLink`] when its far side can be staged ([`stage_rule`]);
/// else why it travels behind black.
pub fn stageable(sim: &SimState, d: &PlayData, here: Location, door: u32, seam: bool) -> Option<Result<DoorLink, &'static str>> {
    let refs = sim.refs;
    let l = refs.door_link(FormId(door))?;
    // As `Travel::destination`: into an interior the worldspace stays the one left.
    let dest = match refs.world_of(l.to_cell) {
        Some(w) => Location { world: w.0, interior: None },
        None => Location { world: here.world, interior: Some(l.to_cell.0) },
    };
    if let Err(why) = stage_rule(l.kind, l.mutual, dest, here, seam) {
        return Some(Err(why));
    }
    let (p, q) = (refs.get(l.door)?, refs.get(l.to_door)?);
    // This door's XTEL lands in front of the partner, the partner's in front of this door.
    let (there, back) = (p.teleport?, q.teleport?);
    let (near, far, arrival) = if seam {
        // A seam gate's openings coincide under the seam offset (#8713): each side's
        // frame faces its arrivals in its own world (the partner's XTEL lands in front
        // of this door; its own XTEL is in the other world's coordinates), and the
        // arrival is the far opening's origin at ground height, not the XTEL.
        let near = seam_opening(d, refs, p, q, back.pos);
        let far = seam_opening(d, refs, q, p, there.pos);
        (near, far, (far.origin, heading_deg(q.rot)))
    } else {
        (opening(d, p, back.pos), opening(d, q, there.pos), (there.pos, heading_deg(there.rot)))
    };
    let link = DoorLink { door, partner: l.to_door.0, kind: l.kind, near, far, offset: std::array::from_fn(|k| far.centre()[k] - near.centre()[k]), dest, cell: l.to_cell.0, arrival };
    Some(Ok(link))
}

/// `link` with a seam gate's trimmed offset from the seam table ([`DoorLink::offset`]):
/// the one offset the flip and the staged root's parent read. A link that is no seam
/// door keeps what [`stageable`] gave it [design, #8713].
fn with_seam_offset(mut link: DoorLink, frames: &super::seam::SeamFrames) -> DoorLink {
    if let Some(s) = frames.table.iter().find(|s| s.door.0 == link.door || s.partner.0 == link.door) {
        link.offset = if s.door.0 == link.door { s.offset } else { [-s.offset[0], -s.offset[1], -s.offset[2]] };
    }
    link
}

/// What the staged place for `link` still waits for before it is ready (none: ready): its
/// cells drawn (nvforever's streamer settled for this destination, `render`), its residents
/// put at their package's places (`arriving`: [`crate::seamless::StagedArrivals`]) and its
/// cells in physics around the arrival (`physics`: `phys::staged_ready`).
pub fn not_ready(link: &DoorLink, render: &StagedRender, arriving: Option<Location>, physics: bool) -> impl Iterator<Item = &'static str> {
    let drawn = render.settled && render.dest == Some(link.dest);
    [(drawn, "its cells to draw"), (arriving != Some(link.dest), "its residents to place"), (physics, "its cells in physics")].into_iter().filter(|(ok, _)| !ok).map(|(_, what)| what)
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
    /// Each door of the place weighed so far (`None`: its far side cannot be staged).
    built: HashMap<u32, Option<DoorLink>>,
    /// A door nearer than the staged one, and since when ([`choose`]).
    dwell: Option<(u32, f32)>,
    /// The seam door whose not-staged reason was last logged (0: none), so a seam left
    /// unstaged at a vantage is logged once, not every frame.
    seam_note: u32,
    /// Either door of the staged pair changed (`RefChanged`): looked at once no crossing is
    /// under way.
    recheck: bool,
    /// The candidates of a selection, nearest first (kept for its allocation).
    scored: Vec<(f32, u32)>,
}

/// Any travel, behind a loading screen or behind black, leaves the staged place behind, and
/// ends a crossing: released before physics and the renderer take the travel.
pub fn travel_releases(mut travels: MessageReader<Travel>, mut staged: ResMut<Staged>, mut events: MessageWriter<StageEvent>) {
    if travels.read().count() > 0 && (staged.place.is_some() || staged.crossing.is_some()) {
        staged.release("a travel", &mut |e| {
            events.write(e);
        });
    }
}

/// nvforever does not draw a place ahead ([`StagedRender::declined`]; [`stage_rule`] never
/// asks it for one): it is never staged again in this run ([`Staged::declined`]), the staged
/// place is released, and a crossing into it, its black held for a staging that never comes,
/// travels behind black as a door that cannot be staged does: the door's deferred activation
/// completed (the simulation's player at the door's XTEL in the cell entered,
/// `Game::complete_door_crossing`) and the travel sent with the black up
/// ([`Loading::black_next`]) [design, #5771].
#[allow(clippy::type_complexity)] // a Bevy system: its parameters
pub fn declined(
    render: Res<StagedRender>,
    (mut staged, mut events): (ResMut<Staged>, MessageWriter<StageEvent>),
    (mut sim, mut script, mut screen): (ResMut<SimState>, Option<ResMut<ScriptState>>, Option<ResMut<Loading>>),
    mut travel: MessageWriter<TravelRequest>,
) {
    let Some(dest) = render.declined else { return };
    let place = staged.place.as_ref().is_some_and(|p| p.link.dest == dest);
    let crossing = staged.crossing.filter(|c| c.swapped.is_none() && c.link.dest == dest).map(|c| c.link);
    if staged.declined.insert(dest) {
        info!("seamless: {dest:?} is not drawn ahead by the renderer: its doors travel behind black from now on");
    } else if !place && crossing.is_none() {
        return;
    }
    if place || crossing.is_some() {
        staged.release("the renderer does not draw it ahead", &mut |e| {
            events.write(e);
        });
    }
    let Some(link) = crossing else { return };
    let from = sim.world.peek(FormId::PLAYER_REF).map(|p| (p.cell, p.pos));
    match sim.world.get(FormId::PLAYER_REF) {
        Ok(p) => {
            (p.pos, p.cell) = (link.arrival.0, Some(FormId(link.cell)));
            p.rot[2] = link.arrival.1.to_radians();
        }
        Err(e) => warn!("seamless: the simulation's player reference: {e}"),
    }
    if let Some(rt) = script.as_mut().and_then(|s| s.rt.as_mut()) {
        with_world(rt, &mut sim, |rt| {
            rt.game.complete_door_crossing(FormId(link.door), Some(FormId(link.cell)), from);
        });
    }
    if let Some(s) = screen.as_deref_mut() {
        (s.black_next, s.arriving) = (true, true);
    }
    let world = link.dest.interior.is_none().then_some(link.dest.world);
    travel.write(TravelRequest(Travel { world, interior: link.dest.interior, feet: link.arrival.0, heading_deg: link.arrival.1, pitch_deg: None }));
    info!("seamless: door 0x{:08X} travels behind black ({dest:?} is not drawn ahead)", link.door);
}

/// The row, the release rules, a crossing's door, readiness and the selection (module notes).
#[allow(clippy::too_many_arguments, clippy::type_complexity)] // a Bevy system: its parameters
pub fn stage(
    time: Res<Time<Real>>,
    (settings, state, loading, d): (Res<SeamlessSettings>, Res<State<PlayState>>, Option<Res<Loading>>, Res<PlayWorld>),
    (player, location, sim, mut phys): (Option<Res<Player>>, Option<Res<Location>>, Res<SimState>, ResMut<PhysState>),
    (staged_phys, render, arrivals, mut script, lobby): (Option<Res<StagedPhys>>, Res<StagedRender>, Option<Res<StagedArrivals>>, Option<ResMut<ScriptState>>, Option<Res<LobbyState>>),
    (seam_rows, seam_frames, mut seam_view_link): (Res<super::seam::SeamSettings>, Res<super::seam::SeamFrames>, ResMut<SeamViewLink>),
    mut changed: MessageReader<RefChanged>,
    (mut staged, mut events): (ResMut<Staged>, MessageWriter<StageEvent>),
    mut st: Local<Selector>,
) {
    let now = time.elapsed_secs();
    let mut send = |e| {
        events.write(e);
    };
    let coop = coop_session(script.as_deref().and_then(|s| s.rt.as_ref()).is_some_and(|rt| rt.game.coop_game), lobby.as_deref());
    let on = settings.on && !coop;
    if staged.on != on {
        staged.on = on;
    }
    // The seam table is active only with both rows on (`staged.on` already folds in
    // Seamless doors and co-op): co-op keeps the classic gate [owner 2026-12-17, #8713].
    let seam_on = seam_rows.on && on;
    if let Some(rt) = script.as_deref_mut().and_then(|s| s.rt.as_mut()) {
        rt.game.seams.active = seam_on;
    }
    // No view-only seam while seams are off or a crossing holds the screen: its copy
    // goes at once (nvforever drops it; a crossing's swap makes it another world's).
    if !seam_on || staged.crossing.is_some() {
        seam_view_link.0 = None;
    }
    let pair = staged.place.as_ref().map(|s| (s.link.door, s.link.partner));
    match pair {
        Some((door, partner)) => st.recheck |= changed.read().fold(false, |hit, c| hit || c.form_id == door || c.form_id == partner),
        None => {
            changed.clear();
            st.recheck = false;
        }
    }
    let crossing = staged.crossing.map(|c| c.link);
    if let (Some((door, partner)), None) = (pair, crossing) {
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
            staged.release(why, &mut send);
            (st.dwell, st.recheck) = (None, false);
        }
    }
    // The place drawn now, its pipelines made: a cut into it later shows it whole.
    let drawn = *state.get() == PlayState::Playing && crossing.is_none() && !loading.as_deref().is_some_and(Loading::active);
    if let Some(here) = location.as_deref().copied().filter(|h| drawn && !staged.seen.contains(h)) {
        staged.seen.insert(here);
    }
    // E on a door whose far side is not staged: staged at once, the black held meanwhile.
    if let Some(link) = staged.crossing_unstaged() {
        staged.stage(with_seam_offset(link, &seam_frames), now, "another door taken", &mut send);
        st.dwell = None;
    }
    // Ready: rendered and settled for this destination, and the staged physics world streamed
    // around the arrival.
    if let Some(s) = staged.place.as_ref().filter(|s| s.phase == Phase::Loading) {
        let link = s.link;
        let physics = staged_phys.as_deref().is_some_and(|p| crate::phys::staged_ready(p, link.arrival.0));
        if not_ready(&link, &render, arrivals.as_deref().and_then(|a| a.0), physics).next().is_none() {
            let ms = ((now - s.since) * 1000.0).round() as u32;
            let s = staged.place.as_mut().expect("staged");
            (s.phase, s.since) = (Phase::Ready, now);
            info!("seamless: staged {:?} ready in {ms} ms", link.dest);
        }
    }
    // Seam selection (#8713): near a seam door's opening in the current world, its far
    // side is the staged place, and normal selection is suspended while it is staged.
    // Released once the eye is beyond SEAM_RELEASE_REACH of the opening.
    if seam_on && crossing.is_none() {
        if let (Some(player), Some(here)) = (player.as_deref(), location.as_deref().copied()) {
            let eye = player.eye();
            // A seam held shut (its gate locked, `seam::hold_locked_seams`) is an ordinary
            // door again: not staged, and released at once when it was [design, #8713].
            let open = |door: u32| script.as_deref().and_then(|s| s.rt.as_ref()).is_some_and(|rt| rt.game.seams.of_door(FormId(door)).is_some());
            let held = staged.place.as_ref().filter(|p| seam_frames.frames.contains_key(&p.link.door)).map(|p| (p.link.door, distance(&p.link.near, eye)));
            if let Some((door, d)) = held {
                let why = if d > SEAM_RELEASE_REACH {
                    Some("away from the seam")
                } else if !open(door) {
                    Some("its gate is locked")
                } else {
                    None
                };
                if let Some(why) = why {
                    staged.release(why, &mut send);
                    st.dwell = None;
                }
            }
            let staged_seam = staged.place.as_ref().filter(|p| seam_frames.frames.contains_key(&p.link.door)).map(|p| (p.link.door, distance(&p.link.near, eye)));
            // The nearest seam within reach is staged. East and North join one pair of
            // worlds 8,713 units apart in the Mojave: the first of the table within
            // reach was staged, the east gate's, until the eye was beyond the release
            // reach of it, so walking from the east gate to the north one the staged far
            // side was still the east's, at its offset, when the north gate came in
            // reach [observed: GateParityAudit, 2026-12-19]. The staged seam stays while
            // within reach, replaced by another a quarter nearer or more for the dwell
            // as the doors' are [design, #8713].
            let keep = staged_seam.filter(|&(_, d)| d <= SEAM_STAGE_REACH);
            let best = nearest_within(seam_frames.table.iter().filter_map(|s| {
                let door = if s.world.0 == here.world { s.door } else if s.partner_world.0 == here.world { s.partner } else { return None };
                open(door.0).then_some(())?;
                Some((door.0, distance(seam_frames.frames.get(&door.0)?, eye)))
            }));
            let cand = choose(keep, best, &mut st.dwell, now).or(keep.map(|(door, _)| door));
            if let Some(door) = cand {
                if let Some(Ok(link)) = stageable(&sim, &d, here, door, true) {
                    staged.stage(with_seam_offset(link, &seam_frames), now, "a seam", &mut send);
                }
            }
            // The other seam in reach (#8713 MultiSeam): drawn view-only through its
            // opening at its own offset, so the gate the player can see but is not
            // nearest does not stand open on the current world's terrain beyond the
            // wall [owner 2026-12-19]. The previously picked view seam is kept to the
            // release reach, as the staged seam is.
            {
                let primary = staged.place.as_ref().map(|p| p.link.door);
                let prev = seam_view_link.0.map(|l| l.door);
                let pick = view_pick(
                    primary,
                    seam_frames.table.iter().filter_map(|s| {
                        let door = if s.world.0 == here.world { s.door } else if s.partner_world.0 == here.world { s.partner } else { return None };
                        open(door.0).then_some(())?;
                        let dist = distance(seam_frames.frames.get(&door.0)?, eye);
                        (dist <= SEAM_STAGE_REACH || (prev == Some(door.0) && dist <= SEAM_RELEASE_REACH)).then_some((door.0, dist))
                    }),
                );
                seam_view_link.0 = pick
                    .and_then(|door| stageable(&sim, &d, here, door, true))
                    .and_then(Result::ok)
                    .map(|link| with_seam_offset(link, &seam_frames));
            }
            // A staged seam is this block's to release (above, at [`SEAM_RELEASE_REACH`]):
            // the door selection below would drop it at [`STAGE_FAR`] for [`RELEASE_AFTER`]
            // seconds — the release the owner saw deep in Freeside, where the seam was
            // dropped at 6,000 (past staging reach) and the sky with it [observed: owner
            // log 2026-12-19 19:06:27, "the player went away from the door" past the east
            // gate]. While a seam is staged nothing else is staged instead.
            if staged.place.as_ref().is_some_and(|p| seam_frames.frames.contains_key(&p.link.door)) {
                st.seam_note = 0;
                return;
            }
            // Nothing staged: say once why the nearest seam of this world is not (the
            // distance, or its gate locked): no ray is cast for a seam — staging is
            // distance-only, so an oblique view of a gate stages as a head-on one does.
            // Only once the table is copied into the game: before that a seam reads as
            // locked when it is merely unbuilt.
            if staged.place.is_none() && staged.seen.contains(&here) {
                let mut near: Option<(u32, f32, bool, bool)> = None;
                for s in &seam_frames.table {
                    let door = if s.world.0 == here.world { s.door } else if s.partner_world.0 == here.world { s.partner } else { continue };
                    let Some(f) = seam_frames.frames.get(&door.0) else { continue };
                    let d = distance(f, eye);
                    if near.is_none_or(|(_, best_d, _, _)| d < best_d) {
                        let svc = script.as_deref().and_then(|s| s.rt.as_ref()).map(|rt| &rt.game.seams);
                        let built = svc.is_some_and(|svc| svc.seams().iter().any(|s| s.door == door || s.partner == door));
                        near = Some((door.0, d, built, open(door.0)));
                    }
                }
                if let Some((door, d, _built, is_open)) = near.filter(|(_, _, built, _)| *built) {
                    if st.seam_note != door {
                        st.seam_note = door;
                        if is_open {
                            info!("seamless: seam 0x{door:08X} not staged: the eye is {d:.0} units from its opening (staged within {SEAM_STAGE_REACH:.0})");
                        } else {
                            info!("seamless: seam 0x{door:08X} not staged: its gate is locked (a door until unlocked)");
                        }
                    }
                }
            }
        }
    }
    if !on || crossing.is_some() || now < st.next {
        return;
    }
    st.next = now + SELECT_PERIOD;
    let (Some(player), Some(here)) = (player.as_deref(), location.as_deref().copied()) else { return };
    if *state.get() != PlayState::Playing {
        return;
    }
    let eye = player.eye();
    let mut have = None;
    if let Some((door, dist, was)) = staged.place.as_ref().map(|s| (s.link.door, distance(&s.link.near, eye), s.away_since)) {
        let mut away_since = was;
        if away(dist, &mut away_since, now) {
            staged.release("the player went away from the door", &mut send);
            st.dwell = None;
        } else {
            if away_since != was {
                staged.place.as_mut().expect("staged").away_since = away_since;
            }
            have = Some((door, dist));
        }
    }
    if loading.as_deref().is_some_and(|l| l.active() || l.render_busy) {
        return;
    }
    if st.at != Some(here) {
        st.at = Some(here);
        st.built.clear();
        st.dwell = None;
    }
    let Selector { doors, built, dwell, scored, .. } = &mut *st;
    let doors = doors.entry((here.world, here.interior)).or_insert_with(|| crate::compass::doors_of(sim.refs, &here));
    scored.clear();
    for &(door, pos) in doors.iter() {
        if (pos[0] - eye[0]).powi(2) + (pos[1] - eye[1]).powi(2) + (pos[2] - eye[2]).powi(2) > REACH * REACH {
            continue;
        }
        let seam_door = script.as_deref().and_then(|s| s.rt.as_ref()).is_some_and(|rt| rt.game.seams.active && rt.game.seams.of_door(FormId(door)).is_some());
        let Some(link) = built.entry(door).or_insert_with(|| stageable(&sim, &d, here, door, seam_door).and_then(Result::ok)) else { continue };
        if sim.present(door) && sim.present(link.partner) && !staged.declined.contains(&link.dest) && !sim.world.locked_against(FormId::PLAYER_REF, FormId(door)) {
            scored.extend(score(&link.near, eye).map(|s| (s, door)));
        }
    }
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    let best = scored.iter().copied().find(|&(_, door)| built[&door].as_ref().is_some_and(|l| sees_opening(&mut phys, eye, &l.near, door)));
    let Some(door) = choose(have, best.map(|(dist, door)| (door, dist)), dwell, now) else { return };
    let Some(link) = built.get(&door).copied().flatten() else { return };
    staged.stage(with_seam_offset(link, &seam_frames), now, "a nearer door", &mut send);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::message::Messages;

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
        assert_eq!(choose(None, Some((7, 500.0)), &mut dwell, 0.0), Some(7), "nothing staged");
        assert_eq!(choose(Some((7, 400.0)), None, &mut dwell, 0.0), None);
        assert_eq!(choose(Some((7, 400.0)), Some((7, 100.0)), &mut dwell, 0.0), None, "the staged door itself");
        assert_eq!(choose(Some((7, 400.0)), Some((8, 301.0)), &mut dwell, 0.0), None, "not a quarter nearer");
        assert_eq!(dwell, None);
        assert_eq!(choose(Some((7, 400.0)), Some((8, 300.0)), &mut dwell, 1.0), None, "the dwell starts");
        assert_eq!(choose(Some((7, 400.0)), Some((8, 280.0)), &mut dwell, 1.25), None);
        assert_eq!(choose(Some((7, 400.0)), Some((9, 200.0)), &mut dwell, 1.5), None, "another door starts it again");
        assert_eq!(choose(Some((7, 400.0)), Some((9, 200.0)), &mut dwell, 1.75), None);
        assert_eq!(choose(Some((7, 400.0)), Some((9, 200.0)), &mut dwell, 1.5 + DWELL), Some(9));
        assert_eq!(dwell, None);
        let mut away_since = None;
        assert!(!away(STAGE_FAR + 1.0, &mut away_since, 10.0));
        assert!(!away(STAGE_FAR - 1.0, &mut away_since, 11.0));
        assert_eq!(away_since, None, "back near: the clock starts again");
        assert!(!away(STAGE_FAR + 1.0, &mut away_since, 12.0));
        assert!(!away(STAGE_FAR + 1.0, &mut away_since, 14.0));
        assert!(away(STAGE_FAR + 1.0, &mut away_since, 12.0 + RELEASE_AFTER));
    }

    /// #8713 MultiSeam: the view-only seam is the nearest in-reach seam that is not the
    /// staged one; the staged seam itself is never its own view copy.
    #[test]
    fn the_view_seam_is_the_other_seam() {
        let (east, north) = (0x10u32, 0x20u32);
        assert_eq!(view_pick(Some(east), [(east, 100.0), (north, 9000.0)].into_iter()), Some(north));
        assert_eq!(view_pick(Some(north), [(east, 9000.0), (north, 100.0)].into_iter()), Some(east));
        assert_eq!(view_pick(None, [(east, 9000.0), (north, 100.0)].into_iter()), Some(north), "nearest either way");
        assert_eq!(view_pick(Some(east), [(east, 100.0)].into_iter()), None, "no other seam");
        assert_eq!(view_pick(Some(east), std::iter::empty()), None);
    }

    /// #8713: of the seams in reach the nearest is staged, not the first of the table (the east
    /// gate's), and the one staged is traded for another only a quarter nearer, after the dwell:
    /// between the east and the north gates (8,713 apart) the one walked to takes over, once.
    #[test]
    fn the_nearest_seam_in_reach_is_staged_and_the_staged_one_is_traded_with_the_dwell() {
        let (east, north) = (0x10u32, 0x20u32);
        // Walking from the east gate to the north one: east 5,800 away, north 4,100.
        assert_eq!(nearest_within([(east, 5800.0), (north, 4100.0)].into_iter()), Some((north, 4100.0)));
        assert_eq!(nearest_within([(east, SEAM_STAGE_REACH - 1.0), (north, SEAM_STAGE_REACH + 1.0)].into_iter()), Some((east, SEAM_STAGE_REACH - 1.0)));
        assert_eq!(nearest_within([(east, SEAM_STAGE_REACH + 1.0), (north, SEAM_STAGE_REACH + 500.0)].into_iter()), None, "beyond reach");
        assert_eq!(nearest_within(std::iter::empty()), None);
        let mut dwell = None;
        // East staged and 5,800 away; north 4,100 (0.71 of it): the dwell starts, and the swap follows it.
        assert_eq!(choose(Some((east, 5800.0)), Some((north, 4100.0)), &mut dwell, 1.0), None);
        assert_eq!(choose(Some((east, 5700.0)), Some((north, 4000.0)), &mut dwell, 1.0 + DWELL), Some(north));
        // North staged, east not a quarter nearer by the middle of the way: it stays.
        assert_eq!(choose(Some((north, 4400.0)), Some((east, 4300.0)), &mut dwell, 9.0), None);
        assert_eq!(dwell, None);
    }

    /// #5771: the far side of every link with an interior on one side is staged, whatever
    /// the door looks like; worldspace gates, teleports within a worldspace, a partner that
    /// leads elsewhere, a teleport within the place and an exterior of another worldspace
    /// than the one drawn go behind black instead (none of them behind a loading screen).
    #[test]
    fn interior_links_are_staged_and_gates_go_behind_black() {
        let mojave = Location { world: 0xDA726, interior: None };
        let freeside = Location { world: 0x12D94D, interior: None };
        let saloon = Location { world: 0xDA726, interior: Some(0x106185) };
        let back_room = Location { world: 0xDA726, interior: Some(0x10618D) };
        assert_eq!(stage_rule(LinkKind::ExteriorInterior, true, saloon, mojave, false), Ok(()));
        assert_eq!(stage_rule(LinkKind::InteriorExterior, true, mojave, saloon, false), Ok(()));
        assert_eq!(stage_rule(LinkKind::InteriorInterior, true, back_room, saloon, false), Ok(()));
        assert_eq!(stage_rule(LinkKind::WorldGate, true, freeside, mojave, false), Err("a worldspace gate"), "row off: the gate goes behind black");
        assert_eq!(stage_rule(LinkKind::WorldGate, true, freeside, mojave, true), Ok(()), "a seam gate (#8713): staged through the opening");
        assert_eq!(stage_rule(LinkKind::WorldGate, false, freeside, mojave, true), Err("its partner leads elsewhere"));
        assert_eq!(stage_rule(LinkKind::SameWorld, true, mojave, mojave, false), Err("a teleport within the worldspace"));
        assert_eq!(stage_rule(LinkKind::ExteriorInterior, false, saloon, mojave, false), Err("its partner leads elsewhere"));
        assert_eq!(stage_rule(LinkKind::InteriorInterior, true, saloon, saloon, false), Err("a teleport within the place"));
        assert_eq!(stage_rule(LinkKind::InteriorExterior, true, freeside, saloon, false), Err("outdoors in another worldspace than the one drawn"));
    }

    /// #5771: the staged place is ready once drawn for its own destination, its residents
    /// placed and in physics; what is missing is named for the held black's watchdog.
    #[test]
    fn the_staged_place_is_ready_once_drawn_placed_and_in_physics() {
        let saloon = Location { world: 0xDA726, interior: Some(0x106185) };
        let link = DoorLink { dest: saloon, ..crate::seamless::tests::link(0x10636F, saloon) };
        let drawn = StagedRender { dest: Some(saloon), settled: true, declined: None };
        assert_eq!(not_ready(&link, &drawn, None, true).count(), 0);
        assert_eq!(not_ready(&link, &drawn, None, false).collect::<Vec<_>>(), ["its cells in physics"]);
        assert_eq!(not_ready(&link, &drawn, Some(saloon), true).collect::<Vec<_>>(), ["its residents to place"]);
        let elsewhere = Location { interior: Some(1), ..saloon };
        assert_eq!(not_ready(&link, &drawn, Some(elsewhere), true).count(), 0, "another place's arrival is not this one's");
        assert_eq!(not_ready(&link, &StagedRender { dest: Some(elsewhere), ..drawn }, None, true).collect::<Vec<_>>(), ["its cells to draw"]);
        assert_eq!(not_ready(&link, &StagedRender::default(), Some(saloon), false).collect::<Vec<_>>(), ["its cells to draw", "its residents to place", "its cells in physics"]);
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

    /// `link`'s far side staged, ready, with a crossing through it under way, its swap not
    /// yet out.
    fn crossing_into(link: DoorLink) -> Staged {
        let mut s = Staged { on: true, ..default() };
        s.place = Some(super::super::StagedPlace { link, phase: Phase::Ready, since: 0.0, away_since: None });
        s.crossing = Some(super::super::Crossing::new(link, super::super::SwapMode::Held, "test", 1.0));
        s
    }

    /// #5771: any travel, behind a loading screen or behind black (a script's MoveTo, a
    /// fast travel), drops the staged place and a crossing under way, and tells the renderer
    /// and physics to let it go; no travel, nothing changes.
    #[test]
    fn a_travel_releases_the_staged_place_and_ends_the_crossing() {
        let saloon = Location { world: 0xDA726, interior: Some(0x106185) };
        let link = crate::seamless::tests::link(0x10636F, saloon);
        let mut app = App::new();
        app.insert_resource(crossing_into(link)).add_message::<Travel>().add_message::<StageEvent>().add_systems(Update, travel_releases);
        app.update();
        assert!(app.world().resource::<Staged>().crossing());
        app.world_mut().resource_mut::<Messages<Travel>>().write(Travel { world: None, interior: Some(0x1234), feet: [0.0; 3], heading_deg: 0.0, pitch_deg: None });
        app.update();
        let s = app.world().resource::<Staged>();
        assert!(s.place.is_none() && s.crossing.is_none());
        let sent: Vec<StageEvent> = app.world().resource::<Messages<StageEvent>>().iter_current_update_messages().copied().collect();
        assert_eq!(sent, [StageEvent::Release { dest: saloon }]);
    }

    /// #5771: a place the renderer does not draw ahead (reported back, never asked for by the
    /// staging rule) does not hold a crossing's black for ever: it is released and remembered,
    /// and the crossing into it travels behind black to the door's arrival, as a door that
    /// cannot be staged; the report seen again sends nothing more.
    #[test]
    fn a_place_the_renderer_declines_is_released_and_its_crossing_travels_behind_black() {
        use std::sync::LazyLock;
        static FORMS: LazyLock<fnv_sim::FormStore> = LazyLock::new(Default::default);
        static REFS: LazyLock<fnv_sim::RefTable> = LazyLock::new(Default::default);
        let freeside = Location { world: 0x12D94D, interior: None };
        let link = DoorLink { cell: 0xE5, ..crate::seamless::tests::link(0x20, freeside) };
        let mut app = App::new();
        app.insert_resource(crossing_into(link))
            .insert_resource(StagedRender { declined: Some(freeside), ..default() })
            .insert_resource(SimState { forms: &FORMS, refs: &REFS, world: fnv_sim::World::new(&FORMS, &REFS, fnv_sim::SimConfig::default()) })
            .init_resource::<Loading>()
            .add_message::<StageEvent>()
            .add_message::<TravelRequest>()
            .add_systems(Update, declined);
        app.update();
        let s = app.world().resource::<Staged>();
        assert!(s.place.is_none() && s.crossing.is_none(), "released, the black's crossing over");
        assert!(s.declined.contains(&freeside));
        let travels: Vec<TravelRequest> = app.world().resource::<Messages<TravelRequest>>().iter_current_update_messages().copied().collect();
        assert_eq!(travels, [TravelRequest(Travel { world: Some(freeside.world), interior: None, feet: link.arrival.0, heading_deg: link.arrival.1, pitch_deg: None })]);
        let l = app.world().resource::<Loading>();
        assert!(l.black_next && l.arriving, "behind black, the player's own trip");
        app.update();
        assert_eq!(app.world().resource::<Messages<TravelRequest>>().iter_current_update_messages().count(), 0);
    }
}
