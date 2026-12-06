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
//! - [`StagedReady`]: whether the main view can draw the staged place (its meshes'
//!   pipelines made, materials bound, meshes on the GPU). Written by nvforever only.
//! - [`PlaceFrames`]: how nvforever draws each place (the staged one placed behind its
//!   door), for readers of a drawn entity's own game position. Written by nvforever only.
//! - [`StageEvent`]: staging began or the staged place was released; nvforever and
//!   physics follow it.
//! - [`PlaceSwap`]: a crossing; [`swap::apply_swap`] applies the play side, nvforever's
//!   readers the render side, the same frame.
//! - [`SwapCount`]: crossings so far, for temporal history cuts (upscalers, TAA).
//! - [`WalkedIn`]: the door the player last walked in through, while they are near it in
//!   front (the third-person camera keeps in front of it: `control::place_camera`).
//!
//! The row `seamless-doors` gates every system here: off (the default), nothing is staged,
//! nothing opens, fades or swaps, and every load door shows its loading screen as on main.
//! Turned off, it releases the staged place (a crossing under way, or the player standing in
//! an open doorway, finishes first).
//!
//! A ready Walk pair opens both its doors on their clock when activated
//! ([`Staged::begin_opening`], `crate::doors`) and stands open: the player stays where they
//! are, sees the place beyond through the doorway (nvforever's placed view), and crosses only by
//! walking through the opening ([`crossing`]; the doorway's passage lets them walk into the
//! wall behind the door up to its plane: [`doorway`]); the pair closes behind the player
//! ([`pair`]). An Instant pair goes through behind the fade at once ([`fade`]).
//!
//! While the staged pair stands open, the staged place is heard through it ([`hearing`]): its
//! sounds carried into the current place by the pair's map, as loud as the doorway lets them.
//!
//! Order within `PlaySet::Physics`: [`stage::travel_releases`] before the physics streaming
//! (`phys::PhysSystems`), [`doorway::update`] within it (before the player's steps);
//! [`crossing::crossing`] after the player's body is posed (`player::BodySet`) and before the
//! camera is placed (`control::place_camera`); after it, [`stage::stage`] (release rules,
//! readiness and swings, selection), [`pair::run`] (the pair's doors opening and closing),
//! [`fade::run`] (the black, the faded [`PlaceSwap`]) and [`swap::apply_swap`].
//!
//! Log: `seamless: staging <dest> for door 0x… (<class>)`, `seamless: door 0x… is framed by
//! its drawn shapes: …` ([`stage::drawn_frame`]), `seamless: staged <dest> ready in <ms> ms
//! (<class>)`, `seamless: door 0x… swings to its <side> on its <end> end`,
//! `seamless: doors 0x… and 0x… play their own Open and Close sequences` ([`pair`]),
//! `seamless: the doorway of 0x… passes <n> references, …`, `seamless: door 0x… opens with
//! 0x…`, `seamless: door 0x… stands open`, `seamless: doors 0x… and 0x… close …`,
//! `seamless: released <dest>: <why>`, `seamless: crossed 0x… into <dest> (<mode>)`,
//! `seamless: crossing refused: <why>` ([`crossing`]), `seamless: heard 0x… through door 0x…
//! at gain … (<what>)` ([`hearing`]).

pub mod crossing;
pub mod doorway;
pub mod fade;
pub mod hearing;
pub mod opening;
pub mod pair;
pub mod stage;
pub mod swap;

use crate::doors::Doors;
use bevy::math::Affine3A;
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
    /// A Walk pair is opening (activated).
    Opening,
    /// A Walk pair stands open: the player may walk through ([`crossing`]). A walked
    /// crossing leaves the pair turned round in this phase, open behind the player.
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

/// The generated swing of one leaf of a Walk pair, a door with Open and Close sequences
/// included: each turns exactly a quarter turn on [`crate::doors::LEAF_SWING_SECS`], the
/// pair's leaves on mirrored ends so that each lies where the other would through the pair's
/// map (`pair::choose_swing`) [design, #5771].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LeafSwing {
    /// Which end of the frame's width axis is the hinge: +1 the `+u` end, -1 the `-u` end.
    pub hinge: f32,
    /// Towards which side it opens: +1 its front (`+n`), -1 its back (`-n`).
    pub opens: f32,
    /// Its leaf's thickness as placed (game units): how far the leaf stands out of its
    /// opening's plane (the doorway's opening reaches that far: [`pair::in_opening`]).
    pub thickness: f32,
    /// What turns of a door with Open and Close sequences; `None`: a single leaf with none,
    /// turned whole about the ends of its DOOR record's bounds.
    pub parts: Option<PartsSwing>,
    /// A double door (`fnv_world::doorway::DoorKind::Double`): its two leaves, one each side
    /// of its middle, open to `opens`, each hinged on its own outer end
    /// (`fnv_collide::swing::half_swing`); `hinge` does not apply to it.
    pub two_leaves: bool,
}

/// How a door with Open and Close sequences swings ([`LeafSwing::parts`]), as nvforever
/// read its model (nvf-assets `DoorLeaf`) [design, #5771].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PartsSwing {
    /// The nodes its Open sequence moves turn as one leaf about the hinge end of their
    /// shapes' bounds (model space at rest, min and max), the frame standing.
    Turned(([f32; 3], [f32; 3])),
    /// What moves could not be told from the rest: its Open sequence plays only up to the
    /// time (seconds after its start) its moving node has turned a quarter turn, there and
    /// back on the swing's clock.
    Played(f32),
}

/// The swings of a staged pair: `None` for a door that does not swing (not of a Walk pair).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PairSwing {
    /// The door in the current place (it opens to its back, where the staged place shows).
    pub near: Option<LeafSwing>,
    /// Its partner in the staged place (it opens to its front, into the room beyond).
    pub far: Option<LeafSwing>,
    /// Both doors are openings (`fnv_world::doorway::DoorKind::Opening`): nothing swings, the
    /// pair stands open while its far side is ready, and E on its door goes through behind the
    /// fade ([`opening`]) [design, #5771].
    pub opening: bool,
}

/// The staged place, if any.
#[derive(Resource, Default, Debug)]
pub struct Staged(pub Option<StagedPlace>);

impl Staged {
    /// Whether `door` can be crossed seamlessly now: it is the staged link's door and
    /// the staged place is ready, or the pair is an opening's, standing open
    /// ([`PairSwing::opening`]: E on it goes through behind the fade).
    pub fn ready_door(&self, door: u32) -> Option<&StagedPlace> {
        self.0.as_ref().filter(|s| s.link.door == door && (s.phase == Phase::Ready || (s.swing.opening && s.phase == Phase::Open)))
    }

    /// A crossing of the staged door begins behind the fade (an Instant pair activated, or a
    /// Walk pair whose door has no clock): fade, then swap.
    pub fn begin_crossing(&mut self, now: f32) {
        if let Some(s) = self.0.as_mut() {
            s.phase = Phase::Fading { since: now, swapped: false };
            s.since = now;
        }
    }

    /// A ready Walk pair was activated: both doors open on their clock (`doors`), and the
    /// player crosses by walking through once they stand open enough ([`Phase::Opening`],
    /// [`Phase::Open`], [`pair::run`], [`crossing`]). False, with nothing changed, for an
    /// Instant pair or a door with no clock (not drawn with a rig): such a pair crosses behind
    /// the fade at once ([`Staged::begin_crossing`]) [design, #5771].
    pub fn begin_opening(&mut self, doors: Option<&mut Doors>, now: f32) -> bool {
        let (Some(s), Some(doors)) = (self.0.as_mut(), doors) else { return false };
        let link = s.link;
        if link.class != PairClass::Walk || s.swing.opening || doors.get(link.door).is_none() || doors.get(link.partner).is_none() {
            return false;
        }
        crate::doors::set_pair(doors, link.door, link.partner, true);
        (s.phase, s.since) = (Phase::Opening, now);
        info!("seamless: door 0x{:08X} opens with 0x{:08X}", link.door, link.partner);
        true
    }

    /// Whether `door`'s pair is opening or open (phase 3): it is the staged door and the
    /// pair is opening or open, or its clock heads open (left open by a crossing).
    /// Activating it again closes the pair (`pair::close_by_hand`); never an opening's,
    /// which has nothing to close ([`PairSwing::opening`]) [design, #5771].
    pub fn pair_open(&self, door: u32, doors: Option<&Doors>) -> bool {
        self.0.as_ref().is_some_and(|s| s.link.door == door && !s.swing.opening && (matches!(s.phase, Phase::Opening | Phase::Open) || doors.and_then(|d| d.get(door)).is_some_and(|d| d.motion.opens())))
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

/// A door of the staged pair as the renderer drew it ([`StagedRender`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FarModel {
    /// It has Open and Close sequences.
    pub open_close: bool,
    /// It has other sequences.
    pub other_sequences: bool,
    /// It is drawn with a rig on the door clock (`crate::doors::Doors`); a load door drawn
    /// static counts as Instant.
    pub rig: bool,
    /// How it swings when it has Open and Close sequences ([`LeafSwing::parts`]).
    pub parts: Option<PartsSwing>,
    /// Its model splits into two leaves at its middle (`fnv_world::doorway::DoorInputs::
    /// two_leaves`: what its Open sequence moves stands on both sides, or its shapes split
    /// there, nvf-assets `ModelCtx::door_halves`), and it is drawn so.
    pub two_leaves: bool,
    /// Its Open sequence slides, lifts, rolls or tips a piece (nvf-assets `DoorLeaf::plays`):
    /// it plays its own Open and Close as the pair's motion, on their timing
    /// (`fnv_world::doorway::DoorKind::Played`, `fnv_world::doorway::classify_played`).
    pub plays: bool,
    /// The bounds of its drawn shapes (model space, as its record's OBND; shapes its model
    /// hides left out); `None` without any. A door that plays its own Open and Close is
    /// framed by them ([`stage::drawn_frame`]).
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// Its drawn shapes show nothing but darkness (nvf-assets `door_look::shows_nothing`,
    /// `fnv_world::opening::shows_nothing`): an opening, whatever it is drawn with
    /// ([`opening`]) [design, #5771].
    pub opening: bool,
}

/// What nvforever's render staging reports for the staged place. Written by nvforever
/// only; reset when staging starts.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct StagedRender {
    /// The place these fields are for.
    pub dest: Option<Location>,
    /// The staged streamer is settled around the arrival.
    pub settled: bool,
    /// The near door's model (the current place's), once loaded and the door drawn as the
    /// row draws it (a load door its cell drew static before the row was on drawn again
    /// with its rig); reported with `far_model`.
    pub near_model: Option<FarModel>,
    /// The far door's model, likewise.
    pub far_model: Option<FarModel>,
}

/// Whether the main view can draw the staged place [design, #5771]: what nvforever's placed
/// view (`places.rs`, its warming watch) counts of the staged place's meshes that asked the
/// main view for pipelines. Written by nvforever only, when it changes; reset (`dest` the new
/// pair's place, nothing ready) when the staged pair changes; the default while nothing is
/// staged. Read by the test aids' readiness gate (`crate::test_aid`, `NVF_PLAY_TEST_WAIT_READY`).
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq)]
pub struct StagedReady {
    /// The place these fields are for.
    pub dest: Option<Location>,
    /// Every staged mesh the main view asked a pipeline for has its main and depth pipelines
    /// made (a clean warm, or one under the cap once it has caught up).
    pub warmed: bool,
    /// `None` before any staged mesh asked; `Some(true)` once each of them also has its
    /// material prepared and bound and its mesh on the GPU and in a slab; `Some(false)`
    /// otherwise.
    pub drawable: Option<bool>,
}

/// The actors whose bodies are drawn in the staged place (under nvforever's staged world
/// root), by reference FormID. Written by nvforever only; read where drawn bodies would
/// otherwise go into the current physics world (`crate::hitvol`'s volumes and blocks).
#[derive(Resource, Default, Debug)]
pub struct StagedActors(pub std::collections::HashSet<u32>);

/// How each place is drawn: draw space (Bevy) → the current place's (0) and the staged
/// place's (1) own game space, the inverse of the world root its entities hang under.
/// nvforever draws the staged place at its real place behind its door (its root placed by the
/// pair's map turned round), so a drawn point of it taken as the current place's
/// ([`crate::space::to_game`]) is the point carried through the doorway: a reader of a drawn
/// entity's own game position (a body's or a bone's `GlobalTransform`) takes it through the
/// frame of the place the entity is in ([`StagedActors`] for actors). Written by nvforever
/// only, after each frame's transform propagation, so it matches the `GlobalTransform`s read
/// until the next one; the default draws both places as the current one (nothing staged)
/// [design, #5771].
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct PlaceFrames(pub [Affine3A; 2]);

impl Default for PlaceFrames {
    fn default() -> Self {
        // `space::to_game`: (x, y, z) → (x, -z, y).
        PlaceFrames([Affine3A::from_mat3(Mat3::from_cols(Vec3::X, Vec3::Z, Vec3::NEG_Y)); 2])
    }
}

impl PlaceFrames {
    /// A drawn point of place `place` (0 the current place, else the staged one) in that
    /// place's own game space.
    pub fn to_game(&self, place: u8, p: Vec3) -> [f32; 3] {
        self.0[usize::from(place != 0)].transform_point3(p).to_array()
    }

    /// A drawn direction of place `place`, in that place's own game axes.
    pub fn dir_to_game(&self, place: u8, v: Vec3) -> [f32; 3] {
        self.0[usize::from(place != 0)].transform_vector3(v).to_array()
    }
}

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

/// The opening the player last walked in through (a walked crossing's door arrived at, in
/// the current place), while the player's feet are no more than [`WALKED_CAMERA_REACH`] in
/// front of its plane and its pair is the staged one; `control::place_camera` keeps the
/// third-person camera in front of that plane, so it never stands behind the wall the player
/// came through. Set by [`swap::apply_swap`], let go by [`doorway::update`] [design, #5771].
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq)]
pub struct WalkedIn(pub Option<WalkedDoor>);

/// The door of [`WalkedIn`] and its opening.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WalkedDoor {
    pub door: u32,
    pub frame: DoorFrame,
}

/// [`WalkedIn`] holds while the player's feet are within this in front of the door walked in
/// through (game units) [design, #5771].
pub const WALKED_CAMERA_REACH: f32 = 200.0;

pub struct SeamlessPlugin;

impl Plugin for SeamlessPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SeamlessSettings>()
            .init_resource::<Staged>()
            .init_resource::<StagedRender>()
            .init_resource::<StagedReady>()
            .init_resource::<SwapCount>()
            .init_resource::<StagedActors>()
            .init_resource::<WalkedIn>()
            .add_message::<StageEvent>()
            .add_message::<PlaceSwap>();
        stage::build(app);
        doorway::build(app);
        crossing::build(app);
        pair::build(app);
        opening::build(app);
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

    /// #5771: activating a ready Walk pair opens both its doors and waits for them; E on the
    /// pair again while it opens or stands open (left open by a crossing too) finds it open
    /// and shuts both doors (`pair::close_by_hand`); an Instant pair, or one whose door was
    /// drawn without a rig (no clock), goes through behind the fade at once.
    #[test]
    fn a_ready_walk_pair_opens_both_doors_and_e_on_an_open_one_shuts_it() {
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
        // E on it again, no one in either doorway (no physics here): both doors close.
        pair::close_by_hand(walk.0.as_mut().expect("staged"), &mut doors, None, None, 2.0);
        assert!(!heads_open(&doors, 0x10) && !heads_open(&doors, 0x20), "both doors close");
        assert!(!walk.pair_open(0x10, Some(&doors)), "closing: it opens again");
    }

    /// #5771: an opening pair standing open is still crossed by E (behind the fade): its door
    /// is ready to go through, E opens nothing and never shuts it, even with both doors open on
    /// the clock (`Doors::register_opening`).
    #[test]
    fn e_on_an_open_opening_goes_through_and_never_shuts_it() {
        let (near, far) = (frame([0.0; 3], 0.0), frame([5000.0, 0.0, 0.0], 1.0));
        let inside = Location { world: 0xA, interior: Some(0x11) };
        let link = DoorLink { door: 0x10, partner: 0x20, kind: LinkKind::ExteriorInterior, class: PairClass::Walk, near, far, map: PairTransform::between(&near, &far), dest: inside, cell: 0x11, arrival: ([5000.0, 60.0, 0.0], 0.0) };
        let mut doors = Doors::default();
        doors.register_opening(0x10);
        doors.register_opening(0x20);
        assert_eq!((doors.is_open(0x10), doors.is_open(0x20)), (Some(true), Some(true)), "open at rest");
        let swing = PairSwing { opening: true, ..PairSwing::default() };
        let mut staged = Staged(Some(StagedPlace { link, phase: Phase::Open, since: 0.0, away_since: None, swing }));
        assert!(staged.ready_door(0x10).is_some(), "standing open, its door goes through");
        assert!(staged.ready_door(0x20).is_none(), "only the staged door");
        assert!(!staged.pair_open(0x10, Some(&doors)), "nothing to shut");
        assert!(!staged.begin_opening(Some(&mut doors), 1.0), "nothing to open: behind the fade");
        assert_eq!(staged.0.as_ref().map(|s| s.phase), Some(Phase::Open));
        let swinging = Staged(Some(StagedPlace { swing: PairSwing::default(), ..staged.0.expect("staged") }));
        assert!(swinging.ready_door(0x10).is_none(), "a pair that swings is only ready when ready");
    }
}
