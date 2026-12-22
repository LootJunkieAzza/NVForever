//! Seamless locations (#8713, docs/design/seamless-locations.md): the
//! `seamless-locations` row, the gate pairs joined as one opening, and
//! building [`fnv_sim::seam::Seams`] into the game.
//!
//! Freeside's three gates [owner 2026-12-17 east; all three 2026-12-18]:
//! east (0x0011641F in WastelandNV, 0x00116423 in FreesideNorthWorld), north
//! (0x00116420, 0x00116424, the same pair of worldspaces ~9,000 units away)
//! and Strip (0x0013BB0D in TheStripWorldNew, 0x00116425 in FreesideWorld),
//! whose openings coincide under one translation each [observed: fnvtool
//! over FalloutNV.esm]. A pair whose refs or DOOR bounds are missing (a mod
//! removed it) is skipped with a warning, never guessed.
//!
//! The table is built from the placed refs once the script runtime exists
//! (its `Game` owns `seams`), and rebuilt into a fresh `Game` if the runtime
//! is remade; [`SeamFrames`] keeps the template and both openings' frames.

use crate::script::ScriptState;
use crate::settings::{add_setting, Setting};
use crate::sim::SimState;
use crate::{PlayData, PlaySet, PlayWorld};
use bevy::prelude::*;
use fnv_sim::seam::{Seam, Seams};
use fnv_sim::FormId;
use fnv_world::doorway::{door_frame, DoorFrame};
use std::collections::HashMap;

/// The gate pairs joined as one opening (outside, inside), east first
/// [design, owner 2026-12-17; north and Strip gates added 2026-12-18]:
/// the east gate (0x0011641F in WastelandNV 0x000DA726, 0x00116423 in
/// FreesideNorthWorld 0x0012D94D), the north gate (0x00116420 in
/// WastelandNV, 0x00116424 in FreesideNorthWorld, about 9,000 units from
/// the east gate in each worldspace [observed: fnvtool over
/// FalloutNV.esm]) and the Strip gate (0x0013BB0D in TheStripWorldNew
/// 0x0013B308, 0x00116425 in FreesideWorld 0x0010BEEA: a different pair of
/// worldspaces, so nothing here may assume WastelandNV/FreesideNorth).
/// The east pair's doors are exactly a half turn apart; the north pair is
/// 0.10 rad off and the Strip pair 0.11 rad off [observed]: each seam's
/// offset still maps opening centre to opening centre and each frame stays
/// its own door's (see [`SEAM_HYST`]).
pub const SEAM_DOORS: &[(u32, u32)] = &[(0x0011641F, 0x00116423), (0x00116420, 0x00116424), (0x0013BB0D, 0x00116425)];

/// The height each seam's offset is trimmed by, game units (key: the outside door,
/// [`SEAM_DOORS`]'s first) [observed: physics floors at the walk-throughs, both ways,
/// 2026-12-19]. The offset's height is the forcefields' centre to centre (the doors', where
/// there are none), which does not put the two worlds' floors level at an opening: the
/// feet carried through are put down on the floor of the world entered, so the difference
/// is a step of the player's eye in the frame of the crossing, and of the far floor against
/// the near one in the picture through the opening. Walking in and out, the floor put down
/// on less the feet carried through was (positive: the eye popped up)
///
/// | gate | in | out | trim | in, out after |
/// |---|---|---|---|---|
/// | east | -5.1 | -5.2 | none | the same |
/// | north | +14.8 | -28.1 | +21.5 | -6.7, -6.6 |
/// | Strip | +25.8 | -26.0 | +25.9 | -0.1, -0.1 |
///
/// A trim raises the offset: it lowers the step going in and raises the one coming out by
/// as much, so half the difference leaves both alike (east's, and the north's, rest a few
/// units under the walking height: the landing is that far down a threshold). One number
/// in the one offset the flip and the staged root's parent transform both read, so the
/// walk and the picture agree [design].
pub const SEAM_FLOOR_TRIM: &[(u32, f32)] = &[(0x00116420, 21.5), (0x0013BB0D, 25.9)];

/// One chain-link gate standing in a seam opening: its reference, the seam
/// door pair of its opening (`door` in its own worldspace, `partner` in the
/// other), and whether its "Open" pose must be mirrored to swing outward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeamGate {
    pub gate: u32,
    pub door: u32,
    pub partner: u32,
    /// The model's "Open" swings both leaves to its local +y. Outward, away
    /// from Freeside, is local -y for the three Freeside-side gates, so their
    /// animated pose is mirrored across the gate's local xz-plane (y -> -y)
    /// for drawing and collision alike; the Mojave/Strip-side gates already
    /// open outward as stored. [observed: fnvtool over FalloutNV.esm and the
    /// model, 2026-12-18]
    pub mirrored: bool,
}

impl SeamGate {
    /// Whether a staged place led through `door`/`partner` (in either
    /// orientation: after a walk-through swap the place left is staged, its
    /// doors exchanged) is this gate's seam.
    pub fn matches(&self, door: u32, partner: u32) -> bool {
        (door == self.door && partner == self.partner) || (door == self.partner && partner == self.door)
    }
}

/// The chain-link gates standing in the seam openings, one in each
/// worldspace at each of Freeside's three exterior gates, all of base STAT
/// 0x00167F06 `NVFreesideStripDoor`
/// (`architecture\freeside\NVFreesideStripDoor.NIF`): East 0x00169450
/// (WastelandNV) / 0x0016AE37 (FreesideNorthWorld), North 0x00169401 /
/// 0x0016AE0A, Strip 0x001693CE (TheStripWorldNew) / 0x0016AFD3
/// (FreesideWorld) [observed: fnvtool over FalloutNV.esm, 2026-12-18]. The
/// model has "Open" and "Close" sequences moving `NVFreeGateLFT01` and
/// `NVFreeGateRGT01`, each with its own bhkRigidBody, and a MOPP static frame
/// [observed: fnvtool nif decode]; as a STAT it is drawn flattened and its
/// sequences never play, so vanilla shows it closed. Rigged as in-place
/// doors (nvforever `world.rs`, `phys::prepare`) purely so the leaves open
/// for the seam ([`gates`]), each gate only for its own seam; closed at rest
/// a gate keeps the model's stored pose, the static's look and collision.
pub const SEAM_GATES: &[SeamGate] = &[
    SeamGate { gate: 0x00169450, door: 0x0011641F, partner: 0x00116423, mirrored: false },
    SeamGate { gate: 0x0016AE37, door: 0x00116423, partner: 0x0011641F, mirrored: true },
    SeamGate { gate: 0x00169401, door: 0x00116420, partner: 0x00116424, mirrored: false },
    SeamGate { gate: 0x0016AE0A, door: 0x00116424, partner: 0x00116420, mirrored: true },
    SeamGate { gate: 0x001693CE, door: 0x0013BB0D, partner: 0x00116425, mirrored: false },
    SeamGate { gate: 0x0016AFD3, door: 0x00116425, partner: 0x0013BB0D, mirrored: true },
];

/// The leaf backing shapes of the gates' model: each leaf is double-skinned
/// [observed: fnvtool nif decode of
/// `meshes\architecture\freeside\nvfreesidestripdoor.nif`]: under hinge node
/// `NVFreeGateLFT01` the shape `NVFreeGateLFT01:1` wears
/// `NV_StripWall01` (a solid wall panel, 392 vertices) beside `:2` in
/// `chainlinkfencekit01` (1,169 vertices), and under `NVFreeGateRGT01`
/// `:1` (388 vertices, the same wall) beside `:2` chain-link (1,036).
/// Vanilla shows the pair closed, chain-link out and solid backs in; with
/// the row on the leaves stand open beside the player and read as a solid
/// panel behind the mesh [observed: owner's screenshot; control
/// 99994-portaltex-east-vanilla, identical sandwich with the row off].
/// A seam-gate rig therefore hides these two shapes while the row is on
/// (nvforever `doors::seam_backings`); the static frame's own wall shape
/// (`NVFreesideStripDoor01:1`) and the latch's chain-link are not leaves
/// and stay. The base STAT has a few smaller placed refs besides the six
/// gates [observed: fnvtool world refs]; they are not seam gates, are drawn
/// flat as before, and keep their backings.
/// The frame's wall shape ([`GATE_FRAME_SHAPE`]) carries the same panels
/// behind the fence sections beside the passage [observed: portaltex
/// frames with only the leaf backings hidden], but in one shape with the
/// arch band and pillars (8,824 vertices, 3,870 triangles, z to 1,095 over
/// the passage [observed: fnvtool nif decode]), so it cannot be hidden
/// whole. While the row is on, a seam-gate rig draws a filtered clone of
/// it with the fence backing triangles removed by the local rules at
/// [`GATE_FRAME_PANEL_OUT_X`] and [`GATE_FRAME_SIDE_MIN_X`] (nvforever
/// `doors::seam_backings`); the model's collision and the row-off picture
/// are its own.
pub const GATE_BACKING_SHAPES: &[&str] = &["NVFreeGateLFT01:1", "NVFreeGateRGT01:1"];

/// Whether `shape` (a shape name in the gate model) is one of its leaf
/// backing shapes ([`GATE_BACKING_SHAPES`]).
pub fn is_gate_backing_shape(shape: &str) -> bool {
    GATE_BACKING_SHAPES.iter().any(|n| n.eq_ignore_ascii_case(shape))
}

/// The gate frame's wall shape: the arch band, the pillars and the fence
/// wall beside the passage in one shape ([observed: fnvtool nif decode of
/// `meshes\architecture\freeside\nvfreesidestripdoor.nif`]). Its fence
/// backing triangles are filtered out on seam gates while the
/// seamless-locations row is on ([`GATE_FRAME_PANEL_OUT_X`]); the smaller
/// placed refs of the same base keep the original mesh untouched.
pub const GATE_FRAME_SHAPE: &str = "NVFreesideStripDoor01:1";

/// The fence regions of [`GATE_FRAME_SHAPE`] in model units, measured on
/// its decoded triangles [observed: fnvtool nif decode and raycasts of
/// the portaltex sideways views, 2026-12-21]: the passage centre is
/// x = 7.5 (as [`PASSAGE_CENTRE_X`]); the jamb inner faces stand at
/// |x − centre| ≲ 292 and the pillars' outer faces at ≳ 345, with the
/// solid wall behind the side chain-link (itself at 265–315) on planes
/// at 295–325 running the passage's depth, and the front/back fence wall
/// beginning just outside 400 from the centre (nearest vertices
/// x −397.3/+409.4), running to |x| 780 below z ≈ 400 and rising at the
/// far ends into pilasters to z ≈ 785. The filter (nvforever
/// `doors::seam_backings`) drops a triangle with any vertex in the side
/// band ([`GATE_FRAME_SIDE_MIN_X`]..=[`GATE_FRAME_SIDE_MAX_X`] below
/// [`GATE_FRAME_SIDE_TOP_Z`]), any vertex outside the pillars below
/// [`GATE_FRAME_PANEL_TOP_Z`], or every vertex outside the pillars:
/// 1,655 of the shape's 3,870 triangles go, no kept triangle carries a
/// fence vertex below the bands, and the side band's extra drops include
/// no arch triangle (centroid z ≥ 450), so the arch band, the jamb faces
/// and the pillar outers stand.
pub const GATE_FRAME_CENTRE_X: f32 = 7.5;
pub const GATE_FRAME_PANEL_OUT_X: f32 = 400.0;
pub const GATE_FRAME_PANEL_TOP_Z: f32 = 450.0;
pub const GATE_FRAME_SIDE_MIN_X: f32 = 292.0;
pub const GATE_FRAME_SIDE_MAX_X: f32 = 340.0;
pub const GATE_FRAME_SIDE_TOP_Z: f32 = 420.0;

/// The seam gate whose reference is `form_id`, if any ([`SEAM_GATES`]).
pub fn seam_gate(form_id: u32) -> Option<&'static SeamGate> {
    SEAM_GATES.iter().find(|g| g.gate == form_id)
}

/// Whether `form_id` is one of the seam's gate references ([`SEAM_GATES`]).
pub fn is_seam_gate(form_id: u32) -> bool {
    seam_gate(form_id).is_some()
}

/// Whether the gate `form_id`'s animated pose must be mirrored to open
/// outward ([`SeamGate::mirrored`]): false for non-gates and for the gates
/// that already open outward as stored.
pub fn gate_opens_mirrored(form_id: u32) -> bool {
    seam_gate(form_id).is_some_and(|g| g.mirrored)
}

/// The passage of the gates' own model (`NVFreesideStripDoor`) at its leaf hinge
/// plane, in model units, measured from the model's triangles [observed:
/// fnvtool nif decode of `meshes\architecture\freeside\nvfreesidestripdoor.nif`]:
/// the hinge line of `NVFreeGateLFT01`/`NVFreeGateRGT01` is at local y = 71.5;
/// at that plane the arch's inner faces stand at local x −275.7 and +290.0
/// (centre 7.5, half width 282.9) and the arch's underside over the middle is
/// at local z 571.7, well above the leaves' top (local z 322).
///
/// The seam's frame is this passage, not the forcefield door's rectangle
/// (482 × 321 at the east gate), which is narrower and lower than the passage:
/// the portal quad on it had its edges in the open passage, where the near
/// world past the plane showed beside it (straight lines on the ground past
/// the jambs) and the near gate's leaves were cut at its edge; and keyed to
/// the forcefields the two passages lay 20 units apart in depth and 35 across
/// [observed: owner's playtest 2026-12-19]. Keyed to the passage, each
/// world's frame is its own arch's opening and the two coincide in plan under
/// the seam offset (the gates are a half turn apart about the passage centre;
/// north and Strip a few degrees off, as their forcefields are [observed]).
/// The arch is symmetric about the passage centre's vertical plane
/// (x = 7.5) within a few units [observed: the model's triangles], so the
/// half turn maps the passage onto itself.
const PASSAGE_CENTRE_X: f32 = 7.5;
const PASSAGE_HINGE_Y: f32 = 71.5;
const PASSAGE_HALF_WIDTH: f32 = 283.0;
/// To the arch's underside over the passage's middle (local z 571.7, rounded
/// down a touch): the opening the portal must cover is the whole arch mouth,
/// above the leaves as well as between them.
const PASSAGE_HEIGHT: f32 = 565.0;

/// The seam opening of `door`'s gate ([`SEAM_GATES`]): the gate model's
/// passage at its leaf hinge plane, from the gate reference's placement,
/// facing the gate's own world's side (where arrivals into that world stand,
/// as [`door_frame`]'s normal does). `None` when `door` is no seam door or its
/// gate reference is missing or laid on its side, so the caller falls back to
/// the forcefield door's own frame.
pub fn passage_frame(refs: &fnv_sim::RefTable, door: u32) -> Option<DoorFrame> {
    let gate = SEAM_GATES.iter().find(|g| g.door == door)?;
    let g = refs.get(FormId(gate.gate))?;
    let scale = g.scale.unwrap_or(1.0);
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let r = fnv_world::transform::ref_rotation(g.rot);
    if r[8] < fnv_world::doorway::UPRIGHT_MIN {
        return None;
    }
    // Model +y in world space (the matrix's second column): for every gate
    // its own world's arrival side, the way its stored "Open" swings (§2 of
    // the design notes). Whether the drawn pose is mirrored to swing outward
    // ([`SeamGate::mirrored`]) does not change which side is the world's own.
    let len = r[1].hypot(r[4]);
    if len < 1e-4 {
        return None;
    }
    let n = [r[1] / len, r[4] / len];
    let local = [PASSAGE_CENTRE_X * scale, PASSAGE_HINGE_Y * scale, 0.0];
    let origin = [
        g.pos[0] + r[0] * local[0] + r[1] * local[1] + r[2] * local[2],
        g.pos[1] + r[3] * local[0] + r[4] * local[1] + r[5] * local[2],
        g.pos[2] + r[6] * local[0] + r[7] * local[1] + r[8] * local[2],
    ];
    Some(DoorFrame { origin, n, half_width: PASSAGE_HALF_WIDTH * scale, height: PASSAGE_HEIGHT * scale })
}

/// Whether `form_id` is one of the seam door pairs' doors (either side of
/// East, North or the Strip). Their model (`forcefieldrightimpact01.nif`)
/// carries one keyframed hull slab spanning the opening [observed: fnvtool
/// collide/phys over FalloutNV.esm, 2026-12-18], solid to characters: left
/// in physics it stops a walker a capsule-radius before the opening plane,
/// so the feet never cross it.
pub fn is_seam_door(form_id: u32) -> bool {
    SEAM_GATES.iter().any(|g| g.door == form_id || g.partner == form_id)
}

/// The six seam doors, each once (both sides of the three pairs): what the tests walk.
#[cfg(test)]
fn seam_door_ids() -> [u32; 6] {
    let mut ids = [0u32; 6];
    let mut n = 0;
    for gate in SEAM_GATES {
        for id in [gate.door, gate.partner] {
            if !ids[..n].contains(&id) {
                ids[n] = id;
                n += 1;
            }
        }
    }
    ids
}

/// The index in [`SEAM_DOORS`] of the pair `form_id` is a door of.
fn pair_of(form_id: u32) -> Option<usize> {
    SEAM_DOORS.iter().position(|&(a, b)| form_id == a || form_id == b)
}

/// Whether physics builds no collision for `form_id`'s forcefield slab:
/// only while its seam is in effect (`bypassed`, from [`seam_doors_bypassed`]:
/// a bit for each [`SEAM_DOORS`] pair). With the row off the slab stands exactly
/// as before [owner rule, 2026-12-18: row off = as before], and so does that of
/// a pair held as a door while its gate is locked ([`hold_locked_seams`]); with
/// a seam in effect, the passage is barred by the closed gate leaves only until
/// they swing.
pub fn forcefield_skipped(form_id: u32, bypassed: u8) -> bool {
    pair_of(form_id).is_some_and(|i| bypassed & (1 << i) != 0)
}

/// Which seams are in effect, a bit for each [`SEAM_DOORS`] pair, as last
/// written by [`gates`] each frame from `Game::seams` (the row on, and the
/// pair's gate not locked). Cell preparation runs off the main thread with no
/// `Game` at hand, so it consults this instead; [`gates`] writes `RefChanged`
/// for the doors of a pair when its bit flips, and physics rebuilds their
/// collision under the new value.
static SEAM_BYPASSED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn seam_doors_bypassed() -> u8 {
    SEAM_BYPASSED.load(std::sync::atomic::Ordering::Relaxed)
}

fn set_seam_doors_bypassed(mask: u8) {
    SEAM_BYPASSED.store(mask, std::sync::atomic::Ordering::Relaxed);
}

/// The settings row (`seamless-locations`, NVF Features › World Interaction),
/// off by default; greyed without Seamless doors (settings layout `NEEDS`).
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct SeamSettings {
    pub on: bool,
}

/// Both openings' frames by door FormID, and the built seam table as a
/// template for (re)building `Game::seams`. Written by [`ensure_built`].
#[derive(Resource, Default, Debug)]
pub struct SeamFrames {
    pub frames: HashMap<u32, DoorFrame>,
    pub table: Vec<Seam>,
}

pub(super) fn build(app: &mut App) {
    app.init_resource::<SeamSettings>()
        .init_resource::<SeamFrames>()
        .add_systems(Update, (ensure_built, hold_locked_seams).chain().in_set(PlaySet::Physics).before(super::stage::stage))
        .add_systems(Update, (load_far_side, walk_through).chain().in_set(PlaySet::Physics).after(super::stage::stage).before(super::fade::run))
        // After `stage` (this frame's `seams.active`); the physics poses the new target
        // the next frame: `PhysSystems` runs before `stage` (through the player's
        // `place_camera`), so ordering `gates` before it would close a cycle.
        .add_systems(Update, gates.in_set(PlaySet::Physics).after(super::stage::stage));
    add_setting(
        app,
        Setting {
            key: "seamless-locations",
            group: crate::pause::GROUP_MENUS,
            label: "Seamless locations",
            note: "On: walk into Freeside through its east, north and Strip gates with no loading screen, seeing the other side through the gate. Needs Seamless doors. Off: the gates travel as doors.",
            switches: "",
            get: |w| w.resource::<SeamSettings>().on,
            set: |w, on| w.resource_mut::<SeamSettings>().on = on,
            slider: None,
        },
    );
}

/// One door's forcefield frame: its DOOR record's bounds and placement, facing
/// where its arrivals stand: its partner's XTEL (its own XTEL is in the other
/// worldspace's coordinates). `None` when a ref is missing or neither side's
/// bounds make a frame (no marker fallback: a seam needs the measured opening).
///
/// A door whose own bounds are degenerate takes its partner's base bounds
/// instead, scaled by its own placement: the Strip gate's outside door
/// 0x0013BB0D (base `VFSStripGateToFreeside`) has an all-zero OBND while its
/// partner 0x00116425 carries the same forcefield-door bounds as the other
/// gates' [observed: fnvtool over FalloutNV.esm; design, #8713: the two
/// bases are the same gate model, so the partner's measured opening is this
/// door's opening at its own scale]. Logged once per such door (this runs
/// once per data set, from [`ensure_built`]).
fn forcefield_frame(d: &PlayData, sim: &SimState, door: u32, partner: u32) -> Option<DoorFrame> {
    let r = sim.refs.get(FormId(door))?;
    let partner_ref = sim.refs.get(FormId(partner))?;
    let front = partner_ref.teleport?.pos;
    let scale = r.scale.unwrap_or(1.0);
    let bounds_of = |base: u32| fnv_world::placed::door_record(d.lo, d.schema, base).and_then(|rec| rec.bounds);
    if let Some(f) = bounds_of(r.base.0).and_then(|b| door_frame(r.pos, r.rot, scale, b, front)) {
        return Some(f);
    }
    let f = bounds_of(partner_ref.base.0).and_then(|b| door_frame(r.pos, r.rot, scale, b, front))?;
    info!("seamless: seam frame of door 0x{door:08X}: its own bounds are degenerate, so it takes partner 0x{partner:08X}'s bounds at its own scale");
    Some(f)
}

/// One door's seam frame, its forcefield frame ([`forcefield_frame`]) and its
/// worldspace. The seam frame is its gate model's passage ([`passage_frame`])
/// when the gate reference stands, else the forcefield frame.
fn seam_frame(d: &PlayData, sim: &SimState, door: u32, partner: u32) -> Option<(DoorFrame, Option<DoorFrame>, FormId)> {
    let r = sim.refs.get(FormId(door))?;
    let world = r.cell.and_then(|c| sim.refs.world_of(c)).or_else(|| r.stored_in.and_then(|c| sim.refs.world_of(c)))?;
    let forcefield = forcefield_frame(d, sim, door, partner);
    let frame = passage_frame(sim.refs, door).or(forcefield)?;
    Some((frame, forcefield, world))
}


/// Build the seam table from the placed refs (once per data set), and copy it
/// into the game's `Game::seams` whenever that is empty (a fresh runtime).
/// A pair with a missing ref or bounds is skipped with one warning.
#[allow(clippy::type_complexity)] // a Bevy system: its parameters
fn ensure_built(
    d: Res<PlayWorld>,
    sim: Res<SimState>,
    mut script: Option<ResMut<ScriptState>>,
    mut frames: ResMut<SeamFrames>,
) {
    if frames.table.is_empty() && frames.frames.is_empty() {
        for &(a, b) in SEAM_DOORS {
            let (Some(fa), Some(fb)) = (seam_frame(&d, &sim, a, b), seam_frame(&d, &sim, b, a)) else {
                warn!("seamless: seam 0x{a:08X} <-> 0x{b:08X} skipped: a door ref or its bounds is missing");
                continue;
            };
            let (fa, ffa, wa) = fa;
            let (fb, ffb, wb) = fb;
            let ca = fa.centre();
            let cb = fb.centre();
            // Centre to centre in plan, as the east gate's: a pure translation,
            // the frames each door's own even where a pair is tilted off a half
            // turn (north, Strip [observed]) — see [`SEAM_HYST`]. The height is
            // the forcefields' centre to centre, where both doors stand: the two
            // gate models do not sit at one height over their floors (east:
            // outside the floor at the crossing is level with the gate's base,
            // 4352.75 against 4352.83; inside it is 12 units under it, 1019.9
            // against 1031.95 [observed: physics floor at the walk-throughs,
            // 2026-12-19]), so keying the height to the gates would step the
            // floor 12 units at the plane, against 5 with the forcefields'.
            let (za, zb) = match (ffa, ffb) {
                (Some(x), Some(y)) => (x.centre()[2], y.centre()[2]),
                _ => (ca[2], cb[2]),
            };
            let trim = SEAM_FLOOR_TRIM.iter().find(|&&(d, _)| d == a).map_or(0.0, |&(_, t)| t);
            let offset = [cb[0] - ca[0], cb[1] - ca[1], zb - za + trim];
            frames.frames.insert(a, fa);
            frames.frames.insert(b, fb);
            frames.table.push(Seam { door: FormId(a), partner: FormId(b), world: wa, partner_world: wb, offset, door_pos: ca, partner_pos: cb });
            info!("seamless: seam 0x{a:08X} <-> 0x{b:08X}, offset ({:.1}, {:.1}, {:.1})", offset[0], offset[1], offset[2]);
        }
    }
    let Some(script) = script.as_deref_mut() else { return };
    let Some(rt) = script.rt.as_mut() else { return };
    if rt.game.seams.is_empty() && !frames.table.is_empty() {
        let mut seams = Seams::default();
        for s in &frames.table {
            seams.push(*s);
        }
        rt.game.seams = seams;
    }
    // `active` is written by `stage::stage` each frame (it owns `Staged::on`,
    // which folds in Seamless doors and co-op); here only the table is kept
    // in the game.
}

/// Feet this far behind the opening's plane flip the world, and the feet put down in
/// the world entered stand at least this far in front of its plane ([`landing`]): the
/// two thresholds are one band `2 * SEAM_HYST` wide, so feet resting on the plane, or
/// pushed a little across it, never cross back and forth (#8713: twenty flips in half
/// a minute in the owner's playtest) [design].
///
/// A crossing needs nothing else: there is no arming. An earlier rule had the feet
/// walk 16 units in front of the plane first, or stand 64 behind it (a load or a
/// teleport); between the two, feet walking back into the opening just after a flip
/// stopped at the gate model's static plug collision, 51 units behind the plane, and
/// flipped nowhere: an invisible wall in front of the portal [observed: owner's
/// playtest 2026-12-19; a start 5 units behind the plane and a walk on: 47 units
/// walked, no flip in 2 s, in both worlds].
///
/// Tilted pairs (north 0.10 rad, Strip 0.11 rad off a half turn [observed]): the
/// offset is a pure translation mapping opening centre to opening centre, so the far
/// frame's plane is tilted against the near one's, and a crossing at lateral `u` lands
/// at far-frame depth `-s·cos δ + u·sin δ`: at most 299·sin(0.11) ≈ 33 units either
/// side of the far plane at the opening's edge (the passage's half width ~283 plus
/// the 16-unit slack in [`walks_through`]), none at its centre. [`landing`] puts feet
/// that land nearer than the band out along the far normal (up to ~33 units at one
/// edge of a tilted gate, nothing at the east gate), so every landing is a full band
/// from crossing back [design].
pub const SEAM_HYST: f32 = 8.0;

/// Whether feet at `local` (the opening frame's width, front and height coordinates)
/// walk through it: within the opening's width and height and [`SEAM_HYST`] behind
/// its plane or more (a load or a teleport may put them deeper).
pub fn walks_through(frame: &DoorFrame, local: [f32; 3]) -> bool {
    let [u, s, z] = local;
    u.abs() <= frame.half_width + 16.0 && z >= -64.0 && z <= frame.height && s <= -SEAM_HYST
}

/// Where feet carried into the entered world (`feet`, in its coordinates) are put
/// down: where they are when they stand [`SEAM_HYST`] or more in front of the entered
/// door's plane (`far`), else straight out along its normal to that depth.
pub fn landing(far: &DoorFrame, feet: [f32; 3]) -> [f32; 3] {
    let short = SEAM_HYST - far.local(feet)[1];
    if short <= 0.0 {
        return feet;
    }
    [feet[0] + far.n[0] * short, feet[1] + far.n[1] * short, feet[2]]
}

/// The far side of a staged seam loads for the game (#8713): the cells around the
/// far world's cell beyond the opening join the loaded area ([`Game::set_seam_cell`],
/// `fnv_game`), so their OnLoad and GameMode blocks run while the far side is drawn
/// through the opening, as a cell's do when its 3D loads, and not only when the
/// player walks in. Lamps a GameMode block switches off by day once OnLoad has run
/// were lit through the opening and went out at the walk-through, the street
/// darkening in one frame [observed: smoke frames at Freeside's east gate,
/// 2026-12-18, SCPT 0x00174E2F on the gate's night lights]. None while no seam is
/// staged; the game's world is the simulation's for the call (`with_world`), as the
/// blocks it runs need it.
///
/// [`Game::set_seam_cell`]: fnv_game::Game::set_seam_cell
fn load_far_side(
    staged: Res<super::Staged>,
    frames: Res<SeamFrames>,
    script: Option<ResMut<ScriptState>>,
    sim: Option<ResMut<SimState>>,
    mut last: Local<Option<FormId>>,
) {
    let (Some(mut script), Some(mut sim)) = (script, sim) else { return };
    let Some(rt) = script.rt.as_mut() else { return };
    let far = staged.place.as_ref().filter(|p| rt.game.seams.active && frames.frames.contains_key(&p.link.door)).map(|p| FormId(p.link.cell));
    // The same far side as last time, still loaded (a new runtime starts empty): done.
    if far == *last && far.is_some() != rt.game.seam_cells.is_empty() {
        return;
    }
    *last = far;
    match far {
        Some(c) => info!("seamless: the far side around cell 0x{:08X} loads for the game (seam)", c.0),
        None => info!("seamless: the far side unloads for the game (no seam staged)"),
    }
    crate::script::with_world(rt, &mut sim, |rt| rt.game.set_seam_cell(far));
}

/// The player's feet crossing a staged seam's opening plane (#8713): while a seam
/// place is staged and ready, the feet [`SEAM_HYST`] behind the plane within the
/// opening flip the player's world ([`PlaceSwap`] with the seam offset,
/// [`apply_swap`](super::swap::apply_swap) carrying it) and are put down in the world
/// entered at least that far in front of its plane ([`landing`]). A staged seam not
/// yet ready blocks nothing: the flip happens the first frame it is ready while the
/// feet are still behind the plane within the opening. Each flip is logged with its
/// frame, both worlds, the feet and the plane distances before and after it.
#[allow(clippy::too_many_arguments)] // a Bevy system: its parameters
fn walk_through(
    player: Option<Res<crate::player::Player>>,
    location: Option<Res<crate::Location>>,
    staged: Res<super::Staged>,
    frames: Res<SeamFrames>,
    script: Option<Res<ScriptState>>,
    sim: Option<Res<SimState>>,
    time: Res<Time>,
    frame: Option<Res<bevy::diagnostic::FrameCount>>,
    mut swaps: MessageWriter<super::PlaceSwap>,
    // When the last crossing was, in seconds (a crossing back within moments is in the log).
    mut last: Local<Option<f32>>,
) {
    let (Some(player), Some(location), Some(sim)) = (player.as_deref(), location.as_deref(), sim.as_deref()) else { return };
    let Some(place) = staged.place.as_ref().filter(|p| p.phase == super::Phase::Ready) else { return };
    if staged.crossing.is_some() || !frames.frames.contains_key(&place.link.door) {
        return;
    }
    let link = place.link;
    let feet = player.feet;
    let local = link.near.local(feet);
    // Through the narrower of the pair's two passages: the Strip-side gate stands at scale
    // 0.9 (its passage 254.7 wide against Freeside's 283), so feet that cleared the one
    // jamb were put down inside the other's collision [observed: GateParityAudit,
    // 2026-12-19, data: REFR 0x001693CE XSCL 0.9].
    let reach = DoorFrame { half_width: frames.frames.get(&link.partner).map_or(link.near.half_width, |f| f.half_width.min(link.near.half_width)), ..link.near };
    if !walks_through(&reach, local) {
        return;
    }
    let Some(rt) = script.as_deref().and_then(|s| s.rt.as_ref()) else { return };
    // Through this door's own gate, never by world pair: two gates may join
    // the same pair of worldspaces with different offsets
    // ([`Seams::offset_via`](fnv_sim::seam::Seams::offset_via)).
    let Some((_, off)) = rt.game.seams.offset_via(FormId(link.door)) else { return };
    let carried = [feet[0] + off[0], feet[1] + off[1], feet[2] + off[2]];
    let far = frames.frames.get(&link.partner);
    let there = far.map_or(carried, |f| landing(f, carried));
    let cell = sim.refs.exterior_cell_at(FormId(link.cell), there).unwrap_or(FormId(link.cell));
    swaps.write(super::PlaceSwap {
        from: *location,
        to: link.dest,
        door: link.door,
        partner: link.partner,
        cell: cell.0,
        feet: there,
        heading_deg: player.heading.to_degrees(),
        mode: super::SwapMode::Cut,
        offset: Some(off),
    });
    let now = time.elapsed_secs();
    let since = last.map_or_else(|| "the first".to_string(), |t| format!("{:.2} s after the last", now - t));
    let after = far.map_or_else(|| "?".to_string(), |f| format!("{:.1}", f.local(there)[1]));
    info!(
        "seamless: walked through 0x{:08X} into {:?} (seam), frame {}: from {:?}, feet ({:.1}, {:.1}, {:.1}) -> ({:.1}, {:.1}, {:.1}), plane distance {:.1} -> {after} (lateral {:.0}), {since} crossing",
        link.door,
        link.dest,
        frame.as_deref().map_or(0, |f| f.0),
        location,
        feet[0],
        feet[1],
        feet[2],
        there[0],
        there[1],
        there[2],
        local[1],
        local[0],
    );
    *last = Some(now);
}

/// Hold each seam gate at rest, open while seams are in effect and closed
/// while they are not (#8713) [owner 2026-12-18: with the setting on the
/// gates are already open — no swing, no sound, at game start, after a
/// load and when the row is switched on]. "In effect" is a seam of
/// `Game::seams` with `active` written by `stage::stage` this frame and its gate
/// not locked ([`hold_locked_seams`]); whether any seam is staged does not
/// matter. [`Doors::set_rest`] puts the door at rest silently (and writes the
/// simulation's flag to match, so `follow_sim` holds it there); the mirrored end
/// pose is the same one the swing reached, so drawing and collision are
/// unchanged. Checked every frame for each gate the door clock knows, so a save
/// taken with the row on and loaded with it off gets its gates snapped shut at
/// rest, and a locked gate is held shut. Unknown gates (not yet drawn or in
/// physics) are skipped until they register; a script moving one through the
/// simulation is answered the same way next frame.
fn gates(script: Option<Res<ScriptState>>, mut doors: ResMut<crate::doors::Doors>, mut changed: MessageWriter<crate::RefChanged>, mut was: Local<u8>) {
    let seams = script.as_deref().and_then(|s| s.rt.as_ref()).map(|rt| &rt.game.seams);
    let mut mask = 0u8;
    for (i, &(door, _)) in SEAM_DOORS.iter().enumerate() {
        if seams.is_some_and(|s| s.active && s.of_door(FormId(door)).is_some()) {
            mask |= 1 << i;
        }
    }
    if *was != mask {
        // The forcefield slabs stand or fall with the seam (row off, or the gate
        // locked: as before): record it for cell preparation, and rebuild the
        // collision of the doors of the pairs that changed (current and staged
        // physics both follow `RefChanged`).
        let flipped = *was ^ mask;
        *was = mask;
        set_seam_doors_bypassed(mask);
        for (i, &(a, b)) in SEAM_DOORS.iter().enumerate() {
            if flipped & (1 << i) != 0 {
                changed.write(crate::RefChanged::new(a));
                changed.write(crate::RefChanged::new(b));
            }
        }
    }
    for gate in SEAM_GATES {
        let id = gate.gate;
        let on = pair_of(gate.door).is_some_and(|i| mask & (1 << i) != 0);
        if doors.set_rest(id, on) {
            info!("seamless: gate 0x{id:08X} {}", if on { "open (seamless locations on)" } else { "closed" });
        }
    }
}

/// Hold each seam shut while its gate is locked against the player (#8713) [owner
/// 2026-12-19, Main's ruling]: either door of the pair locked (by the live reference,
/// so a script's or the console's unlock counts, and a key in the pack does) makes
/// `Game::seams` answer as if the pair were no seam ([`Seams::set_closed`]), and
/// everything built on it falls back to the ordinary door: no staging, no walk-through,
/// the gate leaves closed and the forcefield slab kept ([`gates`]), the prompt and the
/// lock message ([`crate::activate`]), the nav graph's door shut. The Strip's gate
/// (0x00116425, level 255, key 0x00119875) is locked until the greeter lets the player
/// in: seamless, it let them past the check and its first-entry setup [observed:
/// GateParityAudit, 2026-12-19]. The pair opens in the same session once unlocked.
fn hold_locked_seams(sim: Option<Res<SimState>>, script: Option<ResMut<ScriptState>>) {
    let (Some(sim), Some(mut script)) = (sim, script) else { return };
    let Some(rt) = script.rt.as_mut() else { return };
    for &(a, b) in SEAM_DOORS {
        let locked = [a, b].into_iter().any(|d| sim.world.locked_against(FormId::PLAYER_REF, FormId(d)));
        if rt.game.seams.set_closed(FormId(a), locked) {
            if locked {
                info!("seamless: seam 0x{a:08X} <-> 0x{b:08X} held as a door: its gate is locked");
            } else {
                info!("seamless: seam 0x{a:08X} <-> 0x{b:08X} opens: its gate is unlocked");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #8713: feet cross [`SEAM_HYST`] behind the plane and not before, so feet resting
    /// on the plane (or pushed back and forth over it) do not flip the world, and feet put
    /// deeper (a load, a teleport) still cross.
    #[test]
    fn a_walk_through_is_the_hysteresis_behind_the_plane_within_the_opening() {
        let f = DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 200.0, height: 300.0 };
        assert!(walks_through(&f, [0.0, -SEAM_HYST, 0.0]), "at the hysteresis");
        assert!(walks_through(&f, [0.0, -(SEAM_HYST + 56.0), 0.0]), "deep behind: a load or a push");
        assert!(!walks_through(&f, [0.0, -(SEAM_HYST - 0.5), 0.0]), "inside the band");
        assert!(!walks_through(&f, [0.0, 0.0, 0.0]), "on the plane");
        assert!(!walks_through(&f, [0.0, 1.0, 0.0]), "in front");
        assert!(!walks_through(&f, [300.0, -SEAM_HYST, 0.0]), "beside the opening");
        assert!(!walks_through(&f, [0.0, -SEAM_HYST, 400.0]), "above it");
    }

    /// #8713 [owner 2026-12-18]: with the row in effect every seam gate
    /// stands open at rest — none needs its seam staged, let alone its far
    /// side ready — and with the row off they stand shut at rest. `gates`
    /// enforces exactly that with `Doors::set_rest` (covered in doors.rs);
    /// here the table it enforces over: all six gates, two per opening, the
    /// three Freeside-side ones mirrored.
    #[test]
    fn the_seam_gates_stand_at_rest_with_the_row() {
        assert!(SEAM_GATES.iter().all(|g| is_seam_gate(g.gate)) && !is_seam_gate(0x0011641F));
        assert_eq!(SEAM_GATES.len(), 6);
        for gate in SEAM_GATES {
            assert_eq!(gate_opens_mirrored(gate.gate), gate.mirrored);
            // Both sides of this gate's opening are seam gates, no other pair is.
            assert_eq!(
                SEAM_GATES.iter().filter(|g| g.matches(gate.door, gate.partner)).count(),
                2,
                "0x{:08X}'s opening has exactly its two gates",
                gate.gate,
            );
        }
        assert_eq!(
            SEAM_GATES.iter().filter(|g| g.mirrored).map(|g| g.gate).collect::<Vec<_>>(),
            vec![0x0016AE37, 0x0016AE0A, 0x0016AFD3],
            "the Freeside-side gates (into town as stored) open mirrored",
        );
    }

    /// #8713: the six seam doors (both sides of East, North and the Strip)
    /// are the references whose forcefield slab physics must not build;
    /// the gate props standing in the same openings are not among them.
    #[test]
    fn the_seam_doors_are_both_sides_of_each_pair() {
        for id in [0x0011641Fu32, 0x00116423, 0x00116420, 0x00116424, 0x0013BB0D, 0x00116425] {
            assert!(is_seam_door(id), "0x{id:08X}");
        }
        for gate in SEAM_GATES {
            assert!(!is_seam_door(gate.gate), "gate 0x{:08X} keeps its collision", gate.gate);
        }
        assert!(!is_seam_door(0x00000000));
        // The slab is skipped only while its seam is in effect: row off, or a gate
        // locked, the doors keep their vanilla collision, gates always keep theirs.
        for id in seam_door_ids() {
            assert!(forcefield_skipped(id, 0b111));
            assert!(!forcefield_skipped(id, 0), "row off: 0x{id:08X} keeps its slab");
        }
        for gate in SEAM_GATES {
            assert!(!forcefield_skipped(gate.gate, 0b111));
        }
        assert_eq!(seam_door_ids().len(), 6);
        // One pair held as a door (the Strip's, locked): its slab stays, the others' go.
        let strip_locked = 0b011;
        assert!(forcefield_skipped(0x0011641F, strip_locked) && forcefield_skipped(0x00116424, strip_locked));
        assert!(!forcefield_skipped(0x0013BB0D, strip_locked) && !forcefield_skipped(0x00116425, strip_locked));
    }
    /// #8713: there is no wall in the opening. Feet that just crossed (an east-style pair
    /// half a turn apart) stand a full band in front of the entered plane, and feet walking
    /// back cross again once past it: a way both ways, with no stretch where nothing
    /// flips (the old unarmed stretch, 51 units behind the plane, ended at the gate's plug
    /// collision).
    #[test]
    fn a_crossing_and_the_way_back_have_no_dead_zone() {
        let near = DoorFrame { origin: [0.0, 0.0, 0.0], n: [0.0, 1.0], half_width: 283.0, height: 565.0 };
        let far = DoorFrame { origin: [1000.0, 2000.0, 0.0], n: [0.0, -1.0], half_width: 283.0, height: 565.0 };
        let off = [1000.0, 2000.0, 0.0];
        // Walking on from the plane: the first feet behind it by the hysteresis cross.
        let mut s = 20.0f32;
        while !walks_through(&near, near.local([0.0, s, 10.0])) {
            s -= 0.5;
            assert!(s > -200.0, "never crossed");
        }
        assert!((-s - SEAM_HYST).abs() <= 0.5, "crossed at {s}");
        // Carried and landed: in front of the far plane by what they were behind the near.
        let carried = [off[0], s + off[1], 10.0];
        assert_eq!(landing(&far, carried), carried, "a half-turn pair needs no nudge");
        let l = far.local(carried);
        assert!(l[1] >= SEAM_HYST && !walks_through(&far, l));
        // Straight back: no stop before the far plane's band is crossed (a 51-unit plug
        // would not be reached).
        let mut back = l[1];
        let mut steps = 0;
        while !walks_through(&far, [0.0, back, 10.0]) {
            back -= 0.5;
            steps += 1;
            assert!(steps < 200, "the way back never crossed");
        }
        assert!(back > -SEAM_HYST - 1.0 && back <= -SEAM_HYST, "back across at {back}");
    }

    /// #8713 tilted pairs (north 0.10 rad, Strip 0.11 rad off a half turn
    /// [observed]): a crossing at the opening's edge lands up to ~33 units either
    /// side of the far frame's plane; [`landing`] puts it [`SEAM_HYST`] in front at
    /// least, straight out along the far normal, so no landing crosses straight back.
    #[test]
    fn a_tilted_pairs_landing_is_a_full_band_in_front() {
        // The near frame is at the origin facing +y (travel is -y); only its plane and
        // laterals enter the landing depths below. The far frame turned a half turn
        // less 0.11 rad, its origin the near origin under the seam offset (centres
        // coincide in plan).
        let tilt = 0.11f32;
        let far = DoorFrame { origin: [1000.0, 2000.0, 0.0], n: [tilt.sin(), -tilt.cos()], half_width: 283.0, height: 565.0 };
        let off = [1000.0, 2000.0, 0.0];
        for u in [-299.0, -283.0, 0.0, 283.0, 299.0] {
            // Just through the near plane (the hysteresis behind it) at this lateral,
            // carried by the offset into the far frame.
            let carried = [u + off[0], -SEAM_HYST + off[1], 10.0];
            let landed = landing(&far, carried);
            let l = far.local(landed);
            assert!(l[1] >= SEAM_HYST - 1e-3, "u={u}: lands {l:?}");
            assert!(!walks_through(&far, l), "u={u}: no cross-back");
            // Moved only as far as the band needs, and straight out along the normal.
            let moved = (landed[0] - carried[0]).hypot(landed[1] - carried[1]);
            assert!(moved <= SEAM_HYST + 299.0 * tilt.sin() + 1e-2, "u={u}: moved {moved}");
            assert_eq!(landed[2], carried[2]);
            // A walk back out of the band crosses again: back behind the plane by the
            // hysteresis, from however deep in front the landing put it.
            let out = l[1] + SEAM_HYST + 1.0;
            let back = far.local([landed[0] - far.n[0] * out, landed[1] - far.n[1] * out, 10.0]);
            assert!(walks_through(&far, back), "u={u}: back at {back:?}");
        }
    }
}
