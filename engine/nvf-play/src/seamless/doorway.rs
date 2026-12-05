//! Seamless doors: the doorway passage of an open Walk pair (#5771,
//! docs/design/seamless-doors.md).
//!
//! Once a Walk pair is ready ([`Phase::Ready`] and on), the passage through each of its
//! openings (`fnv_phys::doorway::Doorway`: the references that block the opening, which the
//! player walks through there) is found for the player's character in that door's own place
//! (`crate::phys::doorway_for`): the door here in the current world, its partner in the staged
//! one; again after each crossing, the link turned round ([`Passages`]). Both take the narrower
//! of the two openings ([`passage_frames`]), so a player within one is within the other after
//! the crossing.
//!
//! Before the player's steps (in `crate::phys::PhysSystems`), [`update`] gives the player's
//! character the passage of the door here while the pair is open to at least [`OPEN_ENOUGH`]
//! of its swing ([`pair_openness`]) and the character stands in it, else none; the character
//! controller does the rest (`fnv_phys::character`). After a walked crossing the player stands
//! in the passage of the door arrived at, which is the door here now, until they walk out of
//! it. [`update`] also lets go of [`WalkedIn`] once the player is past
//! [`WALKED_CAMERA_REACH`] in front of the door walked in through.
//!
//! Every rule and constant here is NVForever's own [design, #5771].

use super::{DoorLink, Phase, Staged, WalkedIn, WALKED_CAMERA_REACH};
use crate::doors::Doors;
use crate::phys::{PhysState, StagedPhys};
use crate::PlaySet;
use bevy::prelude::*;
use fnv_collide::anim::{DoorMotion, DoorPhase};
use fnv_phys::doorway::Doorway;
use fnv_world::doorway::{DoorFrame, PairClass};

/// A pair is open enough to walk through, and to cross by walking, from this share of its
/// swing on [design, #5771].
pub const OPEN_ENOUGH: f32 = 0.5;

pub(super) fn build(app: &mut App) {
    app.init_resource::<Passages>().add_systems(Update, update.in_set(PlaySet::Physics).in_set(crate::phys::PhysSystems));
}

/// The passages of the staged Walk pair for the player's character.
#[derive(Resource, Default, Debug)]
pub struct Passages {
    /// The pair they were found for: the door here and its partner.
    pub pair: Option<(u32, u32)>,
    /// The door here's passage, in the current world; its partner's, in the staged world.
    pub near: Option<Doorway>,
    pub far: Option<Doorway>,
}

/// How far open a door is on its clock, 0 shut to 1 open: the share of its Open sequence
/// played while it opens, of its Close sequence still to play while it closes.
pub fn openness(m: &DoorMotion) -> f32 {
    let share = |t: f32, end: f32| if end > 0.0 { (t / end).clamp(0.0, 1.0) } else { 1.0 };
    match m.phase {
        DoorPhase::Closed => 0.0,
        DoorPhase::Opening => share(m.time, m.open_end),
        DoorPhase::Open => 1.0,
        DoorPhase::Closing => 1.0 - share(m.time, m.close_end),
    }
}

/// How far a pair is open: the less open of its two doors, 0 when either has no clock.
pub fn pair_openness(doors: Option<&Doors>, link: &DoorLink) -> f32 {
    match doors.map(|d| (d.get(link.door), d.get(link.partner))) {
        Some((Some(a), Some(b))) => openness(&a.motion).min(openness(&b.motion)),
        _ => 0.0,
    }
}

/// The pair's two openings (the door here's, its partner's) as their passages take them: both
/// as wide as the narrower one.
pub fn passage_frames(link: &DoorLink) -> (DoorFrame, DoorFrame) {
    let half_width = link.near.half_width.min(link.far.half_width);
    (DoorFrame { half_width, ..link.near }, DoorFrame { half_width, ..link.far })
}

/// The passages found for the staged Walk pair, and the player's character in the door here's
/// while the pair is open enough and it stands there (module notes). Nothing is staged with the
/// row off; turned off, the staged place waits for the player to leave the passage
/// (`super::stage`).
pub fn update(
    staged: Option<Res<Staged>>,
    doors: Option<Res<Doors>>,
    mut phys: ResMut<PhysState>,
    mut staged_phys: Option<ResMut<StagedPhys>>,
    (mut passages, mut walked): (ResMut<Passages>, Option<ResMut<WalkedIn>>),
) {
    let link = staged.as_deref().and_then(|s| s.0.as_ref()).filter(|s| s.link.class == PairClass::Walk && s.phase != Phase::Loading).map(|s| s.link);
    if let Some(w) = walked.as_deref_mut() {
        if let Some(door) = w.0 {
            let near = phys.player.as_ref().is_some_and(|c| door.frame.local(c.feet)[1] <= WALKED_CAMERA_REACH);
            if !(near && link.is_some_and(|l| l.door == door.door)) {
                w.0 = None;
            }
        }
    }
    let Some(link) = link else {
        if passages.pair.is_some() {
            *passages = Passages::default();
        }
        if let Some(c) = phys.player.as_mut().filter(|c| c.doorway.is_some()) {
            c.doorway = None;
        }
        return;
    };
    let Some(radius) = phys.player.as_ref().map(|c| c.params.radius) else { return };
    if passages.pair != Some((link.door, link.partner)) {
        // Found once both places' worlds are there: the far door's in the staged one.
        let Some(there) = staged_phys.as_deref_mut().and_then(|p| p.0.as_deref_mut()) else { return };
        let (near, far) = passage_frames(&link);
        passages.near = crate::phys::doorway_for(&mut phys, link.door, &near, radius);
        passages.far = crate::phys::doorway_for(there, link.partner, &far, radius);
        passages.pair = Some((link.door, link.partner));
        for (door, d) in [(link.door, &passages.near), (link.partner, &passages.far)] {
            match d {
                Some(d) => info!("seamless: the doorway of 0x{door:08X} passes {} references, from {:.0} in front of the opening to {:.0} behind it", d.bypass.len(), d.front, d.back),
                None => info!("seamless: the doorway of 0x{door:08X} is too narrow to walk through"),
            }
        }
    }
    let open = pair_openness(doors.as_deref(), &link) >= OPEN_ENOUGH;
    let Some(c) = phys.player.as_mut() else { return };
    let want = passages.near.as_ref().filter(|d| open && d.inside(c.feet, c.params.radius));
    if c.doorway.as_ref() != want {
        c.doorway = want.cloned();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #5771: a door is open by the share of its swing played, closing by the share left; a
    /// pair by its less open door, and not at all when a door has no clock; both its openings
    /// take the narrower one's width.
    #[test]
    fn a_pair_is_as_open_as_its_less_open_door() {
        let mut m = DoorMotion::new(false, 1.0, 2.0);
        assert_eq!(openness(&m), 0.0);
        m.set_open(true);
        m.update(0.25);
        assert!((openness(&m) - 0.25).abs() < 1e-5);
        m.update(1.0);
        assert_eq!(openness(&m), 1.0);
        m.set_open(false);
        m.update(0.5);
        assert!((openness(&m) - 0.75).abs() < 1e-5, "a quarter of the Close sequence played");
        let f = |origin: [f32; 3], half_width: f32| DoorFrame { origin, n: [0.0, 1.0], half_width, height: 200.0 };
        let (here, there) = (f([0.0; 3], 52.5), f([500.0, 0.0, 0.0], 64.0));
        let link = DoorLink {
            door: 1,
            partner: 2,
            kind: fnv_sim::refs::LinkKind::ExteriorInterior,
            class: PairClass::Walk,
            near: here,
            far: there,
            map: fnv_world::doorway::PairTransform::between(&here, &there),
            dest: crate::Location { world: 1, interior: Some(3) },
            cell: 3,
            arrival: ([0.0; 3], 0.0),
        };
        let (near, far) = passage_frames(&link);
        assert_eq!((near.half_width, far.half_width, far.origin), (52.5, 52.5, [500.0, 0.0, 0.0]));
        let mut doors = Doors::default();
        assert_eq!(pair_openness(Some(&doors), &link), 0.0, "no clocks");
        doors.register_load_door(1, false, crate::doors::DoorTiming::leaf());
        doors.register_load_door(2, false, crate::doors::DoorTiming::leaf());
        assert_eq!(pair_openness(Some(&doors), &link), 0.0, "shut");
        crate::doors::set_pair(&mut doors, 1, 2, true);
        doors.advance(crate::doors::LEAF_SWING_SECS * 0.4);
        assert!(pair_openness(Some(&doors), &link) < OPEN_ENOUGH);
        doors.advance(crate::doors::LEAF_SWING_SECS * 0.2);
        assert!(pair_openness(Some(&doors), &link) >= OPEN_ENOUGH);
        assert_eq!(pair_openness(None, &link), 0.0);
    }
}
