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
/// its own door's (see [`SEAM_ARM`]).
pub const SEAM_DOORS: &[(u32, u32)] = &[(0x0011641F, 0x00116423), (0x00116420, 0x00116424), (0x0013BB0D, 0x00116425)];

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

/// Whether `form_id` is one of the seam door pairs' doors (either side of
/// East, North or the Strip). Their model (`forcefieldrightimpact01.nif`)
/// carries one keyframed hull slab spanning the opening [observed: fnvtool
/// collide/phys over FalloutNV.esm, 2026-12-18], solid to characters: left
/// in physics it stops a walker a capsule-radius before the opening plane,
/// so the feet never cross it.
pub fn is_seam_door(form_id: u32) -> bool {
    SEAM_GATES.iter().any(|g| g.door == form_id || g.partner == form_id)
}

/// The six seam doors, each once (both sides of the three pairs).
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

/// Whether physics builds no collision for `form_id`'s forcefield slab:
/// only while seams are in effect (`bypassed`, from
/// [`seam_doors_bypassed`]). With the row off the slab stands exactly as
/// before [owner rule, 2026-12-18: row off = as before]; with it on, the
/// passage is barred by the closed gate leaves only until they swing.
pub fn forcefield_skipped(form_id: u32, bypassed: bool) -> bool {
    bypassed && is_seam_door(form_id)
}

/// Whether seams are in effect, as last written by [`gates`] each frame
/// from `Game::seams.active`. Cell preparation runs off the main thread
/// with no `Game` at hand, so it consults this instead; [`gates`] writes
/// `RefChanged` for the six seam doors when it flips, and physics rebuilds
/// their collision under the new value.
static SEAM_BYPASSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn seam_doors_bypassed() -> bool {
    SEAM_BYPASSED.load(std::sync::atomic::Ordering::Relaxed)
}

fn set_seam_doors_bypassed(on: bool) {
    SEAM_BYPASSED.store(on, std::sync::atomic::Ordering::Relaxed);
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
        .add_systems(Update, ensure_built.in_set(PlaySet::Physics).before(super::stage::stage))
        .add_systems(Update, walk_through.in_set(PlaySet::Physics).after(super::stage::stage).before(super::fade::run))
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
            note: "On: walk into Freeside through its east gate with no loading screen, seeing the other side through the gate. Needs Seamless doors. Off: the gate travels as a door.",
            switches: "",
            get: |w| w.resource::<SeamSettings>().on,
            set: |w, on| w.resource_mut::<SeamSettings>().on = on,
            slider: None,
        },
    );
}

/// One door's frame from its DOOR record's bounds and placement, facing where its
/// arrivals stand: its partner's XTEL (its own XTEL is in the other worldspace's
/// coordinates). `None` when a ref is missing or neither side's bounds make a
/// frame (no marker fallback: a seam needs the measured opening).
///
/// A door whose own bounds are degenerate takes its partner's base bounds
/// instead, scaled by its own placement: the Strip gate's outside door
/// 0x0013BB0D (base `VFSStripGateToFreeside`) has an all-zero OBND while its
/// partner 0x00116425 carries the same forcefield-door bounds as the other
/// gates' [observed: fnvtool over FalloutNV.esm; design, #8713: the two
/// bases are the same gate model, so the partner's measured opening is this
/// door's opening at its own scale]. Logged once per such door (this runs
/// once per data set, from [`ensure_built`]).
fn seam_frame(d: &PlayData, sim: &SimState, door: u32, partner: u32) -> Option<(DoorFrame, FormId)> {
    let r = sim.refs.get(FormId(door))?;
    let partner_ref = sim.refs.get(FormId(partner))?;
    let front = partner_ref.teleport?.pos;
    let scale = r.scale.unwrap_or(1.0);
    let bounds_of = |base: u32| fnv_world::placed::door_record(d.lo, d.schema, base).and_then(|rec| rec.bounds);
    let own = bounds_of(r.base.0).and_then(|b| door_frame(r.pos, r.rot, scale, b, front));
    let frame = match own {
        Some(f) => f,
        None => {
            let f = bounds_of(partner_ref.base.0).and_then(|b| door_frame(r.pos, r.rot, scale, b, front))?;
            info!("seamless: door 0x{door:08X}'s own bounds are degenerate; its frame uses partner 0x{partner:08X}'s bounds at its own scale");
            f
        }
    };
    let world = r.cell.and_then(|c| sim.refs.world_of(c)).or_else(|| r.stored_in.and_then(|c| sim.refs.world_of(c)))?;
    Some((frame, world))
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
            let (fa, wa) = fa;
            let (fb, wb) = fb;
            let ca = fa.centre();
            let cb = fb.centre();
            // Centre to centre, as the east gate's: a pure translation, the
            // frames each door's own even where a pair is tilted off a half
            // turn (north, Strip [observed]) — see [`SEAM_ARM`].
            let offset = [cb[0] - ca[0], cb[1] - ca[1], cb[2] - ca[2]];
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

/// Feet this far in front of the opening's plane arm the next walk-through; until then
/// the feet returning behind it are not a crossing. Without it the feet resting on the
/// plane, or a push just after a flip, crossed it back every few frames (#8713: twenty
/// flips in half a minute in the owner's playtest) [design].
///
/// Tilted pairs (north 0.10 rad, Strip 0.11 rad off a half turn [observed]):
/// the offset is a pure translation mapping opening centre to centre, so
/// the far frame's plane is tilted against the near one's and a crossing at
/// lateral `u` lands at far-frame depth `-s·cos δ + u·sin δ` with `s ≈ 0`:
/// at most 246·sin(0.11) ≈ 27 units at the opening's edge (half width ~230
/// plus the 16-unit slack in [`walks_through`]), 0 at its centre. That
/// cannot ping-pong [design]: 27 < [`SEAM_DEEP`] (64), so the landing never
/// crosses back unarmed by depth; arming is reset on every flip and at the
/// door change that follows one; where the landing is in front of the far
/// plane (+27 at one edge) it arms at once but `s > 0` still blocks the
/// crossing, and walking on raises `s` further (the far normal is within
/// 0.11 rad of straight-on), while where it lands behind (-27 at the other
/// edge) it crosses the far plane unarmed at ~27 units on, arms at
/// [`SEAM_ARM`] ~39 units on, and `s > 0` blocks until then. The wedge
/// between the planes is 0 at the centre and ~23 units at the edges
/// (230·tan δ): a player who turns back inside it flips back only once
/// armed in front or 64 units deep behind the far plane, never by resting
/// on either plane.
pub const SEAM_ARM: f32 = 16.0;

/// Feet this far behind the plane cross even unarmed: a load or a teleport that puts the
/// player behind it, where the other world is drawn around them [design]. Also the
/// bound the tilted-pair landing depth (~27 units, [`SEAM_ARM`]) must stay under.
pub const SEAM_DEEP: f32 = 64.0;

/// Whether feet at `local` (the opening frame's width, front and height coordinates)
/// walk through it: within the opening's width and height, and behind the plane (armed)
/// or deep behind it (unarmed).
pub fn walks_through(frame: &DoorFrame, local: [f32; 3], armed: bool) -> bool {
    let [u, s, z] = local;
    let inside = u.abs() <= frame.half_width + 16.0 && z >= -64.0 && z <= frame.height;
    inside && (s <= -SEAM_DEEP || (armed && s <= 0.0))
}

/// The player's feet crossing a staged seam's opening plane (#8713): while a seam
/// place is staged and ready, the feet passing from the plane's front side to its
/// back within the opening flip the player's world ([`PlaceSwap`] with the seam
/// offset, [`apply_swap`](super::swap::apply_swap) carrying it), once armed
/// ([`SEAM_ARM`], [`walks_through`]). A staged seam not yet ready blocks nothing: the
/// flip happens the first frame it is ready while the feet are still behind the
/// plane within the opening.
#[allow(clippy::too_many_arguments)] // a Bevy system: its parameters
fn walk_through(
    player: Option<Res<crate::player::Player>>,
    location: Option<Res<crate::Location>>,
    staged: Res<super::Staged>,
    frames: Res<SeamFrames>,
    script: Option<Res<ScriptState>>,
    sim: Option<Res<SimState>>,
    mut swaps: MessageWriter<super::PlaceSwap>,
    mut armed: Local<(u32, bool)>,
) {
    let (Some(player), Some(location), Some(sim)) = (player.as_deref(), location.as_deref(), sim.as_deref()) else {
        *armed = (0, false);
        return;
    };
    let Some(place) = staged.place.as_ref().filter(|p| p.phase == super::Phase::Ready) else {
        *armed = (0, false);
        return;
    };
    if staged.crossing.is_some() || !frames.frames.contains_key(&place.link.door) {
        *armed = (0, false);
        return;
    }
    let link = place.link;
    let frame = link.near;
    let feet = player.feet;
    let local = frame.local(feet);
    if armed.0 != link.door {
        *armed = (link.door, false);
    }
    if local[1] >= SEAM_ARM {
        armed.1 = true;
    }
    if !walks_through(&frame, local, armed.1) {
        return;
    }
    let Some(rt) = script.as_deref().and_then(|s| s.rt.as_ref()) else { return };
    // Through this door's own gate, never by world pair: two gates may join
    // the same pair of worldspaces with different offsets
    // ([`Seams::offset_via`](fnv_sim::seam::Seams::offset_via)).
    let Some((_, off)) = rt.game.seams.offset_via(FormId(link.door)) else { return };
    let there = [feet[0] + off[0], feet[1] + off[1], feet[2] + off[2]];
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
    info!("seamless: walked through 0x{:08X} into {:?} (seam)", link.door, link.dest);
    *armed = (link.door, false);
}

/// Hold each seam gate at rest, open while seams are in effect and closed
/// while they are not (#8713) [owner 2026-12-18: with the setting on the
/// gates are already open — no swing, no sound, at game start, after a
/// load and when the row is switched on]. "In effect" is
/// `Game::seams.active`, written by `stage::stage` this frame; whether any
/// seam is staged does not matter. [`Doors::set_rest`] puts the door at
/// rest silently (and writes the simulation's flag to match, so
/// `follow_sim` holds it there); the mirrored end pose is the same one the
/// swing reached, so drawing and collision are unchanged. Checked every
/// frame for each gate the door clock knows, so a save taken with the row
/// on and loaded with it off gets its gates snapped shut at rest. Unknown
/// gates (not yet drawn or in physics) are skipped until they register; a
/// script moving one through the simulation is answered the same way next
/// frame.
fn gates(script: Option<Res<ScriptState>>, mut doors: ResMut<crate::doors::Doors>, mut changed: MessageWriter<crate::RefChanged>, mut was_active: Local<bool>) {
    let active = script.as_deref().and_then(|s| s.rt.as_ref()).is_some_and(|rt| rt.game.seams.active);
    if *was_active != active {
        // The forcefield slabs stand or fall with the row (row off = as
        // before): record it for cell preparation, and rebuild the six
        // seam doors' collision under the new value (current and staged
        // physics both follow `RefChanged`).
        *was_active = active;
        set_seam_doors_bypassed(active);
        for id in seam_door_ids() {
            changed.write(crate::RefChanged::new(id));
        }
    }
    for gate in SEAM_GATES {
        let id = gate.gate;
        if doors.set_rest(id, active) {
            info!("seamless: gate 0x{id:08X} {}", if active { "open (seamless locations on)" } else { "closed" });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #8713: a crossing needs the feet armed in front first, so feet resting on the
    /// plane (or pushed back over it just after a flip) do not flip the world back and
    /// forth; a player put deep behind the plane still crosses.
    #[test]
    fn a_walk_through_needs_the_feet_armed_in_front_first() {
        let f = DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 200.0, height: 300.0 };
        assert!(walks_through(&f, [0.0, -1.0, 0.0], true), "armed: just behind the plane");
        assert!(!walks_through(&f, [0.0, -1.0, 0.0], false), "unarmed: resting on the plane");
        assert!(!walks_through(&f, [0.0, -(SEAM_DEEP - 1.0), 0.0], false));
        assert!(walks_through(&f, [0.0, -SEAM_DEEP, 0.0], false), "deep behind, unarmed");
        assert!(!walks_through(&f, [0.0, 1.0, 0.0], true), "in front");
        assert!(!walks_through(&f, [300.0, -1.0, 0.0], true), "beside the opening");
        assert!(!walks_through(&f, [0.0, -1.0, 400.0], true), "above it");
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
        // The slab is skipped only while seams are in effect: row off, the
        // six doors keep their vanilla collision, gates always keep theirs.
        for id in seam_door_ids() {
            assert!(forcefield_skipped(id, true));
            assert!(!forcefield_skipped(id, false), "row off: 0x{id:08X} keeps its slab");
        }
        for gate in SEAM_GATES {
            assert!(!forcefield_skipped(gate.gate, true));
        }
        assert_eq!(seam_door_ids().len(), 6);
    }
    /// #8713 tilted pairs (north 0.10 rad, Strip 0.11 rad off a half turn
    /// [observed]): a crossing at the opening's edge lands at most
    /// ~27 units either side of the far frame's plane — in front (armed at
    /// once, but `s > 0` blocks) or behind (unarmed, and shallower than
    /// `SEAM_DEEP`) — and walking on raises the far depth, so the landing
    /// itself never crosses back ([`SEAM_ARM`]). Arming is reset on the
    /// flip, as `walk_through` does.
    #[test]
    fn a_tilted_pairs_landing_never_crosses_straight_back() {
        // The near frame is at the origin facing +y (travel is -y); only
        // its plane and laterals enter the landing depths below.
        // The far frame turned a half turn less 0.11 rad, its origin the
        // near origin under the seam offset (centres coincide in plan).
        let tilt = 0.11f32;
        let far = DoorFrame { origin: [1000.0, 2000.0, 0.0], n: [tilt.sin(), -tilt.cos()], half_width: 230.0, height: 300.0 };
        let off = [1000.0, 2000.0, 0.0];
        for u in [-246.0, -230.0, 0.0, 230.0, 246.0] {
            // Just through the near plane at this lateral, carried by the
            // offset into the far frame (unarmed, as after a flip).
            let landed = far.local([u + off[0], -1.0 + off[1], 10.0]);
            assert!(landed[1].abs() <= 29.0 && landed[1] > -SEAM_DEEP, "u={u}: lands {landed:?}");
            assert!(!walks_through(&far, landed, false), "u={u}: no unarmed cross-back");
            // Walking on 100 units: in front of the far plane at every
            // lateral, armed or not.
            let on = far.local([u + off[0], -100.0 + off[1], 10.0]);
            assert!(on[1] > 0.0 && !walks_through(&far, on, true), "u={u}: walking on goes {on:?}");
        }
    }
}
