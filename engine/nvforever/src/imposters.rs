//! Imposters: references with the XSRF Imposter flag are drawn while the camera stands
//! in a region whose imposter list names them, at any distance, and not otherwise; cells
//! never draw them (`world::load_cell`). The rule and its sources: `fnv_world::imposter`,
//! docs/spec-notes/world.md §2.
//!
//! WastelandNV's are the Strip's walls, hotels and light glows and the South Vegas
//! buildings, as flat stand-ins seen from far vantage points (StripImposter,
//! StripImposterBlackMountain, StripImposterJacobstown); near Vegas
//! (StripImposterClose) only near versions of the glows are listed, and the full
//! buildings in the loaded cells show [observed].
//!
//! The camera's position stands for the player's [engineering choice: in play mode the
//! camera is the player's eye; the free-fly camera has no player].
//!
//! Seamless locations (#8713): a staged seam's far world has its own imposter set,
//! drawn under the staged root at the far camera's place (`StagedImposters`), so the
//! far skyline (Freeside's `StripImposterFreesideNorth`, 9 references at the east
//! gate [observed]) shows through the opening and is already drawn at the
//! walk-through: the two sets trade places there (`swap_seam`), keeping a short
//! hold while the third-person camera re-seats in the new world, instead of
//! despawning to nothing and respawning (the pop the walk-in log showed:
//! `0 drawn ... for regions []`, then `9 drawn (9 added, 0 removed)`).
//!
//! At a seam (#8713) the imposters standing within [`OPENING_REACH`] of the opening
//! are not drawn in either place while the seam is staged: a couple of thousand units
//! from the gate their cutout textures (the Freeside sign's bulb rows, the Strip wall
//! stonework) break into screen-door dots and floating shards through the opening and
//! around it, where a step either side of the plane, in the direct view, they read
//! solid [observed: owner playtest 2026-12-19, `IMG18` north dome, `IMG9/10` east
//! shards; isolation runs here]. Farther imposters (the Strip skyline through the
//! opening) are unaffected, as are both sets with no seam staged. The A/B switch
//! `NVF_SEAM_TWINS=shown` ([`seam_twins_shown`]) leaves them, and the full-size twins
//! `place_layers::seam_twin_hide` hides, drawn as with no seam.

use crate::emittance::EmittanceState;
use crate::world::{bevy_to_game, ref_affine, spawn_model, StagedRoot, StreamStats, Streamer, WorldData, WorldRoot};
use bevy::prelude::*;
use fnv_world::imposter::ImposterRegion;
use fnv_world::placed::base_object;
use nvf_assets::model::ModelCtx;
use std::collections::{BTreeSet, HashMap};

/// Frames a seam hold keeps its drawn set while the camera re-seats after a flip
/// (~0.5 s at 60 fps; the re-seat takes a few frames [observed]) [design, #8713].
const HOLD_FRAMES: u32 = 30;

/// How near a staged seam's opening (its centre, in the imposter set's own world) an
/// imposter's ref may stand and still be suppressed while the seam is staged
/// ([`update_one`]): one cell. The Freeside sign imposter stands ~1,963 units NW of
/// the north opening and the Strip wall imposters ~800-2,400 units from the east one
/// [observed: refs dump 2026-12-19] [design, #8713].
pub const OPENING_REACH: f32 = 4096.0;

/// Whether `pos` lies within [`OPENING_REACH`] of `opening` (both in one world's
/// game space).
pub(crate) fn near_opening(pos: [f32; 3], opening: [f32; 3]) -> bool {
    let d = [pos[0] - opening[0], pos[1] - opening[1], pos[2] - opening[2]];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < OPENING_REACH * OPENING_REACH
}

/// Test aid `NVF_SEAM_TWINS=shown`: nothing is suppressed or hidden at a seam's opening,
/// neither the imposters ([`update_one`]) nor their full-size twins
/// (`place_layers::seam_twin_hide`), so a run can tell what those rules still hide
/// (module notes).
pub(crate) fn seam_twins_shown() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = std::env::var("NVF_SEAM_TWINS").is_ok_and(|v| v == "shown");
        if on {
            info!("imposters: NVF_SEAM_TWINS=shown: imposters and their full-size twins at a seam's opening are drawn as with no seam");
        }
        on
    });
    *ON
}

/// The regions of worldspace `ws` holding (`x`, `y`): none indoors. Pure, so the
/// current and staged places key their sets the same way.
pub fn regions_at(regions: &[ImposterRegion], ws: u32, x: f32, y: f32, interior: bool) -> Vec<usize> {
    if interior {
        return Vec::new();
    }
    (0..regions.len()).filter(|&i| regions[i].world == Some(ws) && regions[i].contains(x, y)).collect()
}

/// The imposters drawn now.
#[derive(Resource, Default)]
pub struct Imposters {
    /// The worldspace and the regions (indices into `WorldData::imposters`) the camera
    /// was in when the drawn set was chosen; `None` before the first choice.
    chosen: Option<(u32, Vec<usize>)>,
    /// Reference → the entity holding its model (a child of the world root).
    drawn: HashMap<u32, Entity>,
    /// Translation from the current world's game frame into this set's world (zero for
    /// the current place, the seam offset for a staged one) (#8713).
    offset: [f32; 3],
    /// After a seam flip (`swap_seam`): the (worldspace, regions) whose set is drawn,
    /// kept while the camera re-seats in the new world (its game position passes
    /// through no region for a few frames), and how many updates it has been kept for.
    hold: Option<(u32, Vec<usize>, u32)>,
}

impl Imposters {
    /// A staged seam set (#8713): nothing chosen yet, keyed on the far world at the
    /// camera plus `off` (current-world positions into the far world's).
    pub fn staged_for(off: [f32; 3]) -> Imposters {
        Imposters { offset: off, ..default() }
    }

    /// Despawn every drawn imposter and forget the choice (a staged seam released).
    pub fn clear(&mut self, commands: &mut Commands) {
        for (_, e) in self.drawn.drain() {
            commands.entity(e).despawn();
        }
        self.chosen = None;
        self.hold = None;
    }
    /// Trade places with the staged set at a seam walk-through (#8713): the entities
    /// stay under their roots (the roots trade markers in `apply_place_swap`), each
    /// set keeps its choice and arms a short hold, the offsets become zero and its
    /// reverse. `off` maps the place left into the place entered.
    pub fn swap_seam(&mut self, other: &mut Imposters, off: [f32; 3]) {
        std::mem::swap(&mut self.drawn, &mut other.drawn);
        std::mem::swap(&mut self.chosen, &mut other.chosen);
        self.offset = [0.0; 3];
        other.offset = [-off[0], -off[1], -off[2]];
        self.hold = self.chosen.clone().map(|(w, r)| (w, r, 0));
        other.hold = other.chosen.clone().map(|(w, r)| (w, r, 0));
    }

    /// Whether this update keeps the drawn set untouched because a seam hold is still
    /// running: the computed regions are empty (the camera has not re-seated in this
    /// world yet) in the hold's worldspace, something is drawn, and the hold has not
    /// run out. A larger worldspace (a classic travel) or a non-empty choice ends it.
    fn held(&mut self, key: &(u32, Vec<usize>)) -> bool {
        let Some((w, _, frames)) = self.hold.as_mut() else { return false };
        if key.0 != *w {
            self.hold = None;
            return false;
        }
        if !key.1.is_empty() {
            self.hold = None;
            return false;
        }
        *frames += 1;
        if *frames > HOLD_FRAMES || self.drawn.is_empty() {
            self.hold = None;
            return false;
        }
        true
    }
}

/// The staged seam's far-world imposter set (#8713), built by `world::stage_events`
/// when a seam stages and dropped on release; `None` otherwise (nothing staged:
/// no state, no work).
#[derive(Resource, Default)]
pub struct StagedImposters(pub Option<Imposters>);

#[allow(clippy::too_many_arguments)]
pub fn update(
    mut commands: Commands,
    world: Res<WorldData>,
    mut streamer: ResMut<Streamer>,
    mut state: ResMut<Imposters>,
    root: Query<Entity, With<WorldRoot>>,
    camera: Query<&GlobalTransform, crate::fly::WorldCamera>,
    mut models: ModelCtx,
    mut emittance: ResMut<EmittanceState>,
    slots: Res<crate::place_layers::PlaceSlots>,
    staged_place: Option<Res<nvf_play::seamless::Staged>>,
    script: Option<Res<nvf_play::script::ScriptState>>,
    mut staged: Option<ResMut<StagedImposters>>,
    mut staged_streamer: Option<ResMut<crate::world::StagedStreamer>>,
    staged_root: Query<Entity, With<StagedRoot>>,
    mut seam_seen: Local<(bool, u32)>,
) {
    let _span = info_span!("imposters::update").entered();
    let (Ok(root), Ok(cam)) = (root.single(), camera.single()) else { return };
    let g = bevy_to_game(cam.translation());
    let off = state.offset;
    // The staged seam's opening centre in the current world's frame and the offset
    // into the staged world (`None` with no seam staged): through the staged link's
    // own door, as `grass::cull` takes its joined offset. Imposters within
    // [`OPENING_REACH`] of it are suppressed in both sets while the seam lasts.
    let opening = (slots.seam && !seam_twins_shown()).then(|| {
        let link = staged_place.as_deref()?.place.as_ref()?.link;
        let rt = script.as_deref()?.rt.as_ref()?;
        let (_, joined) = rt.game.seams.offset_via(fnv_sim::FormId(link.door))?;
        Some((link.near.origin, joined))
    }).flatten();
    // A seam starting or ending, or handing over to another door (the seam bool
    // stays set but the primary door changes), re-judges both sets (their `chosen`
    // key does not carry the suppression), so the near-opening imposters go, and come back.
    let primary_door = if slots.seam {
        staged_place.as_deref().and_then(|s| s.place.as_ref()).map(|p| p.link.door).unwrap_or(0)
    } else {
        0
    };
    let seam_key = (slots.seam, primary_door);
    let toggled = std::mem::replace(&mut *seam_seen, seam_key) != seam_key;
    if toggled {
        state.chosen = None;
    }
    {
        let s = &mut *streamer;
        let interior = s.interior.is_some();
        update_one(
            &mut commands,
            &world,
            &mut state,
            world.world,
            [g.x + off[0], g.y + off[1]],
            root,
            interior,
            &s.hide,
            &mut s.stats,
            &mut models,
            &mut emittance,
            false,
            opening.map(|(near, _)| near),
        );
    }
    // The staged seam's far world (#8713): its regions at the camera plus the seam
    // offset, drawn under the staged root so the portal camera shows them. Nothing
    // is built or looked at while no seam is staged.
    let (Some(staged), Some(staged_streamer), Ok(sroot)) = (staged.as_deref_mut(), staged_streamer.as_deref_mut(), staged_root.single()) else { return };
    let Some(far) = staged.0.as_mut() else { return };
    let (foff, ws) = (far.offset, staged_streamer.0.world);
    let ss = &mut staged_streamer.0;
    let finterior = ss.interior.is_some();
    if toggled {
        far.chosen = None;
    }
    update_one(
        &mut commands,
        &world,
        far,
        ws,
        [g.x + foff[0], g.y + foff[1]],
        sroot,
        finterior,
        &ss.hide,
        &mut ss.stats,
        &mut models,
        &mut emittance,
        true,
        opening.map(|(near, joined)| [near[0] + joined[0], near[1] + joined[1], near[2] + joined[2]]),
    );
}

#[allow(clippy::too_many_arguments)]
fn update_one(
    commands: &mut Commands,
    world: &WorldData,
    state: &mut Imposters,
    ws: u32,
    at: [f32; 2],
    root: Entity,
    interior: bool,
    hide: &[String],
    stats: &mut StreamStats,
    models: &mut ModelCtx,
    emittance: &mut EmittanceState,
    staged: bool,
    opening: Option<[f32; 3]>,
) {
    let regions = regions_at(&world.imposters.regions, ws, at[0], at[1], interior);
    let key = (ws, regions);
    if state.held(&key) {
        return;
    }
    if state.chosen.as_ref() == Some(&key) {
        return;
    }
    let rs = &world.imposters.regions;
    let listed: BTreeSet<u32> = key.1.iter().flat_map(|&i| rs[i].refs.iter().copied()).collect();
    // Only flagged references (the GECK draws a listed one only with the flag
    // [documented: GECK wiki "Reference"]), enabled at the start; a script's Enable or
    // Disable later is `RefVisual` sync's (nvf-play).
    let placed: Vec<(u32, fnv_world::Placement)> = listed
        .iter()
        .filter_map(|&r| Some((r, world.index.placement(world.lo, world.schema, r)?)))
        .filter(|(_, p)| p.imposter && world.enabled(p, 0))
        .collect();
    // At a staged seam: the imposters standing at the opening are left out (module
    // notes), and one drawn before the seam staged goes with them.
    let suppressed: std::collections::HashSet<u32> = match opening {
        Some(o) => placed.iter().filter(|(_, p)| near_opening(p.position, o)).map(|(r, _)| *r).collect(),
        None => Default::default(),
    };
    let want: Vec<(u32, fnv_world::Placement)> = placed.into_iter().filter(|(r, _)| !suppressed.contains(r)).collect();
    let gone: Vec<u32> = state.drawn.keys().filter(|r| !listed.contains(r) || suppressed.contains(r)).copied().collect();
    for r in &gone {
        if let Some(e) = state.drawn.remove(r) {
            commands.entity(e).despawn();
        }
    }
    let mut added = 0;
    for (r, p) in &want {
        if state.drawn.contains_key(r) {
            continue;
        }
        let Some(base) = p.base.and_then(|b| base_object(world.lo, world.schema, b)) else { continue };
        let holder = commands.spawn((Name::new(format!("Imposter {r:08X}")), Transform::IDENTITY, Visibility::default())).id();
        commands.entity(root).add_child(holder);
        spawn_model(commands, holder, world, p, *r, &base, ref_affine(p), models, emittance, hide, stats, crate::world::SpawnMode::Full);
        state.drawn.insert(*r, holder);
        added += 1;
    }
    let names: Vec<&str> = key.1.iter().map(|&i| rs[i].edid.as_deref().unwrap_or("?")).collect();
    if staged {
        info!(
            "imposters: {} drawn ({} added, {} removed) for regions [{}] (staged place)",
            state.drawn.len(),
            added,
            gone.len(),
            names.join(", ")
        );
    } else {
        info!(
            "imposters: {} drawn ({} added, {} removed) for regions [{}]",
            state.drawn.len(),
            added,
            gone.len(),
            names.join(", ")
        );
    }
    if !suppressed.is_empty() {
        let mut ids: Vec<u32> = suppressed.iter().copied().collect();
        ids.sort_unstable();
        info!("imposters: {} suppressed at the seam opening ({})", ids.len(), ids.iter().map(|r| format!("{r:08X}")).collect::<Vec<_>>().join(", "));
    }
    state.chosen = Some(key);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(world: u32, refs: &[u32]) -> ImposterRegion {
        ImposterRegion {
            form_id: 1,
            edid: Some("r".into()),
            world: Some(world),
            areas: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]],
            refs: refs.to_vec(),
        }
    }

    fn at_ref(r: u32) -> Entity {
        // Distinct placeholder entities per reference (values only; nothing spawned).
        Entity::from_bits((r as u64) << 32 | 1)
    }

    #[test]
    fn regions_are_keyed_by_worldspace_and_interior() {
        let rs = vec![region(7, &[1]), region(9, &[2])];
        assert_eq!(regions_at(&rs, 7, 5.0, 5.0, false), vec![0]);
        assert_eq!(regions_at(&rs, 9, 5.0, 5.0, false), vec![1]);
        assert!(regions_at(&rs, 7, 50.0, 5.0, false).is_empty());
        assert!(regions_at(&rs, 7, 5.0, 5.0, true).is_empty(), "indoors draws none");
    }

    #[test]
    fn a_seam_swap_trades_the_sets_and_holds_each() {
        let mut here = Imposters { chosen: Some((7, vec![0])), drawn: HashMap::from([(1, at_ref(1))]), ..default() };
        let mut far = Imposters::staged_for([100.0, -200.0, 3.0]);
        far.chosen = Some((9, vec![1]));
        far.drawn.insert(2, at_ref(2));
        here.swap_seam(&mut far, [100.0, -200.0, 3.0]);
        assert_eq!(here.chosen, Some((9, vec![1])), "the far choice is current now");
        assert_eq!(far.chosen, Some((7, vec![0])), "the near choice is staged now");
        assert_eq!(here.drawn.keys().copied().collect::<Vec<_>>(), vec![2]);
        assert_eq!(far.drawn.keys().copied().collect::<Vec<_>>(), vec![1]);
        assert_eq!(here.offset, [0.0; 3]);
        assert_eq!(far.offset, [-100.0, 200.0, -3.0]);
        assert_eq!(here.hold, Some((9, vec![1], 0)));
        assert_eq!(far.hold, Some((7, vec![0], 0)));
    }

    #[test]
    fn a_hold_keeps_the_set_until_the_camera_re_seats() {
        let mut s = Imposters { chosen: Some((9, vec![1])), drawn: HashMap::from([(2, at_ref(2))]), hold: Some((9, vec![1], 0)), ..default() };
        assert!(s.held(&(9, vec![])), "empty regions while re-seating: keep");
        assert!(s.held(&(9, vec![])));
        assert!(!s.held(&(9, vec![1])), "the region reached again: release");
        assert!(s.hold.is_none());
        // A classic travel (another worldspace) ends the hold at once.
        s.hold = Some((9, vec![1], 0));
        assert!(!s.held(&(7, vec![])));
        assert!(s.hold.is_none());
        // And a hold that never re-seats runs out instead of keeping forever.
        s.hold = Some((9, vec![1], HOLD_FRAMES));
        assert!(!s.held(&(9, vec![])));
        assert!(s.hold.is_none());
    }

    #[test]
    fn the_sign_imposter_is_within_reach_of_the_north_opening_and_the_strip_skyline_is_not() {
        // Freeside north opening centre and the sign imposter NW of it, game units
        // [observed: refs dump 2026-12-19].
        let opening = [8485.0, 7049.0, 1022.0];
        assert!(near_opening([7078.9, 8530.1, 1004.8], opening), "the sign, ~1,963 units NW");
        assert!(near_opening(opening, opening));
        assert!(!near_opening([opening[0], opening[1] + OPENING_REACH, opening[2]] , opening), "exactly one cell away is out");
        assert!(!near_opening([-20000.0, 90000.0, 4400.0], opening), "a far skyline imposter stays");
    }
}
