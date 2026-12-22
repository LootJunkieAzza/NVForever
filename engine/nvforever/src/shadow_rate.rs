//! The sun shadows' modes: the settings page's Sun shadows row, Off, Performance or Quality
//! ([`SUN_SHADOW_CHOICES`]; `--sun-shadows[=quality|performance]`). Performance trades some
//! of the shadows' precision for frame time. [engineering choices throughout; the original
//! casts no sun shadows from the world at all, docs/spec-notes/world.md §6]
//!
//! Performance:
//! - **The sun's shadow maps are drawn every other frame**, the farthest cascade's every
//!   fourth ([`PERFORMANCE_SCHEDULE`], [`hold_cascades`]). On the frames between, the
//!   lights keep the cascades of the frame that drew them, so the maps and the matrices
//!   they are read with still belong together, and the renderer is told to leave the maps
//!   alone (`bevy::pbr::HoldDirectionalShadowMaps`, a patched bevy_pbr:
//!   engine/vendor/README.md). The shadow of a moving thing then moves at half the frame
//!   rate (a quarter in the farthest cascade), and on a fast turn the edge of the view can
//!   lie outside a held cascade for one frame (up to three in the farthest; unshadowed).
//! - **The sun's shadows are split over 3 cascades** (`sky::CascadeLayout::Performance`;
//!   2 until #2843) instead of Quality's 4 ([`set_performance`]): one
//!   shadow view less, and shadows near the camera coarser (the cascades end at 1,500 and
//!   4,500 of 8,000 units instead of 700, 2,000 and 5,000 with 2048² maps:
//!   `sky::shadow_cascade_layout`).
//! - **The first-person arms have no shade light of their own** (player_body.rs
//!   `shade_light`): another shadow view less; the arms take the sun's own shadows.
//! - **A tree casts a shadow only within [`TREE_SHADOW_NEAR`] of the camera**
//!   ([`far_trees_cast_no_shadow`]): a SpeedTree tree is thousands of leaf cards and a
//!   finely divided trunk in every cascade it falls in.
//!
//! Quality (the default) draws the sun's 4 cascades on a staggered schedule
//! ([`STAGGERED_SCHEDULE`], #2063; 3 cascades until #2843): the nearest every frame, the
//! second every other frame, the third and the fourth every fourth frame, on different
//! frames, each held cascade kept with the matrices of the frame that drew it, as above.
//! A moving thing's shadow in the far cascades moves at a half or a quarter of the frame
//! rate, and on a fast turn the edge of the view can lie outside a held cascade for up to
//! three frames. Test aid `NVF_PLAY_TEST_SHADOW_STAGGER=0` draws
//! every cascade every frame.
//!
//! A held cascade is kept as the sun's cascades stand after they are snapped to a grid
//! anchored near the camera and stretched toward the sun (shadow_anchor.rs
//! `cascade_edits`, which schedules [`hold_cascades`] after those two), so it is given back
//! exactly as its map was drawn. Without the anchoring the sun light's turn with the clock
//! made the shadows shimmer, strongest on the frames a held cascade is drawn again
//! (docs/design/frame-rate-audit.md §11).
//!
//! The frame of a seamless crossing (`nvf_play::seamless::SwapCount`) draws every cascade:
//! the camera and the places move into other coordinates there, which a held cascade's
//! matrices do not follow, so it would leave its part of the view unshadowed (a seam
//! walk-through's far cascades for a frame, #8713). So does any change of the places a
//! view draws (the seam's slots, [`SeamView`]'s near side).
//!
//! While multiple active 3D views consume directional shadows, all cascades draw
//! every frame: the renderer reuses view-local shadow array layers between cameras.
//! Holding the last camera's maps would pair them with another camera's matrices.
//! The water mirror (reflection.rs) and the extra cameras are the exception: on a schedule
//! they are given the main camera's cascades every frame, so those views draw the same maps
//! into the same layers and a held layer is right for each (#2674). Their shadows then
//! cover what the main camera's cascades cover; past that they are sunlit.
//!
//! **Seams** (#8713) [owner 2026-12-21: standing outside, the city's shadows show through
//! the gate; lighting and shadows seamless]: every surface takes sun shadows only from
//! casters of the world it belongs to, in every view ([`share_mirror_casters`]): the main
//! camera from the world it draws, portal camera N from the world it draws, and the
//! player's body and actors straddling the opening from both. The portal camera (portal.rs)
//! is given the main camera's cascades whenever it is active (its own would be fitted to
//! the opening's screen rectangle), but draws maps of its own. Its casters are cut from the
//! main camera's lists, which hold every live world's (the sun draws from both worlds'
//! layers) from the same eye, so a world has the same casters seen through the gate as
//! after walking in. Two sets of casters in the same layers means nothing is held while a
//! gate is in view: every cascade of the main camera and of each open portal is drawn each
//! frame (Quality with one gate: 4 + 4 maps, against the schedule's 2). The crossing moves
//! the anchored grid with the world (shadow_anchor.rs), so no shadow edge shifts. Debug
//! switch `NVF_SEAM_SHADOWS=shared` ([`SeamShadows`]): one set of maps with both worlds'
//! casters, the portals reusing it as the mirror does.
//!
//! What it costs and saves: docs/design/frame-rate-audit.md §9 and §10.

use crate::fly::FlyCam;
use crate::place_layers::{PlaceSlots, SeamView, Slot};
use crate::portal::PortalCamera;
use crate::sky::{CascadeLayout, SkyState};
use bevy::camera::visibility::{CascadesVisibleEntities, RenderLayers};
use bevy::ecs::entity::EntityHashMap;
use bevy::light::{CascadeShadowConfig, Cascades, DirectionalLight, DirectionalLightShadowMap, NotShadowCaster};
use bevy::pbr::HoldDirectionalShadowMaps;
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResourcePlugin;

/// `--sun-shadows=<mode>`: the mode the sun's shadows start in.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SunShadowMode {
    Performance,
    Quality,
}

/// Whether the sun's shadows start on, before the shadow distance and the INI (`main`): a
/// mode given (`--sun-shadows`), or a `--play` run without `--no-sun-shadows`.
pub fn sun_shadows_start(mode_given: bool, play: bool, no_sun_shadows: bool) -> bool {
    mode_given || (play && !no_sun_shadows)
}

/// Sun shadows in Performance mode (the Sun shadows row's middle choice).
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct PerformanceShadows(pub bool);

/// The Sun shadows row's choices, in the order the page and the INI keep them: an INI
/// written while the row was an on/off switch (`1`/`0`) reads back as Quality or Off.
pub const SUN_SHADOW_CHOICES: [&str; 3] = ["Off", "Performance", "Quality"];

/// The adaptive quality governor's hold on the mode (quality_governor.rs): `Some(chosen)`
/// while it keeps Performance in force, `chosen` being whether the player's Sun shadows row
/// says Performance. The row reads and writes the player's choice through it, so the page and
/// `NVForever.ini` never take the governor's Performance for the player's; [`PerformanceShadows`]
/// stays what is in force, which every consumer reads as before.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct GovernedShadows(pub Option<bool>);

/// Whether the player's row says Performance: the governor's record of it while it holds the
/// mode ([`GovernedShadows`]), else the mode in force.
fn chosen_performance(world: &World) -> bool {
    world.get_resource::<GovernedShadows>().and_then(|g| g.0).unwrap_or_else(|| world.resource::<PerformanceShadows>().0)
}

/// The Sun shadows row's choice now (an index into [`SUN_SHADOW_CHOICES`]): the player's,
/// not a mode the adaptive quality governor holds in force.
pub fn sun_shadow_choice(world: &World) -> usize {
    if !world.resource::<SkyState>().shadows {
        0
    } else if chosen_performance(world) {
        1
    } else {
        2
    }
}

/// Set the Sun shadows row's choice: Off turns the sun's shadows off and leaves the mode
/// as it was; Performance and Quality set the mode, then turn the shadows on. While the
/// adaptive quality governor holds Performance in force, the choice is kept as the player's
/// and takes effect when it lets go ([`govern_performance`]).
pub fn set_sun_shadow_choice(world: &mut World, choice: usize) {
    if choice > 0 {
        let performance = choice == 1;
        let governed = world.get_resource::<GovernedShadows>().is_some_and(|g| g.0.is_some());
        if governed {
            world.resource_mut::<GovernedShadows>().0 = Some(performance);
            // Held while the shadows were off: Performance comes in force as they come on.
            if !world.resource::<PerformanceShadows>().0 {
                set_performance(world, true);
            }
        } else if world.resource::<PerformanceShadows>().0 != performance {
            set_performance(world, performance);
        }
    }
    if world.resource::<SkyState>().shadows != (choice > 0) {
        crate::sky::set_shadows(world, choice > 0);
    }
}

/// The adaptive quality governor (quality_governor.rs) puts Performance in force (`on`) or lets
/// go of it, the way the Sun shadows row switches the mode live ([`set_performance`]), without
/// touching the player's choice: letting go gives back Quality only where the player's row
/// says Quality. Nothing happens without the shadow resources (a run without sun shadows).
/// With the sun's shadows off the hold is only recorded: the mode, its log line and the far
/// trees stay as they are, and Performance comes in force if the row turns them on while it
/// holds ([`set_sun_shadow_choice`]).
pub fn govern_performance(world: &mut World, on: bool) {
    if !world.contains_resource::<PerformanceShadows>() || !world.contains_resource::<SkyState>() {
        return;
    }
    let held = world.get_resource::<GovernedShadows>().and_then(|g| g.0);
    match (on, held) {
        (true, None) => {
            let chosen = world.resource::<PerformanceShadows>().0;
            world.get_resource_or_init::<GovernedShadows>().0 = Some(chosen);
            if !chosen && world.resource::<SkyState>().shadows {
                set_performance(world, true);
            }
        }
        (false, Some(chosen)) => {
            world.resource_mut::<GovernedShadows>().0 = None;
            if !chosen && world.resource::<PerformanceShadows>().0 {
                set_performance(world, false);
            }
        }
        _ => {}
    }
}

/// With the switch on a tree casts a shadow within this distance of the camera (game
/// units: about 43 m), and again once it is back within [`TREE_SHADOW_BACK`] of it.
pub const TREE_SHADOW_NEAR: f32 = 3000.0;
pub const TREE_SHADOW_BACK: f32 = 2700.0;

/// Seconds between two looks at the trees.
const TREES_EVERY: f32 = 0.5;

/// The sun's cascade layout Performance replaced when it was chosen (Quality's, or the
/// count `--graphics-cycle cascades=` asked for), given back with Quality.
#[derive(Resource, Default)]
struct CascadesBeforePerformance(Option<CascadeLayout>);

/// Performance mode on or off now (the Sun shadows row): the cascade layout changes with
/// it. Only the layout is set here; graphics.rs `sun_shadow_quality` puts the cascades on
/// the sun as the hour wants them (the moon's single cascade by night).
pub fn set_performance(world: &mut World, on: bool) {
    let was = std::mem::replace(&mut world.resource_mut::<PerformanceShadows>().0, on);
    let current = world.resource::<SkyState>().shadow_layout;
    let mut before = world.get_resource_or_init::<CascadesBeforePerformance>();
    let layout = if on {
        if !was {
            before.0 = Some(current);
        }
        CascadeLayout::Performance
    } else if was {
        before.0.take().unwrap_or_default()
    } else {
        current
    };
    world.resource_mut::<SkyState>().shadow_layout = layout;
    let cascades = layout.count();
    let how = if on {
        "performance (maps drawn every other frame, the farthest every fourth, trees cast near the camera only, no arms shade light)"
    } else if staggered() {
        "cascades on a staggered schedule (the nearest every frame, the farther ones less often)"
    } else {
        "drawn every frame"
    };
    info!("sun shadows: {how}, {cascades} cascades");
}

/// A part of a SpeedTree tree (tree.rs `spawn`).
#[derive(Component)]
pub struct TreePart;

/// Marks the tree parts whose `NotShadowCaster` [`far_trees_cast_no_shadow`] put there.
#[derive(Component)]
pub struct FarTreeNoShadow;

/// Whether a tree part `distance` from the camera casts a shadow with the switch on,
/// given whether it casts now.
pub fn tree_casts(distance: f32, casting_now: bool) -> bool {
    distance <= if casting_now { TREE_SHADOW_NEAR } else { TREE_SHADOW_BACK }
}

/// With the switch on, trees far from the camera cast no shadow (module notes); with it
/// off every tree casts again.
#[allow(clippy::too_many_arguments)]
fn far_trees_cast_no_shadow(
    mut commands: Commands,
    on: Res<PerformanceShadows>,
    time: Res<Time<Real>>,
    cams: Query<&GlobalTransform, With<FlyCam>>,
    trees: Query<(Entity, &GlobalTransform, Has<FarTreeNoShadow>), With<TreePart>>,
    ours: Query<Entity, With<FarTreeNoShadow>>,
    swaps: Option<Res<nvf_play::seamless::SwapCount>>,
    mut swaps_seen: Local<u32>,
    mut since: Local<f32>,
) {
    if !on.0 {
        for e in &ours {
            commands.entity(e).try_remove::<(NotShadowCaster, FarTreeNoShadow)>();
        }
        return;
    }
    // A seamless crossing moves the camera before the trees' transforms are propagated:
    // measured now, each tree would be judged from the other place. The distances are the
    // same after it, so the marks stand.
    let swaps = swaps.map_or(0, |s| s.0);
    if std::mem::replace(&mut *swaps_seen, swaps) != swaps {
        *since = 0.0;
        return;
    }
    *since += time.delta_secs();
    if *since < TREES_EVERY && !on.is_changed() {
        return;
    }
    *since = 0.0;
    let Some(cam) = cams.iter().next().map(|t| t.translation()) else { return };
    for (e, at, held) in &trees {
        let casts = tree_casts(at.translation().distance(cam), !held);
        if casts && held {
            commands.entity(e).try_remove::<(NotShadowCaster, FarTreeNoShadow)>();
        } else if !casts && !held {
            commands.entity(e).try_insert((NotShadowCaster, FarTreeNoShadow));
        }
    }
}

/// How often each cascade's map is drawn, nearest cascade first: `(n, phase)` draws it on
/// the frames where (frame + phase) is a multiple of n; a cascade past the list is drawn
/// every frame. With the switch on, the first two cascades every other frame, together,
/// and the third every fourth frame, on a frame the other two are not drawn (#2843): never
/// more than two drawn in a frame, 1.25 of 3 on average against 1 of the 2 of before. The
/// third holds the farthest and coarsest shadows, where a moving thing's shadow moving at a
/// quarter of the frame rate shows least.
pub const PERFORMANCE_SCHEDULE: [(u32, u32); 3] = [(2, 0), (2, 0), (4, 1)];
/// With the switch off: the nearest cascade every frame, the second every other frame,
/// the third and the fourth every fourth frame, all on different frames, so exactly two
/// are drawn in each frame (2 of 4 on average; 1.75 of 3 with the 3 cascades of before
/// #2843, which drew the farthest every fourth frame: `--graphics-cycle cascades=3` still
/// does). The far cascades hold most of the casters (with 3 cascades the farthest held
/// about 1,150 of 1,400 at Goodsprings, 1,570 of 2,140 at Novac), and their shadows are
/// the coarsest, so a moving thing's shadow there moving at a quarter of the frame rate
/// shows least.
pub const STAGGERED_SCHEDULE: [(u32, u32); 4] = [(1, 0), (2, 1), (4, 2), (4, 0)];

/// The cascades (a bit each, nearest first) whose maps frame `frame` keeps from an earlier
/// frame under `schedule`, of `cascades` cascades.
pub fn held_mask(schedule: &[(u32, u32)], frame: u64, cascades: usize) -> u32 {
    (0..cascades.min(32)).fold(0, |mask, i| {
        let (n, phase) = schedule.get(i).copied().unwrap_or((1, 0));
        if n > 1 && !(frame + u64::from(phase)).is_multiple_of(u64::from(n)) { mask | 1 << i } else { mask }
    })
}

/// A light's cascades kept from the frame that drew them, with what its
/// `CascadeShadowConfig` was then (far bounds, overlap, minimum distance; `None` without
/// one).
#[derive(Clone)]
pub(crate) struct Kept {
    cascades: Cascades,
    config: Option<(Vec<f32>, f32, f32)>,
}

impl Kept {
    fn new(cascades: &Cascades, config: Option<&CascadeShadowConfig>) -> Self {
        Kept { cascades: cascades.clone(), config: config.map(|c| (c.bounds.clone(), c.overlap_proportion, c.minimum_distance)) }
    }

    /// Whether `config` is the one these cascades were kept under.
    fn same_config(&self, config: Option<&CascadeShadowConfig>) -> bool {
        match (&self.config, config) {
            (None, None) => true,
            (Some((bounds, overlap, minimum)), Some(c)) => *bounds == c.bounds && *overlap == c.overlap_proportion && *minimum == c.minimum_distance,
            _ => false,
        }
    }
}

/// A light casting shadows this frame: its cascades as Bevy built them and the config they
/// were built from.
type Lit<'a> = (Entity, &'a Cascades, Option<&'a CascadeShadowConfig>);

/// Whether the cascades kept from earlier frames can stand in for this frame's: every
/// light has kept cascades for the same views, as many of them, under the same config.
/// The vendored renderer reads each cascade's far bound from the light's config, not from
/// the kept cascade, so a held cascade under changed bounds (the Shadow resolution row,
/// the Shadow distance slider, Longer shadows, the mode) would be read against the wrong
/// slice: a change of the config draws every cascade that frame (#2843 review).
fn same_layout(kept: &EntityHashMap<Kept>, now: &[Lit]) -> bool {
    !now.is_empty()
        && now.iter().all(|(light, cascades, config)| {
            kept.get(light).is_some_and(|k| {
                k.same_config(*config)
                    && k.cascades.cascades.len() == cascades.cascades.len()
                    && cascades.cascades.iter().all(|(view, c)| k.cascades.cascades.get(view).is_some_and(|kc| kc.len() == c.len()))
            })
        })
}

/// Whether the cascades are drawn on a staggered schedule with the switch off (test aid
/// `NVF_PLAY_TEST_SHADOW_STAGGER=0` draws every cascade every frame).
fn staggered() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("NVF_PLAY_TEST_SHADOW_STAGGER").map_or(true, |v| v != "0"))
}

/// The main camera and the water mirror while the mirror shares the main camera's shadow
/// maps this frame ([`hold_cascades`]), for `sky::sun_casters_over_slice` and
/// [`share_mirror_casters`].
#[derive(Resource, Default)]
pub(crate) struct MirrorShadowShare(pub Option<(Entity, Entity)>);

/// The main camera and the secondary cameras given its cascades and casters this frame (the
/// water mirror, the extra cameras and the portals; [`hold_cascades`]), for
/// [`share_mirror_casters`]. The portals draw maps of their own unless
/// [`SeamShadows::Shared`].
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SharedShadowTargets {
    pub donor: Option<Entity>,
    pub targets: [Option<Entity>; 4],
}

impl SharedShadowTargets {
    pub(crate) fn clear(&mut self) {
        self.donor = None;
        self.targets = [None; 4];
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.donor.is_none() || self.targets.iter().all(Option::is_none)
    }

    pub(crate) fn contains_target(&self, view: Entity) -> bool {
        self.targets.contains(&Some(view))
    }

    pub(crate) fn push_target(&mut self, view: Entity) {
        if self.contains_target(view) {
            return;
        }
        if let Some(slot) = self.targets.iter_mut().find(|s| s.is_none()) {
            *slot = Some(view);
        }
    }
}

/// How sun shadows are cast across a seamless seam (#8713): the debug switch
/// `NVF_SEAM_SHADOWS=own|shared`, read once.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SeamShadows {
    /// Each view's casters are those of the world it draws, in its own maps (module notes).
    #[default]
    Own,
    /// Both worlds' casters in one set of maps the portals reuse.
    Shared,
}

impl SeamShadows {
    fn name(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::Shared => "shared",
        }
    }

    /// `NVF_SEAM_SHADOWS`, logged (the plugin reads it once).
    fn from_env() -> Self {
        let value = std::env::var("NVF_SEAM_SHADOWS").unwrap_or_default();
        let mode = if value == "shared" { Self::Shared } else { Self::Own };
        if !matches!(value.as_str(), "" | "own" | "shared") {
            warn!("sun shadows: NVF_SEAM_SHADOWS={value} is neither own nor shared");
        }
        info!("sun shadows: seam casters {} (NVF_SEAM_SHADOWS=own|shared)", mode.name());
        mode
    }
}

/// A place's bit in [`world_bits`].
fn slot_bit(slot: Slot) -> u8 {
    1 << slot as u8
}

/// The places whose layer `layers` (none: the world's layer 0, slot A) holds, a bit each.
fn world_bits(layers: Option<&RenderLayers>) -> u8 {
    let Some(layers) = layers else { return slot_bit(Slot::A) };
    Slot::ALL.into_iter().filter(|s| layers.intersects(&RenderLayers::layer(s.place()))).fold(0, |bits, s| bits | slot_bit(s))
}

/// Whether a caster of places `caster` casts into a view drawing places `view`
/// ([`world_bits`]): one of its own world; one standing in two (a body straddling a seam's
/// opening, `place_layers::straddle`) into either; one of none (the player's body, on the
/// sky's shadow and body layers) into every view.
fn casts_into(caster: u8, view: u8) -> bool {
    caster == 0 || caster & view != 0
}

/// `view`'s caster lists become `from`'s, in `view`'s own buffers; without lists of its own
/// or of `from`'s it is left as it is.
fn copy_casters(visible: &mut CascadesVisibleEntities, from: Entity, view: Entity) {
    let Some(mut lists) = visible.entities.remove(&view) else { return };
    if let Some(source) = visible.entities.get(&from) {
        lists.resize_with(source.len(), Default::default);
        for (to, from) in lists.iter_mut().zip(source) {
            to.entities.clear();
            to.entities.extend_from_slice(&from.entities);
        }
    }
    visible.entities.insert(view, lists);
}

/// The caster lists of every directional shadow view, after Bevy's visibility pass and the
/// per-view cuts (`sky::sun_casters_over_slice`, `player_body::near_shade_casters`): runs
/// after both.
///
/// Views given the main camera's cascades ([`hold_cascades`]) get its casters. The same
/// matrices are not enough for the same maps: a view cut by its own outline and eye would
/// draw other casters into the shared layers than the main camera reads.
///
/// Across a seam (two places live, [`SeamShadows::Own`]) every view's list, the main
/// camera's included, holds only the casters of the world its camera draws ([`casts_into`]):
/// the sun draws from every live world's layers, so the visibility pass lists every world's
/// casters for each view. The portals are cut from the main camera's list before it is cut
/// itself: that list is culled to one frustum, the eye's, so a world's casters are the same
/// through the gate as after walking in.
#[allow(clippy::too_many_arguments)]
pub(crate) fn share_mirror_casters(
    mode: Option<Res<SeamShadows>>,
    share: Res<MirrorShadowShare>,
    extra_shares: Option<Res<SharedShadowTargets>>,
    slots: Option<Res<PlaceSlots>>,
    mut lights: Query<&mut CascadesVisibleEntities, With<DirectionalLight>>,
    portals: Query<(), With<PortalCamera>>,
    cameras: Query<Option<&RenderLayers>, With<Camera>>,
    casters: Query<Option<&RenderLayers>>,
) {
    let (main, targets) = match extra_shares.as_deref().filter(|s| !s.is_empty()) {
        Some(extra) => (extra.donor, extra.targets),
        None => match share.0 {
            Some((main, mirror)) => (Some(main), [Some(mirror), None, None, None]),
            None => (None, [None; 4]),
        },
    };
    let cut = mode.is_none_or(|m| *m == SeamShadows::Own) && slots.is_some_and(|s| s.seam && (s.staged.is_some() || s.view.is_some()));
    if main.is_none() && !cut {
        return;
    }
    for mut visible in &mut lights {
        if let Some(main) = main {
            // The portals first: the main camera's list still holds every world's casters.
            for view in targets.into_iter().flatten().filter(|&v| portals.contains(v)) {
                copy_casters(&mut visible, main, view);
            }
        }
        if cut {
            for (&view, lists) in visible.entities.iter_mut() {
                // The mirror and the extra cameras are given the main camera's list below.
                if targets.contains(&Some(view)) && !portals.contains(view) {
                    continue;
                }
                let Ok(layers) = cameras.get(view) else { continue };
                let world = world_bits(layers);
                for cascade in lists {
                    cascade.entities.retain(|&e| casts_into(world_bits(casters.get(e).ok().flatten()), world));
                }
            }
        }
        if let Some(main) = main {
            for view in targets.into_iter().flatten().filter(|&v| !portals.contains(v)) {
                copy_casters(&mut visible, main, view);
            }
        }
    }
}

/// What one view's sun shadow maps are drawn from this frame, for the JSON state stream.
#[derive(Default, Clone)]
pub(crate) struct ShadowViewDebug {
    /// The view's camera (`Entity::to_bits`).
    pub view: u64,
    /// The portal camera's index; `None` for any other view.
    pub portal: Option<u8>,
    /// The view draws its maps itself, not reusing another view's.
    pub own_maps: bool,
    /// Casters per cascade by the world they belong to: the current place's,
    pub casters_current: [u32; 4],
    /// the staged place's,
    pub casters_staged: [u32; 4],
    /// the view-only seam copy's,
    pub casters_view: [u32; 4],
    /// and the player's body and actors straddling a seam's opening.
    pub casters_shared: [u32; 4],
    /// A bit per cascade whose map is drawn this frame.
    pub redrawn: u8,
}

/// [`ShadowViewDebug`] per sun shadow view, filled each frame while `on`.
#[derive(Resource, Default)]
pub(crate) struct ShadowDebug {
    pub on: bool,
    /// `NVF_SEAM_SHADOWS` in force: `own` or `shared`.
    pub mode: &'static str,
    pub views: Vec<ShadowViewDebug>,
}

/// Fill [`ShadowDebug`] from the sun's final caster lists, after [`share_mirror_casters`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn shadow_debug(
    mode: Option<Res<SeamShadows>>,
    slots: Option<Res<PlaceSlots>>,
    hold: Option<Res<HoldDirectionalShadowMaps>>,
    reuse: Option<Res<bevy::pbr::NvfReuseDirectionalShadowMaps>>,
    sun: Query<&CascadesVisibleEntities, With<crate::sky::Sun>>,
    portals: Query<&PortalCamera>,
    casters: Query<Option<&RenderLayers>>,
    mut debug: ResMut<ShadowDebug>,
) {
    if !debug.on {
        return;
    }
    debug.mode = mode.map_or(SeamShadows::Own, |m| *m).name();
    debug.views.clear();
    let slots = slots.map_or_else(PlaceSlots::default, |s| *s);
    let (current, staged, view_only) = (slot_bit(slots.current), slots.staged.map(slot_bit), slots.view.map(slot_bit));
    let held = hold.map_or(0, |h| h.0);
    for visible in &sun {
        for (&view, lists) in &visible.entities {
            let mut out = ShadowViewDebug {
                view: view.to_bits(),
                portal: portals.get(view).ok().map(|p| p.0),
                own_maps: !reuse.as_ref().is_some_and(|r| r.skips(view)),
                ..default()
            };
            for (i, cascade) in lists.iter().enumerate().take(4) {
                if held & (1 << i) == 0 {
                    out.redrawn |= 1 << i;
                }
                for &e in &cascade.entities {
                    let world = world_bits(casters.get(e).ok().flatten());
                    let count = if world.count_ones() != 1 {
                        &mut out.casters_shared
                    } else if world == current {
                        &mut out.casters_current
                    } else if Some(world) == staged {
                        &mut out.casters_staged
                    } else if Some(world) == view_only {
                        &mut out.casters_view
                    } else {
                        continue;
                    };
                    count[i] += 1;
                }
            }
            debug.views.push(out);
        }
    }
    debug.views.sort_unstable_by_key(|v| (v.portal, v.view));
}

/// A secondary view given the main camera's cascades this frame.
struct Target {
    view: Entity,
    order: isize,
    mirror: bool,
    portal: bool,
}

/// The cascades not drawn this frame ([`PERFORMANCE_SCHEDULE`], [`STAGGERED_SCHEDULE`]): give
/// the directional lights back those cascades as the frame that drew them had them, and
/// have the renderer keep their maps (module notes). Runs after Bevy has built this
/// frame's cascades, after they are anchored and stretched toward the sun, and before Bevy
/// fits the lights' frusta to them (shadow_anchor.rs `cascade_edits` schedules it). Also
/// gives the secondary views the main camera's cascades ([`SharedShadowTargets`]).
///
/// Only lights casting shadows count. Bevy does not rebuild the cascades of a light casting
/// none, and draws no maps for it: nothing of it is kept or given back, so the first frame
/// it casts again (Sun shadows switched back on, the sun or moon past the horizon's fade)
/// finds nothing kept for it and draws every cascade. (Before, a light casting no shadows
/// was kept and given back like the others; when it cast again with the same layout a held
/// frame gave it the cascades of the frame its shadows went off, read against maps drawn
/// before then, or, with a new shadow texture, drawn with those stale matrices.)
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn hold_cascades(
    on: Res<PerformanceShadows>,
    mode: Option<Res<SeamShadows>>,
    map: Option<Res<DirectionalLightShadowMap>>,
    mut hold: ResMut<HoldDirectionalShadowMaps>,
    mut reuse: Option<ResMut<bevy::pbr::NvfReuseDirectionalShadowMaps>>,
    mut share: Option<ResMut<MirrorShadowShare>>,
    mut extra_shares: Option<ResMut<SharedShadowTargets>>,
    mut skip_view: Option<ResMut<bevy::light::NvfSkipDirLightShadowView>>,
    mut all_lights: Query<(Entity, &DirectionalLight, &mut Cascades, Option<&CascadeShadowConfig>, Option<&RenderLayers>)>,
    views: Query<
        (
            Entity,
            &Camera,
            Option<&RenderLayers>,
            Has<FlyCam>,
            Has<crate::reflection::ReflectionCamera>,
            Has<crate::extra_camera::ExtraCameraTag>,
            Has<PortalCamera>,
        ),
        With<Camera3d>,
    >,
    (swaps, slots, seam_view): (Option<Res<nvf_play::seamless::SwapCount>>, Option<Res<PlaceSlots>>, Option<Res<SeamView>>),
    mut kept: Local<EntityHashMap<Kept>>,
    mut frame: Local<u64>,
    mut swaps_seen: Local<u32>,
    mut places_seen: Local<(Option<PlaceSlots>, Option<(Slot, Slot)>)>,
    mut said: Local<Option<bool>>,
) {
    let _span = bevy::log::info_span!("shadow_rate::hold_cascades").entered();
    *frame = frame.wrapping_add(1);
    if let Some(share) = share.as_mut().filter(|s| s.0.is_some()) {
        share.0 = None;
    }
    if let Some(extra) = extra_shares.as_mut().filter(|s| !s.is_empty()) {
        extra.clear();
    }
    if let Some(reuse) = reuse.as_mut().filter(|r| r.donor_view.is_some() || r.has_skips()) {
        reuse.clear();
    }
    if let Some(skip) = skip_view.as_mut().filter(|s| s.any_views() || s.held_mask != 0) {
        skip.clear_views();
        skip.held_mask = 0;
    }
    let schedule: &[(u32, u32)] = if on.0 {
        &PERFORMANCE_SCHEDULE
    } else if staggered() {
        &STAGGERED_SCHEDULE
    } else {
        &[]
    };
    // Secondary views (water mirror and B42 Optics extra cameras) share the main camera's
    // directional shadow maps when their directional lights match. An unmatched
    // light can shift or overwrite the shared texture layers [design].
    //
    // The seamless locations' portal camera (portal.rs) is given the main camera's cascades
    // whenever it is active, schedule or not: it has the main camera's eye, and its own
    // cascades would be fitted to the opening's screen rectangle. It draws maps of its own
    // ([`SeamShadows::Own`], module notes) or reuses these ([`SeamShadows::Shared`]). The
    // mirror and the extra cameras keep sharing only on a schedule.
    let own = mode.is_none_or(|m| *m == SeamShadows::Own);
    let mut world_views = views.iter().filter(|(_, c, _, fly, mirror, extra, portal)| c.is_active && *fly && !*mirror && !*extra && !*portal);
    let main = world_views.next().filter(|_| world_views.next().is_none());
    let mut shared_targets: Vec<Target> = Vec::new();
    if let Some((main_e, _, main_layers, _, _, _, _)) = main {
        let main_layers = main_layers.unwrap_or_default();
        for (entity, cam, sec_layers, _, is_mirror, is_extra, is_portal) in &views {
            let candidate = is_portal || (!schedule.is_empty() && (is_mirror || is_extra));
            if !cam.is_active || !candidate {
                continue;
            }
            let sec_layers = sec_layers.unwrap_or_default();
            let mut has_shared_shadows = false;
            let compatible = all_lights.iter().all(|(_, light, cascades, _, layers)| {
                let layers = layers.unwrap_or_default();
                let lit = layers.intersects(sec_layers);
                if lit != layers.intersects(main_layers) {
                    return false;
                }
                if lit && light.shadow_maps_enabled {
                    has_shared_shadows = true;
                    return cascades.cascades.get(&main_e).zip(cascades.cascades.get(&entity))
                        .is_some_and(|(main, secondary)| !main.is_empty() && main.len() == secondary.len());
                }
                true
            });
            if compatible && has_shared_shadows {
                shared_targets.push(Target { view: entity, order: cam.order, mirror: is_mirror, portal: is_portal });
            }
        }
        // The shared-view resources hold four; a portal must never be the one left out.
        shared_targets.sort_by_key(|t| !t.portal);
        shared_targets.truncate(4);
    }
    // Directional shadow array layers are view-local: each camera redraws the
    // same layers before consuming them. With multiple non-shared shadowed views, the last
    // camera's maps cannot stand in for another camera next frame. Count the
    // union across lights, excluding inactive/disjoint cameras, empty lists and secondary
    // cameras that share the main camera's maps.
    let other_view = views
        .iter()
        .filter(|(entity, camera, layers, _, _, _, _)| {
            camera.is_active
                && !shared_targets.iter().any(|t| t.view == *entity)
                && all_lights.iter().any(|(_, light, cascades, _, light_layers)| {
                    light.shadow_maps_enabled
                        && light_layers.unwrap_or_default().intersects(layers.unwrap_or_default())
                        && cascades.cascades.get(entity).is_some_and(|c| !c.is_empty())
                })
        })
        .nth(1)
        .is_some();
    if other_view {
        // Nothing to share then but the portals' cascades.
        shared_targets.retain(|t| t.portal);
    }
    let holding = !other_view && !(own && shared_targets.iter().any(|t| t.portal));
    let lights: Vec<Lit> = all_lights.iter().filter(|(_, l, _, _, _)| l.shadow_maps_enabled).map(|(e, _, c, config, _)| (e, c, config)).collect();
    let count = lights.iter().flat_map(|(_, c, _)| c.cascades.values().map(Vec::len)).max().unwrap_or(0);
    // A new map size makes new maps: nothing to keep.
    let same_maps = !map.is_some_and(|m| m.is_changed());
    // A seamless crossing (`nvf_play::seamless::SwapCount`) moved the camera and both
    // places into other coordinates, each place keeping its own: a held cascade's
    // matrices are the old coordinates', which put every receiver outside it, so every
    // cascade is drawn afresh that frame. A seam walk-through showed the far cascades
    // unshadowed for a frame without it [observed: smoke frames at Freeside's east gate,
    // 2026-12-19, #8713]. So is every cascade when a view draws another place (`follow`
    // puts the main camera on the seam's near slot, the portals draw the far ones): its
    // held maps and lists hold the other place's casters.
    let swaps = swaps.map_or(0, |s| s.0);
    let crossed = std::mem::replace(&mut *swaps_seen, swaps) != swaps;
    let places = (slots.map(|s| *s), seam_view.and_then(|v| v.0).map(|s| (s.near, s.far)));
    let replaced = std::mem::replace(&mut *places_seen, places) != places;
    let mut mask = if holding { held_mask(schedule, *frame, count) } else { 0 };
    if mask != 0 && (crossed || replaced || !(same_maps && same_layout(&kept, &lights))) {
        mask = 0;
    }
    if mask == 0 {
        // Forget matrices as well as the hold mask. While not holding, nothing is kept: on
        // return to one view fresh maps are drawn first, even if the layout still matches.
        kept.clear();
        if holding && !schedule.is_empty() {
            kept.extend(lights.iter().map(|(e, c, config)| (*e, Kept::new(c, *config))));
        }
    } else {
        // A light that stopped casting while another casts on: forget what it kept.
        if kept.len() != lights.len() {
            kept.retain(|e, _| lights.iter().any(|(l, _, _)| l == e));
        }
        for (light, directional, mut cascades, _, _) in &mut all_lights {
            if !directional.shadow_maps_enabled {
                continue;
            }
            let Some(k) = kept.get_mut(&light) else { continue };
            for (view, list) in cascades.cascades.iter_mut() {
                let Some(kl) = k.cascades.cascades.get_mut(view) else { continue };
                for (i, (c, kc)) in list.iter_mut().zip(kl.iter_mut()).enumerate() {
                    if mask & (1 << i) != 0 {
                        *c = kc.clone();
                    } else {
                        *kc = c.clone();
                    }
                }
            }
        }
    }
    // Every frame, drawn or held, so shared secondary cameras' shadows do not change fit
    // with the schedule: the earliest-order sharing view draws (on drawn frames) and all
    // other sharing views (including main) reuse its maps.
    if let (Some((main_e, main_cam, _, _, _, _, _)), false) = (main, shared_targets.is_empty()) {
        if let Some(share) = share.as_mut() {
            share.0 = shared_targets.iter().find(|t| t.mirror).map(|t| (main_e, t.view));
        }
        if let Some(extra) = extra_shares.as_mut() {
            extra.donor = Some(main_e);
            for t in &shared_targets {
                extra.push_target(t.view);
            }
        }
        // Bevy's pass skips them: `share_mirror_casters` writes their lists.
        if let Some(skip) = skip_view.as_mut() {
            for t in &shared_targets {
                skip.push_view(t.view);
            }
        }
        if let Some(reuse) = reuse.as_mut() {
            // One set of maps for the main camera and the views reading it, drawn by the
            // earliest of them. A portal drawing its own casters overwrites the layers, so
            // the set starts after the last portal; views drawn before it draw their own.
            let overwritten = shared_targets.iter().filter(|t| own && t.portal).map(|t| t.order).max();
            let mut participants: Vec<(Entity, isize)> = std::iter::once((main_e, main_cam.order))
                .chain(shared_targets.iter().filter(|t| !(own && t.portal)).map(|t| (t.view, t.order)))
                .filter(|&(_, order)| overwritten.is_none_or(|last| order > last))
                .collect();
            participants.sort_by_key(|&(e, order)| (order, e));
            if let Some((&(earliest, _), readers)) = participants.split_first() {
                reuse.donor_view = Some(earliest);
                for &(reader, _) in readers {
                    reuse.push_skip(reader);
                }
            }
        }
        for (_, directional, mut cascades, _, _) in &mut all_lights {
            if !directional.shadow_maps_enabled {
                continue;
            }
            let Some(list) = cascades.cascades.get(&main_e).cloned() else { continue };
            for t in &shared_targets {
                if cascades.cascades.contains_key(&t.view) {
                    cascades.cascades.insert(t.view, list.clone());
                }
            }
        }
    }
    if let Some(skip) = skip_view.as_mut() {
        if skip.held_mask != mask {
            skip.held_mask = mask;
        }
    }
    // Once for each schedule that comes into use (the switch on, or the staggered one with
    // it off): the first frame that kept maps.
    if schedule.is_empty() {
        *said = None;
    } else if mask != 0 && *said != Some(on.0) {
        if on.0 {
            info!("sun shadows: a frame kept the shadow maps of the frame before ({} light(s))", kept.len());
        } else {
            // As many bits as cascades (`0b0110` of 4).
            info!("sun shadows: a frame kept its farther cascades' maps (staggered schedule, held cascades {mask:#0width$b}, {} light(s))", kept.len(), width = count + 2);
        }
        *said = Some(on.0);
    }
    if hold.0 != mask {
        hold.0 = mask;
    }
}

/// `performance`: start in Performance mode (`--sun-shadows=performance`; the program sets
/// `SkyState`'s cascade layout to match).
pub struct ShadowRatePlugin {
    pub performance: bool,
}

impl Plugin for ShadowRatePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(PerformanceShadows(self.performance))
            .insert_resource(CascadesBeforePerformance(self.performance.then_some(CascadeLayout::Quality)))
            .insert_resource(SeamShadows::from_env())
            .init_resource::<ShadowDebug>()
            .init_resource::<GovernedShadows>()
            .init_resource::<HoldDirectionalShadowMaps>()
            .init_resource::<bevy::pbr::NvfReuseDirectionalShadowMaps>()
            .init_resource::<MirrorShadowShare>()
            .init_resource::<SharedShadowTargets>()
            .init_resource::<bevy::light::NvfSkipDirLightShadowView>()
            .add_plugins((
                ExtractResourcePlugin::<HoldDirectionalShadowMaps>::default(),
                ExtractResourcePlugin::<bevy::pbr::NvfReuseDirectionalShadowMaps>::default(),
            ))
            // `hold_cascades` runs with the other edits of the cascades, in their order
            // (shadow_anchor.rs `cascade_edits`).
            .add_systems(Update, far_trees_cast_no_shadow)
            .add_systems(PostUpdate, shadow_debug.after(share_mirror_casters));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::light::cascade::Cascade;

    fn cascades(view: Entity, n: usize) -> Cascades {
        let mut c = Cascades::default();
        c.cascades.insert(view, vec![Cascade::default(); n]);
        c
    }

    #[test]
    fn maps_are_held_only_for_the_same_lights_and_cascades() {
        let (sun, arms, view) = (Entity::from_raw_u32(1).unwrap(), Entity::from_raw_u32(2).unwrap(), Entity::from_raw_u32(3).unwrap());
        let (three, two) = (cascades(view, 3), cascades(view, 2));
        let mut kept = EntityHashMap::default();
        kept.insert(sun, Kept::new(&three, None));
        assert!(same_layout(&kept, &[(sun, &three, None)]));
        // Never without lights.
        assert!(!same_layout(&kept, &[]));
        // A light that was not there (the arms' shade light switching on), a different
        // number of cascades, or another view: this frame draws.
        assert!(!same_layout(&kept, &[(sun, &three, None), (arms, &three, None)]));
        assert!(!same_layout(&kept, &[(sun, &two, None)]));
        assert!(!same_layout(&kept, &[(sun, &cascades(arms, 3), None)]));
    }

    /// The same number of cascades under other bounds or another overlap (the Shadow
    /// resolution row, the Shadow distance slider, Longer shadows): this frame draws.
    #[test]
    fn maps_are_held_only_under_the_same_config() {
        let (sun, view) = (Entity::from_raw_u32(1).unwrap(), Entity::from_raw_u32(3).unwrap());
        let four = cascades(view, 4);
        let config = |bounds: [f32; 4], overlap: f32| CascadeShadowConfig { bounds: bounds.to_vec(), overlap_proportion: overlap, minimum_distance: 5.0 };
        let near = config([700.0, 2000.0, 5000.0, 8000.0], 0.2);
        let mut kept = EntityHashMap::default();
        kept.insert(sun, Kept::new(&four, Some(&near)));
        assert!(same_layout(&kept, &[(sun, &four, Some(&near))]));
        assert!(!same_layout(&kept, &[(sun, &four, Some(&config([1500.0, 2400.0, 4800.0, 8000.0], 0.4)))]), "other bounds");
        assert!(!same_layout(&kept, &[(sun, &four, Some(&config([700.0, 2000.0, 5000.0, 8000.0], 0.4)))]), "another overlap");
        assert!(!same_layout(&kept, &[(sun, &four, None)]), "the config gone");
        // In the system: a frame that would hold draws every cascade when the bounds changed.
        let mut world = World::new();
        world.insert_resource(PerformanceShadows(true));
        world.init_resource::<HoldDirectionalShadowMaps>();
        let mut schedule = Schedule::default();
        schedule.add_systems(hold_cascades);
        let light = world.spawn((DirectionalLight { shadow_maps_enabled: true, ..default() }, near.clone(), cascades(view, 2))).id();
        let mut run = |world: &mut World| {
            schedule.run(world);
            world.resource::<HoldDirectionalShadowMaps>().0
        };
        // Performance with 2 cascades: frames 1 and 2 draw, 3 holds both.
        assert_eq!((run(&mut world), run(&mut world), run(&mut world)), (0, 0, 0b11));
        // Frame 4 draws, frame 5 would hold: under new bounds it draws.
        assert_eq!(run(&mut world), 0);
        world.entity_mut(light).insert(config([1500.0, 2400.0, 4800.0, 8000.0], 0.4));
        assert_eq!(run(&mut world), 0, "new bounds, same count: every cascade drawn");
        // Then held as usual under the new config.
        assert_eq!((run(&mut world), run(&mut world)), (0, 0b11));
    }

    /// The switch gives back the cascade layout it replaced (#2182 review: it reset a
    /// `--graphics-cycle cascades=` value to the default), and only sets the layout. Since
    /// #2843 Performance has as many cascades as `cascades=3`, but not their spacing.
    #[test]
    fn the_switch_gives_back_the_cascades_it_replaced() {
        let mut world = World::new();
        world.init_resource::<PerformanceShadows>();
        let mut sky = SkyState::default();
        // `--graphics-cycle cascades=3`: the old spacing, as many cascades as Performance.
        let given = CascadeLayout::Spaced(3);
        assert_eq!(given.count(), CascadeLayout::Performance.count());
        sky.shadow_layout = given;
        world.insert_resource(sky);
        set_performance(&mut world, true);
        assert_eq!(world.resource::<SkyState>().shadow_layout, CascadeLayout::Performance);
        set_performance(&mut world, true);
        set_performance(&mut world, false);
        assert_eq!(world.resource::<SkyState>().shadow_layout, given);
        // Off when it already is: the layout stays.
        set_performance(&mut world, false);
        assert_eq!(world.resource::<SkyState>().shadow_layout, given);
        // Started in Performance (`--sun-shadows=performance`): Quality's layout back.
        let mut world = World::new();
        world.insert_resource(PerformanceShadows(true));
        world.insert_resource(CascadesBeforePerformance(Some(CascadeLayout::Quality)));
        let mut sky = SkyState::default();
        sky.shadow_layout = CascadeLayout::Performance;
        world.insert_resource(sky);
        set_performance(&mut world, false);
        assert_eq!(world.resource::<SkyState>().shadow_layout, CascadeLayout::Quality);
    }

    #[test]
    fn the_schedules_hold_the_cascades_they_should() {
        // Performance: the first two cascades every other frame, together, the third every
        // fourth frame, on a frame the first two are held.
        let performance: Vec<u32> = (0..4).map(|f| held_mask(&PERFORMANCE_SCHEDULE, f, 3)).collect();
        assert_eq!(performance, [0b100, 0b111, 0b100, 0b011]);
        // Over four frames each cascade is drawn at least once.
        assert_eq!(performance.iter().fold(0b111, |all, m| all & m), 0);
        // With 2 cascades (still a valid input): both every other frame, together.
        let two: Vec<u32> = (0..4).map(|f| held_mask(&PERFORMANCE_SCHEDULE, f, 2)).collect();
        assert_eq!(two, [0, 0b11, 0, 0b11]);
        // Staggered: the nearest every frame, the second every other, the third and the
        // fourth every fourth on different frames: exactly two drawn in each frame.
        let staggered: Vec<u32> = (0..4).map(|f| held_mask(&STAGGERED_SCHEDULE, f, 4)).collect();
        assert_eq!(staggered, [0b0110, 0b1100, 0b1010, 0b1100]);
        assert!(staggered.iter().all(|m| m.count_ones() == 2));
        // With 3 cascades (`--graphics-cycle cascades=3`) the schedule of before: the
        // farthest every fourth frame, never both of the far two drawn in one frame.
        let three: Vec<u32> = (0..4).map(|f| held_mask(&STAGGERED_SCHEDULE, f, 3)).collect();
        assert_eq!(three, [0b110, 0b100, 0b010, 0b100]);
        // More cascades than the schedule: those are drawn every frame.
        assert_eq!(held_mask(&PERFORMANCE_SCHEDULE, 1, 4), 0b0111);
        assert_eq!(held_mask(&[], 1, 3), 0);
    }

    /// A light casting no shadows is neither kept nor given back, and the first frame it
    /// casts again draws every cascade, whatever the frame's place in the schedule.
    #[test]
    fn a_light_casting_again_draws_every_cascade_first() {
        let mut world = World::new();
        world.insert_resource(PerformanceShadows(true));
        world.init_resource::<HoldDirectionalShadowMaps>();
        let mut schedule = Schedule::default();
        schedule.add_systems(hold_cascades);
        let view = world.spawn_empty().id();
        let sun = world.spawn(DirectionalLight { shadow_maps_enabled: true, ..default() }).id();
        // Frame `k`'s cascades, told apart by their texel size.
        let built = |k: f32| {
            let mut c = Cascades::default();
            c.cascades.insert(view, vec![Cascade { texel_size: k, ..default() }; 2]);
            c
        };
        let mut run = |world: &mut World, k: u32, casting: bool| {
            world.get_mut::<DirectionalLight>(sun).unwrap().shadow_maps_enabled = casting;
            world.entity_mut(sun).insert(built(k as f32));
            schedule.run(world);
            let texels: Vec<f32> = world.get::<Cascades>(sun).unwrap().cascades[&view].iter().map(|c| c.texel_size).collect();
            (world.resource::<HoldDirectionalShadowMaps>().0, texels)
        };
        // Performance: frame 1 draws (nothing kept yet), 2 draws, 3 holds both.
        assert_eq!(run(&mut world, 1, true), (0, vec![1.0, 1.0]));
        assert_eq!(run(&mut world, 2, true), (0, vec![2.0, 2.0]));
        assert_eq!(run(&mut world, 3, true), (0b11, vec![2.0, 2.0]));
        // Shadows off: its cascades left alone, nothing held, on held frames too.
        for k in 4..=6 {
            assert_eq!(run(&mut world, k, false), (0, vec![k as f32; 2]), "frame {k}");
        }
        // Casting again on a frame that would hold: drawn, then held as usual.
        assert_eq!(run(&mut world, 7, true), (0, vec![7.0, 7.0]));
        assert_eq!(run(&mut world, 8, true), (0, vec![8.0, 8.0]));
        assert_eq!(run(&mut world, 9, true), (0b11, vec![8.0, 8.0]));
    }

    #[test]
    fn multiple_shadowed_views_draw_fresh_and_single_view_cache_recovers() {
        let mut world = World::new();
        world.insert_resource(PerformanceShadows(true));
        world.init_resource::<HoldDirectionalShadowMaps>();
        let mut schedule = Schedule::default();
        schedule.add_systems(hold_cascades);
        let main = world.spawn((Camera3d::default(), Camera::default())).id();
        let second = world.spawn((Camera3d::default(), Camera::default(), RenderLayers::layer(2))).id();
        let ui = world.spawn(Camera::default()).id(); // A UI-only view has no Camera3d.
        let empty = world.spawn((Camera3d::default(), Camera::default())).id();
        let light = world.spawn(DirectionalLight { shadow_maps_enabled: true, ..default() }).id();
        let mut run = |world: &mut World, k: u32| {
            let mut built = Cascades::default();
            for view in [main, second, ui] {
                built.cascades.insert(view, vec![Cascade { texel_size: k as f32, ..default() }; 2]);
            }
            built.cascades.insert(empty, Vec::new());
            world.entity_mut(light).insert(built);
            schedule.run(world);
            let texels: Vec<f32> = world.get::<Cascades>(light).unwrap().cascades[&main].iter().map(|c| c.texel_size).collect();
            (world.resource::<HoldDirectionalShadowMaps>().0, texels)
        };
        // Disjoint layers, a 2D/UI camera, and an empty cascade list do not disable holding.
        assert_eq!(run(&mut world, 1), (0, vec![1.0; 2]));
        assert_eq!(run(&mut world, 2), (0, vec![2.0; 2]));
        assert_eq!(run(&mut world, 3), (0b11, vec![2.0; 2]));
        // A second shadowed 3D view: no old matrices restored, even on held frames.
        world.entity_mut(second).insert(RenderLayers::default());
        for k in 4..=6 {
            assert_eq!(run(&mut world, k), (0, vec![k as f32; 2]));
        }
        // Its old cascades can still be present when the camera switches off.
        world.get_mut::<Camera>(second).unwrap().is_active = false;
        assert_eq!(run(&mut world, 7), (0, vec![7.0; 2]), "return on held frame must draw fresh");
        assert_eq!(run(&mut world, 8), (0, vec![8.0; 2]));
        assert_eq!(run(&mut world, 9), (0b11, vec![8.0; 2]));
    }

    /// A seamless crossing (`nvf_play::seamless::SwapCount`) moves the camera and the
    /// places into other coordinates: its frame draws every cascade afresh, held frame
    /// or not, and the schedule holds the new cascades after it (#8713).
    #[test]
    fn a_seamless_crossing_draws_every_cascade_afresh() {
        let mut world = World::new();
        world.insert_resource(PerformanceShadows(true));
        world.init_resource::<HoldDirectionalShadowMaps>();
        world.init_resource::<nvf_play::seamless::SwapCount>();
        let mut schedule = Schedule::default();
        schedule.add_systems(hold_cascades);
        let main = world.spawn((Camera3d::default(), Camera::default())).id();
        let light = world.spawn(DirectionalLight { shadow_maps_enabled: true, ..default() }).id();
        let mut run = |world: &mut World, k: u32| {
            let mut built = Cascades::default();
            built.cascades.insert(main, vec![Cascade { texel_size: k as f32, ..default() }; 2]);
            world.entity_mut(light).insert(built);
            schedule.run(world);
            let texels: Vec<f32> = world.get::<Cascades>(light).unwrap().cascades[&main].iter().map(|c| c.texel_size).collect();
            (world.resource::<HoldDirectionalShadowMaps>().0, texels)
        };
        assert_eq!(run(&mut world, 1), (0, vec![1.0; 2]));
        assert_eq!(run(&mut world, 2), (0, vec![2.0; 2]));
        assert_eq!(run(&mut world, 3), (0b11, vec![2.0; 2]), "held");
        assert_eq!(run(&mut world, 4), (0, vec![4.0; 2]));
        world.resource_mut::<nvf_play::seamless::SwapCount>().0 += 1;
        assert_eq!(run(&mut world, 5), (0, vec![5.0; 2]), "the crossing's frame draws afresh");
        assert_eq!(run(&mut world, 6), (0, vec![6.0; 2]));
        assert_eq!(run(&mut world, 7), (0b11, vec![6.0; 2]), "then the new cascades are held");
    }

    /// A view's world changing (the seam's slots) draws every cascade: a held one has the
    /// other world's casters in it.
    #[test]
    fn another_world_in_a_view_draws_every_cascade_afresh() {
        let mut world = World::new();
        world.insert_resource(PerformanceShadows(true));
        world.init_resource::<HoldDirectionalShadowMaps>();
        let mut schedule = Schedule::default();
        schedule.add_systems(hold_cascades);
        let main = world.spawn((Camera3d::default(), Camera::default())).id();
        world.spawn((DirectionalLight { shadow_maps_enabled: true, ..default() }, cascades(main, 2)));
        let mut run = |world: &mut World| {
            schedule.run(world);
            world.resource::<HoldDirectionalShadowMaps>().0
        };
        assert_eq!((run(&mut world), run(&mut world), run(&mut world), run(&mut world)), (0, 0, 0b11, 0));
        world.insert_resource(PlaceSlots { current: Slot::A, staged: Some(Slot::B), seam: true, view: None });
        assert_eq!((run(&mut world), run(&mut world), run(&mut world)), (0, 0, 0b11));
    }

    /// The seam's near side flipping with `PlaceSlots` unchanged (the camera crossing the
    /// opening into the tunnel, or back) also draws every cascade: the main camera's slots
    /// and the portals' far slots have traded, so held maps and lists hold the other place.
    #[test]
    fn flipping_the_seams_near_side_draws_every_cascade_afresh() {
        use crate::place_layers::{Opening, SeamSides};
        let mut world = World::new();
        world.insert_resource(PerformanceShadows(true));
        world.init_resource::<HoldDirectionalShadowMaps>();
        let slots = PlaceSlots { current: Slot::A, staged: Some(Slot::B), seam: true, view: None };
        world.insert_resource(slots);
        let opening = Opening { origin: Vec3::ZERO, normal: Vec3::Z, right: Vec3::X, half_width: 100.0, height: 200.0 };
        world.insert_resource(SeamView(Some(SeamSides { opening, near: Slot::A, far: Slot::B })));
        let mut schedule = Schedule::default();
        schedule.add_systems(hold_cascades);
        let main = world.spawn((Camera3d::default(), Camera::default())).id();
        world.spawn((DirectionalLight { shadow_maps_enabled: true, ..default() }, cascades(main, 2)));
        let mut run = |world: &mut World| {
            schedule.run(world);
            world.resource::<HoldDirectionalShadowMaps>().0
        };
        assert_eq!((run(&mut world), run(&mut world), run(&mut world), run(&mut world)), (0, 0, 0b11, 0));
        // The next frame would hold; the flip (slots untouched) draws it afresh instead.
        world.insert_resource(SeamView(Some(SeamSides { opening, near: Slot::B, far: Slot::A })));
        assert_eq!(*world.resource::<PlaceSlots>(), slots);
        assert_eq!((run(&mut world), run(&mut world), run(&mut world)), (0, 0, 0b11));
    }

    #[test]
    fn shadowed_view_count_is_union_across_directional_lights() {
        let mut world = World::new();
        world.insert_resource(PerformanceShadows(true));
        world.init_resource::<HoldDirectionalShadowMaps>();
        let mut schedule = Schedule::default();
        schedule.add_systems(hold_cascades);
        let main = world.spawn((Camera3d::default(), Camera::default())).id();
        let other = world.spawn((Camera3d::default(), Camera::default(), RenderLayers::layer(2))).id();
        world.spawn((DirectionalLight { shadow_maps_enabled: true, ..default() }, cascades(main, 2)));
        let separate = world.spawn((DirectionalLight { shadow_maps_enabled: true, ..default() }, cascades(other, 2), RenderLayers::layer(2))).id();
        // Neither light has two views, but their view-local layers still share storage.
        for _ in 0..2 {
            schedule.run(&mut world);
            assert_eq!(world.resource::<HoldDirectionalShadowMaps>().0, 0);
        }
        world.get_mut::<DirectionalLight>(separate).unwrap().shadow_maps_enabled = false;
        schedule.run(&mut world);
        assert_eq!(world.resource::<HoldDirectionalShadowMaps>().0, 0, "fresh draw before resuming single-view holds");
        schedule.run(&mut world);
        schedule.run(&mut world);
        assert_eq!(world.resource::<HoldDirectionalShadowMaps>().0, 0b11);
    }

    /// The mirror takes the main camera's final caster lists while it shares its maps.
    #[test]
    fn the_sharing_mirror_draws_the_main_cameras_casters() {
        use bevy::camera::visibility::{CascadesVisibleEntities, VisibleMeshEntities};
        let mut world = World::new();
        let (main, mirror, other) = (world.spawn_empty().id(), world.spawn_empty().id(), world.spawn_empty().id());
        let (a, b) = (world.spawn_empty().id(), world.spawn_empty().id());
        let list = |e: &[Entity]| vec![VisibleMeshEntities { entities: e.to_vec() }];
        let mut visible = CascadesVisibleEntities::default();
        visible.entities.insert(main, list(&[a]));
        visible.entities.insert(mirror, list(&[a, b]));
        visible.entities.insert(other, list(&[b]));
        let light = world.spawn((DirectionalLight::default(), visible)).id();
        world.insert_resource(MirrorShadowShare(None));
        let mut schedule = Schedule::default();
        schedule.add_systems(share_mirror_casters);
        let lists = |world: &World, view: Entity| world.get::<CascadesVisibleEntities>(light).unwrap().entities[&view][0].entities.clone();
        schedule.run(&mut world);
        assert_eq!(lists(&world, mirror), vec![a, b], "not sharing: the mirror's own list");
        world.insert_resource(MirrorShadowShare(Some((main, mirror))));
        schedule.run(&mut world);
        assert_eq!((lists(&world, mirror), lists(&world, main), lists(&world, other)), (vec![a], vec![a], vec![b]));
    }

    fn layers(l: &[usize]) -> RenderLayers {
        RenderLayers::from_layers(l)
    }

    fn lists(cascades: &[&[Entity]]) -> Vec<bevy::camera::visibility::VisibleMeshEntities> {
        cascades.iter().map(|e| bevy::camera::visibility::VisibleMeshEntities { entities: e.to_vec() }).collect()
    }

    fn casters_of(world: &World, light: Entity, view: Entity) -> Vec<Entity> {
        world.get::<CascadesVisibleEntities>(light).unwrap().entities[&view][0].entities.clone()
    }

    /// Across a seam each view's casters are those of the world it draws, though the sun's
    /// visibility pass lists both worlds' for every view; the player's body and a body
    /// straddling the opening cast in both (#8713). The debug counts say so.
    #[test]
    fn across_a_seam_each_view_takes_only_its_worlds_casters() {
        let mut world = World::new();
        world.insert_resource(PlaceSlots { current: Slot::A, staged: Some(Slot::B), seam: true, view: None });
        world.insert_resource(ShadowDebug { on: true, ..default() });
        let body = crate::sky::BODY_LAYER;
        let main = world.spawn((Camera::default(), layers(&[0, body]))).id();
        let mirror = world.spawn((Camera::default(), layers(&[0]))).id();
        let portal = world.spawn((Camera::default(), layers(&[5, body]), PortalCamera(0))).id();
        // A view of its own on the far slot: cut like the others.
        let other = world.spawn((Camera::default(), layers(&[5]))).id();
        let here = world.spawn_empty().id();
        let there = world.spawn(layers(&[5])).id();
        let player = world.spawn(layers(&[crate::sky::SHADOW_LAYER])).id();
        let straddler = world.spawn(layers(&[0, 5])).id();
        let all: &[Entity] = &[here, there, player, straddler];
        let mut visible = CascadesVisibleEntities::default();
        visible.entities.insert(main, lists(&[all]));
        visible.entities.insert(mirror, lists(&[&[]]));
        // Skipped by Bevy's pass: last frame's list.
        visible.entities.insert(portal, lists(&[&[here]]));
        visible.entities.insert(other, lists(&[all]));
        let light = world.spawn((DirectionalLight::default(), crate::sky::Sun, visible)).id();
        world.insert_resource(MirrorShadowShare(Some((main, mirror))));
        world.insert_resource(SharedShadowTargets { donor: Some(main), targets: [Some(portal), Some(mirror), None, None] });
        let mut schedule = Schedule::default();
        schedule.add_systems((share_mirror_casters, shadow_debug).chain());
        schedule.run(&mut world);
        assert_eq!(casters_of(&world, light, main), vec![here, player, straddler]);
        assert_eq!(casters_of(&world, light, mirror), vec![here, player, straddler]);
        assert_eq!(casters_of(&world, light, portal), vec![there, player, straddler]);
        assert_eq!(casters_of(&world, light, other), vec![there, player, straddler]);
        let debug = world.resource::<ShadowDebug>();
        let of = |view: Entity| debug.views.iter().find(|v| v.view == view.to_bits()).unwrap();
        let counts = |v: &ShadowViewDebug| (v.casters_current[0], v.casters_staged[0], v.casters_view[0], v.casters_shared[0]);
        assert_eq!((debug.mode, of(main).portal, counts(of(main))), ("own", None, (1, 0, 0, 2)));
        assert_eq!((of(portal).portal, counts(of(portal))), (Some(0), (0, 1, 0, 2)));
    }

    /// What a portal draws of the far world is what the main camera draws of it after the
    /// crossing, and the place left keeps its own when looked back at.
    #[test]
    fn a_world_keeps_its_casters_across_the_crossing() {
        let mut world = World::new();
        world.insert_resource(PlaceSlots { current: Slot::A, staged: Some(Slot::B), seam: true, view: None });
        let main = world.spawn((Camera::default(), layers(&[0]))).id();
        let portal = world.spawn((Camera::default(), layers(&[5]), PortalCamera(0))).id();
        let a = world.spawn_empty().id();
        let b = world.spawn(layers(&[5])).id();
        let player = world.spawn(layers(&[crate::sky::SHADOW_LAYER])).id();
        let mut visible = CascadesVisibleEntities::default();
        visible.entities.insert(main, lists(&[&[a, b, player]]));
        visible.entities.insert(portal, lists(&[&[]]));
        let light = world.spawn((DirectionalLight::default(), visible)).id();
        world.insert_resource(MirrorShadowShare(None));
        world.insert_resource(SharedShadowTargets { donor: Some(main), targets: [Some(portal), None, None, None] });
        let mut schedule = Schedule::default();
        schedule.add_systems(share_mirror_casters);
        schedule.run(&mut world);
        let through_the_gate = casters_of(&world, light, portal);
        assert_eq!(through_the_gate, vec![b, player]);
        // The crossing: B current, the main camera on it, the portal looking back at A;
        // Bevy's pass lists both worlds for the main camera again.
        world.insert_resource(PlaceSlots { current: Slot::B, staged: Some(Slot::A), seam: true, view: None });
        world.entity_mut(main).insert(layers(&[5]));
        world.entity_mut(portal).insert(layers(&[0]));
        world.get_mut::<CascadesVisibleEntities>(light).unwrap().entities.insert(main, lists(&[&[a, b, player]]));
        schedule.run(&mut world);
        assert_eq!(casters_of(&world, light, main), through_the_gate);
        assert_eq!(casters_of(&world, light, portal), vec![a, player]);
    }

    /// Both portals open at once (the staged seam and the view-only copy in slot C,
    /// layer 27): each takes only its own world's casters, and a body standing on two
    /// places' layers casts into those two views but not the third.
    #[test]
    fn two_portals_at_once_take_only_their_own_worlds_casters() {
        let mut world = World::new();
        world.insert_resource(PlaceSlots { current: Slot::A, staged: Some(Slot::B), seam: true, view: Some(Slot::C) });
        world.insert_resource(ShadowDebug { on: true, ..default() });
        let main = world.spawn((Camera::default(), layers(&[0]))).id();
        let portal = world.spawn((Camera::default(), layers(&[5]), PortalCamera(0))).id();
        let view_portal = world.spawn((Camera::default(), layers(&[27]), PortalCamera(1))).id();
        let a = world.spawn_empty().id();
        let b = world.spawn(layers(&[5])).id();
        let c = world.spawn(layers(&[27])).id();
        let player = world.spawn(layers(&[crate::sky::SHADOW_LAYER])).id();
        let ab = world.spawn(layers(&[0, 5])).id();
        let bc = world.spawn(layers(&[5, 27])).id();
        let all: &[Entity] = &[a, b, c, player, ab, bc];
        let mut visible = CascadesVisibleEntities::default();
        visible.entities.insert(main, lists(&[all]));
        // Skipped by Bevy's pass: last frame's lists.
        visible.entities.insert(portal, lists(&[&[a]]));
        visible.entities.insert(view_portal, lists(&[&[c]]));
        let light = world.spawn((DirectionalLight::default(), crate::sky::Sun, visible)).id();
        world.insert_resource(MirrorShadowShare(None));
        world.insert_resource(SharedShadowTargets { donor: Some(main), targets: [Some(portal), Some(view_portal), None, None] });
        let mut schedule = Schedule::default();
        schedule.add_systems((share_mirror_casters, shadow_debug).chain());
        schedule.run(&mut world);
        assert_eq!(casters_of(&world, light, main), vec![a, player, ab]);
        assert_eq!(casters_of(&world, light, portal), vec![b, player, ab, bc]);
        assert_eq!(casters_of(&world, light, view_portal), vec![c, player, bc]);
        let debug = world.resource::<ShadowDebug>();
        let counts = |view: Entity| {
            let v = debug.views.iter().find(|v| v.view == view.to_bits()).unwrap();
            (v.casters_current[0], v.casters_staged[0], v.casters_view[0], v.casters_shared[0])
        };
        assert_eq!(counts(main), (1, 0, 0, 2));
        assert_eq!(counts(portal), (0, 1, 0, 3));
        assert_eq!(counts(view_portal), (0, 0, 1, 2));
        assert_eq!(debug.views.iter().find(|v| v.view == view_portal.to_bits()).unwrap().portal, Some(1));
    }

    /// A portal is given the main camera's cascades, whatever its own were fitted to (its
    /// screen rectangle), and draws its own maps: nothing is held, and the views reading
    /// the main camera's maps start after it. In shared mode it draws them for all.
    #[test]
    fn a_portal_takes_the_main_cameras_cascades_and_draws_its_own_maps() {
        let mut world = World::new();
        world.insert_resource(PerformanceShadows(true));
        world.init_resource::<HoldDirectionalShadowMaps>();
        world.init_resource::<bevy::pbr::NvfReuseDirectionalShadowMaps>();
        world.init_resource::<SharedShadowTargets>();
        world.init_resource::<bevy::light::NvfSkipDirLightShadowView>();
        let mut schedule = Schedule::default();
        schedule.add_systems(hold_cascades);
        let body = crate::sky::BODY_LAYER;
        let fly = FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 };
        let main = world.spawn((Camera3d::default(), Camera { order: 0, ..default() }, fly, layers(&[0, body]))).id();
        let mirror = world.spawn((Camera3d::default(), Camera { order: -1, ..default() }, crate::reflection::ReflectionCamera, layers(&[0, body]))).id();
        let extra = world.spawn((Camera3d::default(), Camera { order: -10, ..default() }, crate::extra_camera::ExtraCameraTag, layers(&[0, body]))).id();
        let portal = world.spawn((Camera3d::default(), Camera { order: -7, ..default() }, PortalCamera(0), layers(&[5, body]))).id();
        let sun = world.spawn((DirectionalLight { shadow_maps_enabled: true, ..default() }, layers(&[0, 5, body]))).id();
        let mut run = |world: &mut World, k: u32| {
            let mut built = Cascades::default();
            for (view, base) in [(main, 0), (mirror, 100), (extra, 200), (portal, 300)] {
                built.cascades.insert(view, vec![Cascade { texel_size: (base + k * k) as f32, ..default() }; 2]);
            }
            world.entity_mut(sun).insert(built);
            schedule.run(world);
            if world.get::<Camera>(portal).unwrap().is_active {
                let c = world.get::<Cascades>(sun).unwrap();
                let texels = |view: Entity| c.cascades[&view].iter().map(|c| c.texel_size).collect::<Vec<f32>>();
                assert_eq!(texels(portal), texels(main), "frame {k}: the main camera's cascades");
            }
            (world.resource::<HoldDirectionalShadowMaps>().0, *world.resource::<bevy::pbr::NvfReuseDirectionalShadowMaps>())
        };
        for k in 1..=4 {
            let (held, reuse) = run(&mut world, k);
            assert_eq!(held, 0, "frame {k}: nothing held with a portal's own casters in the layers");
            assert_eq!(reuse.donor_view, Some(mirror), "the first drawn after the portal");
            assert!(reuse.skips(main) && !reuse.skips(portal) && !reuse.skips(extra), "{reuse:?}");
            assert!(world.resource::<bevy::light::NvfSkipDirLightShadowView>().skips(portal), "its list is written, not culled");
        }
        // The gate out of view: one set of maps again, held after a fresh frame.
        world.get_mut::<Camera>(portal).unwrap().is_active = false;
        let held: Vec<u32> = (5..=7).map(|k| run(&mut world, k).0).collect();
        assert_eq!(held, [0, 0, 0b11]);
        // Shared mode: one set of maps for every view, the portal in it, held as ever.
        world.insert_resource(SeamShadows::Shared);
        world.get_mut::<Camera>(portal).unwrap().is_active = true;
        let (_, reuse) = run(&mut world, 8);
        assert_eq!(reuse.donor_view, Some(extra));
        assert!(reuse.skips(portal) && reuse.skips(main), "{reuse:?}");
        assert_eq!(run(&mut world, 9).0, 0b11);
    }

    /// Compatible extra cameras share the main camera's sun cascades. A light visible
    /// only to the main camera forces both views to draw their own layouts [design].
    #[test]
    fn extra_camera_shares_main_sun_cascades_and_keeps_staggered_hold() {
        let mut world = World::new();
        world.insert_resource(PerformanceShadows(true));
        world.init_resource::<HoldDirectionalShadowMaps>();
        world.init_resource::<bevy::pbr::NvfReuseDirectionalShadowMaps>();
        world.init_resource::<MirrorShadowShare>();
        world.init_resource::<SharedShadowTargets>();
        world.init_resource::<bevy::light::NvfSkipDirLightShadowView>();
        let mut schedule = Schedule::default();
        schedule.add_systems(hold_cascades);
        let fly = FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 };
        let main = world.spawn((Camera3d::default(), Camera { order: 0, ..default() }, fly, RenderLayers::from_layers(&[0, 2]))).id();
        let extra = world.spawn((Camera3d::default(), Camera { order: -10, ..default() }, crate::extra_camera::ExtraCameraTag, RenderLayers::layer(0))).id();
        let sun = world.spawn((DirectionalLight { shadow_maps_enabled: true, ..default() }, RenderLayers::layer(0))).id();
        for k in 1..=3u32 {
            let mut sun_c = Cascades::default();
            sun_c.cascades.insert(main, vec![Cascade { texel_size: k as f32, ..default() }; 2]);
            sun_c.cascades.insert(extra, vec![Cascade { texel_size: 100.0 + k as f32, ..default() }; 2]);
            world.entity_mut(sun).insert(sun_c);
            schedule.run(&mut world);
            let reuse = *world.resource::<bevy::pbr::NvfReuseDirectionalShadowMaps>();
            assert_eq!(reuse.donor_view, Some(extra), "earliest-order ExtraCamera draws shared sun cascades");
            assert!(reuse.skips(main), "main reuses ExtraCamera's drawn sun cascades");
            assert!(world.resource::<bevy::light::NvfSkipDirLightShadowView>().skips(extra), "extra skips redundant CPU culling");
            assert!(world.resource::<SharedShadowTargets>().contains_target(extra), "extra is registered for caster sharing");
        }
        assert_eq!(world.resource::<HoldDirectionalShadowMaps>().0, 0b11);
        world.spawn((DirectionalLight { shadow_maps_enabled: true, ..default() }, RenderLayers::layer(2), cascades(main, 1)));
        schedule.run(&mut world);
        assert_eq!(world.resource::<HoldDirectionalShadowMaps>().0, 0);
        assert!(world.resource::<SharedShadowTargets>().is_empty());
        assert!(!world.resource::<bevy::pbr::NvfReuseDirectionalShadowMaps>().has_skips());
    }

    /// The water mirror is given the main camera's cascades, held ones included, every
    /// frame: both draw the same maps into the same layers, so the schedule keeps holding.
    #[test]
    fn the_water_mirror_shares_the_main_cameras_cascades_and_holds() {
        let mut world = World::new();
        world.insert_resource(PerformanceShadows(true));
        world.init_resource::<HoldDirectionalShadowMaps>();
        let mut schedule = Schedule::default();
        schedule.add_systems(hold_cascades);
        let fly = FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 };
        let main = world.spawn((Camera3d::default(), Camera::default(), fly, RenderLayers::from_layers(&[0, 1]))).id();
        let mirror = world.spawn((Camera3d::default(), Camera::default(), crate::reflection::ReflectionCamera, RenderLayers::layer(0))).id();
        let light = world.spawn(DirectionalLight { shadow_maps_enabled: true, ..default() }).id();
        let mut run = |world: &mut World, k: u32| {
            let mut built = Cascades::default();
            built.cascades.insert(main, vec![Cascade { texel_size: k as f32, ..default() }; 2]);
            built.cascades.insert(mirror, vec![Cascade { texel_size: 100.0 + k as f32, ..default() }; 2]);
            world.entity_mut(light).insert(built);
            schedule.run(world);
            let c = world.get::<Cascades>(light).unwrap();
            let texels = |view: Entity| c.cascades[&view].iter().map(|c| c.texel_size).collect::<Vec<f32>>();
            assert_eq!(texels(mirror), texels(main), "frame {k}: the mirror reads the main camera's maps");
            (world.resource::<HoldDirectionalShadowMaps>().0, texels(main))
        };
        assert_eq!(run(&mut world, 1), (0, vec![1.0; 2]));
        assert_eq!(run(&mut world, 2), (0, vec![2.0; 2]));
        assert_eq!(run(&mut world, 3), (0b11, vec![2.0; 2]), "held with the mirror on");
        assert_eq!(run(&mut world, 4), (0, vec![4.0; 2]));
        // A shadowed light the main camera sees and the mirror does not: the layers differ
        // between the views, so nothing is held.
        world.spawn((DirectionalLight { shadow_maps_enabled: true, ..default() }, cascades(main, 2), RenderLayers::layer(1)));
        for _ in 0..3 {
            schedule.run(&mut world);
            assert_eq!(world.resource::<HoldDirectionalShadowMaps>().0, 0);
        }
    }

    #[test]
    fn a_far_tree_stops_casting_and_starts_again_nearer() {
        assert!(tree_casts(TREE_SHADOW_NEAR, true) && !tree_casts(TREE_SHADOW_NEAR + 1.0, true));
        // Between the two distances it stays as it is.
        let between = (TREE_SHADOW_NEAR + TREE_SHADOW_BACK) / 2.0;
        assert!(tree_casts(between, true) && !tree_casts(between, false));
        assert!(tree_casts(TREE_SHADOW_BACK, false));
    }

    /// #3779: switching between third person (4), first person with ArmsShade (5) and
    /// flashlight (6) grows the directional shadow texture's layer count once per peak and
    /// reuses it on every later transition instead of reallocating on shrink/grow.
    #[test]
    fn directional_shadow_layer_high_water_reuses_texture_across_view_and_flashlight_toggles() {
        let mut hw = bevy::pbr::NvfDirectionalShadowLayerHighWater::default();
        // Staying in third person keeps exactly 4 layers (no extra memory for 3rd-person-only players).
        assert_eq!(hw.layers(4096, 4, 256), 4);
        assert_eq!(hw.layers(4096, 4, 256), 4);
        // Entering first person (4 sun + 1 ArmsShade) grows once to 5; leaving stays at 5.
        assert_eq!(hw.layers(4096, 5, 256), 5);
        assert_eq!(hw.layers(4096, 4, 256), 5);
        // Toggling flashlight on (5 + 1 spot) grows once to 6.
        assert_eq!(hw.layers(4096, 6, 256), 6);
        // Repeatedly toggling 1st/3rd person and flashlight never changes the allocated layer count.
        let mut changes = 0usize;
        let mut last = 6usize;
        for needed in [5, 4, 5, 6, 4, 5, 4, 6, 5, 4] {
            let allocated = hw.layers(4096, needed, 256);
            if allocated != last {
                changes += 1;
                last = allocated;
            }
            assert_eq!(allocated, 6);
        }
        assert_eq!(changes, 0, "no texture reallocation across 4 <-> 5 <-> 6 transitions");
        // Changing shadow resolution resets the high-water mark to the newly needed layer count.
        assert_eq!(hw.layers(2048, 4, 256), 4);
        assert_eq!(hw.layers(2048, 5, 256), 5);
        assert_eq!(hw.layers(2048, 4, 256), 5);
        assert_eq!(hw.layers(4096, 4, 256), 4);
        // Respects max_layers cap and >= 1 floor, and reset() clears remembered state.
        assert_eq!(hw.layers(4096, 0, 256), 4);
        assert_eq!(hw.layers(4096, 300, 8), 8);
        hw.reset();
        assert_eq!(hw.layers(4096, 0, 256), 1);
    }
}
