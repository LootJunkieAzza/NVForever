//! Seamless doors: a Walk pair opens and closes together (#5771, docs/design/seamless-doors.md).
//!
//! A ready Walk pair activated (`activate.rs`, [`Staged::begin_opening`]) opens both its doors
//! on their clock (`crate::doors::Doors`): each door's leaf swings exactly a quarter turn about
//! a vertical edge ([`LeafSwing`], chosen when the pair became ready: [`choose_swing`]), a door
//! with Open and Close sequences too (what its Open sequence moves turns, its frame stands).
//! Once the activated door stands open ([`Phase::Open`]) the pair stays open, and the player
//! crosses only by walking through it (`super::crossing`).
//!
//! - The pair has one hinge: the near door's leaf hinges on one end of its opening and its
//!   partner's on the end the pair's map takes that end to (the map sends `+u` to `-u`), so
//!   the far leaf, seen through the doorway, stands where the near one would. The near door
//!   hinges on its right edge seen from its front (its `+u` end), as a door does in life,
//!   when both leaves' open footprints there ([`open_footprint`]: a leaf turned a quarter turn
//!   to the side it opens to) overlap nothing fixed in their own places' physics worlds; else
//!   on its left, when that side is free; and when neither side is, no leaf swings: the pair
//!   goes through behind the fade, never swinging a leaf through a wall ([`choose_swing`]).
//!   The door in the current place opens to its back, behind the doorway; its partner to its
//!   front, into the room beyond.
//! - An open pair closes once the player has been further than [`CLOSE_AWAY`] from both
//!   openings for [`CLOSE_AFTER`] seconds with no actor in either doorway ([`in_doorway`]),
//!   and is then ready again; when the player activates its door again ([`close_by_hand`]:
//!   not while the player or an actor stands in either doorway, where a leaf stands shut,
//!   [`in_opening`]); and as soon as its staged place is released or another door's takes its
//!   place (`super::release`). A walked crossing leaves it open, turned round: it closes
//!   behind the player by the same rules.
//! - The activated door no longer heading open while its pair opens or stands open (a script
//!   shut it) calls the crossing off: the pair is ready again.
//!
//! Every rule and constant here is NVForever's own [design, #5771].

use super::stage::distance;
use super::{DoorLink, LeafSwing, PairSwing, PartsSwing, Phase, Staged, StagedPlace};
use crate::doors::Doors;
use crate::phys::{PhysState, StagedPhys};
use crate::player::Player;
use crate::PlaySet;
use bevy::prelude::*;
use fnv_collide::{Iso, Shape};
use fnv_phys::{Filter, Key, Owner, PhysWorld};
use fnv_world::doorway::{DoorFrame, DoorKind};

/// An open pair closes once the player has been further than this from both openings (game
/// units, to the opening's centre) for [`CLOSE_AFTER`] seconds [design, #5771].
pub const CLOSE_AWAY: f32 = 250.0;
pub const CLOSE_AFTER: f32 = 1.5;
/// A leaf's open footprint keeps this far inside its opening's sides and under its top, so
/// that the frame around the opening is not counted (game units) [design, #5771].
pub const FOOTPRINT_INSET: f32 = 2.0;
/// ... and starts this far above the opening's bottom: a threshold, a rug or a step that a
/// leaf clears is not counted (game units) [design, #5771].
pub const FOOTPRINT_FLOOR: f32 = 16.0;
/// An actor keeps its pair open with its feet from this far under the opening's bottom up to
/// its top ([`in_doorway`], [`in_opening`], game units) [design, #5771].
pub const DOORWAY_BELOW: f32 = 32.0;
/// An actor's capsule within this much of where a leaf stands shut stands in the doorway
/// ([`in_opening`], game units) [design, #5771].
pub const OPENING_SLACK: f32 = 8.0;

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, run.in_set(PlaySet::Physics).after(super::stage::stage).before(super::fade::run));
}

/// The box a leaf `thickness` thick fills once open: hinged on the `hinge` end of opening `f`
/// (+1 its `+u` end), turned a quarter turn to the `opens` side (+1 its front), kept
/// [`FOOTPRINT_INSET`] inside the opening's sides and top and [`FOOTPRINT_FLOOR`] above its
/// bottom. Its shape and placement in game space.
pub fn open_footprint(f: &DoorFrame, hinge: f32, opens: f32, thickness: f32) -> (Shape, Iso) {
    let (hw, t) = (f.half_width, thickness.max(1.0));
    // Out along the front normal by the leaf's width, across by its thickness at the hinge's
    // side of the opening, up by the opening's height.
    let half = [(hw - FOOTPRINT_INSET).max(1.0), t * 0.5, ((f.height - FOOTPRINT_INSET - FOOTPRINT_FLOOR) * 0.5).max(1.0)];
    let centre = f.world([hinge * (hw - FOOTPRINT_INSET - t * 0.5), opens * hw, FOOTPRINT_FLOOR + half[2]]);
    // The box's x along `n` and y along `u` (`n × u = +z`, a turn).
    let (n, u) = (f.n, f.u());
    (Shape::Box { half_extents: half }, Iso { translation: centre, rotation: [n[0], u[0], 0.0, n[1], u[1], 0.0, 0.0, 0.0, 1.0] })
}

/// What the open footprint ([`open_footprint`]) of door `door`'s leaf in `world`, hinged on
/// the `hinge` end of opening `f` and opening to the `opens` side, overlaps first among fixed
/// things (the door itself, actors, moving bodies, the landscape and what a character walks
/// through left out); `None` when it is free.
pub fn footprint_blocker(world: &mut PhysWorld, door: u32, f: &DoorFrame, thickness: f32, hinge: f32, opens: f32) -> Option<Owner> {
    let filter = Filter { exclude: vec![Key::Ref(door)], no_terrain: true, no_dynamic: true, no_actors: true, exclude_layers: fnv_phys::layers::character_ignores() };
    let (shape, at) = open_footprint(f, hinge, opens, thickness);
    world.queries_no_hitvol().overlap(&shape, &at, &filter).ok().and_then(|hits| hits.first().copied())
}

/// A door of a Walk pair as its swing is chosen ([`choose_swing`]): its kind, its leaf's
/// thickness as placed (`DoorInputs::thickness`) and what turns of it when it has sequences
/// (`FarModel::parts`).
pub type SwingDoor = (DoorKind, f32, Option<PartsSwing>);

/// The swings of a Walk pair: the near door (in `here`) opening to its back, the far one (in
/// `there`) to its front, on the pair's one hinge (module notes): the near door's right edge
/// seen from its front (`+u`) when both leaves' open footprints there are free in their own
/// worlds ([`footprint_blocker`]; a world not there counts as free), else its left edge
/// when that side is; `None` when neither side is free (no leaf swings: the pair goes
/// through behind the fade). Logged: the side used, and what blocks the right swing.
/// A door that does not swing (Instant) gets no swing.
pub fn choose_swing(link: &DoorLink, near: SwingDoor, far: SwingDoor, here: &mut PhysWorld, mut there: Option<&mut PhysWorld>) -> Option<PairSwing> {
    let swings = |kind: DoorKind| matches!(kind, DoorKind::Leaf | DoorKind::Sequenced);
    // What blocks the near door hinged on its `h` end (its partner on `-h`): the door whose
    // swing is blocked, and by what.
    let mut blocked = |h: f32| {
        if swings(near.0) {
            if let Some(o) = footprint_blocker(here, link.door, &link.near, near.1, h, -1.0) {
                return Some((link.door, o));
            }
        }
        let w = there.as_deref_mut().filter(|_| swings(far.0))?;
        footprint_blocker(w, link.partner, &link.far, far.1, -h, 1.0).map(|o| (link.partner, o))
    };
    let what = |(door, o): (u32, Owner)| {
        let side = if door == link.door { "here" } else { "beyond, at its partner" };
        match o {
            Owner::Ref { form_id, .. } => format!("0x{form_id:08X} ({side})"),
            o => format!("{o:?} ({side})"),
        }
    };
    let h = match blocked(1.0) {
        None => {
            info!("seamless: door 0x{:08X} hinged on the right (seen from its front); 0x{:08X} on its left, lined up through the pair", link.door, link.partner);
            1.0
        }
        Some(right) => match blocked(-1.0) {
            None => {
                info!("seamless: door 0x{:08X} hinged on the left: the right swing is blocked by {}", link.door, what(right));
                -1.0
            }
            Some(left) => {
                info!("seamless: doors 0x{:08X} and 0x{:08X} swing on neither side: the right swing is blocked by {}, the left by {}; through the fade", link.door, link.partner, what(right), what(left));
                return None;
            }
        },
    };
    let leaf = |(kind, thickness, parts): SwingDoor, hinge: f32, opens: f32| swings(kind).then_some(LeafSwing { hinge, opens, thickness, parts: parts.filter(|_| kind == DoorKind::Sequenced) });
    Some(PairSwing { near: leaf(near, h, -1.0), far: leaf(far, -h, 1.0) })
}

/// Whether an actor's character, feet at `feet` and `radius` wide, stands in opening `f`'s
/// doorway: within the opening's width and a leaf's sweep (its width) before or behind it,
/// from [`DOORWAY_BELOW`] under its bottom to its top.
pub fn in_doorway(f: &DoorFrame, feet: [f32; 3], radius: f32) -> bool {
    let [u, n, z] = f.local(feet);
    u.abs() <= f.half_width + radius && n.abs() <= 2.0 * f.half_width + radius && (-DOORWAY_BELOW..=f.height).contains(&z)
}

/// Whether an actor's character, feet at `feet` and `radius` wide, stands in opening `f`'s
/// doorway itself, where its leaf (`thickness` thick) stands shut: within the opening's width,
/// its capsule reaching the leaf's place ([`OPENING_SLACK`] to spare), from [`DOORWAY_BELOW`]
/// under its bottom to its top. A leaf shut on it would hold it in the door.
pub fn in_opening(f: &DoorFrame, feet: [f32; 3], radius: f32, thickness: f32) -> bool {
    let [u, n, z] = f.local(feet);
    u.abs() <= f.half_width + radius && n.abs() <= thickness * 0.5 + radius + OPENING_SLACK && (-DOORWAY_BELOW..=f.height).contains(&z)
}

/// Whether an actor's character of `phys`'s world stands in opening `f`'s doorway.
fn actor_in_doorway(phys: &PhysState, f: &DoorFrame) -> bool {
    phys.npcs.values().any(|b| in_doorway(f, b.ch.feet, b.ch.params.radius))
}

/// The player activated the door of the staged pair while it opens or stands open (`activate.rs`):
/// both doors close (`crate::doors::set_pair`) and the pair is ready again, unless the player
/// (in `here`, the current place's physics; carried into the staged place by the pair's map
/// for its partner) or an actor (of `here`, or of `there`, the staged place's) stands in
/// either doorway ([`in_opening`], each leaf's thickness as its swing has it). A leaf swinging
/// shut passes through anyone in its way, as every door's moving parts do while they swing.
/// Logged either way; the reason it stays open when it does [design, #5771].
pub fn close_by_hand(s: &mut StagedPlace, doors: &mut Doors, here: Option<&PhysState>, there: Option<&PhysState>, now: f32) {
    let link = s.link;
    let meets = |f: &DoorFrame, swing: Option<LeafSwing>, feet: [f32; 3], radius: f32| in_opening(f, feet, radius, swing.map_or(0.0, |l| l.thickness));
    let actors = |p: Option<&PhysState>, f: &DoorFrame, swing: Option<LeafSwing>| p.is_some_and(|p| p.npcs.values().any(|b| meets(f, swing, b.ch.feet, b.ch.params.radius)));
    let player = here.and_then(|p| p.player.as_ref()).map(|c| (c.feet, c.params.radius));
    let blocked = if player.is_some_and(|(feet, r)| meets(&link.near, s.swing.near, feet, r) || meets(&link.far, s.swing.far, link.map.point(feet), r)) {
        Some("the player stands in the doorway")
    } else if actors(here, &link.near, s.swing.near) || actors(there, &link.far, s.swing.far) {
        Some("an actor stands in the doorway")
    } else {
        None
    };
    if let Some(why) = blocked {
        info!("seamless: doors 0x{:08X} and 0x{:08X} stay open: {why}", link.door, link.partner);
        return;
    }
    crate::doors::set_pair(doors, link.door, link.partner, false);
    if matches!(s.phase, Phase::Opening | Phase::Open) {
        (s.phase, s.since) = (Phase::Ready, now);
    }
    info!("seamless: doors 0x{:08X} and 0x{:08X} close: the player shut them", link.door, link.partner);
}

/// The pair's doors on their clock (module notes): the activated door standing open ends the
/// opening ([`Phase::Open`]); an open pair closes behind the player and is ready again
/// (`away_since`: since when the player has been away from both openings).
pub fn run(
    time: Res<Time>,
    player: Option<Res<Player>>,
    phys: Res<PhysState>,
    staged_phys: Option<Res<StagedPhys>>,
    mut staged: ResMut<Staged>,
    doors: Option<ResMut<Doors>>,
    mut away_since: Local<Option<f32>>,
) {
    let (Some(mut doors), Some(s)) = (doors, staged.0.as_mut()) else {
        *away_since = None;
        return;
    };
    let (now, link) = (time.elapsed_secs(), s.link);
    let heads_open = |id: u32| doors.get(id).is_some_and(|d| d.motion.opens());
    match s.phase {
        Phase::Opening => match doors.get(link.door).map(|d| d.motion) {
            Some(m) if m.is_open() => {
                (s.phase, s.since) = (Phase::Open, now);
                info!("seamless: door 0x{:08X} stands open", link.door);
            }
            Some(m) if m.opens() => {}
            _ => {
                (s.phase, s.since) = (Phase::Ready, now);
                info!("seamless: door 0x{:08X} stopped opening: no crossing", link.door);
            }
        },
        Phase::Open if !heads_open(link.door) => {
            (s.phase, s.since) = (Phase::Ready, now);
            info!("seamless: door 0x{:08X} no longer stands open", link.door);
        }
        Phase::Open | Phase::Loading | Phase::Ready if heads_open(link.door) || heads_open(link.partner) => {
            let Some(eye) = player.as_deref().map(Player::eye) else { return };
            if distance(&link.near, eye) <= CLOSE_AWAY || distance(&link.far, link.map.point(eye)) <= CLOSE_AWAY {
                *away_since = None;
                return;
            }
            let away = now - *away_since.get_or_insert(now);
            let occupied = actor_in_doorway(&phys, &link.near) || staged_phys.as_deref().and_then(|p| p.0.as_deref()).is_some_and(|p| actor_in_doorway(p, &link.far));
            if away >= CLOSE_AFTER && !occupied {
                crate::doors::set_pair(&mut doors, link.door, link.partner, false);
                info!("seamless: doors 0x{:08X} and 0x{:08X} close behind the player", link.door, link.partner);
                *away_since = None;
                if s.phase == Phase::Open {
                    (s.phase, s.since) = (Phase::Ready, now);
                }
            }
        }
        _ => *away_since = None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_collide::{CollisionObject, Motion};
    use fnv_phys::{PhysParams, PreparedRef, RefPose};

    const DOOR: u32 = 0x10;

    /// An opening 90 wide and 200 high at the origin, its front towards +y (so `+u` is -x).
    fn opening() -> DoorFrame {
        DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 45.0, height: 200.0 }
    }

    /// A fixed box of reference `id` centred at `at`.
    fn place_box(world: &mut PhysWorld, id: u32, at: [f32; 3], half: [f32; 3], motion: Motion) {
        let o = CollisionObject {
            node: None,
            node_block: 0,
            node_transform: Iso::IDENTITY,
            body_transform: Iso::IDENTITY,
            motion,
            layer: fnv_phys::layers::STATIC,
            mass: 20.0,
            friction: 0.5,
            restitution: 0.0,
            shape: Shape::Box { half_extents: half }.into(),
            shell: 0.0,
            material: None,
            wind: false,
        };
        let pose = RefPose { form_id: id, position: at, rotation: Iso::IDENTITY.rotation, scale: 1.0 };
        let p = PreparedRef::new(&world.params, &pose, &[o]);
        world.insert_ref(p);
    }

    /// #5771: an open leaf's footprint stands at its hinge's end of the opening, a leaf's width
    /// out on the side it opens to, inside the opening's width and off its floor.
    #[test]
    fn a_leafs_open_footprint_stands_at_its_hinge_on_its_side() {
        let f = opening();
        for (hinge, opens) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            let (shape, at) = open_footprint(&f, hinge, opens, 4.0);
            let mut corners = Vec::new();
            shape.bound_points(&at, &mut |p| corners.push(f.local(p)));
            for [u, n, z] in corners {
                assert!(u * hinge > 45.0 - FOOTPRINT_INSET - 4.0 - 1e-3 && u * hinge < 45.0 - FOOTPRINT_INSET + 1e-3, "{hinge} {opens}: u {u}");
                assert!(n * opens >= FOOTPRINT_INSET - 1e-3 && n * opens <= 90.0 - FOOTPRINT_INSET + 1e-3, "{hinge} {opens}: n {n}");
                assert!((FOOTPRINT_FLOOR - 1e-3..=200.0 - FOOTPRINT_INSET + 1e-3).contains(&z), "{hinge} {opens}: z {z}");
            }
        }
    }

    /// #5771: a pair's leaves hinge on mirrored ends (the near door's `+u` end with its
    /// partner's `-u` end, where the pair's map takes it): the near door's right edge seen from
    /// its front (`+u`) while both open swings there hit nothing fixed in their own worlds,
    /// else its left edge when that side is free, else no swing at all (through the fade).
    /// Walls beside the opening, the door's own collision and moving bodies do not count; a
    /// door with sequences swings too, carrying what turns of it.
    #[test]
    fn a_pair_hinges_on_the_right_unless_its_swing_there_is_blocked() {
        use crate::Location;
        use fnv_sim::refs::LinkKind;
        use fnv_world::doorway::{PairClass, PairTransform};
        const PARTNER: u32 = 0x20;
        // The near opening fronts +y (its `+u` end, the right seen from in front, at -x) and
        // swings to its back (-y); the far one fronts -y in a world of its own (its `+u` end
        // at +x) and swings to its front (-y).
        let (near, far) = (opening(), DoorFrame { n: [0.0, -1.0], ..opening() });
        let link = DoorLink { door: DOOR, partner: PARTNER, kind: LinkKind::ExteriorInterior, class: PairClass::Walk, near, far, map: PairTransform::between(&near, &far), dest: Location { world: 1, interior: Some(2) }, cell: 2, arrival: ([0.0, -60.0, 0.0], 180.0) };
        let walled = |door: u32| {
            let mut world = PhysWorld::new(PhysParams::default());
            place_box(&mut world, 1, [125.0, 0.0, 100.0], [80.0, 8.0, 100.0], Motion::Static);
            place_box(&mut world, 2, [-125.0, 0.0, 100.0], [80.0, 8.0, 100.0], Motion::Static);
            place_box(&mut world, door, [0.0, 0.0, 100.0], [45.0, 2.0, 100.0], Motion::Keyframed);
            world
        };
        let (mut here, mut there) = (walled(DOOR), walled(PARTNER));
        let turned = PartsSwing::Turned(([-8.0, 0.0, 0.0], [8.0, 129.0, 176.0]));
        let leaf = (DoorKind::Leaf, 4.0, None);
        let hinge = |here: &mut PhysWorld, there: &mut PhysWorld| {
            let s = choose_swing(&link, leaf, (DoorKind::Sequenced, 4.0, Some(turned)), here, Some(there))?;
            let (n, f) = (s.near.expect("a leaf swings"), s.far.expect("a door with sequences swings"));
            assert_eq!((n.opens, f.opens, n.hinge), (-1.0, 1.0, -f.hinge), "to the near door's back, the far one's front, mirrored");
            assert_eq!((n.parts, f.parts, f.thickness), (None, Some(turned), 4.0));
            Some(n.hinge)
        };
        assert_eq!(hinge(&mut here, &mut there), Some(1.0), "both free: the right");
        // A crate that can be pushed stands behind the near door's right end: it does not count.
        place_box(&mut here, 3, [-30.0, -50.0, 60.0], [12.0, 12.0, 12.0], Motion::Dynamic);
        assert_eq!(hinge(&mut here, &mut there), Some(1.0), "a moving body");
        // A cabinet in front of the far door's -u end, where its leaf swings with the right
        // one: the pair hinges on the near door's left.
        place_box(&mut there, 4, [-35.0, -60.0, 80.0], [12.0, 12.0, 60.0], Motion::Static);
        assert_eq!(hinge(&mut here, &mut there), Some(-1.0), "the right swing blocked beyond");
        // And one behind the near door's left end: neither side swings.
        place_box(&mut here, 4, [35.0, -60.0, 80.0], [12.0, 12.0, 60.0], Motion::Static);
        assert_eq!(hinge(&mut here, &mut there), None, "both blocked: through the fade");
        // An Instant door does not swing; its partner hinges by the rule alone.
        let s = choose_swing(&link, (DoorKind::Instant, 4.0, None), leaf, &mut here, None).expect("nothing blocks the partner");
        assert_eq!((s.near, s.far.map(|f| (f.hinge, f.opens))), (None, Some((-1.0, 1.0))));
    }

    /// #5771: shutting a pair by hand waits for whoever stands in a doorway itself, where a
    /// leaf stands shut (its capsule reaching the leaf's place); not for someone in front or
    /// behind, beside the opening, or on another floor.
    #[test]
    fn someone_in_the_doorway_keeps_a_pair_from_being_shut_by_hand() {
        let f = opening();
        let thick = 4.0;
        assert!(in_opening(&f, [0.0, 0.0, 0.0], 20.0, thick), "in the opening");
        assert!(in_opening(&f, [30.0, -25.0, 0.0], 20.0, thick), "half through, behind");
        assert!(in_opening(&f, [60.0, 10.0, 0.0], 20.0, thick), "its capsule reaches in from the side");
        assert!(!in_opening(&f, [0.0, 50.0, 0.0], 20.0, thick), "in front: the player who shuts it");
        assert!(!in_opening(&f, [0.0, -50.0, 0.0], 20.0, thick), "behind, clear of the leaf");
        assert!(!in_opening(&f, [70.0, 0.0, 0.0], 20.0, thick), "beside the opening");
        assert!(!in_opening(&f, [0.0, 0.0, 300.0], 20.0, thick), "the floor above");
    }

    /// #5771: E on an open pair shuts both its doors and makes it ready again (one left open
    /// by a crossing, already ready, stays so), unless the player or an actor stands in either
    /// doorway itself: an actor of the staged place in the far doorway holds it open, one of
    /// the current place standing where the far doorway lies in the staged place's own
    /// coordinates does not, nor one beside the far opening.
    #[test]
    fn e_on_an_open_pair_shuts_both_doors_unless_someone_stands_in_a_doorway() {
        use crate::doors::DoorTiming;
        use crate::phys::NpcBody;
        use crate::Location;
        use fnv_phys::CharacterParams;
        use fnv_sim::refs::LinkKind;
        use fnv_world::doorway::{PairClass, PairTransform};
        const PARTNER: u32 = 0x20;
        // The far opening fronts -y 5000 units along x, in a place of its own: the pair's map
        // carries the near doorway onto it.
        let (near, far) = (opening(), DoorFrame { origin: [5000.0, 0.0, 0.0], n: [0.0, -1.0], ..opening() });
        let link = DoorLink { door: DOOR, partner: PARTNER, kind: LinkKind::ExteriorInterior, class: PairClass::Walk, near, far, map: PairTransform::between(&near, &far), dest: Location { world: 1, interior: Some(2) }, cell: 2, arrival: ([5000.0, -60.0, 0.0], 180.0) };
        let leaf = |hinge, opens| Some(LeafSwing { hinge, opens, thickness: 4.0, parts: None });
        let swing = PairSwing { near: leaf(1.0, -1.0), far: leaf(-1.0, 1.0) };
        let open_pair = |phase| {
            let mut doors = Doors::default();
            for d in [DOOR, PARTNER] {
                doors.register_load_door(d, true, DoorTiming::leaf());
            }
            (StagedPlace { link, phase, since: 0.0, away_since: None, swing }, doors)
        };
        let heads_open = |d: &Doors| [DOOR, PARTNER].map(|id| d.get(id).is_some_and(|d| d.motion.opens()));
        // A place's physics with the player's character and an actor's, where given.
        let with = |player: Option<[f32; 3]>, actor: Option<[f32; 3]>| {
            let mut p = PhysState::default();
            p.player = player.map(|feet| p.world.add_character(0, CharacterParams::default(), feet));
            if let Some(feet) = actor {
                let ch = p.world.add_character(7, CharacterParams::default(), feet);
                let standing_height = ch.params.height;
                p.npcs.insert(7, NpcBody { prev_feet: ch.feet, ch, velocity: [0.0; 2], jump: false, sink: 0.0, lift: Default::default(), standing_height, sneak_crouch: false });
            }
            p
        };
        // The player who shuts it stands in front of the near door.
        let front = Some([0.0, 150.0, 0.0]);
        for (here, there, why) in [
            (with(Some([0.0; 3]), None), None, "the player in the doorway"),
            (with(front, Some([10.0, 0.0, 0.0])), None, "an actor in the near doorway"),
            (with(front, None), Some(with(None, Some([5000.0, 0.0, 0.0]))), "an actor in the far doorway"),
        ] {
            let (mut s, mut doors) = open_pair(Phase::Open);
            close_by_hand(&mut s, &mut doors, Some(&here), there.as_ref(), 3.0);
            assert_eq!(heads_open(&doors), [true; 2], "{why}: both stay open");
            assert_eq!((s.phase, s.since), (Phase::Open, 0.0), "{why}");
        }
        let here = with(front, Some([5000.0, 0.0, 0.0]));
        let there = with(None, Some([5200.0, 0.0, 0.0]));
        for phase in [Phase::Opening, Phase::Open] {
            let (mut s, mut doors) = open_pair(phase);
            close_by_hand(&mut s, &mut doors, Some(&here), Some(&there), 3.0);
            assert_eq!(heads_open(&doors), [false; 2], "{phase:?}: both doors close");
            assert_eq!((s.phase, s.since), (Phase::Ready, 3.0), "{phase:?}: ready again");
        }
        // Left open by a crossing (ready, its doors open): they close, it stays ready.
        let (mut s, mut doors) = open_pair(Phase::Ready);
        close_by_hand(&mut s, &mut doors, Some(&here), None, 3.0);
        assert_eq!(heads_open(&doors), [false; 2]);
        assert_eq!((s.phase, s.since), (Phase::Ready, 0.0));
    }

    /// #5771: an actor holds a pair open while it stands in the opening or within a leaf's
    /// sweep of it, on either side; not beside the wall, far in front, or on another floor.
    #[test]
    fn an_actor_in_the_doorway_holds_the_pair_open() {
        let f = opening();
        assert!(in_doorway(&f, [0.0, 0.0, 0.0], 20.0));
        assert!(in_doorway(&f, [10.0, -100.0, 0.0], 20.0), "behind, within the sweep");
        assert!(in_doorway(&f, [-60.0, 80.0, -20.0], 20.0), "its capsule reaches in");
        assert!(!in_doorway(&f, [0.0, 200.0, 0.0], 20.0), "far in front");
        assert!(!in_doorway(&f, [100.0, 0.0, 0.0], 20.0), "beside the opening");
        assert!(!in_doorway(&f, [0.0, 0.0, 300.0], 20.0), "the floor above");
        assert!(!in_doorway(&f, [0.0, 0.0, -100.0], 20.0), "the floor below");
    }
}
