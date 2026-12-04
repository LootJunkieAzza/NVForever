//! Seamless doors: a Walk pair opens and closes together (#5771, docs/design/seamless-doors.md).
//!
//! A ready Walk pair activated (`activate.rs`, [`Staged::begin_opening`]) opens both its doors
//! on their clock (`crate::doors::Doors`): a door with Open and Close sequences plays them, a
//! single leaf swings about a vertical edge ([`LeafSwing`], chosen when the pair became ready:
//! [`choose_swing`]). Once the activated door stands open ([`Phase::Open`]) the crossing goes
//! through behind the fade (`fade::run`), until the player walks through (phase 5).
//!
//! - A leaf hinges on the end of its opening whose open footprint ([`open_footprint`]: the
//!   leaf turned a quarter turn to the side it opens to) overlaps nothing fixed in its own
//!   place's physics world ([`free_hinge`]); both ends free, or neither: the `+u` end. The door
//!   in the current place opens to its back, behind the doorway; its partner to its front, into
//!   the room beyond.
//! - An open pair closes once the player has been further than [`CLOSE_AWAY`] from both
//!   openings for [`CLOSE_AFTER`] seconds with no actor in either doorway ([`in_doorway`]), and
//!   as soon as its staged place is released or another door's takes its place
//!   (`super::release`).
//! - The activated door no longer heading open while its pair opens (a script shut it) calls
//!   the crossing off: the pair is ready again.
//!
//! Every rule and constant here is NVForever's own [design, #5771].

use super::stage::distance;
use super::{DoorLink, LeafSwing, PairSwing, Phase, Staged};
use crate::doors::Doors;
use crate::phys::{PhysState, StagedPhys};
use crate::player::Player;
use crate::PlaySet;
use bevy::prelude::*;
use fnv_collide::{Iso, Shape};
use fnv_phys::{Filter, Key, PhysWorld};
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
/// its top ([`in_doorway`], game units) [design, #5771].
pub const DOORWAY_BELOW: f32 = 32.0;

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

/// The end of opening `f` (door `door`'s, in `world`) that its leaf hinges on when it opens
/// to the `opens` side: the `+u` end (+1) unless only the `-u` end's open footprint
/// ([`open_footprint`]) overlaps nothing fixed (the door itself, actors, moving bodies, the
/// landscape and what a character walks through left out).
pub fn free_hinge(world: &mut PhysWorld, door: u32, f: &DoorFrame, thickness: f32, opens: f32) -> f32 {
    let filter = Filter { exclude: vec![Key::Ref(door)], no_terrain: true, no_dynamic: true, no_actors: true, exclude_layers: fnv_phys::layers::character_ignores() };
    let q = world.queries_no_hitvol();
    let free = |hinge: f32| {
        let (shape, at) = open_footprint(f, hinge, opens, thickness);
        q.overlap(&shape, &at, &filter).is_ok_and(|hits| hits.is_empty())
    };
    if free(1.0) || !free(-1.0) {
        1.0
    } else {
        -1.0
    }
}

/// The swings of a Walk pair whose doors are of kinds `near` and `far`, each with its leaf's
/// thickness (`DoorInputs::thickness`): a Leaf hinged by [`free_hinge`] in its own place's
/// world, the near door (in `here`) opening to its back, the far one (in `there`) to its
/// front; `None` for a door that plays its own sequences.
pub fn choose_swing(link: &DoorLink, near: (DoorKind, f32), far: (DoorKind, f32), here: &mut PhysWorld, there: Option<&mut PhysWorld>) -> PairSwing {
    PairSwing { near: leaf(near.0, Some(here), link.door, &link.near, near.1, -1.0), far: leaf(far.0, there, link.partner, &link.far, far.1, 1.0) }
}

/// [`choose_swing`] for one door.
fn leaf(kind: DoorKind, world: Option<&mut PhysWorld>, door: u32, f: &DoorFrame, thickness: f32, opens: f32) -> Option<LeafSwing> {
    (kind == DoorKind::Leaf).then(|| LeafSwing { hinge: world.map_or(1.0, |w| free_hinge(w, door, f, thickness, opens)), opens })
}

/// Whether an actor's character, feet at `feet` and `radius` wide, stands in opening `f`'s
/// doorway: within the opening's width and a leaf's sweep (its width) before or behind it,
/// from [`DOORWAY_BELOW`] under its bottom to its top.
pub fn in_doorway(f: &DoorFrame, feet: [f32; 3], radius: f32) -> bool {
    let [u, n, z] = f.local(feet);
    u.abs() <= f.half_width + radius && n.abs() <= 2.0 * f.half_width + radius && (-DOORWAY_BELOW..=f.height).contains(&z)
}

/// Whether an actor's character of `phys`'s world stands in opening `f`'s doorway.
fn actor_in_doorway(phys: &PhysState, f: &DoorFrame) -> bool {
    phys.npcs.values().any(|b| in_doorway(f, b.ch.feet, b.ch.params.radius))
}

/// The pair's doors on their clock (module notes): the activated door standing open ends the
/// opening ([`Phase::Open`]); an open pair closes behind the player (`away_since`: since when
/// the player has been away from both openings).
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
        Phase::Loading | Phase::Ready if heads_open(link.door) || heads_open(link.partner) => {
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

    /// #5771: a leaf hinges on the end whose open footprint hits nothing fixed: the `+u` end
    /// when both are free or neither is; the walls beside the opening, the door's own
    /// collision and moving bodies do not count.
    #[test]
    fn a_leaf_hinges_where_its_open_swing_hits_nothing() {
        let f = opening();
        let mut world = PhysWorld::new(PhysParams::default());
        // The wall the opening is cut in, and the door's own leaf.
        place_box(&mut world, 1, [125.0, 0.0, 100.0], [80.0, 8.0, 100.0], Motion::Static);
        place_box(&mut world, 2, [-125.0, 0.0, 100.0], [80.0, 8.0, 100.0], Motion::Static);
        place_box(&mut world, DOOR, [0.0, 0.0, 100.0], [45.0, 2.0, 100.0], Motion::Keyframed);
        assert_eq!(free_hinge(&mut world, DOOR, &f, 4.0, -1.0), 1.0, "both free");
        // A crate that can be pushed stands behind the +u end (x < 0): it does not count.
        place_box(&mut world, 3, [-30.0, -50.0, 60.0], [12.0, 12.0, 12.0], Motion::Dynamic);
        assert_eq!(free_hinge(&mut world, DOOR, &f, 4.0, -1.0), 1.0, "a moving body");
        // A cabinet behind the +u end: the leaf hinges on the -u end.
        place_box(&mut world, 4, [-35.0, -60.0, 80.0], [12.0, 12.0, 60.0], Motion::Static);
        assert_eq!(free_hinge(&mut world, DOOR, &f, 4.0, -1.0), -1.0, "the +u end is blocked");
        assert_eq!(free_hinge(&mut world, DOOR, &f, 4.0, 1.0), 1.0, "nothing in front");
        // Another behind the -u end: neither is free.
        place_box(&mut world, 5, [35.0, -60.0, 80.0], [12.0, 12.0, 60.0], Motion::Static);
        assert_eq!(free_hinge(&mut world, DOOR, &f, 4.0, -1.0), 1.0, "both blocked");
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
