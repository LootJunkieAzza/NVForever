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
//! The two places' floors need not meet at the opening (the pair's map lines the openings'
//! bottoms up, and a door may stand on a sill or high over the ground), so a walked crossing
//! sets the feet on the floor of the place entered (`PhysState::swap_place`). Drawn, that
//! height is changed on the walk up to the opening instead ([`blend`]): through an open Walk
//! pair, walking towards the plane, the player's drawn height aims from the floor under the
//! feet to the floor just past the plane on the far side, as the opening draws it
//! ([`beyond_probe`]), all of the way within [`BLEND_NEAR`] of the plane and less further
//! out, nothing [`BLEND_REACH`] (or [`BLEND_PER_UNIT`] a unit of the floors' height apart,
//! if longer) beyond that or beside the opening ([`blend_aim`]); walking away from the plane
//! it aims at the floor here, and standing or walking along it, it holds ([`blend_target`]).
//! The aim's change is drawn as walked over a ramp; what comes faster is eased as a step
//! (`step_lift::StepLift::aim_doorway`). So the change is over before the plane, the feet
//! set on the floor there move nothing drawn, and walking on away from the door arrived at
//! nothing changes: the view climbs or comes down the floors' difference as over a gentle
//! ramp up to the threshold, never past either floor's height. With the settle eased as a
//! step after the crossing, the view was still the porch's height when the room was entered
//! and rose the 9.2 units in half a second (35 at the side door, which stands that high over
//! the street and has no steps; walking out of it the player fell the 35): the owner felt it
//! as "a small dip in the ground, like we sink a little bit right after walking in",
//! 2026-12-05.
//!
//! Log: `seamless: crossing refused: …` (at most one line every [`REFUSED_LOG_SECS`]); at debug
//! level, every frame the player's character stands in the doorway's passage, the tested
//! point's depth, how far the body is drawn over the feet and what it decided
//! (`seamless: doorway 0x…: …`).
//!
//! Every rule and constant here is NVForever's own [design, #5771].

use super::doorway::{pair_openness, OPEN_ENOUGH};
use super::{Phase, PlaceSwap, Staged, SwapMode};
use crate::control::PlayerControl;
use crate::doors::Doors;
use crate::ease::smoothstep;
use crate::phys::step_lift::footing;
use crate::phys::{PhysState, StagedPhys};
use crate::player::{MoveIntent, Player};
use crate::{Location, PlaySet, PlayState};
use bevy::prelude::*;
use fnv_world::doorway::{DoorFrame, PairClass, PairTransform};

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

/// Within this far of a doorway's plane (frame-local depth of the feet, game units) the
/// player's drawn height, walking towards the plane, is on the floor beyond ([`blend_aim`]):
/// a crossing comes with the feet a few units either side of the plane (the eye is off the
/// body's axis), so the change is over before it [design, #5771].
pub const BLEND_NEAR: f32 = 16.0;

/// The blend reaches at least this far beyond [`BLEND_NEAR`] (game units) [design, #5771].
pub const BLEND_REACH: f32 = 96.0;

/// ... and this far for each unit of height between the two floors, if longer: a taller
/// difference is spread over a longer walk (the saloon's side door's 35 units over 210, about
/// 14° at the steepest; its front door's 9.9 over 96, about 9°) [design, #5771].
pub const BLEND_PER_UNIT: f32 = 6.0;

/// The floor beyond is looked for this far past the opening's plane (game units), about
/// where a walked crossing sets the feet down [design, #5771].
pub const BLEND_PROBE: f32 = 8.0;

/// The feet walk towards a doorway's plane from this speed across it on (units/s); slower,
/// or along the plane, the blend's aim holds ([`blend_target`]) [design, #5771].
pub const BLEND_TOWARDS: f32 = 10.0;

/// The most of a change of the blend's aim drawn at once, per unit the feet move over the
/// ground: the blend's own ramps (0.25 at the steepest) are drawn as walked; what comes
/// faster (the pair opening or shutting, the feet turning back, a step in the floor beyond)
/// is eased as a step [design, #5771].
pub const BLEND_GRADE: f32 = 0.5;

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, (blend, crossing).chain().in_set(PlaySet::Physics).after(crate::player::BodySet).before(crate::control::place_camera));
}

/// How much of a doorway's blend the feet at `feet` (game space) take, the blend reaching
/// `reach` beyond [`BLEND_NEAR`]: 1 within [`BLEND_NEAR`] of the opening's plane, easing to
/// 0 over `reach` beyond that, and to the side from the opening's half width to `radius`
/// beyond it; 0 with the feet over the opening's top or more than half its height under
/// its bottom.
pub fn blend_weight(frame: &DoorFrame, feet: [f32; 3], radius: f32, reach: f32) -> f32 {
    let [u, n, z] = frame.local(feet);
    if z > frame.height || z < -0.5 * frame.height {
        return 0.0;
    }
    (1.0 - smoothstep(BLEND_NEAR, BLEND_NEAR + reach, n.abs())) * (1.0 - smoothstep(frame.half_width, frame.half_width + radius, u.abs()))
}

/// How far the drawn height aims above the feet at `feet` in the doorway of `frame`, `rise`
/// the height of the floor beyond ([`beyond_probe`]) over them: all of it by
/// [`blend_weight`], over a reach of [`BLEND_REACH`] or [`BLEND_PER_UNIT`] for each unit of
/// `rise`, whichever is longer.
pub fn blend_aim(frame: &DoorFrame, feet: [f32; 3], radius: f32, rise: f32) -> f32 {
    rise * blend_weight(frame, feet, radius, BLEND_REACH.max(rise.abs() * BLEND_PER_UNIT))
}

/// The blend's aim this frame for feet at `feet` moving at `velocity` (game space) in the
/// doorway of `frame`, the pair `open` (0-1), the aim held so far `held`: walking towards the
/// plane faster than [`BLEND_TOWARDS`], [`blend_aim`] of `rise` (the floor beyond over the
/// feet; none, nothing), as much as the pair is open; walking away from it, nothing (the
/// floor here: just through the door the view stays on the floor entered); slower, or along
/// the plane, `held`.
pub fn blend_target(frame: &DoorFrame, feet: [f32; 3], velocity: [f32; 2], radius: f32, open: f32, held: f32, rise: impl FnOnce() -> Option<f32>) -> f32 {
    let towards = -(velocity[0] * frame.n[0] + velocity[1] * frame.n[1]);
    if towards < -BLEND_TOWARDS {
        0.0
    } else if towards <= BLEND_TOWARDS {
        held
    } else {
        rise().map_or(0.0, |r| open * blend_aim(frame, feet, radius, r))
    }
}

/// Where the floor beyond the opening of door `near` is looked for, in the place beyond
/// (`map` the pair's from here to there), for feet at `feet` here: their point of the
/// opening (across it within its width less `radius`, at their height over its bottom)
/// carried [`BLEND_PROBE`] past the plane, where the feet come down walking through. Not the
/// feet themselves carried by the map: that takes them as far behind the door beyond as they
/// stand in front of the door here, and walking away from the door after a crossing in, the
/// floor looked up was the ground in the hollow of the saloon's walls outside, which the
/// view sank towards (a seamless-door-walk run, 2026-12-05).
pub fn beyond_probe(near: &DoorFrame, map: &PairTransform, feet: [f32; 3], radius: f32) -> [f32; 3] {
    let [u, _, z] = near.local(feet);
    let side = (near.half_width - radius).max(0.0);
    map.point(near.world([u.clamp(-side, side), -BLEND_PROBE, z]))
}

/// The doorway's blend of the two floors, each frame before the crossing is looked for
/// (module notes): through an open Walk pair, with the player's character on its footing,
/// [`blend_target`] from the drawn feet and the staged place's floor just past the plane
/// ([`beyond_probe`]; `PhysWorld::walked_arrival`, the floor a crossing sets the feet on);
/// off it, the aim held; 0 with no open Walk pair. The aim's change is drawn as walked
/// ([`BLEND_GRADE`]), the rest eased.
#[allow(clippy::type_complexity)] // a Bevy system: its parameters
pub fn blend(
    (state, staged, doors, player, time): (Res<State<PlayState>>, Res<Staged>, Option<Res<Doors>>, Option<Res<Player>>, Res<Time>),
    mut phys: ResMut<PhysState>,
    mut beyond: Option<ResMut<StagedPhys>>,
) {
    if *state.get() != PlayState::Playing {
        return;
    }
    let Some(c) = phys.player.as_ref() else { return };
    let direct = BLEND_GRADE * c.velocity[0].hypot(c.velocity[1]) * time.delta_secs();
    let held = phys.player_lift.doorway;
    let aim = (|| {
        let s = staged.0.as_ref().filter(|s| s.link.class == PairClass::Walk && matches!(s.phase, Phase::Opening | Phase::Open))?;
        let c = phys.player.as_ref()?;
        if !footing(c) {
            // In the air (a jump, a fall) or swimming: the aim holds till the feet are down.
            return Some(held);
        }
        let feet = player.as_deref()?.feet;
        let (near, radius) = (&s.link.near, c.params.radius);
        let open = (pair_openness(doors.as_deref(), &s.link) / OPEN_ENOUGH).min(1.0);
        Some(blend_target(near, feet, c.velocity, radius, open, held, || {
            // Out of the widest reach a floor beyond could ask for: nothing to look up.
            if blend_weight(near, feet, radius, BLEND_REACH.max(c.params.height * 0.5 * BLEND_PER_UNIT)) <= 0.0 {
                return None;
            }
            let at = beyond_probe(near, &s.link.map, feet, radius);
            Some(beyond.as_deref_mut()?.0.as_deref_mut()?.world.walked_arrival(c, at)? - at[2])
        }))
    })()
    .unwrap_or(0.0);
    phys.player_lift.aim_doorway(aim, direct);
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
            "seamless: doorway 0x{:08X}: the {what} at depth {:.2} (across {:.1}, up {:.1}), the feet at depth {:.2}, drawn {:+.2} over them; {}; keys towards the plane {towards:.2}{}; {}",
            link.door,
            l[1],
            l[0],
            l[2],
            link.near.local(c.feet)[1],
            phys.drawn_lift_of(fnv_sim::FormId::PLAYER_REF.0),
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

    /// #5771: the doorway's blend takes the whole of the floors' difference within
    /// [`BLEND_NEAR`] of the plane, on either side of it, half of it halfway out, none beyond
    /// its reach, beside the opening or far under or over it; a taller difference reaches
    /// further. Its aim counts walking towards the plane; walking away the floor here is the
    /// aim, and standing or walking along the plane the aim holds.
    #[test]
    fn the_blend_takes_the_whole_difference_at_the_plane_and_holds_still() {
        let frame = DoorFrame { origin: [0.0, 0.0, 9.7], n: [0.0, 1.0], half_width: 52.5, height: 144.0 };
        let r = 18.0;
        let at = |u: f32, n: f32, z: f32| frame.world([u, n, z]);
        let w = |p: [f32; 3]| blend_weight(&frame, p, r, BLEND_REACH);
        assert_eq!(w(at(0.0, 0.0, -9.7)), 1.0);
        assert_eq!(w(at(30.0, -BLEND_NEAR, -9.7)), 1.0, "behind the plane as in front");
        assert!((w(at(0.0, BLEND_NEAR + BLEND_REACH * 0.5, -9.7)) - 0.5).abs() < 1e-5);
        assert_eq!(w(at(0.0, BLEND_NEAR + BLEND_REACH, -9.7)), 0.0);
        assert_eq!(w(at(52.5 + r, 0.0, -9.7)), 0.0, "beside the opening");
        assert_eq!(w(at(0.0, 0.0, -80.0)), 0.0, "far under it");
        assert_eq!(w(at(0.0, 0.0, 150.0)), 0.0, "over it");
        assert!((blend_aim(&frame, at(0.0, 2.0, -9.7), r, 9.9) - 9.9).abs() < 1e-5);
        assert!((blend_aim(&frame, at(0.0, -2.0, -9.7), r, -9.9) + 9.9).abs() < 1e-5);
        assert_eq!(blend_aim(&frame, at(0.0, BLEND_NEAR + BLEND_REACH + 8.0, -9.7), r, 9.9), 0.0);
        assert!(blend_aim(&frame, at(0.0, BLEND_NEAR + BLEND_REACH + 8.0, -9.7), r, 35.0) > 0.0, "35 reaches further");
        // In front of the door (its front faces +y), 30 units out: towards it, away, still, along.
        let feet = at(0.0, 30.0, -9.7);
        let target = |v: [f32; 2]| blend_target(&frame, feet, v, r, 1.0, 2.5, || Some(9.9));
        assert_eq!(target([0.0, -86.8]), blend_aim(&frame, feet, r, 9.9), "walking towards the plane");
        assert_eq!(target([0.0, 86.8]), 0.0, "walking away from it");
        assert_eq!((target([0.0, 0.0]), target([86.8, -5.0])), (2.5, 2.5), "standing, and along it");
        assert_eq!(blend_target(&frame, feet, [0.0, -86.8], r, 1.0, 2.5, || None), 0.0, "no floor beyond");
    }

    /// #5771: walking through the saloon's doors at a walk, sixty frames a second, each place
    /// with floors of its own: the porch in front of the outside door 9.7 under its frame and
    /// the ground 32 lower in the hollow of the walls behind it; the street in front of the
    /// side door 35 under its frame, and under the walls behind it; the room level with the
    /// inside door's frame and nothing behind that door. The drawn height (the feet's plus
    /// the drawn lift with the blend's aim; as drawn, through the pair's map) moves only
    /// towards the floor entered, never below or above both where it started and where it
    /// ends (looked up where the map carried the feet, the floor beyond was the ground in the
    /// walls once the room was entered, and the view sank: a seamless-door-walk run,
    /// 2026-12-05), never faster than the blend's steepest ramp (9.7 at most 13.2 units a
    /// second, 35 at most 21.7; eased as a step after the crossing they rose at up to 25 and
    /// 95), and is on the floor entered by the crossing, which moves nothing, as walking on
    /// does not (the owner, the room entered with the settle eased after the crossing: "a
    /// small dip in the ground, like we sink a little bit right after walking in"). In and
    /// out.
    #[test]
    fn walking_through_is_on_the_floor_entered_by_the_crossing() {
        use crate::phys::step_lift::StepLift;
        type Floor<'a> = &'a dyn Fn([f32; 3]) -> Option<f32>;
        let (dt, walk, r) = (1.0 / 60.0, 86.8f32, 18.0);
        // Door B inside, its frame on the room's floor (top 500), the pair turned.
        let room = 500.0f32;
        let b = DoorFrame { origin: [-3000.0, 1500.0, room], n: [0.6, 0.8], half_width: 64.0, height: 175.0 };
        // As `walked_arrival` finds a floor: within half the character's height of `at`.
        let found = |floor: Option<f32>, at: [f32; 3]| floor.filter(|f| (f - at[2]).abs() <= 64.0);
        // The outside door's frame over the floor in front of it, and how much lower the
        // ground lies in the walls behind it.
        for (sill, hollow) in [(9.7f32, 32.0f32), (35.0, 0.0)] {
            let a = DoorFrame { origin: [100.0, 200.0, sill], n: [0.0, -1.0], half_width: 52.5, height: 144.0 };
            let map = PairTransform::between(&a, &b);
            let outside = move |p: [f32; 3]| Some(if a.local(p)[1] >= 0.0 { 0.0 } else { -hollow });
            let inside = move |p: [f32; 3]| (b.local(p)[1] >= 0.0).then_some(room);
            for into in [true, false] {
                let (mut here, mut there, mut m) = if into { (a, b, map) } else { (b, a, map.inverse()) };
                let (mut floor_here, mut floor_there): (Floor, Floor) = if into { (&outside, &inside) } else { (&inside, &outside) };
                let mut in_room = !into;
                // As drawn: heights in the outside place's (the room's through the map).
                let as_drawn = |in_room: bool, z: f32| if in_room { z - (b.origin[2] - a.origin[2]) } else { z };
                let mut lift = StepLift::default();
                let start = here.world([0.0, 300.0, 0.0]);
                let mut feet = [start[0], start[1], floor_here(start).expect("a floor to start on")];
                let (mut drawn, mut crossed) = (Vec::new(), None);
                for _ in 0..(600.0 / (walk * dt)) as usize {
                    // Straight at the door here, then on away from the door arrived at.
                    let way = if crossed.is_none() { -walk } else { walk };
                    let velocity = [way * here.n[0], way * here.n[1]];
                    feet = [feet[0] + velocity[0] * dt, feet[1] + velocity[1] * dt, feet[2]];
                    lift.step(0.0, walk * dt, true, dt);
                    if crossed.is_none() && here.local(feet)[1] < -5.0 {
                        // The crossing: the feet carried by the map, set on the floor entered.
                        let arrived = m.point(feet);
                        let z = found(floor_there(arrived), arrived).expect("a floor to arrive on");
                        lift.feet_set(z - arrived[2]);
                        feet = [arrived[0], arrived[1], z];
                        (here, there, m, floor_here, floor_there, in_room) = (there, here, m.inverse(), floor_there, floor_here, !in_room);
                        crossed = Some(drawn.len());
                    }
                    let velocity = if crossed.is_some() { [walk * here.n[0], walk * here.n[1]] } else { velocity };
                    let aim = blend_target(&here, feet, velocity, r, 1.0, lift.doorway, || {
                        let at = beyond_probe(&here, &m, feet, r);
                        found(floor_there(at), at).map(|f| f - at[2])
                    });
                    if crossed == Some(drawn.len()) {
                        assert!((lift.doorway - aim).abs() < 1e-3, "the aim carried through meets the aim beyond: {} against {aim}", lift.doorway);
                    }
                    lift.aim_doorway(aim, BLEND_GRADE * walk * dt);
                    drawn.push(as_drawn(in_room, feet[2] + lift.at(1.0)));
                }
                let what = format!("{} the door {sill} over the floor outside", if into { "into" } else { "out of" });
                let (k, first, last) = (crossed.expect("crossed"), drawn[0], drawn[drawn.len() - 1]);
                let (from, to) = if into { (0.0, sill) } else { (sill, 0.0) };
                assert!((first - from).abs() < 1e-3 && (last - to).abs() < 1e-3, "{what}: from {first} to {last}");
                let (lo, hi) = (from.min(to), from.max(to));
                assert!(drawn.iter().all(|d| (lo - 1e-3..=hi + 1e-3).contains(d)), "{what}: past a floor: {:?}", drawn.iter().fold((f32::MAX, f32::MIN), |(l, h), d| (l.min(*d), h.max(*d))));
                assert!(drawn.windows(2).all(|w| (w[1] - w[0]) * (to - from).signum() >= -1e-4), "{what}: moved back");
                assert!(drawn[k - 1..].iter().all(|d| (d - to).abs() < 1e-3), "{what}: not on the floor entered by the crossing, or moved after it: {:?}", &drawn[k - 1..k + 3]);
                let ramp = 1.5 * sill / BLEND_REACH.max(sill * BLEND_PER_UNIT) * walk;
                let steepest = drawn.windows(2).map(|w| ((w[1] - w[0]) / dt).abs()).fold(0.0f32, f32::max);
                assert!(steepest <= ramp * 1.01, "{what}: {steepest} units a second, the blend's steepest {ramp}");
            }
        }
    }
}
