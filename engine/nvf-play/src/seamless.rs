//! Seamless doors (#5771, docs/design/seamless-doors.md): a load door whose far side is
//! already loaded (the **staged** place) goes through with no loading screen.
//!
//! Everything here is NVForever's own design [design, #5771]: the original shows a
//! loading screen at every load door.
//!
//! This module holds the types every part shares (the contract):
//! - [`SeamlessSettings`]: the `seamless-doors` settings row (NVF Features, off).
//! - [`Staged`]: the staged place (its door link, phase and a Walk pair's swings). Written
//!   by [`stage`] (selection, readiness), activation (`activate.rs`), [`pair`] and [`swap`].
//! - [`StagedRender`]: what nvforever's render staging reports back (settled, the far
//!   door's model). Written by nvforever only.
//! - [`StageEvent`]: staging began or the staged place was released; nvforever and
//!   physics follow it.
//! - [`PlaceSwap`]: a crossing; [`swap::apply_swap`] applies the play side, nvforever's
//!   readers the render side, the same frame.
//! - [`SwapCount`]: crossings so far, for temporal history cuts (upscalers, TAA).
//!
//! The row `seamless-doors` gates every system here: off (the default), nothing is staged,
//! nothing opens, fades or swaps, and every load door shows its loading screen as on main.
//! Turned off, it releases the staged place (a crossing under way finishes first).
//!
//! A ready Walk pair (phase 3) opens both its doors on their clock when activated
//! ([`Staged::begin_opening`], `crate::doors`), and once the activated door stands open the
//! crossing goes through behind the fade, as an Instant pair's does at once; the pair closes
//! behind the player ([`pair`]).
//!
//! Order within `PlaySet::Physics`: [`stage::travel_releases`] before the physics streaming
//! (`phys::PhysSystems`); after the camera is placed (`control::place_camera`),
//! [`stage::stage`] (release rules, readiness and swings, selection), [`pair::run`] (the
//! pair's doors opening and closing), [`fade::run`] (the black, the [`PlaceSwap`]) and
//! [`swap::apply_swap`].
//!
//! Log: `seamless: staging <dest> for door 0x… (<class>)`, `seamless: staged <dest> ready in
//! <ms> ms (<class>)`, `seamless: door 0x… swings to its <side> on its <end> end`,
//! `seamless: door 0x… opens with 0x…`, `seamless: door 0x… stands open`, `seamless: doors
//! 0x… and 0x… close …`, `seamless: released <dest>: <why>`, `seamless: crossed 0x… into
//! <dest> (<mode>)`.

pub mod fade;
pub mod pair;
pub mod stage;
pub mod swap;

use crate::doors::Doors;
use bevy::prelude::*;
use fnv_sim::refs::{LinkKind, RefTable};
use fnv_sim::FormId;
use fnv_world::doorway::{DoorFrame, PairClass, PairTransform};

use crate::settings::{add_setting, Setting};
use crate::Location;

/// The settings row (`seamless-doors`, NVF Features › World Interaction), off by default.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct SeamlessSettings {
    pub on: bool,
}

/// One seamless door and the place it leads to, from the current place's side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DoorLink {
    /// The door in the current place.
    pub door: u32,
    /// Its partner in the staged place.
    pub partner: u32,
    pub kind: LinkKind,
    /// The pair's class. Provisional until [`Phase::Ready`] (the far door's model may
    /// not be read yet); final from then on.
    pub class: PairClass,
    /// The door's frame (current place) and the partner's (staged place).
    pub near: DoorFrame,
    pub far: DoorFrame,
    /// Current place → staged place.
    pub map: PairTransform,
    /// The staged place.
    pub dest: Location,
    /// The cell the player lands in (the far door's cell, or outdoors the exterior cell
    /// at the arrival).
    pub cell: u32,
    /// The door's XTEL: where the player arrives (feet, game space) and the compass
    /// heading in degrees.
    pub arrival: ([f32; 3], f32),
}

impl DoorLink {
    /// The same pair seen from the staged side, for after a crossing: the place just left
    /// (`dest`) is staged behind the door arrived at (`partner`), leading back to `door`.
    /// `arrival` is the arrived-at door's own XTEL (where crossing back lands, in front of
    /// `door`) and `cell` the cell it lands in [design, #5771].
    pub fn reversed(&self, dest: Location, cell: u32, arrival: ([f32; 3], f32)) -> DoorLink {
        let kind = match self.kind {
            LinkKind::ExteriorInterior => LinkKind::InteriorExterior,
            LinkKind::InteriorExterior => LinkKind::ExteriorInterior,
            k => k,
        };
        DoorLink { door: self.partner, partner: self.door, kind, class: self.class, near: self.far, far: self.near, map: self.map.inverse(), dest, cell, arrival }
    }
}

/// Where the staged place is in its life.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    /// Render, physics and the far door's model are loading.
    Loading,
    /// Everything is in: the door can be crossed without a loading screen.
    Ready,
    /// A Walk pair is opening (phase 3).
    Opening,
    /// A Walk pair is open (phase 3).
    Open,
    /// Fading out to swap, then in. `swapped` once the [`PlaceSwap`] went out.
    Fading { since: f32, swapped: bool },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StagedPlace {
    pub link: DoorLink,
    pub phase: Phase,
    /// Seconds (`Time::elapsed_secs`) when the phase began.
    pub since: f32,
    /// Since when the eye has been past `STAGE_FAR` of the door (release rule).
    pub away_since: Option<f32>,
    /// How each leaf of a Walk pair swings (phase 3): chosen at `Ready`, read by the
    /// renderer's generated swing and by the doors' collision.
    pub swing: PairSwing,
}

/// The generated swing of one Leaf door (no sequences) [design, #5771].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LeafSwing {
    /// Which end of the frame's width axis is the hinge: +1 the `+u` end, -1 the `-u` end.
    pub hinge: f32,
    /// Towards which side it opens: +1 its front (`+n`), -1 its back (`-n`).
    pub opens: f32,
}

/// The swings of a staged pair: `None` for a door that plays its own sequences (or is not
/// a Leaf).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PairSwing {
    /// The door in the current place (it opens to its back, hidden behind the portal).
    pub near: Option<LeafSwing>,
    /// Its partner in the staged place (it opens to its front, into the room beyond).
    pub far: Option<LeafSwing>,
}

/// The staged place, if any.
#[derive(Resource, Default, Debug)]
pub struct Staged(pub Option<StagedPlace>);

impl Staged {
    /// Whether `door` can be crossed seamlessly now: it is the staged link's door and
    /// the staged place is ready.
    pub fn ready_door(&self, door: u32) -> Option<&StagedPlace> {
        self.0.as_ref().filter(|s| s.link.door == door && s.phase == Phase::Ready)
    }

    /// A crossing of the staged door begins behind the fade (an Instant pair activated, or
    /// a Walk pair standing open until the player walks through, phase 5): fade, then swap.
    pub fn begin_crossing(&mut self, now: f32) {
        if let Some(s) = self.0.as_mut() {
            s.phase = Phase::Fading { since: now, swapped: false };
            s.since = now;
        }
    }

    /// A ready Walk pair was activated (phase 3): both doors open on their clock
    /// (`doors`), and the crossing waits for the activated one to stand open
    /// ([`Phase::Opening`], [`pair::run`]). False, with nothing changed, for an Instant pair
    /// or a door with no clock (not drawn with a rig): such a pair crosses behind the fade
    /// at once ([`Staged::begin_crossing`]) [design, #5771].
    pub fn begin_opening(&mut self, doors: Option<&mut Doors>, now: f32) -> bool {
        let (Some(s), Some(doors)) = (self.0.as_mut(), doors) else { return false };
        let link = s.link;
        if link.class != PairClass::Walk || doors.get(link.door).is_none() || doors.get(link.partner).is_none() {
            return false;
        }
        crate::doors::set_pair(doors, link.door, link.partner, true);
        (s.phase, s.since) = (Phase::Opening, now);
        info!("seamless: door 0x{:08X} opens with 0x{:08X}", link.door, link.partner);
        true
    }

    /// Whether `door`'s pair is opening or open (phase 3): it is the staged door and the
    /// pair is opening or open, or its clock heads open (left open by a crossing).
    /// Activating it again does nothing [design, #5771].
    pub fn pair_open(&self, door: u32, doors: Option<&Doors>) -> bool {
        self.0.as_ref().is_some_and(|s| s.link.door == door && (matches!(s.phase, Phase::Opening | Phase::Open) || doors.and_then(|d| d.get(door)).is_some_and(|d| d.motion.opens())))
    }

    /// A seamless crossing is moving the player (no autosave now).
    pub fn crossing(&self) -> bool {
        matches!(self.0, Some(StagedPlace { phase: Phase::Fading { .. }, .. }))
    }
}

/// Whether load door `door` is built to open while the row is on: its link has an
/// interior on a side (`LinkKind::seamless`). Physics then poses its collision by its clock
/// (`crate::phys`) [design, #5771].
pub fn seamless_link(refs: &RefTable, door: u32) -> bool {
    refs.door_link(FormId(door)).is_some_and(|l| l.kind.seamless())
}

/// The far door's model as the renderer read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FarModel {
    /// It has Open and Close sequences.
    pub open_close: bool,
    /// It has other sequences.
    pub other_sequences: bool,
    /// It was drawn with an animation rig (phase 3; static doors count as Instant).
    pub rig: bool,
}

/// What nvforever's render staging reports for the staged place. Written by nvforever
/// only; reset when staging starts.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct StagedRender {
    /// The place these fields are for.
    pub dest: Option<Location>,
    /// The staged streamer is settled around the arrival.
    pub settled: bool,
    /// The far door's model, once loaded.
    pub far_model: Option<FarModel>,
}

/// The actors whose bodies are drawn in the staged place (under nvforever's staged world
/// root), by reference FormID. Written by nvforever only; read where drawn bodies would
/// otherwise go into the current physics world (`crate::hitvol`'s volumes and blocks).
#[derive(Resource, Default, Debug)]
pub struct StagedActors(pub std::collections::HashSet<u32>);

/// Staging began or the staged place was released. Sent by [`stage`] (and by
/// [`swap::apply_swap`] when the place left becomes the staged one, as `Restaged`).
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub enum StageEvent {
    /// Start loading `link.dest` as the staged place.
    Stage(DoorLink),
    /// The swap made the place just left the staged place: nothing to load, the staged
    /// resources already hold it.
    Restaged(DoorLink),
    /// Drop the staged place.
    Release { dest: Location },
}

/// How a crossing went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwapMode {
    /// The player walked through the open doorway (phase 5).
    Walked,
    /// Behind a fade.
    Faded,
}

/// The player crosses into the staged place: the current and staged places swap.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct PlaceSwap {
    pub from: Location,
    pub to: Location,
    pub door: u32,
    pub partner: u32,
    /// The cell the player lands in.
    pub cell: u32,
    /// Feet in the new place (game space).
    pub feet: [f32; 3],
    pub heading_deg: f32,
    /// `None` keeps the pitch.
    pub pitch_deg: Option<f32>,
    /// Velocity in the new place.
    pub velocity: [f32; 3],
    pub mode: SwapMode,
    /// Old current place → new current place.
    pub map: PairTransform,
}

/// Seamless crossings so far: a camera cut for every temporal history.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwapCount(pub u32);

pub struct SeamlessPlugin;

impl Plugin for SeamlessPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SeamlessSettings>()
            .init_resource::<Staged>()
            .init_resource::<StagedRender>()
            .init_resource::<SwapCount>()
            .init_resource::<StagedActors>()
            .add_message::<StageEvent>()
            .add_message::<PlaceSwap>();
        stage::build(app);
        pair::build(app);
        fade::build(app);
        swap::build(app);
        // NVF Features › World Interaction, off by default [owner 2026-12-04, #5771].
        add_setting(
            app,
            Setting {
                key: "seamless-doors",
                group: crate::pause::GROUP_MENUS,
                label: "Seamless doors",
                note: "On: load doors open onto the live room beyond and you walk through with no loading screen; ladders and hatches fade instead. Off: the original's doors.",
                switches: "",
                get: |w| w.resource::<SeamlessSettings>().on,
                set: |w, on| w.resource_mut::<SeamlessSettings>().on = on,
                slider: None,
            },
        );
    }
}

/// Drop the staged place (nvforever and physics follow the [`StageEvent::Release`]) and
/// close its pair's doors on their clock (`doors`: a Walk pair left open swings shut, a shut
/// one stays so); `why` for the log. Nothing staged: nothing happens.
pub(crate) fn release(staged: &mut Staged, events: &mut MessageWriter<StageEvent>, doors: Option<&mut Doors>, why: &str) {
    if let Some(s) = staged.0.take() {
        info!("seamless: released {:?}: {why}", s.link.dest);
        if let Some(doors) = doors {
            crate::doors::set_pair(doors, s.link.door, s.link.partner, false);
        }
        events.write(StageEvent::Release { dest: s.link.dest });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(origin: [f32; 3], heading: f32) -> DoorFrame {
        DoorFrame { origin, n: [heading.sin(), heading.cos()], half_width: 45.0, height: 140.0 }
    }

    /// #5771: after a crossing the place left is staged through the door arrived at: the
    /// doors, their frames and the kind of link trade sides, the map leads back, and the
    /// reverse of the reverse is the link the player came through.
    #[test]
    fn the_reverse_link_leads_back_through_the_door_arrived_at() {
        let (near, far) = (frame([100.0, 200.0, 0.0], 0.4), frame([-3000.0, 900.0, -50.0], 2.2));
        let outside = Location { world: 0xA, interior: None };
        let inside = Location { world: 0xA, interior: Some(0x11) };
        let link = DoorLink { door: 0x10, partner: 0x20, kind: LinkKind::ExteriorInterior, class: PairClass::Instant, near, far, map: PairTransform::between(&near, &far), dest: inside, cell: 0x11, arrival: ([-3000.0, 960.0, -50.0], 15.0) };
        let back = link.reversed(outside, 0xE1, ([140.0, 230.0, 0.0], 200.0));
        assert_eq!((back.door, back.partner, back.kind, back.dest, back.cell, back.arrival), (0x20, 0x10, LinkKind::InteriorExterior, outside, 0xE1, ([140.0, 230.0, 0.0], 200.0)));
        assert_eq!((back.near, back.far, back.class), (far, near, PairClass::Instant));
        // What the map took into the staged place, the reverse map brings back.
        for p in [[150.0, 260.0, 30.0], [90.0, 120.0, 0.0], [-40.0, 700.0, 12.0]] {
            let q = back.map.point(link.map.point(p));
            assert!(p.iter().zip(q).all(|(a, b)| (a - b).abs() < 1e-2), "{p:?} -> {q:?}");
        }
        assert_eq!(back.reversed(link.dest, link.cell, link.arrival), link);
        let rooms = DoorLink { kind: LinkKind::InteriorInterior, ..link };
        assert_eq!(rooms.reversed(outside, 0xE1, link.arrival).kind, LinkKind::InteriorInterior);
    }

    /// #5771: activating a ready Walk pair opens both its doors and waits for them, and E on
    /// the pair again does nothing while it opens or stands open; an Instant pair, or one
    /// whose door was drawn without a rig (no clock), goes through behind the fade at once.
    #[test]
    fn a_ready_walk_pair_opens_both_doors_and_an_open_one_is_left_alone() {
        use crate::doors::DoorTiming;
        let (near, far) = (frame([0.0; 3], 0.0), frame([5000.0, 0.0, 0.0], 1.0));
        let inside = Location { world: 0xA, interior: Some(0x11) };
        let link = DoorLink { door: 0x10, partner: 0x20, kind: LinkKind::ExteriorInterior, class: PairClass::Walk, near, far, map: PairTransform::between(&near, &far), dest: inside, cell: 0x11, arrival: ([5000.0, 60.0, 0.0], 0.0) };
        let ready = |class| Staged(Some(StagedPlace { link: DoorLink { class, ..link }, phase: Phase::Ready, since: 0.0, away_since: None, swing: PairSwing::default() }));
        let phase = |s: &Staged| s.0.as_ref().map(|p| p.phase);
        let mut doors = Doors::default();
        doors.register_load_door(0x10, false, DoorTiming::leaf());
        let heads_open = |d: &Doors, id: u32| d.get(id).is_some_and(|d| d.motion.opens());
        let mut instant = ready(PairClass::Instant);
        assert!(!instant.begin_opening(Some(&mut doors), 1.0), "an Instant pair");
        let mut walk = ready(PairClass::Walk);
        assert!(!walk.begin_opening(Some(&mut doors), 1.0), "the far door has no clock");
        assert!(!walk.begin_opening(None, 1.0), "no clocks at all");
        assert_eq!(phase(&walk), Some(Phase::Ready));
        assert!(!heads_open(&doors, 0x10), "nothing opened");
        doors.register_load_door(0x20, false, DoorTiming::leaf());
        assert!(!walk.pair_open(0x10, Some(&doors)));
        assert!(walk.begin_opening(Some(&mut doors), 1.0));
        assert_eq!(phase(&walk), Some(Phase::Opening));
        assert!(heads_open(&doors, 0x10) && heads_open(&doors, 0x20), "both doors open");
        assert!(walk.pair_open(0x10, Some(&doors)), "opening");
        assert!(!walk.pair_open(0x20, Some(&doors)), "only the staged door is activated");
        // Left open by a crossing, the place ready again: still open.
        walk.0.as_mut().expect("staged").phase = Phase::Ready;
        assert!(walk.pair_open(0x10, Some(&doors)));
        crate::doors::set_pair(&mut doors, 0x10, 0x20, false);
        assert!(!walk.pair_open(0x10, Some(&doors)), "closing: it opens again");
    }
}
