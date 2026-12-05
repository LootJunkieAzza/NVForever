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

/// The vertical line a leaf turns about so that, open, it stands wholly beside its opening,
/// none of its thickness in the way (a door hung in its jamb): the `hinge` end of its bounds'
/// width axis ([`leaf_hinges`]: +1 the `+u` end) on the face away from the side it opens to
/// (`opens`: +1 its front), `u_model` and `n_model` being the door frame's width axis and
/// front normal turned into the model's space [design, #5771].
pub fn flush_hinge(bounds: ([f32; 3], [f32; 3]), u_model: [f32; 3], n_model: [f32; 3], hinge: f32, opens: f32) -> [f32; 3] {
    let (min, max) = bounds;
    let mut p = leaf_hinges(bounds, u_model)[usize::from(hinge > 0.0)];
    // The thin axis: x unless y is the thinner one (as `leaf_hinges` reads the bounds).
    let thin = usize::from(max[0] - min[0] > max[1] - min[1]);
    p[thin] -= opens * (max[thin] - min[thin]) * 0.5 * if n_model[thin] < 0.0 { -1.0 } else { 1.0 };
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

    /// #5771: a leaf turned a quarter turn about its flush hinge stands wholly beside its
    /// opening, on the side it opens to: none of it within the opening's width, from the
    /// opening's plane (less half its thickness) out a width on that side.
    #[test]
    fn a_leaf_turned_on_its_flush_hinge_stands_beside_its_opening() {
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
                        assert!(along_u * hinge >= 45.0 - 1e-3 && along_u * hinge <= 55.0 + 1e-3, "flip {flip} hinge {hinge} opens {opens}: {to:?} within the opening");
                        assert!(along_n * opens >= -5.0 - 1e-3 && along_n * opens <= 85.0 + 1e-3, "flip {flip} hinge {hinge} opens {opens}: {to:?} out on its side");
                    }
                }
            }
        }
    }
}
