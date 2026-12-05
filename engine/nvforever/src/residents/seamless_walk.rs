//! Seamless doors (#5771, docs/design/seamless-doors.md): residents walk through the staged
//! Walk pair instead of fading out at one door and in at the other, out of a building as
//! well as into one (the staged place is the exterior while the player is inside), and the
//! teammates and followers left behind by the player's walk through it walk after the
//! player.
//!
//! **Walking through.** An actor whose walk reaches a door of the staged Walk pair (either
//! side, [`WalkPair::side`]) while the place beyond is loaded faces the door as at any load
//! door (`fnv_nav::Walker::face_door`), opens both doors on their clock
//! (`nvf_play::doors::set_pair`) and waits until the pair is open enough
//! (`nvf_play::seamless::doorway::OPEN_ENOUGH`, the player's rule), then walks in front of
//! the opening's middle and on to two radii behind its plane ([`through_target`]), its
//! character carrying the door's passage (`fnv_phys::doorway::Doorway`, found for its own
//! radius in its own place's world by `nvf_play::phys::doorway_for`) while it stands in it.
//! When its centre crosses the plane inside the opening ([`AtDoor::Cross`]) its character is
//! handed to the other place's world ([`hand_over`]: feet, velocity and heading carried by
//! the pair's map, [`carried`]), its walk goes on with the next leg of its path from there,
//! and it walks on out of the other door's passage to two radii in front of it
//! ([`walk_out`]) before its path steers it again. `residents::drive` moves its body under
//! the other place's root, carried the same way, with no fade ([`Walked`]).
//! A pair whose doors have no clock (drawn without a rig), a passage too narrow for the
//! actor, or one not walked through within [`GIVE_UP_SECONDS`] goes the old way.
//!
//! **Followers** ([`Behind`]). After the player walks through, the teammates and followers
//! `Game::bring_teammates` would bring along that stand in the place left within
//! [`FOLLOW_WALK`] of the door walk after the player (their packages path them through the
//! pair); the others are brought at once. Those still behind after [`FOLLOW_WAIT`], or
//! once the pair has closed, are brought as on a loading screen.
//!
//! Every rule and constant here is NVForever's own [design, #5771]: the original shows a
//! loading screen at every load door.

use bevy::prelude::*;
use fnv_game::game::Game;
use fnv_nav::follow::{arc_step, heading_of, turn_towards};
use fnv_nav::graph::DoorEdge;
use fnv_nav::{Space, Walker};
use fnv_phys::doorway::Doorway;
use fnv_sim::FormId;
use fnv_world::doorway::{DoorFrame, PairClass, PairTransform};
use nvf_play::doors::Doors;
use nvf_play::phys::PhysState;
use nvf_play::seamless::doorway::{pair_openness, passage_frames, OPEN_ENOUGH};
use nvf_play::seamless::{DoorLink, Phase, PlaceSwap, Staged};
use nvf_play::Location;
use std::collections::HashMap;

/// A passage not walked through this long after its doors began to open (they did not
/// open, the actor stuck in the doorway), or not walked out of this long after the
/// crossing, is given up: through it the old way, or on along its path, seconds [design,
/// #5771].
pub(super) const GIVE_UP_SECONDS: f32 = 10.0;
/// The body is through the opening when its centre crosses the plane within the opening
/// grown by this much, game units [design, #5771].
const CROSS_MARGIN: f32 = 8.0;
/// An actor walks this many of its radii behind the plane of the door it walks through, and
/// as far in front of the one it comes out of [design, #5771].
const RADII_THROUGH: f32 = 2.0;
/// An actor off to the side of the opening lines up this far inside the width its centre may
/// pass, game units: more than the unit within which it stops walking to a target
/// ([`steer_to`]), so that it ends lined up and goes on through. Lined up exactly on that
/// edge it stopped short of it for good: Easy Pete stood 0.5 outside it in front of the
/// saloon's open door [observed: seamless-door-npc-open, 2026-12-05] [design, #5771].
const LINE_UP_INSET: f32 = 4.0;
/// Teammates and followers this near the door the player walked through, in the place
/// left, walk after the player instead of being brought along, game units [design, #5771].
pub(super) const FOLLOW_WALK: f32 = 1500.0;
/// Those still behind after this long are brought along, seconds [design, #5771].
pub(super) const FOLLOW_WAIT: f32 = 10.0;

/// The staged Walk pair the residents walk through: its link (from the current place's
/// side), the current place's space, and its two openings as their passages take them
/// (`passage_frames`: both as wide as the narrower).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct WalkPair {
    pub link: DoorLink,
    pub here: Space,
    pub near: DoorFrame,
    pub far: DoorFrame,
}

/// One side of a [`WalkPair`]: the door an actor walks through (`door`, in place `place`: 0
/// the current place, 1 the staged one), the door it comes out of (`to_door`), their
/// openings and the map from this side's place onto the other's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Side {
    pub door: u32,
    pub to_door: u32,
    pub place: u8,
    pub frame: DoorFrame,
    pub other: DoorFrame,
    pub map: PairTransform,
}

impl WalkPair {
    /// The side of the pair the load door edge `d` goes through, if it is one of the pair's
    /// two doors leading to the other.
    pub fn side(&self, d: &DoorEdge) -> Option<Side> {
        let l = &self.link;
        if (d.door, d.to_door) == (l.door, l.partner) {
            Some(Side { door: l.door, to_door: l.partner, place: 0, frame: self.near, other: self.far, map: l.map })
        } else if (d.door, d.to_door) == (l.partner, l.door) {
            Some(Side { door: l.partner, to_door: l.door, place: 1, frame: self.far, other: self.near, map: l.map.inverse() })
        } else {
            None
        }
    }

    /// The staged place's space.
    pub fn there(&self) -> Space {
        space_of(self.link.dest)
    }

    /// `pos`, a place in space `from`, in space `to`'s coordinates: carried by the pair's map
    /// when they are its two places, as it is when they are one; `None` otherwise.
    pub fn carry(&self, from: Space, to: Space, pos: [f32; 3]) -> Option<[f32; 3]> {
        if from == to {
            Some(pos)
        } else if from == self.here && to == self.there() {
            Some(self.link.map.point(pos))
        } else if from == self.there() && to == self.here {
            Some(self.link.map.inverse().point(pos))
        } else {
            None
        }
    }
}

/// A place's space as the navmesh names it.
pub(super) fn space_of(l: Location) -> Space {
    l.interior.map_or(Space::World(l.world), Space::Interior)
}

/// Whether `a` and `b` are the same place: the same interior, or outdoors the same
/// worldspace (inside an interior the worldspace is only the one last walked in).
fn same_place(a: Location, b: Location) -> bool {
    match (a.interior, b.interior) {
        (Some(x), Some(y)) => x == y,
        (None, None) => a.world == b.world,
        _ => false,
    }
}

/// The staged Walk pair the residents walk through, with the row on (`on`): a Walk link
/// past loading and not crossing behind a fade, whose place the staged world holds and both
/// of whose doors are on their clock (drawn with a rig; a door without one cannot open).
pub(super) fn walk_pair(on: bool, staged: Option<&Staged>, current: Option<&PhysState>, staged_phys: Option<&PhysState>, doors: &Doors) -> Option<WalkPair> {
    let s = staged?.0.as_ref().filter(|_| on)?;
    let link = s.link;
    if link.class != PairClass::Walk || matches!(s.phase, Phase::Loading | Phase::Fading { .. }) {
        return None;
    }
    if !staged_phys.is_some_and(|p| same_place(p.location(), link.dest)) || doors.get(link.door).is_none() || doors.get(link.partner).is_none() {
        return None;
    }
    let (near, far) = passage_frames(&link);
    Some(WalkPair { link, here: space_of(current?.location()), near, far })
}

/// Where an actor is in its walk through the pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// Opening the doors and walking in; `front_seen` once it stood in front of the plane.
    In { front_seen: bool },
    /// Through: walking out of the door it came out of.
    Out,
    /// Given up: through the old way.
    GaveUp,
}

/// An actor's walk through the pair.
#[derive(Debug, Clone)]
pub(super) struct Passage {
    /// The door walked towards, then the one walked out of (in the actor's place).
    pub door: u32,
    /// Its opening as its passage takes it.
    pub frame: DoorFrame,
    /// Its passage for this actor's radius, once found.
    pub doorway: Option<Doorway>,
    pub stage: Stage,
    /// When the stage began (elapsed seconds).
    pub since: f32,
}

/// An actor walked through door `door` in this update: its body is carried by `map` (the
/// place left onto the place entered) under the other place's root (`residents::drive`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Walked {
    pub actor: u32,
    pub door: u32,
    pub map: PairTransform,
}

/// The side of the walk pair an actor in place `place` walks through at door edge `d`: the
/// pair's door here leading to its partner, the place beyond loaded where it comes out
/// (`there`), and not given up.
pub(super) fn side_for(pair: Option<&WalkPair>, passages: &HashMap<u32, Passage>, id: u32, place: u8, d: &DoorEdge, there: Option<&PhysState>) -> Option<Side> {
    let side = pair?.side(d).filter(|s| s.place == place)?;
    if passages.get(&id).is_some_and(|p| p.door == side.door && p.stage == Stage::GaveUp) {
        return None;
    }
    there.filter(|t| t.ready_at(side.other.centre()))?;
    Some(side)
}

/// Feet and compass heading (radians, as `fnv_nav::Walker` keeps it) carried through the
/// doorway by `map`.
pub(super) fn carried(map: &PairTransform, feet: [f32; 3], heading: f32) -> ([f32; 3], f32) {
    use std::f32::consts::{PI, TAU};
    (map.point(feet), (heading - map.yaw + PI).rem_euclid(TAU) - PI)
}

/// Where an actor at frame-local `l` of opening `f`, `radius` wide, heads to walk through
/// it: in front of the opening's width first ([`LINE_UP_INSET`] inside it), while it stands
/// off to its side and in front of the passage, then on to `depth` behind the plane at its
/// middle.
pub(super) fn through_target(f: &DoorFrame, l: [f32; 3], radius: f32, depth: f32) -> [f32; 3] {
    let side = (f.half_width - radius).max(0.0);
    let line_up = radius + fnv_phys::doorway::FRONT_MARGIN;
    if l[0].abs() > side && l[1] > 0.0 {
        let lined = (side - LINE_UP_INSET).max(0.0);
        f.world([l[0].clamp(-lined, lined), l[1].min(line_up), 0.0])
    } else {
        f.world([0.0, -depth, 0.0])
    }
}

/// The velocity that walks `walker` from `feet` towards `target`: its heading turned there
/// at its walking rate and the speed slowed while it is off the way, as its path's walk
/// does (`fnv_nav::follow::arc_step`).
fn steer_to(walker: &mut Walker, feet: [f32; 3], target: [f32; 3], dt: f32) -> [f32; 2] {
    let d = [target[0] - feet[0], target[1] - feet[1]];
    let len = d[0].hypot(d[1]);
    if len < 1.0 {
        return [0.0, 0.0];
    }
    let way = [d[0] / len, d[1] / len];
    walker.heading = turn_towards(walker.heading, heading_of(way), walker.turn_rate * dt);
    let (along, slow) = arc_step(walker.heading, way);
    let speed = walker.moving_speed().max(0.0).min(len / dt.max(1e-3)) * slow;
    [along[0] * speed, along[1] * speed]
}

/// Give actor `id`'s character its passage `doorway` while it stands in it, else none.
fn set_doorway(phys: &mut PhysState, id: u32, doorway: Option<&Doorway>, feet: [f32; 3]) {
    let Some(b) = phys.npcs.get_mut(&id) else { return };
    let want = doorway.filter(|d| d.inside(feet, b.ch.params.radius));
    if b.ch.doorway.as_ref() != want {
        b.ch.doorway = want.cloned();
    }
}

/// Whether both doors of `link`'s pair are open or opening (the player's, or another
/// actor's, opening): nothing to start.
fn pair_heads_open(doors: &Doors, link: &DoorLink) -> bool {
    [link.door, link.partner].iter().all(|&id| doors.get(id).is_some_and(|d| d.motion.opens()))
}

/// What an actor at a door of the walk pair does in this update.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum AtDoor {
    /// Turns to the door first.
    Turn,
    /// Stands while the doors open.
    Wait,
    /// Walks at this velocity.
    Walk([f32; 2]),
    /// Its centre crossed the plane inside the opening: through ([`cross`]).
    Cross,
    /// Through the old way from the next update.
    GaveUp,
}

/// One update of actor `id` (its character in `phys`, feet at `feet`) at door edge `d` of
/// the walk pair (`link`, `side`): facing the door, opening the pair, walking through (the
/// module notes).
#[allow(clippy::too_many_arguments)]
pub(super) fn at_door(passages: &mut HashMap<u32, Passage>, doors: &mut Doors, link: &DoorLink, side: &Side, d: &DoorEdge, id: u32, walker: &mut Walker, phys: &mut PhysState, feet: [f32; 3], dt: f32, now: f32) -> AtDoor {
    let mine = passages.get(&id).is_some_and(|p| p.door == side.door && matches!(p.stage, Stage::In { .. }));
    // A pair already opening or open is walked through as it stands: no stop to face it.
    if !mine && !pair_heads_open(doors, link) && walker.face_door(d, feet, dt) {
        return AtDoor::Turn;
    }
    if !mine {
        let how = if pair_heads_open(doors, link) { "walks through the open doors" } else { "opens doors" };
        info!("seamless: 0x{id:08X} {how} 0x{:08X} and 0x{:08X} to walk through", link.door, link.partner);
        passages.insert(id, Passage { door: side.door, frame: side.frame, doorway: None, stage: Stage::In { front_seen: false }, since: now });
    }
    let p = passages.get_mut(&id).expect("inserted");
    let give_up = |p: &mut Passage, phys: &mut PhysState, why: &str| {
        info!("seamless: 0x{id:08X} gives up walking through door 0x{:08X} ({why}): through it the old way", p.door);
        p.stage = Stage::GaveUp;
        set_doorway(phys, id, None, feet);
        AtDoor::GaveUp
    };
    if now - p.since > GIVE_UP_SECONDS {
        return give_up(p, phys, "not through in time");
    }
    if pair_openness(Some(&*doors), link) < OPEN_ENOUGH {
        // Opened only when shut or shutting: a pair already opening (or standing open, the
        // player's or another actor's) is walked through as it is, with no door started
        // again and no sound (#5771).
        if !pair_heads_open(doors, link) {
            nvf_play::doors::set_pair(doors, link.door, link.partner, true);
        }
        set_doorway(phys, id, None, feet);
        return AtDoor::Wait;
    }
    let Some((radius, height)) = phys.npcs.get(&id).map(|b| (b.ch.params.radius, b.ch.params.height)) else { return AtDoor::Wait };
    if p.doorway.is_none() {
        match nvf_play::phys::doorway_for(phys, side.door, &side.frame, radius) {
            Some(dw) => {
                info!("seamless: 0x{id:08X} walks into the doorway of 0x{:08X} ({} references passed, {:.0} deep behind it)", side.door, dw.bypass.len(), dw.back);
                p.doorway = Some(dw);
            }
            None => return give_up(p, phys, "the opening is too narrow for it"),
        }
    }
    let l = side.frame.local(feet);
    let Stage::In { front_seen } = &mut p.stage else { return AtDoor::Wait };
    if l[1] > 0.0 {
        *front_seen = true;
    } else if *front_seen && side.frame.within_opening([l[0], 0.0, l[2] + height * 0.5], CROSS_MARGIN) {
        return AtDoor::Cross;
    }
    set_doorway(phys, id, p.doorway.as_ref(), feet);
    AtDoor::Walk(steer_to(walker, feet, through_target(&side.frame, l, radius, RADII_THROUGH * radius), dt))
}

/// Hand actor `id`'s character from world `from` to world `to`, its feet, the feet it is
/// drawn from between steps and its velocities carried by `map`. Where its feet rest now;
/// `None` when it had no character in `from`.
pub(super) fn hand_over(id: u32, from: &mut PhysState, to: &mut PhysState, map: &PairTransform) -> Option<[f32; 3]> {
    let mut b = from.npcs.remove(&id)?;
    to.remove_npc(id);
    let feet = map.point(b.ch.feet);
    let v = map.dir([b.ch.velocity[0], b.ch.velocity[1], b.ch.vertical_speed]);
    b.ch = to.world.move_character_to(&mut from.world, b.ch, feet, v);
    let w = map.dir([b.velocity[0], b.velocity[1], 0.0]);
    b.velocity = [w[0], w[1]];
    b.prev_feet = map.point(b.prev_feet);
    to.npcs.insert(id, b);
    Some(feet)
}

/// Actor `id` crossed the plane of `side`'s door: its character goes to `there` (the other
/// place's world, [`hand_over`]), its walker stands where the character does, turned by the
/// pair's map, and it walks out of the other door's passage ([`walk_out`]). False when it had
/// no character to hand over.
#[allow(clippy::too_many_arguments)]
pub(super) fn cross(passages: &mut HashMap<u32, Passage>, walked: &mut Vec<Walked>, id: u32, phys: &mut PhysState, there: &mut PhysState, walker: &mut Walker, side: &Side, now: f32) -> bool {
    let Some(feet) = hand_over(id, phys, there, &side.map) else { return false };
    let (_, heading) = carried(&side.map, walker.feet, walker.heading);
    (walker.feet, walker.heading, walker.turning, walker.moving) = (feet, heading, false, true);
    let radius = there.npcs.get(&id).map_or(0.0, |b| b.ch.params.radius);
    let doorway = nvf_play::phys::doorway_for(there, side.to_door, &side.other, radius);
    set_doorway(there, id, doorway.as_ref(), feet);
    passages.insert(id, Passage { door: side.to_door, frame: side.other, doorway, stage: Stage::Out, since: now });
    walked.push(Walked { actor: id, door: side.door, map: side.map });
    info!(
        "seamless: 0x{id:08X} walked through door 0x{:08X} into the {} place at door 0x{:08X}, at ({:.0}, {:.0}, {:.0})",
        side.door,
        if side.place == 0 { "staged" } else { "current" },
        side.to_door,
        feet[0],
        feet[1],
        feet[2]
    );
    true
}

/// After its crossing, actor `id` (its character in `phys`, feet at `feet`) walks straight
/// out of the passage of the door it came out of, to [`RADII_THROUGH`] radii in front of it:
/// the velocity for this update, `None` once it is out (its path steers it again).
pub(super) fn walk_out(passages: &mut HashMap<u32, Passage>, phys: &mut PhysState, id: u32, walker: &mut Walker, feet: [f32; 3], dt: f32, now: f32) -> Option<[f32; 2]> {
    let p = passages.get(&id).filter(|p| p.stage == Stage::Out)?;
    let radius = phys.npcs.get(&id).map_or(0.0, |b| b.ch.params.radius);
    let out = RADII_THROUGH * radius;
    let l = p.frame.local(feet);
    if l[1] >= out || now - p.since > GIVE_UP_SECONDS || !phys.npcs.contains_key(&id) {
        debug!("seamless: 0x{id:08X} is out of the doorway of 0x{:08X}, {:.0} in front of it", p.door, l[1]);
        passages.remove(&id);
        set_doorway(phys, id, None, feet);
        return None;
    }
    let target = p.frame.world([0.0, out + 1.0, 0.0]);
    let doorway = p.doorway.clone();
    set_doorway(phys, id, doorway.as_ref(), feet);
    Some(steer_to(walker, feet, target, dt))
}

/// The teammates and followers walking after the player through a seamless door (the module
/// notes).
#[derive(Default)]
pub(super) struct Behind {
    pending: Option<Pending>,
}

struct Pending {
    door: u32,
    partner: u32,
    until: f32,
    who: Vec<FormId>,
}

impl Behind {
    /// The player walked through `swap`'s door (a `SwapMode::Walked` crossing): who would
    /// be brought along from where the player was (the door), near it in the place left,
    /// walks after the player; the others are brought now.
    pub fn crossed(&mut self, game: &mut Game, swap: &PlaceSwap, now: f32) {
        let Some((cell, pos)) = game.world.placed.get(FormId(swap.door)).map(|r| (r.cell, r.pos)) else { return };
        if let Some(p) = self.pending.take() {
            bring(game, p, "the player walked through another door");
        }
        let who = game.teammates_to_bring(Some((cell, pos)));
        let (walk, rest): (Vec<FormId>, Vec<FormId>) = who.into_iter().partition(|&t| cell.is_some_and(|c| game.near_in_space(t, c, pos, FOLLOW_WALK)));
        let brought = game.bring_left_behind(&rest);
        if !walk.is_empty() || !brought.is_empty() {
            info!("seamless: after the player's walk through door 0x{:08X}: {} teammates and followers walk after the player ({}), {} brought along now", swap.door, walk.len(), names(game, &walk), brought.len());
        }
        if !walk.is_empty() {
            self.pending = Some(Pending { door: swap.door, partner: swap.partner, until: now + FOLLOW_WAIT, who: walk });
        }
    }

    /// Each frame: those through are let go; once [`FOLLOW_WAIT`] is over or the pair has
    /// closed (`doors`), the others are brought along.
    pub fn update(&mut self, game: &mut Game, doors: &Doors, now: f32) {
        let Some(p) = self.pending.as_mut() else { return };
        p.who.retain(|&t| {
            let through = game.in_player_space(t);
            if through {
                info!("seamless: {} followed the player through door 0x{:08X} on foot", game.data.name(t), p.door);
            }
            !through && game.present(t)
        });
        let open = |id: u32| doors.get(id).is_some_and(|d| d.motion.opens());
        let why = if p.who.is_empty() {
            self.pending = None;
            return;
        } else if now >= p.until {
            "not through in time"
        } else if !open(p.door) && !open(p.partner) {
            "the doors closed"
        } else {
            return;
        };
        let p = self.pending.take().expect("pending");
        bring(game, p, why);
    }
}

/// Bring along those `p` still waits for (`why` for the log).
fn bring(game: &mut Game, p: Pending, why: &str) {
    let brought = game.bring_left_behind(&p.who);
    if !brought.is_empty() {
        info!("seamless: {} teammates and followers left behind door 0x{:08X} brought along ({why}): {}", brought.len(), p.door, names(game, &brought));
    }
}

fn names(game: &Game, who: &[FormId]) -> String {
    who.iter().map(|&t| game.data.name(t)).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_nav::follow::dir_of;

    fn frame(origin: [f32; 3], n: [f32; 2]) -> DoorFrame {
        DoorFrame { origin, n, half_width: 50.0, height: 200.0 }
    }

    /// An exterior door facing +y and the interior door it leads to, facing +x.
    fn pair() -> WalkPair {
        let (near, far) = (frame([1000.0, 2000.0, 100.0], [0.0, 1.0]), frame([-40.0, 300.0, 0.0], [1.0, 0.0]));
        let link = DoorLink {
            door: 1,
            partner: 2,
            kind: fnv_sim::refs::LinkKind::ExteriorInterior,
            class: PairClass::Walk,
            near,
            far,
            map: PairTransform::between(&near, &far),
            dest: Location { world: 0x3C, interior: Some(0x77) },
            cell: 0x77,
            arrival: ([0.0; 3], 0.0),
        };
        WalkPair { link, here: Space::World(0x3C), near, far }
    }

    fn edge(door: u32, to_door: u32) -> DoorEdge {
        DoorEdge { door, to_door, arrival: [0.0; 3], arrival_heading: 0.0, to: 0, door_at: None }
    }

    #[test]
    fn either_door_of_the_pair_is_walked_through_towards_its_partner_and_no_other() {
        let p = pair();
        let inward = p.side(&edge(1, 2)).unwrap();
        assert_eq!((inward.place, inward.door, inward.to_door), (0, 1, 2));
        assert_eq!(inward.frame, p.near);
        let outward = p.side(&edge(2, 1)).unwrap();
        assert_eq!((outward.place, outward.door, outward.to_door), (1, 2, 1));
        assert_eq!(outward.map, p.link.map.inverse());
        assert!(p.side(&edge(1, 9)).is_none() && p.side(&edge(3, 2)).is_none());
    }

    #[test]
    fn the_crossing_carries_feet_and_heading_through_the_doorway() {
        let p = pair();
        let side = p.side(&edge(1, 2)).unwrap();
        // Just behind the exterior door's plane: just in front of the interior door's.
        let feet = side.frame.world([10.0, -1.0, 0.0]);
        // Walking in through the exterior door: heading along its back (-n).
        let heading = heading_of([-side.frame.n[0], -side.frame.n[1]]);
        let (to, h) = carried(&side.map, feet, heading);
        let l = side.other.local(to);
        assert!((l[0] + 10.0).abs() < 1e-3 && (l[1] - 1.0).abs() < 1e-3 && l[2].abs() < 1e-3, "{l:?}");
        // Now walking out along the interior door's front.
        let way = dir_of(h);
        assert!((way[0] - side.other.n[0]).abs() < 1e-4 && (way[1] - side.other.n[1]).abs() < 1e-4, "{way:?}");
        assert!(h > -std::f32::consts::PI - 1e-6 && h <= std::f32::consts::PI + 1e-6);
        // Back the other way: where it was, facing back out.
        let back = p.side(&edge(2, 1)).unwrap();
        let (again, h2) = carried(&back.map, to, h + std::f32::consts::PI);
        assert!((again[0] - feet[0]).abs() < 1e-2 && (again[1] - feet[1]).abs() < 1e-2);
        let way = dir_of(h2);
        assert!((way[0] - side.frame.n[0]).abs() < 1e-4 && (way[1] - side.frame.n[1]).abs() < 1e-4);
    }

    #[test]
    fn places_carry_between_the_pairs_two_spaces_only() {
        let p = pair();
        let at = p.near.world([5.0, 20.0, 3.0]);
        let inside = p.carry(p.here, p.there(), at).unwrap();
        assert_eq!(inside, p.link.map.point(at));
        let round = p.carry(p.there(), p.here, inside).unwrap();
        assert!((round[0] - at[0]).abs() < 1e-2 && (round[1] - at[1]).abs() < 1e-2);
        assert_eq!(p.carry(p.here, p.here, at), Some(at));
        assert_eq!(p.carry(p.here, Space::Interior(0x99), at), None);
    }

    #[test]
    fn an_actor_lines_up_in_front_of_the_opening_then_walks_through_its_middle() {
        let f = frame([0.0, 0.0, 0.0], [0.0, 1.0]);
        let r = 20.0;
        // Off to the side, well in front: in front of the opening's width, at the passage.
        let t = f.local(through_target(&f, [80.0, 120.0, 0.0], r, 40.0));
        assert!((t[0] - (30.0 - LINE_UP_INSET)).abs() < 1e-4 && (t[1] - (r + fnv_phys::doorway::FRONT_MARGIN)).abs() < 1e-4, "{t:?}");
        // Lined up: on through the middle, two radii behind the plane.
        let l = f.local(through_target(&f, [10.0, 60.0, 0.0], r, 40.0));
        assert!(l[0].abs() < 1e-4 && (l[1] + 40.0).abs() < 1e-4, "{l:?}");
        // Past the plane already: on behind it.
        assert!(f.local(through_target(&f, [70.0, -5.0, 0.0], r, 40.0))[1] < 0.0);
    }

    /// #5771: an actor heading for its line-up spot gets through, wherever it stands off the
    /// opening's side: Easy Pete (radius 23) stood 30 to the side, 31 in front of the saloon's
    /// door (105 wide) and stopped there for good, his line-up spot within the unit
    /// `steer_to` stops at, the spot still outside the width he may pass.
    #[test]
    fn an_actor_off_the_side_is_never_left_short_of_its_line_up() {
        let f = DoorFrame { half_width: 52.5, ..frame([0.0; 3], [0.0, -1.0]) };
        let r = 23.0;
        for start in [[30.0, 31.0], [29.6, 31.0], [-30.5, 40.0], [60.0, 90.0], [-80.0, 31.0]] {
            let mut at = f.world([start[0], start[1], 0.0]);
            let mut through = false;
            for _ in 0..400 {
                let target = through_target(&f, f.local(at), r, 2.0 * r);
                let d = [target[0] - at[0], target[1] - at[1]];
                let len = d[0].hypot(d[1]);
                // As `steer_to`: no step within a unit of the target.
                if len < 1.0 {
                    break;
                }
                let step = len.min(2.0);
                at = [at[0] + d[0] / len * step, at[1] + d[1] / len * step, at[2]];
                through |= f.local(at)[1] < 0.0;
            }
            assert!(through, "{start:?}: stopped at {:?}", f.local(at));
        }
    }
}
