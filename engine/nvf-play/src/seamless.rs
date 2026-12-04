//! Seamless doors (#5771, docs/design/seamless-doors.md): a load door whose far side is
//! already loaded (the **staged** place) goes through with no loading screen.
//!
//! Everything here is NVForever's own design [design, #5771]: the original shows a
//! loading screen at every load door.
//!
//! This module holds the types every part shares (the contract):
//! - [`SeamlessSettings`]: the `seamless-doors` settings row (NVF Features, off).
//! - [`Staged`]: the staged place (its door link and phase). Written by
//!   [`stage`] (selection), activation (`activate.rs`) and [`swap`].
//! - [`StagedRender`]: what nvforever's render staging reports back (settled, the far
//!   door's model). Written by nvforever only.
//! - [`StageEvent`]: staging began or the staged place was released; nvforever and
//!   physics follow it.
//! - [`PlaceSwap`]: a crossing; [`swap::apply_swap`] applies the play side, nvforever's
//!   readers the render side, the same frame.
//! - [`SwapCount`]: crossings so far, for temporal history cuts (upscalers, TAA).
//!
//! The row `seamless-doors` gates every system here: off (the default), nothing is staged,
//! nothing fades or swaps, and every load door shows its loading screen as on main. Turned
//! off, it releases the staged place (a crossing under way finishes first).
//!
//! Order within `PlaySet::Physics`: [`stage::travel_releases`] before the physics streaming
//! (`phys::PhysSystems`); after the camera is placed (`control::place_camera`),
//! [`stage::stage`] (release rules, readiness, selection), [`fade::run`] (the black, the
//! [`PlaceSwap`]) and [`swap::apply_swap`].
//!
//! Log: `seamless: staging <dest> for door 0x… (<class>)`, `seamless: staged <dest> ready in
//! <ms> ms (<class>)`, `seamless: released <dest>: <why>`, `seamless: crossed 0x… into <dest>
//! (<mode>)`.

pub mod fade;
pub mod stage;
pub mod swap;

use bevy::prelude::*;
use fnv_sim::refs::LinkKind;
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

    /// A crossing of the staged door began (activation took it): fade, then swap.
    /// (Phase 3 sends Walk pairs to `Opening` instead.)
    pub fn begin_crossing(&mut self, now: f32) {
        if let Some(s) = self.0.as_mut() {
            s.phase = Phase::Fading { since: now, swapped: false };
            s.since = now;
        }
    }

    /// A seamless crossing is moving the player (no autosave now).
    pub fn crossing(&self) -> bool {
        matches!(self.0, Some(StagedPlace { phase: Phase::Fading { .. }, .. }))
    }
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

/// Drop the staged place (nvforever and physics follow the [`StageEvent::Release`]); `why`
/// for the log. Nothing staged: nothing happens.
pub(crate) fn release(staged: &mut Staged, events: &mut MessageWriter<StageEvent>, why: &str) {
    if let Some(s) = staged.0.take() {
        info!("seamless: released {:?}: {why}", s.link.dest);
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
}
