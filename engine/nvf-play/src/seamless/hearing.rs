//! Seamless doors: the staged place heard through its open doorway (#5771,
//! docs/design/seamless-doors.md §11).
//!
//! While the staged pair stands open (its doors' clock: [`pair_openness`]), what sounds in the
//! staged place is heard in the current place: carried through the doorway by the pair's map
//! turned back ([`Through::hear`]: where the listener hears it) and as loud as [`portal_gain`]
//! lets it through: the pair's openness, whole when the straight line from the listener's eye
//! to the carried place passes the opening, [`BLOCKED_SHARE`] of it when it does not (heard
//! round the doorway's side); nothing while the pair is shut, from behind the door's plane
//! outside its opening, or from what stands behind the far door's own plane (in front of the
//! door here once carried, beyond the far room's wall). With nothing staged (always with the
//! row off) [`Hearing::through`] is `None` and nothing of another place is heard, as before
//! seamless doors.
//!
//! What hears through it: nvforever's `anim_sounds.rs` (the steps, keys, jumps, creature loops
//! and hits of the actors drawn in the staged place, the sounds of its doors) and
//! `own_sounds.rs` (add-on nodes, projectiles in flight, held weapons' idles),
//! `crate::world_sounds` (objects' own sounds, asked for at the listener's eye carried into
//! the staged place, [`Through::eye_there`]), `crate::ambient` (the staged place's sound
//! markers), `crate::voice` (its speakers' lines, and their subtitles), `crate::radio` (its
//! receivers and actors made radios) and `crate::combat` (shots, blows, impacts and blasts
//! there). A source the ambient plays ([`crate::sfx::SoundSource`]) from the staged place has
//! [`STAGED_SOURCE`] in its key; the ambient finds its share again at its carried place. At a
//! crossing the places trade, so the ambient flips [`STAGED_SOURCE`] on every loop it plays
//! and the radios keep theirs (keyed by reference): what is still heard plays on, not started
//! again. The music, the cell's background loop and the region sounds follow the current place
//! as before.
//!
//! Log: `seamless: heard 0x… through door 0x… at gain … (<what>)` the first time a source is
//! heard through the doorway ([`HeardLog`]; at debug when it is heard again after a pause).
//!
//! Every rule and constant here is NVForever's own [design, #5771].

use super::doorway::pair_openness;
use super::{DoorLink, Staged};
use crate::doors::Doors;
use crate::music::Space;
use crate::player::Player;
use crate::Location;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use fnv_world::doorway::{DoorFrame, PairTransform};
use std::collections::HashMap;

/// The share of an open doorway's sound heard where the straight line from the listener does
/// not pass the opening (round its side, through the room it opens into) [design, #5771].
pub const BLOCKED_SHARE: f32 = 0.25;

/// How far the opening is grown for the straight line from the listener (game units)
/// [design, #5771]: as for shots (`crate::combat::PORTAL_MARGIN`).
pub const OPENING_MARGIN: f32 = 2.0;

/// The listener stands in the opening itself up to this far behind the door's plane, within
/// the opening (game units) [design, #5771]: a walked crossing goes through with the eye on
/// the plane, and in third person the capsule's centre crosses, not the eye.
pub const IN_OPENING: f32 = 32.0;

/// In a [`crate::sfx::SoundSource`] key (and an ambient marker's): the source is in the staged
/// place, sent carried through the doorway [design, #5771]. Above every key's kind and
/// reference (`SoundSource::key`), below the sound cover's kinds.
pub const STAGED_SOURCE: u64 = 1 << 56;

/// How loud a sound at `at` (carried into the current place) is heard at `eye` through a
/// doorway `openness` open whose opening in the current place is `near`: 0 while it is shut,
/// for a source not behind `near`'s plane (it stands behind the far door's own plane) and for
/// a listener behind it outside the opening; else the openness, whole when the line from the
/// eye to the source passes the opening ([`OPENING_MARGIN`]) or the eye stands in it
/// ([`IN_OPENING`]), [`BLOCKED_SHARE`] of it otherwise (module notes) [design, #5771].
pub fn portal_gain(near: &DoorFrame, openness: f32, eye: [f32; 3], at: [f32; 3]) -> f32 {
    if openness.is_nan() || openness <= 0.0 {
        return 0.0;
    }
    let open = openness.min(1.0);
    let (e, a) = (near.local(eye), near.local(at));
    // Not behind the door's plane (or at a broken place): behind the far door's own plane.
    if a[1].is_nan() || a[1] >= 0.0 {
        return 0.0;
    }
    let clear = if e[1] > 0.0 {
        near.crossing(eye, at, OPENING_MARGIN).is_some()
    } else if e[1] > -IN_OPENING && near.within_opening(e, OPENING_MARGIN) {
        true
    } else {
        return 0.0;
    };
    open * if clear { 1.0 } else { BLOCKED_SHARE }
}

/// The staged place as the listener hears it this frame through its open pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Through {
    /// The door in the current place and its partner in the staged place.
    pub door: u32,
    pub partner: u32,
    /// The door here's opening (current place).
    pub near: DoorFrame,
    /// Staged place → current place: the pair's map turned back.
    pub back: PairTransform,
    /// How far the pair is open, above 0 up to 1 ([`pair_openness`]).
    pub openness: f32,
    /// The listener's eye (current place).
    pub eye: [f32; 3],
    /// The staged place.
    pub place: Location,
}

impl Through {
    /// `link`'s staged place heard at `eye` through its pair `openness` open; `None` while it
    /// is shut.
    pub fn new(link: &DoorLink, openness: f32, eye: [f32; 3]) -> Option<Through> {
        (openness > 0.0).then(|| Through { door: link.door, partner: link.partner, near: link.near, back: link.map.inverse(), openness: openness.min(1.0), eye, place: link.dest })
    }

    /// The staged place's space (the ambient's and the radios' lists are by space).
    pub fn space(&self) -> Space {
        Space::of(&self.place)
    }

    /// The share heard of a sound at `at`, carried into the current place already
    /// ([`portal_gain`]).
    pub fn gain(&self, at: [f32; 3]) -> f32 {
        portal_gain(&self.near, self.openness, self.eye, at)
    }

    /// A sound at `at` in the staged place (its own coordinates): where the listener hears it
    /// (current place) and its share, or `None` when none of it comes through.
    pub fn hear(&self, at: [f32; 3]) -> Option<([f32; 3], f32)> {
        let here = self.back.point(at);
        let gain = self.gain(here);
        (gain > 0.0).then_some((here, gain))
    }

    /// The listener's eye carried into the staged place: what is in reach there is asked for
    /// at it (the map keeps distances).
    pub fn eye_there(&self) -> [f32; 3] {
        self.back.inverse().point(self.eye)
    }
}

/// The staged place heard at `eye` through its open pair ([`Through`]): `None` with nothing
/// staged, the pair shut or either door without a clock (an Instant pair, a door drawn without
/// a rig), and for a pair whose two sides are one place (`here`: two doors of one interior),
/// whose sounds are heard where they are already.
pub fn through(staged: &Staged, doors: Option<&Doors>, eye: [f32; 3], here: Option<&Location>) -> Option<Through> {
    let link = staged.0.as_ref()?.link;
    if here.is_some_and(|l| Space::of(l) == Space::of(&link.dest)) {
        return None;
    }
    Through::new(&link, pair_openness(doors, &link), eye)
}

/// What a system needs to hear the staged place ([`through`]), read when it runs, so a
/// crossing earlier in the frame is seen. Nothing with the row off.
#[derive(SystemParam)]
pub struct Hearing<'w> {
    staged: Option<Res<'w, Staged>>,
    doors: Option<Res<'w, Doors>>,
    player: Option<Res<'w, Player>>,
    location: Option<Res<'w, Location>>,
}

impl Hearing<'_> {
    /// The staged place heard at the player's eye through its open pair, now.
    pub fn through(&self) -> Option<Through> {
        through(self.staged.as_deref()?, self.doors.as_deref(), self.player.as_deref()?.eye(), self.location.as_deref())
    }
}

/// A sound source's key with [`STAGED_SOURCE`] when it is in the staged place.
pub fn source_key(key: u64, staged: bool) -> u64 {
    if staged {
        key | STAGED_SOURCE
    } else {
        key
    }
}

/// The sources a system has said it heard through the doorway, and the run it last heard each
/// in: the first time at info, again at debug once one is heard after a run without it.
#[derive(Debug, Default)]
pub struct HeardLog {
    run: u64,
    seen: HashMap<u64, u64>,
}

impl HeardLog {
    /// A new run of the system: once per run, before [`HeardLog::note`].
    pub fn tick(&mut self) {
        self.run += 1;
    }

    /// Source `key` (of reference `reference`, `what` for the log) heard through `through` at
    /// `gain`.
    pub fn note(&mut self, key: u64, reference: u32, through: &Through, gain: f32, what: &str) {
        match self.seen.insert(key, self.run) {
            None => info!("seamless: heard 0x{reference:08X} through door 0x{:08X} at gain {gain:.2} ({what})", through.door),
            Some(last) if last + 1 < self.run => debug!("seamless: heard 0x{reference:08X} through door 0x{:08X} at gain {gain:.2} ({what})", through.door),
            Some(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doors::DoorTiming;
    use crate::seamless::{PairSwing, Phase, StagedPlace};
    use fnv_sim::refs::LinkKind;
    use fnv_world::doorway::PairClass;

    /// The door here: 100 wide and 200 high at the origin, its front towards +y.
    fn near() -> DoorFrame {
        DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 50.0, height: 200.0 }
    }

    fn link() -> DoorLink {
        let (near, far) = (near(), DoorFrame { origin: [5000.0, -2000.0, 300.0], n: [1.0, 0.0], half_width: 50.0, height: 200.0 });
        DoorLink { door: 0x10, partner: 0x20, kind: LinkKind::ExteriorInterior, class: PairClass::Walk, near, far, map: PairTransform::between(&near, &far), dest: Location { world: 0xA, interior: Some(0x11) }, cell: 0x11, arrival: ([5060.0, -2000.0, 300.0], 90.0) }
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-2)
    }

    /// #5771: a shut pair lets nothing through; an open one all of it along a straight line
    /// through the opening, a quarter round its side; half open, half of each.
    #[test]
    fn the_doorway_lets_through_as_much_as_it_is_open() {
        let f = near();
        let (eye, inside) = ([0.0, 300.0, 120.0], [10.0, -300.0, 100.0]);
        assert_eq!(portal_gain(&f, 0.0, eye, inside), 0.0, "shut");
        assert_eq!(portal_gain(&f, 1.0, eye, inside), 1.0, "open, the opening in the way");
        // Off to the side: the line meets the plane 200 from the opening's middle (a wall).
        let aside = [400.0, 300.0, 120.0];
        assert_eq!(portal_gain(&f, 1.0, aside, [0.0, -300.0, 100.0]), BLOCKED_SHARE, "open, round the side");
        assert_eq!(portal_gain(&f, 0.5, eye, inside), 0.5, "half open");
        assert_eq!(portal_gain(&f, 0.5, aside, [0.0, -300.0, 100.0]), 0.5 * BLOCKED_SHARE, "half open, round the side");
        // Over the top of the opening: the wall above it.
        assert_eq!(portal_gain(&f, 1.0, [0.0, 50.0, 400.0], [0.0, -50.0, 400.0]), BLOCKED_SHARE);
    }

    /// #5771: what stands behind the far door's own plane (carried in front of the door here)
    /// is never heard, nor is anything from behind the door's plane outside the opening; in
    /// the opening itself (the eye on the plane just after a walked crossing) all of it is.
    #[test]
    fn nothing_comes_round_the_back_of_the_doorway() {
        let f = near();
        assert_eq!(portal_gain(&f, 1.0, [0.0, 300.0, 120.0], [0.0, 100.0, 100.0]), 0.0, "a source in front of the door here");
        assert_eq!(portal_gain(&f, 1.0, [600.0, -400.0, 120.0], [0.0, -300.0, 100.0]), 0.0, "a listener round the back of the building");
        assert_eq!(portal_gain(&f, 1.0, [0.0, 0.0, 120.0], [300.0, -300.0, 100.0]), 1.0, "a listener on the plane, in the opening");
        assert_eq!(portal_gain(&f, 1.0, [10.0, -20.0, 120.0], [300.0, -300.0, 100.0]), 1.0, "just behind it, in the opening");
        assert_eq!(portal_gain(&f, 1.0, [f32::NAN, 300.0, 120.0], [0.0, -300.0, 100.0]), 0.0, "a broken listener");
        assert_eq!(portal_gain(&f, 1.0, [0.0, 300.0, 120.0], [f32::NAN, -300.0, 100.0]), 0.0, "a broken place");
    }

    /// #5771: a sound of the staged place in front of the far door is heard behind the door
    /// here, where the pair's map turned back takes it, at the doorway's share; the listener's
    /// eye carried there and back is where it was; behind the far door's plane nothing is heard.
    #[test]
    fn the_staged_place_is_heard_where_the_map_carries_it() {
        let l = link();
        let t = Through::new(&l, 1.0, [0.0, 250.0, 120.0]).expect("open");
        assert!(Through::new(&l, 0.0, [0.0, 250.0, 120.0]).is_none(), "shut");
        // 300 in front of the far door, in the room beyond it.
        let there = l.far.world([0.0, 300.0, 100.0]);
        let (here, gain) = t.hear(there).expect("heard");
        assert!(close(here, l.near.world([0.0, -300.0, 100.0])), "{here:?}");
        assert!(close(l.map.point(here), there), "the map takes it back");
        assert_eq!(gain, 1.0);
        assert!(close(t.back.point(t.eye_there()), t.eye), "{:?}", t.eye_there());
        // Behind the far door, beyond its room's wall.
        assert!(t.hear(l.far.world([0.0, -150.0, 100.0])).is_none());
        assert_eq!(t.space(), Space::Interior(0x11));
    }

    /// #5771: the staged place is heard only while its pair stands open on the doors' clock:
    /// not with nothing staged, nor with a door without a clock, nor shut; opening, by how far
    /// it is open; never when both sides are one place.
    #[test]
    fn the_staged_place_is_heard_while_its_pair_is_open() {
        let l = link();
        let eye = [0.0, 250.0, 120.0];
        let outside = Location { world: 0xA, interior: None };
        let mut doors = Doors::default();
        doors.register_load_door(0x10, false, DoorTiming::leaf());
        let staged = Staged(Some(StagedPlace { link: l, phase: Phase::Ready, since: 0.0, away_since: None, swing: PairSwing::default() }));
        assert!(through(&Staged(None), Some(&doors), eye, Some(&outside)).is_none(), "nothing staged");
        assert!(through(&staged, Some(&doors), eye, Some(&outside)).is_none(), "the far door has no clock");
        doors.register_load_door(0x20, false, DoorTiming::leaf());
        assert!(through(&staged, Some(&doors), eye, Some(&outside)).is_none(), "shut");
        crate::doors::set_pair(&mut doors, 0x10, 0x20, true);
        doors.advance(0.5);
        let t = through(&staged, Some(&doors), eye, Some(&outside)).expect("half open");
        assert!((t.openness - 0.5).abs() < 1e-4, "{}", t.openness);
        assert_eq!((t.door, t.partner, t.place), (0x10, 0x20, l.dest));
        assert!(through(&staged, Some(&doors), eye, Some(&l.dest)).is_none(), "one place on both sides");
        doors.advance(1.0);
        assert_eq!(through(&staged, Some(&doors), eye, Some(&outside)).map(|t| t.openness), Some(1.0));
    }
}
