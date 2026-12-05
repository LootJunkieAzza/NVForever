//! Gates for seamless doors (docs/design/seamless-doors.md §12, #5771): how the pieces a
//! gate model's "Open" sequence moves go (a hinged swing, a slide, a lift, a roll, a tip),
//! and the gate model a load door stands at.
//!
//! Everything here is NVForever's own design [design, #5771]: the original game shows a
//! loading screen at every load door, so nothing below describes its behaviour. Game space,
//! z up; rotation matrices row-major (`p' = R p`), as NIF transforms are.
//!
//! The town gates of Freeside and the Strip are not doors that move: each is an invisible load
//! door standing in front of the gate's static, whose model holds the gate's Open and Close
//! sequences ([`stands_at`]) [observed: `fnvtool sim gates`, the ten masters].

use crate::doorway::DoorFrame;

/// How one piece of a model goes from the start of its "Open" sequence to its end
/// ([`piece_motion`]) [design, #5771].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PieceMotion {
    /// Turns about a (near) vertical axis: a hinged leaf.
    Swing,
    /// Moves along the ground without turning: a sliding leaf.
    Slide,
    /// Moves up (or down) without turning: a lifting gate, a shutter.
    Lift,
    /// Turns about a level axis while it moves along the ground: a vault's gear door rolled
    /// aside.
    Roll,
    /// Turns about a level axis, its centre moving up or down more than along the ground: a
    /// flap, a barrier arm, a drawbridge.
    Tip,
    /// Moves less than [`TURN_MIN_DEG`] and [`TRAVEL_MIN`].
    Still,
}

impl PieceMotion {
    pub fn name(self) -> &'static str {
        match self {
            PieceMotion::Swing => "swing",
            PieceMotion::Slide => "slide",
            PieceMotion::Lift => "lift",
            PieceMotion::Roll => "roll",
            PieceMotion::Tip => "tip",
            PieceMotion::Still => "still",
        }
    }
}

/// [`piece_motion`]'s rules [design, #5771]: a piece turning at least this much (degrees)
/// turns; one moving its centre at least this far (game units) and turning less moves.
pub const TURN_MIN_DEG: f32 = 15.0;
pub const TRAVEL_MIN: f32 = 8.0;
/// A turn's axis is upright (a swing) when its z part is at least this.
pub const UPRIGHT_AXIS: f32 = 0.9;
/// A move is a lift when its vertical part is at least this share of its length.
pub const LIFT_SHARE: f32 = 0.7;

/// The angle (radians, 0 to π) and unit axis of rotation `r`; +z for no turn.
pub fn turn_of(r: &[f32; 9]) -> (f32, [f32; 3]) {
    let cos = ((r[0] + r[4] + r[8] - 1.0) * 0.5).clamp(-1.0, 1.0);
    let angle = cos.acos();
    let v = [r[7] - r[5], r[2] - r[6], r[3] - r[1]];
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if angle < 1e-3 {
        return (0.0, [0.0, 0.0, 1.0]);
    }
    if len > 1e-3 {
        return (angle, v.map(|x| x / len));
    }
    // A half turn: R = 2aaᵀ - I, so the axis is the column of its largest diagonal entry.
    let k = (0..3).max_by(|&a, &b| r[a * 4].total_cmp(&r[b * 4])).unwrap_or(2);
    let ak = ((r[k * 4] + 1.0) * 0.5).max(0.0).sqrt();
    let mut a = [0.0; 3];
    for (j, aj) in a.iter_mut().enumerate() {
        *aj = if j == k { ak } else { (r[k * 3 + j] + r[j * 3 + k]) / (4.0 * ak) };
    }
    (angle, a)
}

/// How a piece moves between the start and the end of an "Open" sequence: `turn` its
/// rotation from start to end (`R_end · R_startᵀ`, the model's frame), `travel` how far its
/// shapes' centre moves.
pub fn piece_motion(turn: &[f32; 9], travel: [f32; 3]) -> PieceMotion {
    let (angle, axis) = turn_of(turn);
    let level = travel[0].hypot(travel[1]);
    let length = level.hypot(travel[2]);
    if angle.to_degrees() >= TURN_MIN_DEG {
        if axis[2].abs() >= UPRIGHT_AXIS {
            PieceMotion::Swing
        } else if level >= TRAVEL_MIN && level >= travel[2].abs() {
            PieceMotion::Roll
        } else {
            PieceMotion::Tip
        }
    } else if length >= TRAVEL_MIN {
        if travel[2].abs() >= LIFT_SHARE * length {
            PieceMotion::Lift
        } else {
            PieceMotion::Slide
        }
    } else {
        PieceMotion::Still
    }
}

/// Whether a door whose model's Open sequence moves its pieces as `pieces` plays that
/// sequence as a seamless pair's motion (`crate::doorway::DoorKind::Played`): some piece
/// slides, lifts, rolls or tips. A door whose pieces only swing is a leaf, a sequenced door
/// or a double door, whose generated swing stands in for its sequence (docs/design/
/// seamless-doors.md §7) [design, #5771].
pub fn plays(pieces: impl IntoIterator<Item = PieceMotion>) -> bool {
    pieces.into_iter().any(|m| matches!(m, PieceMotion::Slide | PieceMotion::Lift | PieceMotion::Roll | PieceMotion::Tip))
}

/// [`stands_at`]'s rules [design, #5771]: the gate's opening (its frame from its own bounds)
/// is at least as wide as the door's and faces the way the door's does within
/// [`GATE_FACING_DEG`], its bottom centre lies within the door's width grown by
/// [`GATE_SIDE`], no more than [`GATE_REACH`] before or behind the door's plane and no more
/// than [`GATE_LEVEL`] above or below the door's bottom. The town gates' invisible doors,
/// 437-483 wide, stand 196-202 in front of the gates' statics, 1648 wide with their walls,
/// their bottoms within 12 of the doors' (the Strip's inner gates: 142-154 in front, 1236
/// wide, within 30; Lonesome Road's road gate: 50 behind, 67 below) [observed: `fnvtool sim
/// gates`].
pub const GATE_REACH: f32 = 400.0;
pub const GATE_SIDE: f32 = 64.0;
pub const GATE_LEVEL: f32 = 96.0;
pub const GATE_FACING_DEG: f32 = 15.0;

/// Whether a load door with opening `door` stands at a gate model with opening `gate`, both
/// frames facing the door's arrivals (`fnv_world::doorway::door_frame` with the door's
/// arrival marker as `front`).
pub fn stands_at(door: &DoorFrame, gate: &DoorFrame) -> bool {
    let facing = door.n[0] * gate.n[0] + door.n[1] * gate.n[1];
    let [u, n, z] = door.local(gate.origin);
    gate.half_width >= door.half_width && facing >= GATE_FACING_DEG.to_radians().cos() && u.abs() <= door.half_width + GATE_SIDE && n.abs() <= GATE_REACH && z.abs() <= GATE_LEVEL
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    /// A turn of `angle` about unit `axis` (Rodrigues).
    fn rot(axis: [f32; 3], angle: f32) -> [f32; 9] {
        let (s, c) = angle.sin_cos();
        let [x, y, z] = axis;
        let t = 1.0 - c;
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y, t * x * y + s * z, t * y * y + c, t * y * z - s * x, t * x * z - s * y, t * y * z + s * x, t * z * z + c]
    }

    #[test]
    fn a_turns_angle_and_axis_come_back_from_its_matrix() {
        for (axis, angle) in [([0.0, 0.0, 1.0], FRAC_PI_2), ([1.0, 0.0, 0.0], -1.0), ([0.0, 0.6, 0.8], 2.0), ([0.0, 1.0, 0.0], PI)] {
            let (a, x) = turn_of(&rot(axis, angle));
            // A negative turn about an axis is a positive one about the reversed axis; a half
            // turn's axis has no sign.
            let s = if angle < 0.0 { -1.0 } else { 1.0 };
            assert!((a - angle.abs()).abs() < 1e-3, "{axis:?} {angle}: {a}");
            let same = |s: f32| x.iter().zip(axis).all(|(p, q)| (p - s * q).abs() < 1e-3);
            assert!(same(s) || (angle == PI && same(-1.0)), "{axis:?} {angle}: {x:?}");
        }
        assert_eq!(turn_of(&rot([0.0, 0.0, 1.0], 0.0)), (0.0, [0.0, 0.0, 1.0]));
    }

    /// #5771: a leaf turned on an upright hinge swings, whatever its centre's travel; one
    /// moved aside slides, one moved up lifts; a gear door turned about its level normal while
    /// rolled aside rolls; a barrier arm turned up about a level hinge tips; a latch's twitch
    /// is still.
    #[test]
    fn the_pieces_of_a_gate_are_told_by_how_they_turn_and_move() {
        let none = rot([0.0, 0.0, 1.0], 0.0);
        assert_eq!(piece_motion(&rot([0.0, 0.0, 1.0], FRAC_PI_2), [40.0, 40.0, 0.0]), PieceMotion::Swing);
        assert_eq!(piece_motion(&rot([0.0, 0.0, -1.0], 1.2), [0.0; 3]), PieceMotion::Swing, "the other way round");
        assert_eq!(piece_motion(&none, [120.0, 0.0, 3.0]), PieceMotion::Slide);
        assert_eq!(piece_motion(&none, [5.0, 0.0, 150.0]), PieceMotion::Lift);
        assert_eq!(piece_motion(&rot([0.0, 1.0, 0.0], 2.5), [300.0, 0.0, 0.0]), PieceMotion::Roll);
        assert_eq!(piece_motion(&rot([1.0, 0.0, 0.0], FRAC_PI_2), [0.0, 30.0, 60.0]), PieceMotion::Tip);
        assert_eq!(piece_motion(&rot([0.0, 0.0, 1.0], 0.1), [3.0, 0.0, 0.0]), PieceMotion::Still);
        assert_eq!(piece_motion(&rot([0.0, 0.0, 1.0], (TURN_MIN_DEG - 1.0).to_radians()), [TRAVEL_MIN + 1.0, 0.0, 0.0]), PieceMotion::Slide, "a small turn on the way");
    }

    /// #5771: a door plays its Open sequence when a piece slides, lifts, rolls or tips (a
    /// vault's two halves lifting apart, a utility door's folding panels, a gear door); one
    /// whose leaves only swing (a double door's two) does not, nor one that moves nothing.
    #[test]
    fn a_door_plays_its_sequence_when_a_piece_moves_otherwise_than_by_a_swing() {
        use PieceMotion::*;
        assert!(plays([Lift, Lift]), "a vault's sliding door");
        assert!(plays([Lift, Slide, Slide, Swing, Swing, Swing, Swing]), "a utility door");
        assert!(plays([Slide, Roll, Slide]), "a gear door");
        assert!(plays([Swing, Tip]));
        assert!(!plays([Swing, Swing]), "a double door's leaves");
        assert!(!plays([Swing, Still]));
        assert!(!plays([]));
    }

    /// #5771: a door stands at the gate whose opening spans its own and faces its way, its
    /// bottom centre within the door's width, near its plane before or behind it, on the door's
    /// level; not at one beside it, far behind, on another floor, turned across it or narrower
    /// than its opening (a locker or a radio by a door).
    #[test]
    fn a_door_stands_at_a_gate_near_its_opening() {
        let door = DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 230.0, height: 300.0 };
        let gate = |origin: [f32; 3], n: [f32; 2]| DoorFrame { origin, n, half_width: 250.0, height: 600.0 };
        assert!(stands_at(&door, &gate([0.0, -200.0, 8.0], [0.0, 1.0])), "the Freeside gate behind its invisible door");
        assert!(stands_at(&door, &gate([100.0, 150.0, -20.0], [0.0, 1.0])), "in front");
        assert!(stands_at(&door, &gate([230.0 + GATE_SIDE, -GATE_REACH, GATE_LEVEL], [0.0, 1.0])), "at the edges");
        let (s, c) = (GATE_FACING_DEG - 1.0).to_radians().sin_cos();
        assert!(stands_at(&door, &gate([0.0, -200.0, 0.0], [s, c])), "a little askew");
        assert!(!stands_at(&door, &gate([230.0 + GATE_SIDE + 1.0, 0.0, 0.0], [0.0, 1.0])), "beside it");
        assert!(!stands_at(&door, &gate([0.0, -GATE_REACH - 1.0, 0.0], [0.0, 1.0])), "too far behind");
        assert!(!stands_at(&door, &gate([0.0, -100.0, GATE_LEVEL + 1.0], [0.0, 1.0])), "on another level");
        assert!(!stands_at(&door, &gate([0.0, -100.0, 0.0], [1.0, 0.0])), "turned across it");
        assert!(!stands_at(&door, &gate([0.0, -100.0, 0.0], [0.0, -1.0])), "facing away");
        let locker = DoorFrame { origin: [0.0, -40.0, 0.0], n: [0.0, 1.0], half_width: 44.0, height: 168.0 };
        assert!(!stands_at(&door, &locker), "narrower than the opening");
    }
}
