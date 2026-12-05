//! Rule 4 of the seamless doors' placed view (docs/design/seamless-doors.md "Placed view",
//! #5771): light crosses an open doorway for real, by the Rust twin of bevy_pbr's
//! `nvf_lit_through` (places.rs `lit_through`). A lamp, the player's light and the outdoor sun of
//! one place reach the other place's surfaces only along a straight line through the lit gap
//! between the leaves; an interior's own directional light (its XCLL light) never leaves its
//! room. Each light keeps lighting its own place as before.

use crate::places::{lighting_place, lit_gap, lit_through, Leaves, Mask, MaskPhase, Opening};
use bevy::math::{Vec3, Vec4};
use fnv_world::doorway::DoorFrame;

/// The street (slot A, the exterior: its sun and moon cross the doorway) and the room (slot B).
const STREET: u32 = 1;
const ROOM: u32 = 2;

/// Door A at the game origin, 90 wide and 210 high, its front towards game +y.
fn opening() -> Opening {
    Opening::of(&DoorFrame { origin: [0.0, 0.0, 0.0], n: [0.0, 1.0], half_width: 45.0, height: 210.0 })
}

/// The draw-space point `a` along the opening's width, `u` above its sill and `d` in front of
/// its plane (behind it when negative).
fn at(a: f32, u: f32, d: f32) -> Vec3 {
    let o = opening();
    o.origin + o.across * a + o.up() * u + o.n * d
}

/// Towards a directional light that shines through the doorway from the side `side` of its
/// plane (+1 in front, -1 behind), `degrees` above the level.
fn shining_from(side: f32, degrees: f32) -> Vec3 {
    let o = opening();
    let (s, c) = degrees.to_radians().sin_cos();
    (o.n * (side * c) + o.up() * s).normalize()
}

/// The rows of a view showing the staged place: `current` in front of the doorway, `staged`
/// behind it, the pair's leaves (hinged on the doorway's +across end) turned `open` of their
/// quarter turn; the street's directional lights are the ones that cross.
fn rows(current: u32, staged: u32, open: f32) -> [Vec4; 5] {
    let o = opening();
    Mask { opening: o, current, staged, phase: MaskPhase::Shown, e_staged: false, gap: lit_gap(&o, Leaves::Hinged(1.0), open), sun: STREET }.rows()
}

/// A lamp in the room lights the porch only along lines through the open doorway: the floor
/// out from the door, not the porch beside it behind the wall, whichever of the two is the
/// current place (the room behind the doorway with the street current, in front with the room
/// current); it lights its own room everywhere. The player's light (no place code: the current
/// place's) crosses the same way.
#[test]
fn a_lamp_inside_lights_the_porch_through_the_gap_and_not_through_the_wall() {
    // (current, staged, the porch's side of the doorway's plane: +1 in front, -1 behind)
    for (current, staged, porch) in [(STREET, ROOM, 1.0), (ROOM, STREET, -1.0)] {
        let r = rows(current, staged, 1.0);
        let lamp = at(0.0, 150.0, -200.0 * porch);
        let porch_floor = |a: f32, d: f32| at(a, 0.0, d * porch);
        let case = format!("current {current}");
        // The line from the lamp meets the doorway's plane in the doorway.
        assert_eq!(lit_through(&r, ROOM, lamp, false, porch_floor(0.0, 150.0), STREET), 1.0, "{case}: the porch before the door");
        assert_eq!(lit_through(&r, ROOM, lamp, false, porch_floor(20.0, 400.0), STREET), 1.0, "{case}: farther out, a little aside");
        // It meets the plane in the wall.
        for (a, d) in [(300.0, 100.0), (-300.0, 100.0), (120.0, 60.0)] {
            assert_eq!(lit_through(&r, ROOM, lamp, false, porch_floor(a, d), STREET), 0.0, "{case}: the porch {a} aside, {d} out");
        }
        // Its own room, behind the wall too.
        assert_eq!(lit_through(&r, ROOM, lamp, false, at(300.0, 0.0, -100.0 * porch), ROOM), 1.0, "{case}: its own room");
    }
    // The player's flashlight outside, the street current: the room's floor through the
    // doorway, not through the wall.
    let r = rows(STREET, ROOM, 1.0);
    let flashlight = at(10.0, 140.0, 60.0);
    assert_eq!(lit_through(&r, 0, flashlight, false, at(0.0, 0.0, -120.0), ROOM), 1.0, "aimed through the doorway");
    assert_eq!(lit_through(&r, 0, flashlight, false, at(250.0, 0.0, -120.0), ROOM), 0.0, "aimed at the wall");
}

/// A lamp of the staged room that stands beyond door B (its far side, which the placement puts
/// in front of door A, among the street) lights nothing of the street, wherever it lies.
#[test]
fn a_staged_lamp_on_door_b_s_far_side_lights_nothing() {
    let r = rows(STREET, ROOM, 1.0);
    for lamp in [at(0.0, 150.0, 80.0), at(30.0, 100.0, 5.0), at(-200.0, 150.0, 300.0)] {
        for a in [-300.0, -20.0, 0.0, 20.0, 300.0] {
            for u in [0.0, 100.0, 250.0] {
                for d in [-400.0, -50.0, -1.0, 1.0, 50.0, 400.0] {
                    assert_eq!(lit_through(&r, ROOM, lamp, false, at(a, u, d), STREET), 0.0, "{lamp:?} to ({a}, {u}, {d})");
                }
            }
        }
    }
}

/// The street's sun lights the room's floor only where the ray from the floor towards the sun
/// passes the lit gap: the patch inside the door, not the floor beside it behind the wall nor
/// the floor so deep in that the ray meets the wall over the door; with the leaves half turned,
/// not where the ray passes the leaves' half of the doorway.
#[test]
fn the_sun_outside_lights_the_floor_inside_only_where_its_ray_passes_the_gap() {
    let sun = shining_from(1.0, 30.0);
    let open = rows(STREET, ROOM, 1.0);
    let floor = |a: f32, d: f32| at(a, 0.0, -d);
    assert_eq!(lit_through(&open, STREET, sun, true, floor(0.0, 100.0), ROOM), 1.0, "just inside the door");
    assert_eq!(lit_through(&open, STREET, sun, true, floor(30.0, 300.0), ROOM), 1.0, "farther in, under the lintel's line");
    assert_eq!(lit_through(&open, STREET, sun, true, floor(150.0, 100.0), ROOM), 0.0, "beside the door, behind the wall");
    assert_eq!(lit_through(&open, STREET, sun, true, floor(0.0, 500.0), ROOM), 0.0, "so deep in that the ray meets the wall over the door");
    assert_eq!(lit_through(&open, STREET, sun, true, at(300.0, 0.0, 100.0), STREET), 1.0, "its own street");
    // The leaves half turned on the +across hinge: the gap is the doorway's other end.
    let half = rows(STREET, ROOM, 0.5);
    assert_eq!(lit_through(&half, STREET, sun, true, floor(-30.0, 100.0), ROOM), 1.0, "through the gap");
    assert_eq!(lit_through(&half, STREET, sun, true, floor(35.0, 100.0), ROOM), 0.0, "where the leaves stand");
}

/// Both doors shut leave no gap: no lamp, no sun and no light of the player's reaches the other
/// place; each still lights its own.
#[test]
fn shut_doors_pass_nothing() {
    let shut = rows(STREET, ROOM, 0.0);
    let lamp = at(0.0, 150.0, -200.0);
    let sun = shining_from(1.0, 30.0);
    for a in [-30.0, 0.0, 30.0] {
        for d in [50.0, 150.0, 400.0] {
            assert_eq!(lit_through(&shut, ROOM, lamp, false, at(a, 0.0, d), STREET), 0.0, "the room's lamp onto the porch at ({a}, {d})");
            assert_eq!(lit_through(&shut, STREET, sun, true, at(a, 0.0, -d), ROOM), 0.0, "the sun onto the room's floor at ({a}, {d})");
            assert_eq!(lit_through(&shut, 0, at(a, 140.0, d), false, at(a, 0.0, -d), ROOM), 0.0, "the player's light at ({a}, {d})");
        }
    }
    assert_eq!(lit_through(&shut, ROOM, lamp, false, at(0.0, 0.0, -100.0), ROOM), 1.0, "its own room");
    assert_eq!(lit_through(&shut, STREET, sun, true, at(0.0, 0.0, 100.0), STREET), 1.0, "its own street");
}

/// An interior's directional light (its XCLL light, the stand-in for the room's general light)
/// lights its own room only: shining out through the open doorway, from low or high, it reaches
/// nothing of the street, whether the room is the current place or the staged one, while the
/// street's sun shining in does cross.
#[test]
fn an_interior_s_xcll_light_never_crosses() {
    // (current, staged, the street's side of the doorway's plane: +1 in front, -1 behind)
    for (current, staged, street) in [(STREET, ROOM, 1.0), (ROOM, STREET, -1.0)] {
        let r = rows(current, staged, 1.0);
        let case = format!("current {current}");
        for degrees in [10.0, 30.0, 60.0] {
            let xcll = shining_from(-street, degrees);
            for d in [30.0, 100.0, 300.0] {
                assert_eq!(lit_through(&r, ROOM, xcll, true, at(0.0, 0.0, street * d), STREET), 0.0, "{case}: {degrees} degrees, the street {d} out");
            }
            assert_eq!(lit_through(&r, ROOM, xcll, true, at(200.0, 0.0, -street * 100.0), ROOM), 1.0, "{case}: its own room");
        }
        let sun = shining_from(street, 30.0);
        assert_eq!(lit_through(&r, STREET, sun, true, at(0.0, 0.0, -street * 100.0), ROOM), 1.0, "{case}: the street's sun through the doorway");
    }
}

/// What has no place of its own (code 0: the player's body and arms, what is drawn whole across
/// the doorway) is lit as the place it is seen in while the doorway shows: an arm reaching
/// through the doorway takes the room's light past the doorway's plane and the street's short of
/// it; a body beside the building, behind the plane's line but seen past the wall, keeps the
/// street's; a door leaf swung in behind the plane is lit by the room before the crossing as
/// after it (the crossing turns the plane and the roles round); with the eye past the plane
/// before the crossing the arm by the eye is the room's and the street seen back through the
/// doorway the street's. With the doorway not showing (off, warming) it stays code 0, the
/// current place's.
#[test]
fn what_has_no_place_is_lit_as_the_place_it_is_seen_in() {
    let o = opening();
    let mask = |current, staged, phase, e_staged| Mask { opening: o, current, staged, phase, e_staged, gap: lit_gap(&o, Leaves::Hinged(1.0), 1.0), sun: STREET }.rows();
    let street = mask(STREET, ROOM, MaskPhase::Shown, false);
    let eye = at(0.0, 160.0, 40.0);
    let hand = at(10.0, 120.0, -20.0);
    assert_eq!(lighting_place(&street, eye, hand, 0), ROOM, "the hand past the plane");
    assert_eq!(lighting_place(&street, eye, at(10.0, 125.0, 15.0), 0), STREET, "the forearm short of it");
    // So the room's lamp lights the hand as it lights the room, and the street's sun only along
    // its ray through the gap.
    assert_eq!(lit_through(&street, ROOM, at(0.0, 150.0, -200.0), false, hand, ROOM), 1.0, "the room's lamp");
    assert_eq!(lit_through(&street, STREET, shining_from(1.0, 30.0), true, hand, ROOM), 1.0, "the street's sun through the gap");
    assert_eq!(lighting_place(&street, at(300.0, 160.0, 200.0), at(300.0, 100.0, -30.0), 0), STREET, "a body beside the building");
    // The leaf swung in behind the plane: before the crossing (the street current, the eye
    // outside) and after it (the room current, in front of the plane turned round, the eye in).
    let leaf = |street_side: f32| at(40.0, 100.0, -60.0 * street_side);
    assert_eq!(lighting_place(&street, at(0.0, 160.0, 150.0), leaf(1.0), 0), ROOM, "the leaf before the crossing");
    assert_eq!(lighting_place(&mask(ROOM, STREET, MaskPhase::Shown, false), at(0.0, 160.0, 30.0), leaf(-1.0), 0), ROOM, "the leaf after it");
    // The eye past the plane before the crossing (E the staged room).
    let inside = mask(STREET, ROOM, MaskPhase::Shown, true);
    let eye_in = at(0.0, 160.0, -30.0);
    assert_eq!(lighting_place(&inside, eye_in, at(5.0, 130.0, -45.0), 0), ROOM, "the arm by the eye");
    assert_eq!(lighting_place(&inside, eye_in, at(0.0, 100.0, 120.0), 0), STREET, "a body outside seen back through the doorway");
    // A place's own code is its own; with the doorway not showing code 0 stays the current place's.
    assert_eq!(lighting_place(&street, eye, hand, STREET), STREET);
    for phase in [MaskPhase::Off, MaskPhase::Warming] {
        assert_eq!(lighting_place(&mask(STREET, ROOM, phase, false), eye, hand, 0), 0, "{phase:?}");
    }
}
