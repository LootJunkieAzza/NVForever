//! Door openings as planes, and the map from one door's place onto its partner's, for
//! seamless doors (docs/design/seamless-doors.md, #5771).
//!
//! Everything here is NVForever's own design [design, #5771]: the original game shows a
//! loading screen at every load door, so nothing below describes its behaviour. Game
//! space, z up; headings are the game's compass headings (clockwise from +Y, degrees).

use crate::placed::door_flags;
use crate::transform::{ref_rotation, Mat3};

/// The opening of a door: its bottom centre on the leaf's mid-plane, the horizontal unit
/// normal towards the door's front (the side its arrivals stand on), its half width and
/// height [design, #5771].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DoorFrame {
    pub origin: [f32; 3],
    pub n: [f32; 2],
    pub half_width: f32,
    pub height: f32,
}

/// Below this, the door's up axis leans too far for an upright opening (a hatch, a
/// trapdoor) [design, #5771].
pub const UPRIGHT_MIN: f32 = 0.98;

impl DoorFrame {
    /// The width axis in the plane: `n` turned a quarter turn counter-clockwise.
    pub fn u(&self) -> [f32; 2] {
        [-self.n[1], self.n[0]]
    }

    /// `p` in the frame: (along the width, along the front normal, above the bottom).
    pub fn local(&self, p: [f32; 3]) -> [f32; 3] {
        let d = [p[0] - self.origin[0], p[1] - self.origin[1]];
        let u = self.u();
        [u[0] * d[0] + u[1] * d[1], self.n[0] * d[0] + self.n[1] * d[1], p[2] - self.origin[2]]
    }

    /// The world point of frame coordinates `l` ([`DoorFrame::local`] inverted).
    pub fn world(&self, l: [f32; 3]) -> [f32; 3] {
        let u = self.u();
        [
            self.origin[0] + u[0] * l[0] + self.n[0] * l[1],
            self.origin[1] + u[1] * l[0] + self.n[1] * l[1],
            self.origin[2] + l[2],
        ]
    }

    /// The centre of the opening.
    pub fn centre(&self) -> [f32; 3] {
        [self.origin[0], self.origin[1], self.origin[2] + self.height * 0.5]
    }

    /// Whether frame point `l` lies within the opening's rectangle, grown by `margin`.
    pub fn within_opening(&self, l: [f32; 3], margin: f32) -> bool {
        l[0].abs() <= self.half_width + margin && l[2] >= -margin && l[2] <= self.height + margin
    }

    /// The four corners of the opening (bottom right, bottom left, top left, top right,
    /// seen from the front: `+u` is the right seen from the front).
    pub fn corners(&self) -> [[f32; 3]; 4] {
        let (w, h) = (self.half_width, self.height);
        [self.world([w, 0.0, 0.0]), self.world([-w, 0.0, 0.0]), self.world([-w, 0.0, h]), self.world([w, 0.0, h])]
    }

    /// Where segment `a`→`b` passes the opening's plane from its front to its back:
    /// the fraction along the segment and the point, when the point lies within the
    /// opening grown by `margin`.
    pub fn crossing(&self, a: [f32; 3], b: [f32; 3], margin: f32) -> Option<(f32, [f32; 3])> {
        let (la, lb) = (self.local(a), self.local(b));
        if !(la[1] > 0.0 && lb[1] <= 0.0) {
            return None;
        }
        let t = la[1] / (la[1] - lb[1]);
        let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
        self.within_opening(self.local(p), margin).then_some((t, p))
    }
}

/// A door's frame from its placement and its model's object bounds (OBND, model space,
/// min and max), with `front` a point on the door's front side (where arrivals stand).
/// The thin horizontal axis of the bounds is the leaf's normal; the other horizontal axis
/// is the width. `None` when the door is not upright ([`UPRIGHT_MIN`]) or its bounds are
/// not finite and positive [design, #5771].
pub fn door_frame(pos: [f32; 3], rot: [f32; 3], scale: f32, bounds: ([f32; 3], [f32; 3]), front: [f32; 3]) -> Option<DoorFrame> {
    let (min, max) = bounds;
    let ext = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    if !(scale.is_finite() && scale > 0.0) || ext.iter().any(|e| !(e.is_finite() && *e > 0.0)) {
        return None;
    }
    let r = ref_rotation(rot);
    if r[8] < UPRIGHT_MIN {
        return None;
    }
    let thin_x = ext[0] <= ext[1];
    let (thin_axis, width) = if thin_x { ([1.0, 0.0, 0.0], ext[1]) } else { ([0.0, 1.0, 0.0], ext[0]) };
    let local = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5, min[2]];
    let origin = add(pos, mat(&r, local.map(|v| v * scale)));
    let ax = mat(&r, thin_axis);
    let len = (ax[0] * ax[0] + ax[1] * ax[1]).sqrt();
    if len < 1e-4 {
        return None;
    }
    let mut n = [ax[0] / len, ax[1] / len];
    if (front[0] - origin[0]) * n[0] + (front[1] - origin[1]) * n[1] < 0.0 {
        n = [-n[0], -n[1]];
    }
    Some(DoorFrame { origin, n, half_width: scale * width * 0.5, height: scale * ext[2] })
}

fn mat(m: &Mat3, v: [f32; 3]) -> [f32; 3] {
    [
        m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
        m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
        m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
    ]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// The map from door A's place onto door B's: A's opening onto B's, turned half a turn
/// about +z, so in front of A maps to behind B and behind A to in front of B; floors meet
/// at the openings' bottoms [design, #5771].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairTransform {
    pub from: [f32; 3],
    pub to: [f32; 3],
    /// Counter-clockwise turn about +z (radians), `Rz(yaw)·n_A = -n_B`.
    pub yaw: f32,
}

impl PairTransform {
    pub fn between(a: &DoorFrame, b: &DoorFrame) -> PairTransform {
        let yaw = (-b.n[1]).atan2(-b.n[0]) - a.n[1].atan2(a.n[0]);
        PairTransform { from: a.origin, to: b.origin, yaw }
    }

    /// A direction (or velocity): turned only.
    pub fn dir(&self, v: [f32; 3]) -> [f32; 3] {
        let (s, c) = self.yaw.sin_cos();
        [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]]
    }

    pub fn point(&self, p: [f32; 3]) -> [f32; 3] {
        let d = self.dir([p[0] - self.from[0], p[1] - self.from[1], 0.0]);
        [self.to[0] + d[0], self.to[1] + d[1], p[2] - self.from[2] + self.to[2]]
    }

    /// A compass heading (degrees, clockwise from +Y): a counter-clockwise turn lowers it.
    pub fn heading_deg(&self, h: f32) -> f32 {
        (h - self.yaw.to_degrees()).rem_euclid(360.0)
    }

    pub fn inverse(&self) -> PairTransform {
        PairTransform { from: self.to, to: self.from, yaw: -self.yaw }
    }
}

/// How a door goes through when seamless [design, #5771].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DoorKind {
    /// Its model has Open and Close sequences: it plays them.
    Sequenced,
    /// No sequences, one leaf: a generated swing about its vertical edge.
    Leaf,
    /// Two leaves meeting in the middle (its model splits there: [`side_of`]), each with a
    /// generated swing about its own outer vertical edge [owner 2026-12-05].
    Double,
    /// Its model's Open sequence slides, lifts, rolls or tips a piece (a vault's or a utility
    /// door's panels, a gate's: `crate::gate::plays`): it plays its own Open and Close, on
    /// their own timing, as the pair's motion ([`classify_played`]) [design, #5771].
    Played,
    /// Anything else eligible (gates without an Open sequence, ladders, hatches, elevators,
    /// force fields, a wide door whose model does not split into two leaves): through at once
    /// behind a short fade.
    Instant,
}

/// What [`classify`] reads about one door.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DoorInputs {
    pub frame: Option<DoorFrame>,
    /// DOOR FNAM ([`door_flags`]).
    pub flags: u8,
    /// The model has both an Open and a Close sequence.
    pub open_close: bool,
    /// The model has sequences other than Open and Close (Forward, Backward, …).
    pub other_sequences: bool,
    /// The leaf's thickness (the thin extent of its bounds, scaled).
    pub thickness: f32,
    /// The partner's XTEL position: where arrivals stand in front of this door.
    pub marker: Option<[f32; 3]>,
    /// The model splits into two leaves meeting in the middle ([`side_of`], [`halves_fit`]):
    /// what its Open sequence moves stands on both sides of it, or its shapes split there
    /// (nvf-assets `ModelCtx::door_halves`). Not known from the records alone.
    pub two_leaves: bool,
}

/// Rules of [`classify`] [design, #5771; tunable, see the survey counts in
/// docs/design/seamless-doors.md].
pub const MARKER_SIDE: f32 = 64.0;
pub const MARKER_FRONT_MAX: f32 = 256.0;
/// Arrival marker height in the frame (`z`, from the opening's bottom). Walking maps
/// opening bottom onto opening bottom, so the marker only has to show which side is the
/// front; a door at the top of porch steps has its marker at their foot (the saloon's
/// second outside door 0x00106372: 38.8 below). The plan's -12..60 became -24..72 after
/// the first survey of 2026-12-04 (40 markers 13-24 below, 9 at 60-72 above), then the
/// floor went to -96: 25 markers of the masters' seamless links stand 24-83 below (the
/// next lower one is 371 below), and the doors of walk class went from 494 to 512
/// (docs/design/seamless-doors.md §4) [design, #5771].
pub const MARKER_BELOW: f32 = -96.0;
pub const MARKER_ABOVE: f32 = 72.0;
/// Widened from the plan's 40..130 after the survey: single doors whose bounds take in
/// their frame measure 130-152 wide (the Nipton town hall's inside door, 0x00130C7D, is
/// 130.6); double doors start at 171 [design, #5771].
pub const WIDTH_RANGE: std::ops::RangeInclusive<f32> = 40.0..=160.0;
/// The widths of a door with two leaves ([`DoorKind::Double`]): the office double doors
/// measure 202-237 (`offdoorwooddoublestatic.nif`), 270 with their deep frame
/// (`offdoorbig01.nif`) [observed: `fnvtool sim seamless-doors`, 2026-12-05] [design, #5771].
pub const DOUBLE_WIDTH_RANGE: std::ops::RangeInclusive<f32> = 120.0..=300.0;
pub const HEIGHT_RANGE: std::ops::RangeInclusive<f32> = 100.0..=260.0;
pub const LEAF_THICKNESS_MAX: f32 = 24.0;
pub const LEAF_THICKNESS_OF_WIDTH: f32 = 0.3;
/// A leaf of a double door may reach this far past the middle (game units, model space: the
/// strip one leaf laps over the other, 4 on `offdoorbig01.nif`'s); a piece reaching further
/// on both sides crosses it ([`side_of`]) [design, #5771].
pub const SPLIT_REACH: f32 = 8.0;
/// ... and be this much wider than half the door ([`halves_fit`]) [design, #5771].
pub const SPLIT_MARGIN: f32 = 8.0;

/// The kind of a door, with the reason when it is [`DoorKind::Instant`] ("" otherwise).
pub fn classify(i: &DoorInputs) -> (DoorKind, &'static str) {
    let Some(f) = i.frame else { return (DoorKind::Instant, "not upright or no bounds") };
    if i.flags & (door_flags::MINIMAL_USE | door_flags::HIDDEN | door_flags::SLIDING | door_flags::AUTOMATIC) != 0 {
        return (DoorKind::Instant, "flag");
    }
    if i.other_sequences {
        return (DoorKind::Instant, "other sequences");
    }
    if !arrives_in_front(&f, i.marker) {
        return (DoorKind::Instant, "marker");
    }
    let width = 2.0 * f.half_width;
    if i.two_leaves && DOUBLE_WIDTH_RANGE.contains(&width) && HEIGHT_RANGE.contains(&f.height) {
        return (DoorKind::Double, "");
    }
    if !WIDTH_RANGE.contains(&width) || !HEIGHT_RANGE.contains(&f.height) {
        return (DoorKind::Instant, "size");
    }
    if i.open_close {
        (DoorKind::Sequenced, "")
    } else if i.thickness <= LEAF_THICKNESS_MAX && i.thickness <= LEAF_THICKNESS_OF_WIDTH * width {
        (DoorKind::Leaf, "")
    } else {
        (DoorKind::Instant, "not a single leaf")
    }
}

/// Whether arrival marker `marker` stands in front of opening `f` ([`MARKER_SIDE`],
/// [`MARKER_FRONT_MAX`], [`MARKER_BELOW`], [`MARKER_ABOVE`]).
fn arrives_in_front(f: &DoorFrame, marker: Option<[f32; 3]>) -> bool {
    marker.is_some_and(|m| {
        let [mu, mn, mz] = f.local(m);
        mu.abs() <= f.half_width + MARKER_SIDE && mn > 0.0 && mn <= MARKER_FRONT_MAX && (MARKER_BELOW..=MARKER_ABOVE).contains(&mz)
    })
}

/// The widths and heights of a door that plays its own Open sequence ([`DoorKind::Played`]):
/// the masters' sliding doors (the vaults', the utility doors', the Enclave's) measure 222-291
/// by 176-220, their moving gates up to 1033 by 354 (Lonesome Road's road gate) [observed:
/// `fnvtool sim gates`, 2026-12-05] [design, #5771].
pub const PLAYED_WIDTH_RANGE: std::ops::RangeInclusive<f32> = 40.0..=1280.0;
pub const PLAYED_HEIGHT_RANGE: std::ops::RangeInclusive<f32> = 100.0..=640.0;

/// [design, #5771] The kind of a door whose model's Open sequence slides, lifts, rolls or
/// tips a piece (`crate::gate::plays`, not known from the records alone), with the reason
/// when it is [`DoorKind::Instant`]: [`classify`]'s rules for its frame, flags, other
/// sequences and arrival marker, the Sliding flag counting for nothing (such a door plays its
/// own sequence, as sliding as its record says), and its size within [`PLAYED_WIDTH_RANGE`]
/// and [`PLAYED_HEIGHT_RANGE`]. Its thickness and its halves do not count: what moves, and
/// how, is the model's own.
pub fn classify_played(i: &DoorInputs) -> (DoorKind, &'static str) {
    let Some(f) = i.frame else { return (DoorKind::Instant, "not upright or no bounds") };
    if i.flags & (door_flags::MINIMAL_USE | door_flags::HIDDEN | door_flags::AUTOMATIC) != 0 {
        return (DoorKind::Instant, "flag");
    }
    if i.other_sequences {
        return (DoorKind::Instant, "other sequences");
    }
    if !arrives_in_front(&f, i.marker) {
        return (DoorKind::Instant, "marker");
    }
    if !PLAYED_WIDTH_RANGE.contains(&(2.0 * f.half_width)) || !PLAYED_HEIGHT_RANGE.contains(&f.height) {
        return (DoorKind::Instant, "size");
    }
    (DoorKind::Played, "")
}

/// The width axis of a door's model-space bounds (OBND, min and max: 0 for x, 1 for y, the
/// longer horizontal one, as [`door_frame`] reads them) and their middle along it: where a
/// double door's leaves meet.
pub fn width_axis(bounds: ([f32; 3], [f32; 3])) -> (usize, f32) {
    let (min, max) = bounds;
    let w = usize::from(max[0] - min[0] <= max[1] - min[1]);
    (w, (min[w] + max[w]) * 0.5)
}

/// [design, #5771] Which side of a double door's middle (`mid`, along its width axis:
/// [`width_axis`]) a piece of its model spanning `lo..hi` along that axis belongs to: -1
/// below, +1 above, a piece within [`SPLIT_REACH`] of the middle on both sides by its centre;
/// `None` for one that crosses it further (a frame's header, a mesh holding both leaves).
pub fn side_of(lo: f32, hi: f32, mid: f32) -> Option<f32> {
    match (hi <= mid + SPLIT_REACH, lo >= mid - SPLIT_REACH) {
        (true, true) => Some(if lo + hi < 2.0 * mid { -1.0 } else { 1.0 }),
        (true, false) => Some(-1.0),
        (false, true) => Some(1.0),
        (false, false) => None,
    }
}

/// [design, #5771] Whether two leaves spanning `below` and `above` along the width axis of
/// door bounds `bounds` ([`width_axis`]) make a double door: the widths of both, or why not
/// (a side with nothing on it, or a leaf wider than half the door and [`SPLIT_MARGIN`]).
pub fn halves_fit(bounds: ([f32; 3], [f32; 3]), below: Option<(f32, f32)>, above: Option<(f32, f32)>) -> Result<[f32; 2], String> {
    let (w, _) = width_axis(bounds);
    let half = (bounds.1[w] - bounds.0[w]) * 0.5;
    let (Some(b), Some(a)) = (below, above) else {
        return Err(format!("nothing on the {} side of the middle", if below.is_none() { "lower" } else { "upper" }));
    };
    let widths = [b.1 - b.0, a.1 - a.0];
    match widths.iter().find(|&&x| x > half + SPLIT_MARGIN) {
        Some(x) => Err(format!("a leaf {x:.1} wide, more than half the door ({half:.1}) and {SPLIT_MARGIN}")),
        None => Ok(widths),
    }
}

/// [design, #5771] Whether a door with FNAM `flags` and bounds `bounds` (OBND, model space)
/// placed at `scale` may be a double door ([`DoorKind::Double`]), before its model is read
/// for two leaves: wider than one leaf can be and within a double door's widths, and no
/// flag that keeps it whole (sliding, automatic, hidden, minimal use: [`classify`] sends those
/// through the fade). Collision and drawing split only such a door.
pub fn may_be_double(flags: u8, bounds: ([f32; 3], [f32; 3]), scale: f32) -> bool {
    let (w, _) = width_axis(bounds);
    let width = (bounds.1[w] - bounds.0[w]) * scale;
    flags & (door_flags::MINIMAL_USE | door_flags::HIDDEN | door_flags::SLIDING | door_flags::AUTOMATIC) == 0 && width > *WIDTH_RANGE.end() && DOUBLE_WIDTH_RANGE.contains(&width)
}

/// How a door pair goes through [design, #5771].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PairClass {
    /// Both doors open (sequences or a swing) and the player walks through.
    Walk,
    /// Through behind a short fade.
    Instant,
}

pub fn pair_class(a: DoorKind, b: DoorKind) -> PairClass {
    if a == DoorKind::Instant || b == DoorKind::Instant {
        PairClass::Instant
    } else {
        PairClass::Walk
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    fn frame(origin: [f32; 3], heading: f32) -> DoorFrame {
        DoorFrame { origin, n: [heading.sin(), heading.cos()], half_width: 45.0, height: 140.0 }
    }

    const HOME: ([f32; 3], [f32; 3]) = ([-7.1, -45.3, -71.6], [2.8, 45.3, 71.6]);

    #[test]
    fn local_and_world_round_trip() {
        let f = frame([100.0, -40.0, 12.0], 0.7);
        for p in [[0.0, 0.0, 0.0], [130.0, 20.0, -5.0], [-3.0, 1000.0, 77.0]] {
            assert!(close(f.world(f.local(p)), p));
        }
        // The normal is the frame's second axis.
        assert!(close(f.local([100.0 + 50.0 * 0.7f32.sin(), -40.0 + 50.0 * 0.7f32.cos(), 12.0]), [0.0, 50.0, 0.0]));
    }

    #[test]
    fn pair_maps_front_of_a_behind_b_and_back() {
        let a = frame([0.0, 0.0, 0.0], 0.3);
        let b = frame([5000.0, -200.0, 900.0], 2.1);
        let m = PairTransform::between(&a, &b);
        // 50 in front of A lands 50 behind B, 50 behind A lands 50 in front of B.
        assert!(close(b.local(m.point(a.world([0.0, 50.0, 30.0]))), [0.0, -50.0, 30.0]));
        assert!(close(b.local(m.point(a.world([10.0, -50.0, 0.0]))), [-10.0, 50.0, 0.0]));
        // The opening maps onto the opening, and the normal onto the opposite normal.
        assert!(close(m.point(a.origin), b.origin));
        let nd = m.dir([a.n[0], a.n[1], 0.0]);
        assert!(close(nd, [-b.n[0], -b.n[1], 0.0]));
        // Inverse.
        let inv = m.inverse();
        for p in [[1.0, 2.0, 3.0], [-400.0, 77.0, -9.0]] {
            assert!(close(inv.point(m.point(p)), p));
            assert!(close(inv.dir(m.dir(p)), p));
        }
    }

    #[test]
    fn heading_follows_the_engine_rotation() {
        for theta in [0.0, 0.4, FRAC_PI_2, 2.5, -1.2] {
            // An object placed with rot.z = θ faces local +Y turned by the reference
            // rotation: compass heading θ (clockwise from +Y).
            let r = ref_rotation([0.0, 0.0, theta]);
            let fwd = mat(&r, [0.0, 1.0, 0.0]);
            let compass = fwd[0].atan2(fwd[1]);
            assert!(((compass - theta + PI).rem_euclid(2.0 * PI) - PI).abs() < 1e-4, "{theta}");
            // heading_deg agrees with dir.
            let m = PairTransform { from: [0.0; 3], to: [0.0; 3], yaw: 0.9 };
            let turned = m.dir(fwd);
            let want = turned[0].atan2(turned[1]).to_degrees().rem_euclid(360.0);
            let got = m.heading_deg(theta.to_degrees());
            assert!(((got - want + 180.0).rem_euclid(360.0) - 180.0).abs() < 1e-2, "{theta}: {got} vs {want}");
        }
    }

    #[test]
    fn frame_from_bounds() {
        // Goodsprings house door, placed facing +Y turned by 0.5, front at +X side.
        let f = door_frame([100.0, 200.0, 50.0], [0.0, 0.0, 0.5], 1.0, HOME, [100.0 + 300.0 * 0.5f32.cos(), 200.0 - 300.0 * 0.5f32.sin(), 0.0]).unwrap();
        assert!((f.half_width - 45.3).abs() < 1e-3 && (f.height - 143.2).abs() < 1e-3);
        assert!((f.origin[2] - (50.0 - 71.6)).abs() < 1e-3);
        // The normal is the model's local x axis turned, pointing at the front.
        assert!((f.n[0] - 0.5f32.cos()).abs() < 1e-4 && (f.n[1] + 0.5f32.sin()).abs() < 1e-4, "{:?}", f.n);
        // A hatch (rotated a quarter turn about x) has no frame.
        assert!(door_frame([0.0; 3], [FRAC_PI_2, 0.0, 0.0], 1.0, HOME, [100.0, 0.0, 0.0]).is_none());
        // Empty bounds have none.
        assert!(door_frame([0.0; 3], [0.0; 3], 1.0, ([0.0; 3], [0.0, 1.0, 1.0]), [1.0, 0.0, 0.0]).is_none());
    }

    fn inputs(bounds: ([f32; 3], [f32; 3]), rot: [f32; 3], marker: [f32; 3]) -> DoorInputs {
        let frame = door_frame([0.0; 3], rot, 1.0, bounds, [100.0, 0.0, 0.0]);
        let thickness = (bounds.1[0] - bounds.0[0]).min(bounds.1[1] - bounds.0[1]);
        DoorInputs { frame, flags: 0, open_close: false, other_sequences: false, thickness, marker: Some(marker), two_leaves: false }
    }

    #[test]
    fn classify_rules() {
        let at = [80.0, 0.0, -71.6];
        let home = inputs(HOME, [0.0; 3], at);
        assert_eq!(classify(&home), (DoorKind::Leaf, ""));
        let wide = inputs(([-5.0, -91.0, -70.0], [5.0, 91.0, 70.0]), [0.0; 3], at);
        assert_eq!(classify(&wide), (DoorKind::Instant, "size"));
        let hatch = inputs(HOME, [FRAC_PI_2, 0.0, 0.0], at);
        assert_eq!(classify(&hatch).0, DoorKind::Instant);
        assert!(hatch.frame.is_none());
        let below = inputs(HOME, [0.0; 3], [80.0, 0.0, -371.6]);
        assert_eq!(classify(&below), (DoorKind::Instant, "marker"));
        // A marker at the foot of porch steps, 38.8 below the opening (the saloon's 0x00106372).
        assert_eq!(classify(&inputs(HOME, [0.0; 3], [80.0, 0.0, -71.6 - 38.8])), (DoorKind::Leaf, ""));
        assert_eq!(classify(&DoorInputs { flags: door_flags::SLIDING, ..home }), (DoorKind::Instant, "flag"));
        assert_eq!(classify(&DoorInputs { other_sequences: true, ..home }), (DoorKind::Instant, "other sequences"));
        assert_eq!(classify(&DoorInputs { open_close: true, ..home }), (DoorKind::Sequenced, ""));
        assert_eq!(classify(&DoorInputs { thickness: 30.0, ..home }), (DoorKind::Instant, "not a single leaf"));
        assert_eq!(pair_class(DoorKind::Leaf, DoorKind::Sequenced), PairClass::Walk);
        assert_eq!(pair_class(DoorKind::Leaf, DoorKind::Instant), PairClass::Instant);
    }

    /// #5771: a wide door whose model splits into two leaves is a double door, with its Open
    /// and Close sequences or without; one that does not split stays Instant by its size, as
    /// does a split door narrower or wider than a double door is, or one a flag rules out.
    #[test]
    fn a_wide_door_that_splits_in_two_is_a_double_door() {
        let at = [80.0, 0.0, -88.0];
        // The office double door's bounds (offdoorwooddoublestatic.nif-like, 216 wide).
        let double = inputs(([-5.4, -108.3, 1.0], [0.5, 108.7, 175.0]), [0.0; 3], [80.0, 0.0, 1.0]);
        assert_eq!(classify(&double), (DoorKind::Instant, "size"), "not known to split");
        let split = DoorInputs { two_leaves: true, ..double };
        assert_eq!(classify(&split), (DoorKind::Double, ""));
        assert_eq!(classify(&DoorInputs { open_close: true, thickness: 124.0, ..split }), (DoorKind::Double, ""), "two leaves on sequences, its frame deep");
        assert_eq!(classify(&DoorInputs { flags: door_flags::AUTOMATIC, ..split }), (DoorKind::Instant, "flag"));
        assert_eq!(classify(&DoorInputs { flags: door_flags::SLIDING, ..split }), (DoorKind::Instant, "flag"), "a sliding door never takes the two leaves");
        let narrow = DoorInputs { two_leaves: true, ..inputs(HOME, [0.0; 3], at) };
        assert_eq!(classify(&narrow), (DoorKind::Leaf, ""), "90 wide: one leaf, whatever its model");
        let huge = DoorInputs { two_leaves: true, ..inputs(([-5.0, -200.0, 0.0], [5.0, 200.0, 175.0]), [0.0; 3], [80.0, 0.0, 0.0]) };
        assert_eq!(classify(&huge), (DoorKind::Instant, "size"));
        assert_eq!(pair_class(DoorKind::Double, DoorKind::Leaf), PairClass::Walk);
        // Read before the model: only a wide door no flag keeps whole is split at all.
        let wide = ([-5.4, -108.3, 1.0], [0.5, 108.7, 175.0]);
        assert!(may_be_double(0, wide, 1.0));
        assert!(!may_be_double(door_flags::SLIDING, wide, 1.0), "sliding: never two leaves");
        assert!(!may_be_double(door_flags::AUTOMATIC, wide, 1.0));
        assert!(!may_be_double(0, HOME, 1.0), "one leaf wide");
        assert!(!may_be_double(0, wide, 2.0), "scaled past a double door's widths");
    }

    /// #5771: a door whose model plays its own Open sequence (a vault's sliding door, 226 by
    /// 192 and flagged Sliding) walks, whatever its thickness and up to a gate's size; an
    /// automatic, hidden or minimal-use one, one with other sequences, one whose arrivals
    /// stand behind it or one bigger than the largest gate goes through behind the fade. The
    /// same door read as a door that swings stays Instant by its flag.
    #[test]
    fn a_door_that_plays_its_own_open_sequence_walks_whatever_its_sliding_flag() {
        let vault = DoorInputs { flags: door_flags::SLIDING, open_close: true, thickness: 40.0, ..inputs(([-20.0, -113.0, 0.0], [20.0, 113.0, 192.0]), [0.0; 3], [80.0, 0.0, 0.0]) };
        assert_eq!(classify(&vault), (DoorKind::Instant, "flag"), "as a door that swings");
        assert_eq!(classify_played(&vault), (DoorKind::Played, ""));
        assert_eq!(classify_played(&DoorInputs { flags: 0, ..vault }), (DoorKind::Played, ""), "not flagged: the same");
        for flag in [door_flags::AUTOMATIC, door_flags::HIDDEN, door_flags::MINIMAL_USE] {
            assert_eq!(classify_played(&DoorInputs { flags: flag | door_flags::SLIDING, ..vault }), (DoorKind::Instant, "flag"), "{flag:#x}");
        }
        assert_eq!(classify_played(&DoorInputs { other_sequences: true, ..vault }), (DoorKind::Instant, "other sequences"));
        assert_eq!(classify_played(&DoorInputs { marker: Some([-80.0, 0.0, 0.0]), ..vault }), (DoorKind::Instant, "marker"));
        assert_eq!(classify_played(&DoorInputs { frame: None, ..vault }).0, DoorKind::Instant);
        // Lonesome Road's road gate, 1033 by 354, plays; twice that is past any gate.
        let road = inputs(([-27.0, -516.5, 0.0], [27.0, 516.5, 354.0]), [0.0; 3], [80.0, 0.0, 0.0]);
        assert_eq!(classify_played(&road), (DoorKind::Played, ""));
        let huge = inputs(([-27.0, -1033.0, 0.0], [27.0, 1033.0, 354.0]), [0.0; 3], [80.0, 0.0, 0.0]);
        assert_eq!(classify_played(&huge), (DoorKind::Instant, "size"));
        assert_eq!(pair_class(DoorKind::Played, DoorKind::Played), PairClass::Walk);
        assert_eq!(pair_class(DoorKind::Played, DoorKind::Leaf), PairClass::Walk);
        assert_eq!(pair_class(DoorKind::Played, DoorKind::Instant), PairClass::Instant);
    }

    /// #5771: a piece of a double door's model stands on the side of the middle it lies on,
    /// reaching up to the lap past it; one crossing further stays (no leaf); two leaves make
    /// a double door only with something on both sides, neither wider than half the door and
    /// the margin.
    #[test]
    fn a_double_doors_pieces_split_at_its_middle() {
        let bounds = ([-16.0, -112.0, 0.0], [16.0, 112.0, 176.0]);
        assert_eq!(width_axis(bounds), (1, 0.0));
        assert_eq!(width_axis(([-60.0, -5.0, 0.0], [80.0, 5.0, 1.0])), (0, 10.0), "wide along x");
        // offdoorbig01.nif's leaves: each laps 4 past the middle.
        assert_eq!(side_of(-104.0, 4.0, 0.0), Some(-1.0));
        assert_eq!(side_of(-4.0, 104.0, 0.0), Some(1.0));
        assert_eq!(side_of(-112.0, 112.0, 0.0), None, "its frame, or a mesh of both leaves");
        assert_eq!(side_of(-20.0, 20.0, 0.0), None);
        assert_eq!(side_of(-6.0, 2.0, 0.0), Some(-1.0), "a handle at the middle, by its centre");
        assert_eq!(halves_fit(bounds, Some((-104.0, 4.0)), Some((-4.0, 104.0))), Ok([108.0, 108.0]));
        assert!(halves_fit(bounds, None, Some((-4.0, 104.0))).is_err(), "nothing below");
        assert!(halves_fit(bounds, Some((-110.0, 4.0)), Some((-4.0, 120.0))).unwrap_err().contains("124.0 wide"), "too wide a leaf");
    }

    #[test]
    fn segment_crosses_only_the_opening_front_to_back() {
        let f = frame([0.0; 3], 0.0);
        let (t, p) = f.crossing([0.0, 100.0, 50.0], [0.0, -100.0, 50.0], 2.0).unwrap();
        assert!((t - 0.5).abs() < 1e-5 && close(p, [0.0, 0.0, 50.0]));
        assert!(f.crossing([0.0, -100.0, 50.0], [0.0, 100.0, 50.0], 2.0).is_none(), "back to front");
        assert!(f.crossing([200.0, 100.0, 50.0], [200.0, -100.0, 50.0], 2.0).is_none(), "beside");
        assert!(f.crossing([0.0, 100.0, 300.0], [0.0, -100.0, 300.0], 2.0).is_none(), "above");
    }
}
