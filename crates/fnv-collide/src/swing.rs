//! The generated swing of a seamless door's single leaf (a door whose model has no
//! sequences, `fnv_world::doorway::DoorKind::Leaf`): the vertical edge it turns about, which
//! way, and how far it has turned, read from its open/close clock ([`DoorMotion`]). The
//! renderer turns the leaf's drawing by it (nvforever `doors::pose_leaves`) and the physics
//! its collision, so both follow the one clock (docs/design/seamless-doors.md, #5771): in
//! the model's space, `base · T(hinge) · Rz(swing_angle · leaf_turn) · T(-hinge)`.
//!
//! NVForever's own design [design, #5771]: the original game shows a loading screen at
//! every load door, and such a door's model has no motion of its own.

use crate::anim::{DoorMotion, DoorPhase};
use std::f32::consts::FRAC_PI_2;

/// How far a leaf has swung open, radians: 0 closed, a quarter turn open, eased in and out
/// over the swing (smoothstep of the time through it, `end` seconds each way: the timing the
/// leaf's [`DoorMotion`] was made with). Which way it turns is [`leaf_turn`]'s. A leaf told
/// to turn back mid-swing turns back from where it is: [`DoorMotion::set_open`] keeps the
/// same fraction from the end, and the ease is symmetric. A swing of no length (`end` not
/// positive or not finite) is at its end at once [design, #5771].
pub fn swing_angle(motion: &DoorMotion, end: f32) -> f32 {
    let through = if end.is_finite() && end > 0.0 { (motion.time / end).clamp(0.0, 1.0) } else { 1.0 };
    let open = match motion.phase {
        DoorPhase::Closed => 0.0,
        DoorPhase::Open => 1.0,
        DoorPhase::Opening => smoothstep(through),
        DoorPhase::Closing => 1.0 - smoothstep(through),
    };
    FRAC_PI_2 * open
}

/// 0 at 0, 1 at 1, flat at both ends.
fn smoothstep(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

/// The two vertical lines a leaf can turn about, in its model's space: the ends of its
/// bounds' (OBND, min and max) width axis, the longer horizontal one, at the middle of the
/// thin one and the bottom of the bounds (as `fnv_world::doorway::door_frame` reads the
/// bounds: the thin axis is the leaf's normal). `[the -u end, the +u end]`, `u_model` being
/// the door frame's width axis `u` turned into the model's space [design, #5771].
pub fn leaf_hinges(bounds: ([f32; 3], [f32; 3]), u_model: [f32; 3]) -> [[f32; 3]; 2] {
    let (min, max) = bounds;
    let mid = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5, min[2]];
    // The width axis: y when x is the thin one.
    let w = usize::from(max[0] - min[0] <= max[1] - min[1]);
    let half = (max[w] - min[w]) * 0.5 * if u_model[w] < 0.0 { -1.0 } else { 1.0 };
    let (mut minus, mut plus) = (mid, mid);
    minus[w] -= half;
    plus[w] += half;
    [minus, plus]
}

/// The vertical line a leaf turns about, as a door hung in its jamb does: the `hinge` end of
/// its bounds' width axis ([`leaf_hinges`]: +1 the `+u` end) on the face towards the side it
/// opens to (`opens`: +1 its front), `u_model` and `n_model` being the door frame's width axis
/// and front normal turned into the model's space. Open, the leaf stands wholly on that side,
/// beyond the face it turned about, its back along the opening's edge: none of it reaches into
/// the jamb or the wall beside the opening, nor back across the opening's plane (it narrows
/// the opening by its thickness on the hinge side, as a real door does). Turned about the
/// other face, it stood in the jamb and through the frame's trim, half its thickness proud of
/// the wall on the side it came from (#5771, the owner's "it sticks out of the wall")
/// [design, #5771].
pub fn flush_hinge(bounds: ([f32; 3], [f32; 3]), u_model: [f32; 3], n_model: [f32; 3], hinge: f32, opens: f32) -> [f32; 3] {
    let (min, max) = bounds;
    let mut p = leaf_hinges(bounds, u_model)[usize::from(hinge > 0.0)];
    // The thin axis: x unless y is the thinner one (as `leaf_hinges` reads the bounds).
    let thin = usize::from(max[0] - min[0] > max[1] - min[1]);
    p[thin] += opens * (max[thin] - min[thin]) * 0.5 * if n_model[thin] < 0.0 { -1.0 } else { 1.0 };
    p
}

/// Which way a leaf turns about its model's up axis (+1 counter-clockwise seen from above,
/// -1 clockwise) when it hinges on the `hinge` end of its frame's width axis (+1 the `+u`
/// end, -1 the `-u` end) and opens to the `opens` side (+1 its front `+n`, -1 its back `-n`):
/// its free edge, across the opening from the hinge, ends a leaf's width out on that side
/// [design, #5771]. (`u` is `n` turned a quarter turn counter-clockwise, so a counter-clockwise
/// quarter turn takes `-u` to `+n`.)
pub fn leaf_turn(hinge: f32, opens: f32) -> f32 {
    hinge * opens
}

/// [design, #5771] The pivot and turn of one leaf of a double door (`fnv_world::doorway::
/// DoorKind::Double`) whose two leaves together span `bounds` (model space, min and max): the
/// leaf on the `side` (-1 / +1) of their middle along their width axis (the longer horizontal
/// one, `fnv_world::doorway::side_of`) hinges on its outer end, the end of `bounds` on that
/// side, and opens to `opens` as a single leaf does ([`flush_hinge`], [`leaf_turn`]): the two
/// turn opposite ways and stand open on either side of the opening.
pub fn half_swing(bounds: ([f32; 3], [f32; 3]), u_model: [f32; 3], n_model: [f32; 3], side: f32, opens: f32) -> ([f32; 3], f32) {
    let (mut lo, mut hi) = bounds;
    let w = usize::from(hi[0] - lo[0] <= hi[1] - lo[1]);
    let mid = (lo[w] + hi[w]) * 0.5;
    if side < 0.0 {
        hi[w] = mid;
    } else {
        lo[w] = mid;
    }
    // The outer end in the frame's terms: +1 when it lies towards `+u`.
    let hinge = if (side < 0.0) == (u_model[w] < 0.0) { 1.0 } else { -1.0 };
    (flush_hinge((lo, hi), u_model, n_model, hinge, opens), leaf_turn(hinge, opens))
}

#[cfg(test)]
mod tests {
    use super::*;

    const END: f32 = 1.0;

    /// #5771: closed is 0 and open a quarter turn; opening rises from 0 to the quarter turn
    /// without ever going back, closing falls back to 0 the same way, and a leaf turned back
    /// mid-swing starts back from the angle it had.
    #[test]
    fn a_leaf_swings_a_quarter_turn_steadily_both_ways() {
        let mut m = DoorMotion::new(false, END, END);
        assert_eq!(swing_angle(&m, END), 0.0);
        assert!(m.set_open(true));
        assert_eq!(swing_angle(&m, END), 0.0, "opening starts closed");
        let mut last = 0.0;
        for _ in 0..25 {
            m.update(0.05);
            let a = swing_angle(&m, END);
            assert!(a >= last && a <= FRAC_PI_2, "{a} after {last}");
            last = a;
        }
        assert!(m.is_open());
        assert_eq!(swing_angle(&m, END), FRAC_PI_2);
        assert!(m.set_open(false));
        assert_eq!(swing_angle(&m, END), FRAC_PI_2, "closing starts open");
        for _ in 0..25 {
            m.update(0.05);
            let a = swing_angle(&m, END);
            assert!(a <= last && a >= 0.0, "{a} after {last}");
            last = a;
        }
        assert!(m.closed());
        assert_eq!(swing_angle(&m, END), 0.0);
        // Turned back a third of the way open.
        m.set_open(true);
        m.update(END / 3.0);
        let before = swing_angle(&m, END);
        assert!(before > 0.0 && before < FRAC_PI_2);
        m.set_open(false);
        assert!((swing_angle(&m, END) - before).abs() < 1e-5, "{} vs {before}", swing_angle(&m, END));
        // A swing of no length is at its end.
        let snap = DoorMotion { phase: DoorPhase::Opening, time: 0.0, open_end: END, close_end: END };
        assert_eq!(swing_angle(&snap, 0.0), FRAC_PI_2);
    }

    /// #5771: a leaf 90 wide and 10 thin along x hinges at its y ends, the `+u` one on the
    /// side `u` points to; turned a quarter turn by `leaf_turn`, the free edge goes from
    /// across the opening to a width out on the side it opens to, for every hinge and side.
    #[test]
    fn the_free_edge_ends_out_on_the_side_the_leaf_opens_to() {
        let bounds = ([-5.0, -45.0, 0.0], [5.0, 45.0, 200.0]);
        assert_eq!(leaf_hinges(bounds, [0.0, 1.0, 0.0]), [[0.0, -45.0, 0.0], [0.0, 45.0, 0.0]]);
        assert_eq!(leaf_hinges(bounds, [0.0, -1.0, 0.0]), [[0.0, 45.0, 0.0], [0.0, -45.0, 0.0]]);
        let turned = ([-45.0, -5.0, 0.0], [45.0, 5.0, 200.0]);
        assert_eq!(leaf_hinges(turned, [-1.0, 0.0, 0.0]), [[45.0, 0.0, 0.0], [-45.0, 0.0, 0.0]]);
        // The frame: n = +x (the thin axis), u = n turned a quarter turn = +y.
        let (n, u) = ([1.0f32, 0.0], [0.0f32, 1.0]);
        let ends = leaf_hinges(bounds, [u[0], u[1], 0.0]);
        for hinge in [1.0f32, -1.0] {
            for opens in [1.0f32, -1.0] {
                let h = ends[usize::from(hinge > 0.0)];
                let free = ends[usize::from(hinge < 0.0)];
                let (s, c) = (FRAC_PI_2 * leaf_turn(hinge, opens)).sin_cos();
                let d = [free[0] - h[0], free[1] - h[1]];
                let to = [c * d[0] - s * d[1], s * d[0] + c * d[1]];
                // A width out along the side it opens to, nothing along the opening.
                let (along_n, along_u) = (to[0] * n[0] + to[1] * n[1], to[0] * u[0] + to[1] * u[1]);
                assert!((along_n - 90.0 * opens).abs() < 1e-3 && along_u.abs() < 1e-3, "hinge {hinge} opens {opens}: {to:?}");
            }
        }
    }

    /// #5771: a leaf turned a quarter turn about its flush hinge stands on the side it opens
    /// to, wholly beyond its closed face, its back along the opening's edge on the hinge side:
    /// none of it beyond the opening's side (in the jamb, through the frame's trim) nor back
    /// across the opening's plane, for every hinge and side.
    #[test]
    fn a_leaf_turned_on_its_flush_hinge_stays_out_of_its_jamb_and_wall() {
        // 90 wide along y, 10 thin along x; the frame: n = +x, u = +y (or both turned round).
        let bounds = ([-5.0, -45.0, 0.0], [5.0, 45.0, 200.0]);
        for flip in [1.0f32, -1.0] {
            let (n, u) = ([flip, 0.0], [0.0, flip]);
            for hinge in [1.0f32, -1.0] {
                for opens in [1.0f32, -1.0] {
                    let p = flush_hinge(bounds, [u[0], u[1], 0.0], [n[0], n[1], 0.0], hinge, opens);
                    let (s, c) = (FRAC_PI_2 * leaf_turn(hinge, opens)).sin_cos();
                    for corner in [[-5.0, -45.0], [-5.0, 45.0], [5.0, -45.0], [5.0, 45.0]] {
                        let d = [corner[0] - p[0], corner[1] - p[1]];
                        let to = [p[0] + c * d[0] - s * d[1], p[1] + s * d[0] + c * d[1]];
                        let (along_n, along_u) = (to[0] * n[0] + to[1] * n[1], to[0] * u[0] + to[1] * u[1]);
                        let at = format!("flip {flip} hinge {hinge} opens {opens}: {to:?}");
                        assert!(along_u * hinge >= 35.0 - 1e-3 && along_u * hinge <= 45.0 + 1e-3, "{at}: in its jamb, or across the opening");
                        assert!(along_n * opens >= 5.0 - 1e-3 && along_n * opens <= 95.0 + 1e-3, "{at}: back across its closed face");
                    }
                }
            }
        }
    }

    /// #5771: a double door's two leaves hinge on mirrored outer ends and turn opposite ways:
    /// each, a quarter turn open, stands on the side it opens to at its own end of the
    /// opening, clear of its jamb and of the opening's plane, the opening between them free,
    /// for either way the frame's width axis points and either side it opens to.
    #[test]
    fn a_double_doors_leaves_open_each_about_its_outer_end() {
        // Two leaves 108 wide each along y, 6 thin along x, meeting at y 0.
        let bounds = ([-3.0, -108.0, 0.0], [3.0, 108.0, 175.0]);
        for flip in [1.0f32, -1.0] {
            let (n, u) = ([flip, 0.0], [0.0, flip]);
            for opens in [1.0f32, -1.0] {
                let mut turns = Vec::new();
                for side in [-1.0f32, 1.0] {
                    let (p, turn) = half_swing(bounds, [u[0], u[1], 0.0], [n[0], n[1], 0.0], side, opens);
                    turns.push(turn);
                    assert!((p[1] - side * 108.0).abs() < 1e-3, "flip {flip} side {side}: pivot {p:?} not at its outer end");
                    // That end in the frame's width axis.
                    let end = (side * flip).signum();
                    let (s, c) = (FRAC_PI_2 * turn).sin_cos();
                    for corner in [[-3.0, 0.0], [3.0, 0.0], [-3.0, side * 108.0], [3.0, side * 108.0]] {
                        let d = [corner[0] - p[0], corner[1] - p[1]];
                        let to = [p[0] + c * d[0] - s * d[1], p[1] + s * d[0] + c * d[1]];
                        let (along_n, along_u) = (to[0] * n[0] + to[1] * n[1], to[0] * u[0] + to[1] * u[1]);
                        let at = format!("flip {flip} side {side} opens {opens}: {to:?}");
                        assert!(along_u * end >= 108.0 - 6.0 - 1e-3 && along_u * end <= 108.0 + 1e-3, "{at}: in its jamb, or across the opening");
                        assert!(along_n * opens >= 3.0 - 1e-3 && along_n * opens <= 111.0 + 1e-3, "{at}: back across its closed face");
                    }
                }
                assert_eq!(turns[0], -turns[1], "flip {flip} opens {opens}: the leaves turn opposite ways");
            }
        }
    }
}
