//! Seamless doors (#5771, docs/design/seamless-doors.md): with the `seamless-doors` row on,
//! no load door shows a loading screen. The far side of the door the player stands at is
//! loaded ahead (the **staged** place); E on that door once it is in cuts to it, and E on a
//! door whose far side is not in yet holds the screen black until it is ([`fade`]). A door
//! whose far side cannot be staged beside the place the player is in (a worldspace gate, a
//! teleport within a worldspace) and a door a script activates travel as before, behind black
//! instead of the loading screen (`crate::loading::Loading::black_next`).
//!
//! Everything here is NVForever's own design [design, #5771]: the original shows a
//! loading screen at every load door.
//!
//! This module holds the types every part shares (the contract):
//! - [`SeamlessSettings`]: the `seamless-doors` settings row (NVF Features, off).
//! - [`Staged`]: whether doors go through with no loading screen now, the staged place (its
//!   door link and phase) and a crossing under way. Written by [`stage`] (the row, the
//!   selection, readiness), activation (`activate.rs`: [`Staged::cross`]), [`fade`] and
//!   [`swap`].
//! - [`StagedRender`]: what nvforever's render staging reports back (settled). Written by
//!   nvforever only.
//! - [`StageEvent`]: staging began or the staged place was released; nvforever and
//!   physics follow it.
//! - [`PlaceSwap`]: a crossing; [`swap::apply_swap`] applies the play side, nvforever's
//!   readers the render side, the same frame.
//! - [`SwapCount`]: crossings so far, for temporal history cuts (upscalers, TAA).
//!
//! The row `seamless-doors` gates every system here: off (the default), nothing is staged,
//! nothing is cut, held black or sent behind black, and every load door shows its loading
//! screen as in the original; so does every door in a co-op session. Turned off, the row
//! releases the staged place (a crossing under way finishes first).
//!
//! Order within `PlaySet::Physics`: [`stage::travel_releases`] before the physics streaming
//! (`phys::PhysSystems`); after the camera is placed (`control::place_camera`),
//! [`stage::stage`] (the row, release rules, a crossing's door staged, readiness,
//! selection), [`fade::run`] (the cut or the held black, the [`PlaceSwap`]) and
//! [`swap::apply_swap`]. Activation (`PlaySet::Activation`) comes after them, so a cut goes
//! out in the next frame's physics, before that frame is drawn: the first frame drawn after
//! the press shows the place entered.
//!
//! Log: `seamless: staging <dest> for door 0x…`, `seamless: staged <dest> ready in <ms> ms`,
//! `seamless: released <dest>: <why>`, `seamless: door 0x… cuts to <dest>`, `seamless: door
//! 0x… holds black until <dest> is ready (<why>)`, `seamless: still black for door 0x… after
//! <s> s, waiting for <what>`, `seamless: crossed 0x… into <dest> (<mode>, <n> frames and
//! <s> s from E)`, `seamless: door 0x… travels behind black (<why>)`.

pub mod fade;
pub mod stage;
pub mod swap;

use bevy::prelude::*;
use fnv_sim::refs::LinkKind;
use fnv_world::doorway::DoorFrame;

use crate::settings::{add_setting, Setting};
use crate::Location;

/// The settings row (`seamless-doors`, NVF Features › World Interaction), off by default.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct SeamlessSettings {
    pub on: bool,
}

/// A door whose far side can be staged, and the place it leads to, from the current place's
/// side ([`stage::stageable`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DoorLink {
    /// The door in the current place.
    pub door: u32,
    /// Its partner in the staged place.
    pub partner: u32,
    pub kind: LinkKind,
    /// The door's opening (current place), which staging weighs the eye against, and the
    /// partner's (staged place), which it weighs after a crossing back.
    pub near: DoorFrame,
    pub far: DoorFrame,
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
        DoorLink { door: self.partner, partner: self.door, kind, near: self.far, far: self.near, dest, cell, arrival }
    }
}

/// Where the staged place is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Render and physics are loading it.
    Loading,
    /// Everything is in: E on its door cuts to it.
    Ready,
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

/// How a crossing goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwapMode {
    /// The door's far side was staged and ready at E: no black, the place entered shows in
    /// the next frame.
    Cut,
    /// It was not: the screen goes black and stays black until it is ([`fade`]).
    Held,
}

/// A crossing under way: from E on a door until the place entered shows (a cut) or its
/// black has cleared (held).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing {
    /// The door taken and its far side ([`stage::stage`] stages it at once when it is not
    /// the staged place's).
    pub link: DoorLink,
    pub mode: SwapMode,
    /// `Time::elapsed_secs` at E.
    pub began: f32,
    /// Frames [`fade::run`] has counted since E.
    pub frames: u32,
    /// `Time::elapsed_secs` when the crossing's [`PlaceSwap`] went out: a cut ends then, a
    /// held black clears from then. From then on the staged place is the place left.
    pub swapped: Option<f32>,
    /// Seconds after E the watchdog last said what the black waits for (0: not yet).
    pub told: f32,
}

/// What seamless doors hold: whether doors go through with no loading screen now, the staged
/// place, and a crossing under way.
#[derive(Resource, Default, Debug)]
pub struct Staged {
    /// The row is on and no co-op session keeps classic doors: activation and the scripts
    /// send doors through with no loading screen. [`stage::stage`] writes it every frame.
    pub on: bool,
    pub place: Option<StagedPlace>,
    pub crossing: Option<Crossing>,
}

impl Staged {
    /// Whether the staged place is `door`'s and ready.
    pub fn ready_door(&self, door: u32) -> bool {
        self.place.as_ref().is_some_and(|s| s.link.door == door && s.phase == Phase::Ready)
    }

    /// A seamless crossing is moving the player (no activation, no autosave now).
    pub fn crossing(&self) -> bool {
        self.crossing.is_some()
    }

    /// E took `link.door`, its teleport deferred: a cut when its far side is staged and ready,
    /// else the black held until it is ([`stage::stage`] stages it at once). `now`:
    /// `Time::elapsed_secs`.
    pub fn cross(&mut self, link: DoorLink, now: f32) -> SwapMode {
        let mode = if self.ready_door(link.door) { SwapMode::Cut } else { SwapMode::Held };
        self.crossing = Some(Crossing { link, mode, began: now, frames: 0, swapped: None, told: 0.0 });
        mode
    }

    /// The door a crossing has taken whose far side is not the staged place, before its swap
    /// ([`stage::stage`] stages it at once). After the swap the staged place is the place
    /// left, staged behind the door arrived at: it stays.
    pub fn crossing_unstaged(&self) -> Option<DoorLink> {
        let link = self.crossing.filter(|c| c.swapped.is_none())?.link;
        (!self.place.as_ref().is_some_and(|p| p.link.door == link.door)).then_some(link)
    }

    /// Why `door`'s far side is not ready, for the log of a held crossing.
    pub fn why_not_ready(&self, door: u32) -> &'static str {
        match &self.place {
            None => "nothing staged",
            Some(s) if s.link.door == door => "its far side still loading",
            Some(_) => "another door staged",
        }
    }

    /// Stage `link`'s far side ([`StageEvent::Stage`]), for the selection or a crossing.
    /// Staged already for this door: nothing to do. Staged for another door into the same
    /// place (a building's second door): what is loaded stays, and the place is ready again
    /// once it is in around this door's arrival. Else what was staged goes (`why`, the
    /// release's log) [design, #5771].
    pub(crate) fn stage(&mut self, link: DoorLink, now: f32, why: &str, send: &mut impl FnMut(StageEvent)) {
        match &self.place {
            Some(p) if p.link.door == link.door => return,
            Some(p) if p.link.dest == link.dest => info!("seamless: staging {:?} for door 0x{:08X}, loaded already behind door 0x{:08X}", link.dest, link.door, p.link.door),
            _ => {
                self.drop_place(why, send);
                info!("seamless: staging {:?} for door 0x{:08X}", link.dest, link.door);
            }
        }
        self.place = Some(StagedPlace { link, phase: Phase::Loading, since: now, away_since: None });
        send(StageEvent::Stage(link));
    }

    /// Drop the staged place, and a crossing with it (nvforever and physics follow the
    /// [`StageEvent::Release`]); `why` for the log. Nothing staged: nothing happens.
    pub(crate) fn release(&mut self, why: &str, send: &mut impl FnMut(StageEvent)) {
        self.crossing = None;
        self.drop_place(why, send);
    }

    fn drop_place(&mut self, why: &str, send: &mut impl FnMut(StageEvent)) {
        if let Some(s) = self.place.take() {
            info!("seamless: released {:?}: {why}", s.link.dest);
            send(StageEvent::Release { dest: s.link.dest });
        }
    }
}

/// What nvforever's render staging reports for the staged place. Written by nvforever
/// only; reset when staging starts.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct StagedRender {
    /// The place these fields are for.
    pub dest: Option<Location>,
    /// The staged streamer is settled around the arrival.
    pub settled: bool,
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
    /// Start loading `link.dest` as the staged place (or, staged already through another
    /// of its doors, keep it and load it around this door's arrival).
    Stage(DoorLink),
    /// The swap made the place just left the staged place: nothing to load, the staged
    /// resources already hold it.
    Restaged(DoorLink),
    /// Drop the staged place.
    Release { dest: Location },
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
    /// Where the player arrives (feet, game space: the door's XTEL) and the compass heading
    /// there in degrees; the pitch is kept.
    pub feet: [f32; 3],
    pub heading_deg: f32,
    pub mode: SwapMode,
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
                note: "On: doors take you through with no loading screen: at once when the far side is loaded ahead, else after a short black. Off: the original's loading screens.",
                switches: "",
                get: |w| w.resource::<SeamlessSettings>().on,
                set: |w, on| w.resource_mut::<SeamlessSettings>().on = on,
                slider: None,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(origin: [f32; 3], heading: f32) -> DoorFrame {
        DoorFrame { origin, n: [heading.sin(), heading.cos()], half_width: 45.0, height: 140.0 }
    }

    const OUTSIDE: Location = Location { world: 0xA, interior: None };
    const SALOON: Location = Location { world: 0xA, interior: Some(0x11) };
    const SHACK: Location = Location { world: 0xA, interior: Some(0x12) };

    pub(crate) fn link(door: u32, dest: Location) -> DoorLink {
        let (near, far) = (frame([100.0, 200.0, 0.0], 0.4), frame([-3000.0, 900.0, -50.0], 2.2));
        DoorLink { door, partner: door + 1, kind: LinkKind::ExteriorInterior, near, far, dest, cell: dest.interior.unwrap_or(0xE1), arrival: ([-3000.0, 960.0, -50.0], 15.0) }
    }

    fn staged(link: DoorLink, phase: Phase) -> Staged {
        Staged { on: true, place: Some(StagedPlace { link, phase, since: 0.0, away_since: None }), crossing: None }
    }

    /// #5771: after a crossing the place left is staged through the door arrived at: the
    /// doors, their frames and the kind of link trade sides, and the reverse of the reverse
    /// is the link the player came through.
    #[test]
    fn the_reverse_link_leads_back_through_the_door_arrived_at() {
        let link = DoorLink { partner: 0x20, ..link(0x10, SALOON) };
        let back = link.reversed(OUTSIDE, 0xE1, ([140.0, 230.0, 0.0], 200.0));
        assert_eq!((back.door, back.partner, back.kind, back.dest, back.cell, back.arrival), (0x20, 0x10, LinkKind::InteriorExterior, OUTSIDE, 0xE1, ([140.0, 230.0, 0.0], 200.0)));
        assert_eq!((back.near, back.far), (link.far, link.near));
        assert_eq!(back.reversed(link.dest, link.cell, link.arrival), link);
        let rooms = DoorLink { kind: LinkKind::InteriorInterior, ..link };
        assert_eq!(rooms.reversed(OUTSIDE, 0xE1, link.arrival).kind, LinkKind::InteriorInterior);
    }

    /// #5771: E on the door whose far side is staged and ready is a cut; on that door while
    /// its far side still loads, on another door, or with nothing staged, the black is held.
    #[test]
    fn e_on_a_ready_door_cuts_and_on_any_other_holds_black() {
        let saloon = link(0x10, SALOON);
        let mut s = staged(saloon, Phase::Ready);
        assert_eq!(s.cross(saloon, 3.0), SwapMode::Cut);
        assert_eq!(s.crossing.map(|c| (c.link.door, c.mode, c.began, c.swapped)), Some((0x10, SwapMode::Cut, 3.0, None)));
        assert!(s.crossing());
        let mut s = staged(saloon, Phase::Loading);
        assert_eq!((s.why_not_ready(0x10), s.cross(saloon, 3.0)), ("its far side still loading", SwapMode::Held));
        let mut s = staged(saloon, Phase::Ready);
        let shack = link(0x30, SHACK);
        assert_eq!((s.why_not_ready(0x30), s.cross(shack, 3.0)), ("another door staged", SwapMode::Held));
        let mut s = Staged { on: true, ..default() };
        assert_eq!((s.why_not_ready(0x10), s.cross(saloon, 3.0)), ("nothing staged", SwapMode::Held));
    }

    /// #5771: a crossing's door is staged at once only while it waits for its swap; once the
    /// swap went out the staged place is the place left, behind the door arrived at, and it
    /// stays (it was released and the place entered staged again, in the frame after every
    /// crossing).
    #[test]
    fn only_a_crossing_waiting_for_its_swap_asks_for_its_door_staged() {
        let (saloon, shack) = (link(0x10, SALOON), link(0x30, SHACK));
        let mut s = staged(saloon, Phase::Ready);
        s.cross(saloon, 3.0);
        assert_eq!(s.crossing_unstaged(), None, "its far side is the staged place");
        s.cross(shack, 3.0);
        assert_eq!(s.crossing_unstaged(), Some(shack), "another door's far side is staged");
        let mut s = staged(saloon, Phase::Ready);
        s.cross(saloon, 3.0);
        s.crossing.as_mut().expect("crossing").swapped = Some(3.01);
        s.place = Some(StagedPlace { link: saloon.reversed(OUTSIDE, 0xE1, ([140.0, 230.0, 0.0], 200.0)), phase: Phase::Ready, since: 3.01, away_since: None });
        assert!(s.crossing() && s.crossing_unstaged().is_none(), "swapped: the place left stays staged");
    }

    /// #5771: staging the door staged already sends nothing; another door into the place
    /// staged keeps it, loading again around its own arrival; a door into another place
    /// releases the staged one first. A release ends a crossing with it.
    #[test]
    fn staging_keeps_the_place_staged_through_any_of_its_doors_and_replaces_another() {
        let mut sent = Vec::new();
        let saloon = link(0x10, SALOON);
        let mut s = staged(saloon, Phase::Ready);
        s.stage(saloon, 5.0, "a nearer door", &mut |e| sent.push(e));
        assert!(sent.is_empty() && s.ready_door(0x10), "staged already");
        let back_door = DoorLink { arrival: ([500.0, 0.0, 0.0], 90.0), ..link(0x40, SALOON) };
        s.stage(back_door, 5.0, "a nearer door", &mut |e| sent.push(e));
        assert_eq!(sent, vec![StageEvent::Stage(back_door)], "no release: the saloon stays loaded");
        assert_eq!(s.place.map(|p| (p.link.door, p.phase, p.since)), Some((0x40, Phase::Loading, 5.0)));
        sent.clear();
        let shack = link(0x30, SHACK);
        s.cross(shack, 6.0);
        s.stage(shack, 6.0, "another door taken", &mut |e| sent.push(e));
        assert_eq!(sent, vec![StageEvent::Release { dest: SALOON }, StageEvent::Stage(shack)]);
        assert!(s.crossing(), "staging the crossing's door keeps the crossing");
        sent.clear();
        s.release("a travel behind a loading screen", &mut |e| sent.push(e));
        assert_eq!(sent, vec![StageEvent::Release { dest: SHACK }]);
        assert!(s.place.is_none() && !s.crossing(), "the crossing ends with its place");
    }
}
