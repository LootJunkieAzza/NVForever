//! Seamless locations (#8713, docs/design/seamless-locations.md): a table of
//! worldspace-gate door pairs whose openings coincide under one translation,
//! so an actor can walk from one worldspace into the other with no travel.
//!
//! The sim keeps every actor's real worldspace, cell and position; a seam
//! only translates positions between the two frames for rendering, physics,
//! detection and nav. `offset` maps `world` positions to `partner_world`
//! positions (partner = world + offset). [design, owner 2026-12-17]
//!
//! Owned by nvf-play (it builds the table from placed doors); fnv-game and
//! fnv-ai only read it ([`Game::seams`]).

use crate::form::FormId;

/// How near its own door opening a position must be for two positions in the
/// paired worldspaces to count as joined (game units) [design, #8713].
pub const SEAM_REACH: f32 = 8192.0;

/// One joined pair of gate doors: `door` in `world`, `partner` in
/// `partner_world`, openings coinciding under `offset`
/// (partner_world_pos = world_pos + offset). `door_pos`/`partner_pos` are the
/// openings' centres in their own frames, for [`Seams::joined`]'s reach test.
///
/// `offset` maps opening centre to opening centre; it is a pure translation,
/// so where a pair's doors are not exactly a half turn apart (Freeside's
/// north and Strip gates are 0.10-0.11 rad off [observed: fnvtool over
/// FalloutNV.esm]) the two openings' planes stay each door's own, tilted
/// against each other by that much [design, #8713]. The walk-through
/// hysteresis in nvf-play absorbs the tilt (see
/// `seamless::seam::SEAM_ARM`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seam {
    pub door: FormId,
    pub partner: FormId,
    pub world: FormId,
    pub partner_world: FormId,
    pub offset: [f32; 3],
    pub door_pos: [f32; 3],
    pub partner_pos: [f32; 3],
}

/// The seam table of a game. `active` is the `seamless-locations` row made
/// effective by the engine (row on, Seamless doors on, no co-op); while
/// inactive, every query answers as if the table were empty of effect.
#[derive(Default, Clone, Debug)]
pub struct Seams {
    seams: Vec<Seam>,
    pub active: bool,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn neg(a: [f32; 3]) -> [f32; 3] {
    [-a[0], -a[1], -a[2]]
}
fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = sub(a, b);
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

impl Seams {
    pub fn push(&mut self, s: Seam) {
        self.seams.push(s);
    }

    /// The seam for `door` (either side), and whether `door` is the partner side.
    pub fn of_door(&self, door: FormId) -> Option<(&Seam, bool)> {
        self.seams.iter().find_map(|s| {
            if s.door == door {
                Some((s, false))
            } else if s.partner == door {
                Some((s, true))
            } else {
                None
            }
        })
    }

    /// The translation out of `door`'s worldspace through its own seam gate:
    /// the other worldspace FormId and the offset into it (`door` in `world`
    /// gives `+offset` into `partner_world`; the partner door gives `-offset`
    /// into `world`). Keyed by door, never by world pair alone: two gates may
    /// join the same pair of worldspaces (Freeside's east and north gates both
    /// join WastelandNV and FreesideNorthWorld [observed: fnvtool over
    /// FalloutNV.esm]) with different offsets, and the world pair cannot say
    /// which gate a crossing is at. Does not consult `active` (as the old
    /// world-pair lookup did not): callers that stage or walk a seam gate
    /// already require the seam in effect.
    pub fn offset_via(&self, door: FormId) -> Option<(FormId, [f32; 3])> {
        self.seams.iter().find_map(|s| {
            if s.door == door {
                Some((s.partner_world, s.offset))
            } else if s.partner == door {
                Some((s.world, neg(s.offset)))
            } else {
                None
            }
        })
    }

    /// The translation bringing `b`'s position into `a`'s frame, when the two
    /// spaces are one seam's pair, the table is active, and both positions are
    /// within [`SEAM_REACH`] of their own door opening. Same space: identity.
    /// Every seam of the pair is tried (two gates may join one pair [design,
    /// #8713]): the seam whose openings both positions are nearest wins, so a
    /// position midway between two gates joins through the nearer one and
    /// only a position beyond reach of every gate joins through none.
    pub fn joined(&self, a: (FormId, [f32; 3]), b: (FormId, [f32; 3])) -> Option<[f32; 3]> {
        if a.0 == b.0 {
            return Some([0.0; 3]);
        }
        if !self.active {
            return None;
        }
        let mut best: Option<(f32, [f32; 3])> = None;
        for s in &self.seams {
            let (a_door, b_door, off) = if s.world == a.0 && s.partner_world == b.0 {
                (s.door_pos, s.partner_pos, s.offset)
            } else if s.partner_world == a.0 && s.world == b.0 {
                (s.partner_pos, s.door_pos, neg(s.offset))
            } else {
                continue;
            };
            let da = dist2(a.1, a_door);
            let db = dist2(b.1, b_door);
            if da > SEAM_REACH * SEAM_REACH || db > SEAM_REACH * SEAM_REACH {
                continue;
            }
            let near = da + db;
            if best.as_ref().is_none_or(|(d, _)| near < *d) {
                // b in a's frame: b_pos - off (off maps a's frame into b's).
                best = Some((near, neg(off)));
            }
        }
        best.map(|(_, into)| into)
    }

    /// Every seam (either side), for building engine-side tables.
    pub fn seams(&self) -> &[Seam] {
        &self.seams
    }

    pub fn is_empty(&self) -> bool {
        self.seams.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seam() -> Seam {
        Seam {
            door: FormId(0x11641F),
            partner: FormId(0x116423),
            world: FormId(0xDA726),
            partner_world: FormId(0x12D94D),
            offset: [19082.7, -110106.8, -3327.5],
            door_pos: [0.0, 0.0, 0.0],
            partner_pos: [19082.7, -110106.8, -3327.5],
        }
    }

    /// A second gate joining the same world pair, about 9,000 units from the
    /// first in each frame, with its own offset (the north gate's shape
    /// [observed: fnvtool over FalloutNV.esm]).
    fn seam_north() -> Seam {
        Seam {
            door: FormId(0x116420),
            partner: FormId(0x116424),
            world: FormId(0xDA726),
            partner_world: FormId(0x12D94D),
            offset: [18620.0, -104730.0, -3338.0],
            door_pos: [9000.0, 0.0, 0.0],
            partner_pos: [9000.0 + 18620.0, -104730.0, -3338.0],
        }
    }

    #[test]
    fn seam_offset_via_each_door() {
        let mut s = Seams::default();
        s.push(seam());
        s.push(seam_north());
        let (w, pw) = (FormId(0xDA726), FormId(0x12D94D));
        // Each door resolves through its own gate, not the pair's first seam.
        assert_eq!(s.offset_via(FormId(0x11641F)), Some((pw, seam().offset)));
        assert_eq!(s.offset_via(FormId(0x116423)), Some((w, [-19082.7, 110106.8, 3327.5])));
        assert_eq!(s.offset_via(FormId(0x116420)), Some((pw, seam_north().offset)));
        assert_eq!(s.offset_via(FormId(0x116424)), Some((w, [-18620.0, 104730.0, 3338.0])));
        assert_eq!(s.offset_via(FormId(9)), None);
        let (got, from_partner) = s.of_door(FormId(0x116423)).unwrap();
        assert!(from_partner && got.door == FormId(0x11641F));
        assert!(!s.of_door(FormId(0x11641F)).unwrap().1);
        assert!(s.of_door(FormId(9)).is_none());
    }

    #[test]
    fn seam_joined_reach_pair_and_active() {
        let mut s = Seams::default();
        s.push(seam());
        let (w, pw) = (FormId(0xDA726), FormId(0x12D94D));
        let near_w = [100.0, 0.0, 0.0];
        let near_pw = [19082.7 + 100.0, -110106.8, -3327.5];
        // Inactive: no joining across spaces, identity within one.
        assert_eq!(s.joined((w, near_w), (pw, near_pw)), None);
        assert_eq!(s.joined((w, near_w), (w, near_w)), Some([0.0; 3]));
        s.active = true;
        // b (partner frame) into a (world frame): subtract offset.
        assert_eq!(s.joined((w, near_w), (pw, near_pw)), Some([-19082.7, 110106.8, 3327.5]));
        assert_eq!(s.joined((pw, near_pw), (w, near_w)), Some(seam().offset));
        // Beyond reach of its own door.
        assert_eq!(s.joined((w, [SEAM_REACH + 1.0, 0.0, 0.0]), (pw, near_pw)), None);
        assert_eq!(s.joined((w, near_w), (pw, [0.0, 0.0, 0.0])), None);
        // Unrelated spaces.
        assert_eq!(s.joined((w, near_w), (FormId(7), near_w)), None);
    }

    #[test]
    fn seam_joined_picks_the_nearer_gate_of_one_pair() {
        let mut s = Seams::default();
        s.push(seam());
        s.push(seam_north());
        s.active = true;
        let (w, pw) = (FormId(0xDA726), FormId(0x12D94D));
        // Near the east gate: the east offset, both ways round.
        let east_pw = [19082.7 + 100.0, -110106.8, -3327.5];
        assert_eq!(s.joined((w, [100.0, 0.0, 0.0]), (pw, east_pw)), Some([-19082.7, 110106.8, 3327.5]));
        assert_eq!(s.joined((pw, east_pw), (w, [100.0, 0.0, 0.0])), Some(seam().offset));
        // Near the north gate (9,000 away, past the east gate's reach): the
        // north offset, never the east gate's.
        let north_w = [9100.0, 0.0, 0.0];
        let north_pw = [9000.0 + 18620.0 + 100.0, -104730.0, -3338.0];
        assert_eq!(s.joined((w, north_w), (pw, north_pw)), Some([-18620.0, 104730.0, 3338.0]));
        assert_eq!(s.joined((pw, north_pw), (w, north_w)), Some(seam_north().offset));
        // Between the gates but beyond every gate's reach: no joining.
        let between_w = [4500.0, 8000.0, 0.0];
        let between_pw = [4500.0 + 19082.7, 8000.0 - 110106.8, -3327.5];
        assert_eq!(s.joined((w, between_w), (pw, between_pw)), None);
    }
}
