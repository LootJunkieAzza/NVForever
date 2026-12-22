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
/// against each other by that much [design, #8713]. The walk-through's
/// hysteresis and landing in nvf-play absorb the tilt (see
/// `seamless::seam::SEAM_HYST`).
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
/// inactive, every query answers as if the table were empty of effect. A seam
/// can also be held shut ([`Seams::set_closed`]): the engine does so while its
/// gate is locked against the player, and every query then answers as if that
/// seam were not in the table, so the gate is an ordinary door (its prompt, its
/// lock message, its travel) until it is unlocked [design, #8713].
#[derive(Default, Clone, Debug)]
pub struct Seams {
    seams: Vec<Seam>,
    pub active: bool,
    /// The `door` of each seam held shut.
    closed: Vec<FormId>,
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

    /// Hold the seam of `door` (either side) shut, or let it open again. Whether that
    /// changed anything: false for a door of no seam, or a seam already so. A locked
    /// gate stays a classic door until it is unlocked, with the prompt and the lock
    /// message of any door [design, #8713].
    pub fn set_closed(&mut self, door: FormId, closed: bool) -> bool {
        let Some(key) = self.seams.iter().find(|s| s.door == door || s.partner == door).map(|s| s.door) else { return false };
        match (closed, self.closed.iter().position(|&d| d == key)) {
            (true, None) => self.closed.push(key),
            (false, Some(i)) => {
                self.closed.swap_remove(i);
            }
            _ => return false,
        }
        true
    }

    fn is_open(&self, s: &Seam) -> bool {
        !self.closed.contains(&s.door)
    }

    /// The seam for `door` (either side), and whether `door` is the partner side. A seam
    /// held shut ([`Seams::set_closed`]) is not found.
    pub fn of_door(&self, door: FormId) -> Option<(&Seam, bool)> {
        self.open().find_map(|s| {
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
    /// already require the seam in effect. A seam held shut is not found.
    pub fn offset_via(&self, door: FormId) -> Option<(FormId, [f32; 3])> {
        self.open().find_map(|s| {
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
    /// #8713]): the seam whose conversion puts `b` nearest `a` wins, so a position
    /// between two gates joins through the gate it stands nearest through, and only
    /// a position beyond reach of every gate joins through none.
    pub fn joined(&self, a: (FormId, [f32; 3]), b: (FormId, [f32; 3])) -> Option<[f32; 3]> {
        if a.0 == b.0 {
            return Some([0.0; 3]);
        }
        if !self.active {
            return None;
        }
        let mut best: Option<(f32, [f32; 3])> = None;
        for s in self.open() {
            let (a_door, b_door, off) = if s.world == a.0 && s.partner_world == b.0 {
                (s.door_pos, s.partner_pos, s.offset)
            } else if s.partner_world == a.0 && s.world == b.0 {
                (s.partner_pos, s.door_pos, neg(s.offset))
            } else {
                continue;
            };
            if dist2(a.1, a_door) > SEAM_REACH * SEAM_REACH || dist2(b.1, b_door) > SEAM_REACH * SEAM_REACH {
                continue;
            }
            // b in a's frame: b_pos - off (off maps a's frame into b's).
            let into = neg(off);
            let converted = [b.1[0] + into[0], b.1[1] + into[1], b.1[2] + into[2]];
            let near = dist2(a.1, converted);
            if best.as_ref().is_none_or(|(d, _)| near < *d) {
                best = Some((near, into));
            }
        }
        best.map(|(_, into)| into)
    }

    /// The translation bringing a position of `from`'s frame into `to`'s through the
    /// seam of the pair nearest `near` (a position in `to`'s frame), when `near` is
    /// within [`SEAM_REACH`] of that seam's `to`-side door opening: a stored spot far
    /// past its own door (a stale detection measure, past where a view-only actor is
    /// still measured) still converts while the anchor side stands near a door. `None`
    /// in one space, while the table is inactive, or beyond reach of every seam of the
    /// pair.
    pub fn offset_near(&self, to: FormId, near: [f32; 3], from: FormId) -> Option<[f32; 3]> {
        if to == from || !self.active {
            return None;
        }
        let mut best: Option<(f32, [f32; 3])> = None;
        for s in self.open() {
            let (door_pos, into) = if s.world == to && s.partner_world == from {
                (s.door_pos, neg(s.offset))
            } else if s.partner_world == to && s.world == from {
                (s.partner_pos, s.offset)
            } else {
                continue;
            };
            let d = dist2(near, door_pos);
            if best.as_ref().is_none_or(|(b, _)| d < *b) {
                best = Some((d, into));
            }
        }
        best.filter(|(d, _)| *d <= SEAM_REACH * SEAM_REACH).map(|(_, into)| into)
    }

    /// `pos` (in `from`'s frame) brought into `to`'s frame across a seam gate:
    /// [`Seams::joined`]'s translation, or failing that [`Seams::offset_near`]'s (only
    /// the anchor side near a door, and `pos` beyond reach of every `from`-side door:
    /// near one of those, a failed join means the anchor is at another gate of the
    /// pair, whose offset would misplace `pos` by the gates' own separation). Identity
    /// in one space, `None` when no seam joins the two within reach. `near` is a
    /// position in `to`'s frame, for the reach test.
    pub fn try_into_frame(&self, to: FormId, near: [f32; 3], from: FormId, pos: [f32; 3]) -> Option<[f32; 3]> {
        if let Some(into) = self.joined((to, near), (from, pos)) {
            return Some([pos[0] + into[0], pos[1] + into[1], pos[2] + into[2]]);
        }
        let reach2 = SEAM_REACH * SEAM_REACH;
        let near_own_door = self.open().any(|s| {
            let door = if s.world == to && s.partner_world == from {
                Some(s.partner_pos)
            } else if s.partner_world == to && s.world == from {
                Some(s.door_pos)
            } else {
                None
            };
            door.is_some_and(|d| dist2(pos, d) <= reach2)
        });
        if near_own_door {
            return None;
        }
        let into = self.offset_near(to, near, from)?;
        Some([pos[0] + into[0], pos[1] + into[1], pos[2] + into[2]])
    }

    /// [`Seams::try_into_frame`], `pos` unchanged when no seam joins the two.
    pub fn into_frame(&self, to: FormId, near: [f32; 3], from: FormId, pos: [f32; 3]) -> [f32; 3] {
        self.try_into_frame(to, near, from, pos).unwrap_or(pos)
    }

    /// Every seam (either side), held shut or not, for building engine-side tables that
    /// follow [`Seams::set_closed`] themselves.
    pub fn seams(&self) -> &[Seam] {
        &self.seams
    }

    /// The seams not held shut ([`Seams::set_closed`]).
    pub fn open(&self) -> impl Iterator<Item = &Seam> + '_ {
        self.seams.iter().filter(|s| self.is_open(s))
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

    /// A seam held shut (its gate locked) answers no query, as if it were not in the table,
    /// from either of its doors, while the other seams are as before; letting it open
    /// again restores every answer.
    #[test]
    fn a_seam_held_shut_answers_nothing_until_it_is_let_open() {
        let mut s = Seams::default();
        s.push(seam());
        s.push(seam_north());
        s.active = true;
        let (w, pw) = (FormId(0xDA726), FormId(0x12D94D));
        let (east_w, east_pw) = ([100.0, 0.0, 0.0], [19082.7 + 100.0, -110106.8, -3327.5]);
        assert!(!s.set_closed(FormId(9), true), "a door of no seam");
        assert!(s.set_closed(FormId(0x116423), true), "the partner side holds the pair shut");
        assert!(!s.set_closed(FormId(0x11641F), true), "already shut");
        for door in [0x11641F, 0x116423] {
            assert!(s.of_door(FormId(door)).is_none() && s.offset_via(FormId(door)).is_none(), "0x{door:X}");
        }
        assert_eq!(s.joined((w, east_w), (pw, east_pw)), None);
        assert_eq!(s.open().map(|x| x.door).collect::<Vec<_>>(), vec![FormId(0x116420)]);
        assert_eq!(s.seams().len(), 2, "the table still holds both, for the engine's own tables");
        // The other gate is as it was.
        assert!(s.of_door(FormId(0x116424)).is_some() && s.offset_via(FormId(0x116420)).is_some());
        assert!(s.set_closed(FormId(0x11641F), false), "unlocked");
        assert!(!s.set_closed(FormId(0x116423), false), "already open");
        assert_eq!(s.joined((w, east_w), (pw, east_pw)), Some([-19082.7, 110106.8, 3327.5]));
        assert!(s.of_door(FormId(0x11641F)).is_some());
    }

    /// #8713: a position in the other worldspace comes into this one's frame by the
    /// seam offset (a mole rat at Wasteland (-9500, 102700) reads 74 units from a
    /// player just inside at Freeside (9450, -7250), not ~111735 across the pair);
    /// in one space it is identity, beyond reach or inactive it is unchanged;
    /// an anchor near its door alone converts a spot far past its own door.
    #[test]
    fn into_frame_translates_across_the_seam_only() {
        let (w, f) = (FormId(0x000DA726), FormId(0x0012D94D));
        let off = [19082.7, -110106.8, -3327.5];
        let mut seams = Seams { active: true, ..Default::default() };
        seams.push(Seam { door: FormId(0x0011641F), partner: FormId(0x00116423), world: w, partner_world: f, offset: off, door_pos: [-9722.0, 102905.0, 4352.0], partner_pos: [9360.7, -7201.8, 1024.5] });
        let rat = [-9500.0, 102700.0, 4335.0];
        let player = [9450.0, -7250.0, 1020.0];
        let in_rat = seams.into_frame(w, rat, f, player);
        assert!((in_rat[0] - rat[0]).hypot(in_rat[1] - rat[1]) < 400.0, "the player reads near the rat in its frame: {in_rat:?}");
        assert_eq!(seams.into_frame(f, player, f, player), player, "one space is identity");
        assert_eq!(seams.into_frame(w, rat, w, rat), rat);
        // Anchor beyond SEAM_REACH of every door of the pair (the Wasteland door
        // at [-9722, 102905, 4352] and the Freeside door at [9360.7, -7201.8,
        // 1024.5] alike): unchanged, whichever side anchors.
        let far = [0.0, 0.0, 0.0];
        assert_eq!(seams.into_frame(w, far, f, player), player, "beyond reach: unchanged");
        assert_eq!(seams.into_frame(f, far, w, rat), rat, "beyond reach the other way: unchanged");
        // Anchor near its door, pos far past its own door (a stale detection
        // measure): converts by the anchor side alone.
        let deep = [29360.7, -7201.8, 1024.5];
        assert_eq!(seams.into_frame(w, rat, f, deep), [deep[0] - off[0], deep[1] - off[1], deep[2] - off[2]], "anchor-side reach converts a stale spot");
        seams.active = false;
        assert_eq!(seams.into_frame(w, rat, f, player), player, "inactive seam: unchanged");
    }

    fn two_gates() -> Seams {
        // Freeside's east and north gates join the same world pair [observed:
        // fnvtool over FalloutNV.esm], offsets about 5,600 apart, 9,000 apart in
        // the world frame here.
        let (w, pw) = (FormId(0xDA726), FormId(0x12D94D));
        let east = [19075.6_f32, -110146.6, -3327.5];
        let north = [18279.6_f32, -104535.5, -3327.7];
        let mut s = Seams { active: true, ..Default::default() };
        s.push(Seam { door: FormId(0x11641F), partner: FormId(0x116423), world: w, partner_world: pw, offset: east, door_pos: [0.0; 3], partner_pos: east });
        s.push(Seam { door: FormId(0x116420), partner: FormId(0x116424), world: w, partner_world: pw, offset: north, door_pos: [9000.0, 0.0, 0.0], partner_pos: [9000.0 + north[0], north[1], north[2]] });
        s
    }

    /// #8713: the anchor at the north gate must not convert a spot standing at the
    /// east gate through the north offset (about 5,600 units of false nearness);
    /// a spot past every door of its own side still converts by the anchor's gate.
    #[test]
    fn try_into_frame_does_not_convert_through_the_wrong_gate() {
        let s = two_gates();
        let (w, pw) = (FormId(0xDA726), FormId(0x12D94D));
        let east = [19075.6_f32, -110146.6, -3327.5];
        let north = [18279.6_f32, -104535.5, -3327.7];
        let anchor = [9100.0, 0.0, 0.0];
        let at_east = [east[0] + 100.0, east[1], east[2]];
        assert_eq!(s.joined((w, anchor), (pw, at_east)), None, "no one gate has both within reach");
        assert_eq!(s.try_into_frame(w, anchor, pw, at_east), None, "not through the north gate");
        assert_eq!(s.into_frame(w, anchor, pw, at_east), at_east, "unchanged");
        // Past every partner-side door: the anchor's gate still serves.
        let deep = [9000.0 + north[0] + 20000.0, north[1], north[2]];
        assert_eq!(s.try_into_frame(w, anchor, pw, deep), Some([deep[0] - north[0], deep[1] - north[1], deep[2] - north[2]]));
        // The same gate converts, and an unjoined pair does not.
        assert_eq!(s.try_into_frame(w, anchor, pw, [9000.0 + north[0] + 100.0, north[1], north[2]]), Some(anchor));
        assert_eq!(s.try_into_frame(FormId(7), anchor, pw, at_east), None, "an unjoined pair");
        assert_eq!(s.try_into_frame(w, anchor, FormId(7), at_east), None, "an unjoined pair, either way");
        assert_eq!(s.try_into_frame(w, anchor, w, anchor), Some(anchor), "one space is identity");
    }

    /// #8713: with both points between the gates (the sums of door distances tie,
    /// east pushed first), the gate that converts `b` nearest `a` wins.
    #[test]
    fn joined_picks_the_gate_b_converts_nearest_through() {
        let (w, pw) = (FormId(0xDA726), FormId(0x12D94D));
        let east = [19075.6_f32, -110146.6, -3327.5];
        let north = [18279.6_f32, -104535.5, -3327.7];
        let mut s = Seams { active: true, ..Default::default() };
        s.push(Seam { door: FormId(0x11641F), partner: FormId(0x116423), world: w, partner_world: pw, offset: east, door_pos: [5000.0, 0.0, 0.0], partner_pos: [5000.0 + east[0], east[1], east[2]] });
        s.push(Seam { door: FormId(0x116420), partner: FormId(0x116424), world: w, partner_world: pw, offset: north, door_pos: [0.0; 3], partner_pos: north });
        let a = [2500.0, 0.0, 0.0];
        // Equidistant from both partner doors, nearer `a` converted through north.
        let b = [22860.9_f32, -105602.3, -3327.6];
        assert_eq!(s.joined((w, a), (pw, b)), Some([-north[0], -north[1], -north[2]]));
    }
}
