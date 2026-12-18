//! Seamless locations (#8713, docs/design/seamless-locations.md): the
//! `seamless-locations` row, the gate pairs joined as one opening, and
//! building [`fnv_sim::seam::Seams`] into the game.
//!
//! East gate only to start [owner 2026-12-17]: outside door 0x0011641F in
//! WastelandNV and inside door 0x00116423 in FreesideNorthWorld, whose
//! openings coincide under one translation [observed: fnvtool over
//! FalloutNV.esm]. A pair whose refs or DOOR bounds are missing (a mod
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

/// The gate pairs joined as one opening (outside, inside) [design, owner
/// 2026-12-17: the east gate only].
pub const SEAM_DOORS: &[(u32, u32)] = &[(0x0011641F, 0x00116423)];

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
        .add_systems(Update, walk_through.in_set(PlaySet::Physics).after(super::stage::stage).before(super::fade::run));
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
/// coordinates). `None` when a ref or the bounds are missing (no marker fallback:
/// a seam needs the measured opening).
fn seam_frame(d: &PlayData, sim: &SimState, door: u32, partner: u32) -> Option<(DoorFrame, FormId)> {
    let r = sim.refs.get(FormId(door))?;
    let bounds = fnv_world::placed::door_record(d.lo, d.schema, r.base.0).and_then(|rec| rec.bounds)?;
    let front = sim.refs.get(FormId(partner))?.teleport?.pos;
    let frame = door_frame(r.pos, r.rot, r.scale.unwrap_or(1.0), bounds, front)?;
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
pub const SEAM_ARM: f32 = 16.0;

/// Feet this far behind the plane cross even unarmed: a load or a teleport that puts the
/// player behind it, where the other world is drawn around them [design].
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
    let Some(off) = rt.game.seams.offset(FormId(location.world), FormId(link.dest.world)) else { return };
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
}
