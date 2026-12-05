//! Seamless doors: walking through an open Walk pair (#5771, docs/design/seamless-doors.md).
//!
//! While a Walk pair is opening or open and at least `doorway::OPEN_ENOUGH` of its swing open,
//! the player crosses into the staged place by walking through the opening: when the eye
//! (first person; the stepped capsule's centre in third person) goes from in front of the door
//! here (frame-local `n > 0`) to its plane or behind it (`n <= 0`) within the opening, a
//! [`PlaceSwap`] goes out ([`SwapMode::Walked`]): the player's feet, heading and velocity
//! carried through the doorway by the pair's map, the pitch kept. `swap::apply_swap` applies it
//! the same frame, after the camera is placed. The pair is then seen from the place entered
//! (the link turned round), so walking back through the door arrived at crosses the same way.
//!
//! The side last seen is kept ([`side_step`]): the point counts as in front only from
//! [`SIDE_MARGIN`] in front of the plane on. The pair's map takes a depth in front of one door
//! to the same depth behind the other, so a crossing leaves the tested point on the plane of the
//! door arrived at, within a frame's travel in front of it, and there it moves while the player
//! stands: the eye is the arms rig's camera node, which is off the body's axis (the feet were
//! 5-7 units past the saloon door's plane when it went through [observed: the feet the swaps
//! logged, four walks in, 2026-12-04]), so it goes round the feet as the view turns, and the
//! clips move it. A crossing back through the door arrived at within [`BACK_SECS`] of the last
//! walked crossing, or while the feet are within [`BACK_UNITS`] of where it put them, therefore
//! needs the movement keys to ask for a way towards the plane ([`towards_plane`],
//! [`TOWARDS_MIN`]); without, it is refused and the point still counts as in front, so keys
//! asking for it later cross at once. Nothing moves the player off the plane on arrival.
//!
//! Log: `seamless: crossing refused: …` (at most one line every [`REFUSED_LOG_SECS`]); at debug
//! level, every frame the player's character stands in the doorway's passage, the tested
//! point's depth and what it decided (`seamless: doorway 0x…: …`).
//!
//! Every rule and constant here is NVForever's own [design, #5771].

use super::doorway::{pair_openness, OPEN_ENOUGH};
use super::{Phase, PlaceSwap, Staged, SwapMode};
use crate::control::PlayerControl;
use crate::doors::Doors;
use crate::phys::PhysState;
use crate::player::{MoveIntent, Player};
use crate::{Location, PlaySet, PlayState};
use bevy::prelude::*;
use fnv_world::doorway::PairClass;

/// The tested point counts as in front of the door's plane from this far in front of it on
/// (game units) [design, #5771].
pub const SIDE_MARGIN: f32 = 1.0;

/// A crossing back through the door arrived at needs the movement keys towards its plane
/// while the last walked crossing is less than this long ago (seconds) [design, #5771].
pub const BACK_SECS: f32 = 0.5;

/// The same while the feet are less than this far (game units, across the ground) from where
/// the last walked crossing put them [design, #5771].
pub const BACK_UNITS: f32 = 16.0;

/// The movement keys ask for a way towards the plane when at least this share of a whole
/// key's way goes towards it ([`towards_plane`]); a strafe nearly along it does not
/// [design, #5771].
pub const TOWARDS_MIN: f32 = 0.2;

/// A refused crossing is logged at most once in this long (seconds); the line counts the
/// ones left out [design, #5771].
pub const REFUSED_LOG_SECS: f32 = 2.0;

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, crossing.in_set(PlaySet::Physics).after(crate::player::BodySet).before(crate::control::place_camera));
}

/// The last walked crossing into the place here through the staged pair, as [`side_step`]
/// reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Since {
    /// Seconds since it.
    pub secs: f32,
    /// How far the feet are from where it put them (game units, across the ground).
    pub units: f32,
}

impl Since {
    /// Within [`BACK_SECS`] of it, or the feet within [`BACK_UNITS`] of where it put them.
    pub fn near(&self) -> bool {
        self.secs < BACK_SECS || self.units < BACK_UNITS
    }
}

/// What one look at the tested point decides ([`side_step`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// It has not come through the plane.
    Stays,
    /// It came through the plane: the player crosses, within the opening with the pair open
    /// enough.
    Crosses,
    /// It came back through the plane near the last crossing ([`Since::near`]) with no keys
    /// towards it: no crossing, and it still counts as in front.
    Refused,
}

/// One look at which side of a door's plane the tested point is on: `n` its frame-local depth
/// (positive in front), `was` whether it counted as in front at the last look (`None`: not
/// seen yet at this door), `since` the last walked crossing into the place here through this
/// pair (`None`: none), `towards` the share of the movement keys' way going towards the plane
/// ([`towards_plane`]). It comes through the plane when it was in front and is on the plane or
/// behind it now: that crosses, but near the last crossing ([`Since::near`]) only with at
/// least [`TOWARDS_MIN`] of the keys' way towards the plane, else it is refused. Otherwise it
/// is in front from [`SIDE_MARGIN`] in front on, behind from the plane on, and between the two
/// as it was. Returns the verdict and whether the point counts as in front now (a refused one
/// does).
pub fn side_step(was: Option<bool>, n: f32, since: Option<Since>, towards: f32) -> (Verdict, bool) {
    if was == Some(true) && n <= 0.0 {
        return if since.is_some_and(|s| s.near()) && towards < TOWARDS_MIN { (Verdict::Refused, true) } else { (Verdict::Crosses, false) };
    }
    let front = if n > SIDE_MARGIN {
        true
    } else if n <= 0.0 {
        false
    } else {
        was.unwrap_or(false)
    };
    (Verdict::Stays, front)
}

/// The share of the way the movement keys ask for that goes towards a door's plane from its
/// front: `forward` along the compass `heading` (radians, clockwise from +y) and `right` a
/// quarter turn clockwise of it, as [`crate::player::velocity`] takes them, at most a whole
/// key's way long, against the plane's front normal `n`. 1 straight at the plane, 0 along it
/// or with no keys, below 0 away from it.
pub fn towards_plane(forward: f32, right: f32, heading: f32, n: [f32; 2]) -> f32 {
    let (s, c) = heading.sin_cos();
    let way = [s * forward + c * right, c * forward - s * right];
    let len = way[0].hypot(way[1]);
    if len < 1e-6 {
        return 0.0;
    }
    -(way[0] * n[0] + way[1] * n[1]) / len.max(1.0)
}

/// What [`crossing`] keeps from frame to frame.
#[derive(Debug, Default)]
pub struct Watch {
    /// The door here at the last look, and whether the tested point counted as in front of it.
    side: Option<(u32, bool)>,
    /// The last walked crossing: the door arrived at, the feet where it put the player (that
    /// place's game space) and when (`Time::elapsed_secs`).
    last: Option<(u32, [f32; 3], f32)>,
    /// The last look was a refused crossing.
    refusing: bool,
    /// When a refusal was last logged, and the refusals since that were not.
    told: Option<f32>,
    untold: u32,
}

#[allow(clippy::type_complexity)] // a Bevy system: its parameters
pub fn crossing(
    (state, location, time): (Res<State<PlayState>>, Res<Location>, Res<Time>),
    (player, control, intent, phys): (Option<Res<Player>>, Res<PlayerControl>, Res<MoveIntent>, Res<PhysState>),
    (staged, doors): (Res<Staged>, Option<Res<Doors>>),
    mut swaps: MessageWriter<PlaceSwap>,
    mut watch: Local<Watch>,
) {
    let Some(s) = staged.0.as_ref().filter(|s| s.link.class == PairClass::Walk && matches!(s.phase, Phase::Opening | Phase::Open)) else {
        (watch.side, watch.refusing) = (None, false);
        return;
    };
    let (Some(p), Some(c)) = (player.as_deref(), phys.player.as_ref()) else { return };
    if *state.get() != PlayState::Playing {
        return;
    }
    let link = s.link;
    let third = control.third_person_view();
    let at = if third { [c.feet[0], c.feet[1], c.feet[2] + c.params.height * 0.5] } else { p.eye() };
    let l = link.near.local(at);
    let now = time.elapsed_secs();
    let since = watch.last.filter(|(door, ..)| *door == link.door).map(|(_, feet, t)| Since { secs: now - t, units: (c.feet[0] - feet[0]).hypot(c.feet[1] - feet[1]) });
    let towards = towards_plane(intent.forward, intent.right, p.heading, link.near.n);
    let was = watch.side.filter(|(door, _)| *door == link.door).map(|(_, front)| front);
    let (verdict, front) = side_step(was, l[1], since, towards);
    // Through the plane where no crossing can be (beside or over the opening, the pair not
    // open enough): behind it, and nothing refused.
    let can = verdict != Verdict::Stays && link.near.within_opening(l, 0.0) && pair_openness(doors.as_deref(), &link) >= OPEN_ENOUGH;
    let what = if third { "body's centre" } else { "eye" };
    if c.doorway.is_some() {
        debug!(
            "seamless: doorway 0x{:08X}: the {what} at depth {:.2} (across {:.1}, up {:.1}), the feet at depth {:.2}; {}; keys towards the plane {towards:.2}{}; {}",
            link.door,
            l[1],
            l[0],
            l[2],
            link.near.local(c.feet)[1],
            match was {
                None => "first look",
                Some(true) => "was in front",
                Some(false) => "was not in front",
            },
            since.map_or_else(String::new, |s| format!("; {:.2} s and {:.1} units from the last crossing", s.secs, s.units)),
            match (verdict, can) {
                (Verdict::Stays, _) => "stays",
                (Verdict::Crosses, true) => "crosses",
                (Verdict::Refused, true) => "refused",
                (_, false) => "through the plane where it cannot cross",
            },
        );
    }
    watch.side = Some((link.door, front && (verdict != Verdict::Refused || can)));
    let refused = verdict == Verdict::Refused && can;
    if let (true, false, Some(since)) = (refused, watch.refusing, since) {
        // A refusal begins: told at most once every REFUSED_LOG_SECS.
        if watch.told.is_none_or(|t| now - t >= REFUSED_LOG_SECS) {
            let more = if watch.untold > 0 { format!(" ({} more since the last line)", watch.untold) } else { String::new() };
            info!(
                "seamless: crossing refused: the {what} came back through the plane of door 0x{:08X} {:.2} s and {:.1} units from the last crossing, with no movement keys towards it{more}",
                link.door, since.secs, since.units
            );
            (watch.told, watch.untold) = (Some(now), 0);
        } else {
            watch.untold += 1;
        }
    }
    watch.refusing = refused;
    if verdict != Verdict::Crosses || !can {
        return;
    }
    let feet = link.map.point(c.feet);
    let velocity = link.map.dir([c.velocity[0], c.velocity[1], c.vertical_speed]);
    let heading_deg = link.map.heading_deg(p.heading.to_degrees());
    swaps.write(PlaceSwap { from: *location, to: link.dest, door: link.door, partner: link.partner, cell: link.cell, feet, heading_deg, pitch_deg: None, velocity, mode: SwapMode::Walked, map: link.map });
    // On the plane of the door arrived at: not in front of it until the player steps away,
    // and back through it near here only with the keys towards it.
    watch.side = Some((link.partner, false));
    watch.last = Some((link.partner, feet, now));
}

#[cfg(test)]
mod tests {
    use super::*;
    use Verdict::{Crosses, Refused, Stays};

    /// One look at one door: the tested point's depth, the last crossing into the place here
    /// (seconds, units) and the keys' share towards the plane.
    type Look = (f32, Option<(f32, f32)>, f32);

    /// Looks one after another from `start`, as [`crossing`] makes them at one door: the
    /// verdicts.
    fn run(start: Option<bool>, looks: &[Look]) -> Vec<Verdict> {
        let mut was = start;
        looks
            .iter()
            .map(|&(n, since, towards)| {
                let (verdict, front) = side_step(was, n, since.map(|(secs, units)| Since { secs, units }), towards);
                was = Some(front);
                verdict
            })
            .collect()
    }

    /// #5771: walking up to the plane and through it crosses once, at the first look on or
    /// behind it; a point first seen behind the plane, or just in front of it, has not come
    /// through it.
    #[test]
    fn the_plane_is_crossed_once_on_the_way_in() {
        let walk = |ns: &[f32]| run(None, &ns.iter().map(|&n| (n, None, 1.0)).collect::<Vec<_>>());
        assert_eq!(walk(&[60.0, 20.0, 0.5, 0.2, -0.3, -4.0]), [Stays, Stays, Stays, Stays, Crosses, Stays]);
        assert_eq!(walk(&[30.0, 0.0]), [Stays, Crosses], "the plane itself is through");
        assert!(walk(&[-5.0, -1.0, -0.1]).iter().all(|v| *v == Stays));
        assert!(walk(&[0.5, -0.5]).iter().all(|v| *v == Stays));
    }

    /// #5771: after a crossing the tested point stands on the plane of the door arrived at
    /// (counted not in front). Standing there it never crosses back: swaying within
    /// [`SIDE_MARGIN`] never counts as in front, and the eye going round the feet as the view
    /// turns (5 units off them: up to 10 either way) comes back through the plane only with no
    /// keys, ten seconds on, the feet still where the crossing put them: refused every time.
    #[test]
    fn standing_on_the_plane_after_a_crossing_never_crosses_back() {
        let stand = |ns: &[f32]| run(Some(false), &ns.iter().enumerate().map(|(i, &n)| (n, Some((i as f32 * 0.25, 0.4)), 0.0)).collect::<Vec<_>>());
        assert!(stand(&[0.3, -0.3, 0.8, -0.1, 0.9, 0.0, 0.5, -0.2]).iter().all(|v| *v == Stays), "no chatter within the margin");
        let turning: Vec<f32> = (0..40).map(|i| 5.0 * (i as f32 * 0.7).sin()).collect();
        let verdicts = stand(&turning);
        assert!(!verdicts.contains(&Crosses), "{verdicts:?}");
        assert!(verdicts.contains(&Refused), "it did come back through the plane: {verdicts:?}");
        // Refused, it still counts as in front: the first look with the keys towards the plane
        // crosses, though the point is behind it already.
        let (verdict, front) = side_step(Some(false), 3.0, Some(Since { secs: 0.2, units: 1.0 }), 0.0);
        assert_eq!((verdict, front), (Stays, true));
        let (verdict, front) = side_step(Some(front), -2.0, Some(Since { secs: 0.3, units: 1.0 }), 0.0);
        assert_eq!((verdict, front), (Refused, true));
        assert_eq!(side_step(Some(front), -2.5, Some(Since { secs: 0.4, units: 1.0 }), 1.0), (Crosses, false));
    }

    /// #5771: walking back through the door arrived at crosses at the first look on or behind
    /// its plane: right after the crossing with the keys towards it (backing out, or turned
    /// round and walking), and later, away from where it put the feet, without them (pushed
    /// back through).
    #[test]
    fn walking_back_through_crosses() {
        let back = |since: (f32, f32), towards: f32| run(Some(false), &[8.0, 4.0, 0.5, -0.4, -3.0].map(|n| (n, Some(since), towards)));
        assert_eq!(back((0.2, 2.0), 1.0), [Stays, Stays, Stays, Crosses, Stays]);
        assert_eq!(back((3.0, 30.0), 0.0), [Stays, Stays, Stays, Crosses, Stays]);
        assert_eq!(back((3.0, 30.0), -1.0), [Stays, Stays, Stays, Crosses, Stays], "pushed back through against the keys, far from the crossing");
    }

    /// #5771: a crossing back within [`BACK_SECS`] of the last crossing, or with the feet within
    /// [`BACK_UNITS`] of where it put them, needs at least [`TOWARDS_MIN`] of the keys' way
    /// towards the plane; with no crossing in yet, or past both, it crosses as it comes.
    #[test]
    fn near_the_last_crossing_a_crossing_back_needs_the_keys_towards_the_plane() {
        let through = |since: Option<(f32, f32)>, towards: f32| side_step(Some(true), -0.2, since.map(|(secs, units)| Since { secs, units }), towards).0;
        assert_eq!(through(Some((0.3, 40.0)), 0.0), Refused, "too soon");
        assert_eq!(through(Some((3.0, 10.0)), 0.0), Refused, "too near");
        assert_eq!(through(Some((3.0, 10.0)), TOWARDS_MIN * 0.5), Refused, "a strafe nearly along the plane");
        assert_eq!(through(Some((3.0, 10.0)), -1.0), Refused, "the keys away from it");
        assert_eq!(through(Some((0.3, 2.0)), TOWARDS_MIN), Crosses);
        assert_eq!(through(Some((0.3, 2.0)), 1.0), Crosses);
        assert_eq!(through(Some((BACK_SECS, BACK_UNITS)), 0.0), Crosses, "past both");
        assert_eq!(through(None, 0.0), Crosses, "no crossing in yet");
    }

    /// #5771: the keys' way against a door's plane, for a player in front of a door whose
    /// front faces +y: back (S) facing away from it goes straight at it, forward away; a
    /// strafe along it nowhere; a diagonal counts as one key's way, half a stick half.
    #[test]
    fn the_keys_way_towards_the_plane() {
        use std::f32::consts::PI;
        let n = [0.0, 1.0];
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        assert!(near(towards_plane(-1.0, 0.0, 0.0, n), 1.0), "backing out, facing into the room");
        assert!(near(towards_plane(1.0, 0.0, 0.0, n), -1.0), "walking on into it");
        assert!(near(towards_plane(0.0, 1.0, 0.0, n), 0.0) && near(towards_plane(0.0, -1.0, 0.0, n), 0.0), "strafing along the plane");
        assert!(near(towards_plane(1.0, 0.0, PI, n), 1.0), "turned round and walking back");
        assert!(near(towards_plane(1.0, 1.0, PI, n), std::f32::consts::FRAC_1_SQRT_2), "a diagonal");
        assert!(near(towards_plane(0.5, 0.0, PI, n), 0.5), "half a stick");
        assert_eq!(towards_plane(0.0, 0.0, 1.0, n), 0.0, "no keys");
    }
}
