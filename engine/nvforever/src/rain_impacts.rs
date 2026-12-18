//! Rain striking the ground and the water near the camera (`graphics.rs` switch
//! `advanced-weather`; docs/design/weather-wind.md §4 "Impacts"). An engineering choice of
//! NVForever's own, not a fact about the original game, and never used to explain a difference
//! from it [design].
//!
//! - **No drop is followed to the ground** [design, after Remember Me's independent splash
//!   emitter (Lagarde, "Water drop 2a", 2012) and Far Cry 6's extra camera-local splashes snapped
//!   to depth (Weick and Zhou, GDC 2022): how much rain falls and how many impacts are seen are
//!   kept apart, with a fixed budget]. A bounded set of slots ([`MAX_SLOTS`]): slot `i` has a home
//!   cell on a lattice of [`SPACING`] fixed in the world, the one congruent to `i` (modulo
//!   [`SIDE`] both ways) within the region about the camera, so moving on hands the cells left
//!   behind to the ones ahead and leaves the rest where they are (the cover grid's ring, and AC IV's
//!   world clusters about the camera, Wronski, Digital Dragons 2014). Each cell has a hashed phase;
//!   with the clock ([`advance_clock`], summed from the game's time and wrapped on whole periods)
//!   it gives the cell's cycle of [`PERIOD`] and the age in it, and the cell and cycle seed where in
//!   the cell it strikes, whether, its size and its spray. So every impact has a stable place, birth
//!   and seed: a camera turn never reseeds one, the frame rate never changes one, a hitch leaves
//!   no backlog.
//! - **How many** ([`impact_rate`], [`local_rate`]): the share of slots that strike in a period,
//!   by the rain (rain_streaks.rs `rain_intensity`, rain only) and the storm
//!   (`WindState::storm`), from [`SHOWER_RATE`] to [`STORM_RATE`], times the rain's local share at
//!   the camera (rain_haze.rs `LocalRain`, the one eased share it publishes, read after it is
//!   published this frame: snapped on a jump, another world or a travel as the haze's is),
//!   moved by the gust at the place ([`GUST_SHARE`]) so gusts sweep harder strikes across the
//!   ground. Opacity rises with them ([`impact_opacity`]): a rain coming on fades in and going off
//!   fades out. The bounded lattice stays [design: a per-drop event buffer (Far Cry 6's collision
//!   events, slide 119) would follow each drop of the GPU streaks to the ground and needs storage
//!   buffers and a readback-free compaction NVForever's weak devices lack in the vertex stage; the
//!   lattice gives the same density and a fixed cost, at the price of strikes not tied to a drawn
//!   streak]. Phase 4 weighed compacted event lists again (guide sections 40 and 43: prefix-sum
//!   compaction of collision events): they would buy a draw of only the live splashes (some 900 of
//!   2,916 slots in a storm, the rest now exit after a few hashes) and a place to hang secondary
//!   particles with state; they would cost a storage buffer written by a compute pass, an
//!   indirect draw, a clear and a scan every frame, none of which the weak devices' vertex stage
//!   reads, and the depth-snapped candidates would still need the same depth tests. The lattice
//!   already gives a stable, readback-free event (cell, cycle, seed) with no sort, so it stays;
//!   the secondary droplets are closed-form extra quads of it.
//! - **Where it lands** (rain_impacts.wesl): from the scene's depth (the depth prepass) where the
//!   place shows on the screen, with the view's jittered projection, the main pass's rectangle (the
//!   render size under an upscaler) and reverse z. The first guess is the cover's known top
//!   (rain_cover.wesl `nvf_rain_top`): the surface there and its normal from the depth's
//!   differences, one step along that plane to the home's column, then the depth there must agree.
//!   Rejected: the sky, a silhouette, a place off the screen or hidden, a visible surface more than
//!   48 units from the known top (the floor seen under a roof, a ceiling), a face steeper than
//!   about 63°, a square not known (no guessed splash; the falling rain draws there as before) and
//!   a place out of the rain (`nvf_rain_open` along the drop's slanted path; soft across a rim),
//!   and a splash whose spray would hang past a rim (the depth a splash's size away along the
//!   surface, four ways, shows the sky or something behind it).
//! - **The receiver's kind** [design, after Far Cry 6's surface-specific impacts (Weick and Zhou,
//!   GDC 2022, slide 119): the splash told by what it lands on]: what the cover's ray hit there
//!   (rain_cover.wesl `nvf_rain_surface`, from the Havok material: soil and sand absorbent, stone,
//!   metal and wood hard) or a puddle where the wet pass draws one (rain_puddle.wesl `wet_puddle`,
//!   its flatness and reach, by the standing water there as the wet pass mixes it: the ground's
//!   own map, rain_ground.rs, where it stands for the place, through rain_puddle.wesl
//!   `wet_ground_map` and [`RainImpacts::ground`], else the weather-wide `RainWetness::water` in
//!   [`RainImpacts::wet`]; [`receiver_water`] on the CPU), so a splash and the puddle drawn agree
//!   after a passing band.
//!   Absorbent: a low dull spray, a small dark puff, one droplet. Hard: a clear crown, three faster
//!   droplets. Puddle: a small crown and one droplet, no ring: the wet pass draws the rain's rings
//!   in puddles itself at every distance they show (rain_optics.wesl), so none is doubled. Not
//!   told: the splash as before. Metal (the cover's class 3) is its own kind since phase 4: a
//!   brighter, lower crown and a hard face's droplets.
//! - **Its colour and size by kind** (`kind_tone`, rain_impacts.wesl `imp_kind_tone`; after the fork owner's second play test,
//!   2026-12-18 [design]). Before: every kind's spray took the fog colour lifted alike, so the soil
//!   puff on wet ground (its dust laid: plain spray) and soil's crown read as bright white discs
//!   and crowns on dark dirt beside the road's. After: soil's spray is dull, in the ground's tone
//!   (rain_impacts.wesl `EARTH` times the fog colour's luminance, three quarters toward it) at 0.35
//!   of a hard face's light, 0.6 of its crown, lower and three quarters the size; metal a little
//!   brighter (1.15), smaller (0.8) and tighter; a far place past the cover grid (no class known)
//!   takes soil's dull look; and every kind takes the drops' scene share (rain_streaks.rs
//!   `scene_light`: 0.9 under Physical lighting, where the old lift read brighter than the drops),
//!   carried in [`RainImpacts::flash`]'s w. Hard ground, puddles, water and moving receivers are
//!   as before otherwise. No texture is read for it: the draw has no copy of the scene's colour and
//!   no ground colour is kept per place, so the tone is one fixed hue lit by the fog colour. The
//!   landscape is soil to the cover's rays (rain_cover.rs `Surface::of_hit`), so a road painted on
//!   the landscape takes soil's look until the cover reads the landscape texture's material; wood
//!   is Hard to the cover and grass Absorbent, so neither has a look of its own yet.
//! - **Water** [after Valve's precipitation, Source SDK 2013 `c_effects.cpp`: water rings are
//!   their own decision on a known water surface]: the water surface of the cells about the camera
//!   (water.rs `DistantWater::near_surface`, as a loaded cell draws its plane), [`WATER_READS`]
//!   new cell a frame at most. A place whose known top lies below its cell's water (the bottom:
//!   the cover's rays pass the water) rings at the water's own height, never splashes: one kind a
//!   slot and cycle. The water is not in the depth prepass, so what shows there must lie behind
//!   its surface. A bounded share rings ([`ring_share`], [`RING_CAP`]).
//! - **Moving receivers** (phase 4) [design; after Far Cry 6's collision events on depth that let
//!   characters and vehicles receive splashes, their slope factor against splashes on vertical
//!   faces and their extra near-camera splashes snapped to depth (Weick and Zhou, "Simulating
//!   Tropical Weather in Far Cry 6", GDC 2022, slide 119 / guide section 43; no code or numbers
//!   taken); an NVForever adaptation on the fixed lattice]: the cover grid knows the static world
//!   only (Havok's static rays, rain_cover.rs), so whatever the depth shows standing over a
//!   strike's column well above the grid's top is something it does not know: an actor, a
//!   creature, a shrub. rain_impacts.wesl `imp_dynamic` searches the column from `DYN_HIGH` down
//!   to `DYN_MARGIN` over the top (or the water) by halving (`column_transition`: two depth
//!   reads where nothing stands, eight where something does) and judges what shows at the change
//!   (`dynamic_rule`): at the column, half the margin above the top, not on a surface the cover
//!   knows there (its top, or the lower floor under a measured second level: rain_cover.wesl
//!   `nvf_rain_receiver`, so a step under a balcony is no moving receiver), past [`NEAR`] (the first-person shapes' squeezed depth lies nearer); a steep face
//!   rejects the strike (slope rejection: the drop runs off; nothing under it either). It takes the
//!   drop before anything under it: never a ring, a puddle or dust under it, so a ring is drawn
//!   only on water with no receiver over it. Its kind (`material_kind`): from the thin surface
//!   buffer where the view has it (the roughness and metallic the forward shading lit the pixel
//!   with: smooth or metal (glass-like, armour plates) a brighter, tighter crown; rough (cloth)
//!   no crown, a faint dark fleck), else neutral (a small crown): never a guessed class. A
//!   receiver's splash is half the size and lives 0.6 of a splash's, as the column is
//!   fixed in the world and the receiver walks on. Glass that is drawn blended is in no depth
//!   prepass (nvf_assets nif_material.rs, "Blended fragments") [documented: that file's notes], so
//!   no splash lands on a window pane or a blended glass roof; under a glass roof the grid knows
//!   (Havok's glass is hard) the floor seen through it disagrees with the top and is rejected.
//! - **Secondary droplets** (phase 4) [design; after the secondary splash particles of the same
//!   talk's event system, slide 119 / guide section 43; no code or numbers taken]: a hard or metal
//!   strike throws [`secondary_count`] (two to [`MAX_SECONDARY`], fewer past [`SECONDARY_MID`],
//!   none past [`SECONDARY_FAR`]) tiny droplets off the crown's rim, lower and later than the
//!   splash's own, as extra quads of the same draw: a closed-form arc from the slot's seed and age,
//!   no state, and a droplet spawns nothing. Lit by the splash's one lamp evaluation.
//! - **Far tiers** (phase 5) [design; an NVForever adaptation of the same fixed lattice, after a
//!   test at 1706 x 960 render pixels where hardly a splash could be made out past a few metres]:
//!   two coarser lattices of [`SIDE`] x [`SIDE`] slots share the draw, tier `t` of spacing
//!   [`SPACING`] × 2^t out to [`REACH`] × 2^t (some 22 and 45 m), each only from where the finer
//!   one starts to fade ([`tier_band`], cross-faded over [`TIER_BLEND`]), each snapped by its own
//!   spacing ([`tier_base`]) so no tier swims as the camera moves, its seeds salted apart
//!   ([`TIER_SALT`]). A far slot stands for the 4^t near cells of its larger cell: it strikes when
//!   any of them would ([`tier_rate`]), its splash larger and its crown flatter, its ring larger;
//!   it draws two quads ([`VERTS_FAR`]: crown and foot, or two rings), no droplets and no moving
//!   receiver. Where the cover grid holds the place (its ring reaches some 1,400 to 1,500 units:
//!   rain_cover.rs `SIDE` / 2 - 1 squares of `SQUARE`) its static top and coarse slanted shelter
//!   (`nvf_rain_open_coarse`) decide; past it `nvf_rain_known` is 0 and `nvf_rain_top`
//!   `NVF_RAIN_NO_TOP` (rain_cover.wesl `nvf_rain_texel` checks the slot holds the place's own
//!   square, so a wrapped slot is never read as the place's), and the far tier finds the ground in
//!   the depth instead (`imp_far_ground`, `far_ground`: a halving search of the column) and
//!   shelters it by the depth's column alone (`imp_far_open`, `far_open`) [hypothesis: a roof
//!   seen edge on between two of its heights is missed, so a far splash can land under it].
//! - **What is drawn**: on the ground a crown of spray along the normal turned to the camera, a
//!   faint foot of spray spreading over the surface and three droplets thrown out and up, pulled
//!   down and pushed by the wind, all fading within [`LIFE_SPLASH`] and varied in size and
//!   direction; on water two thin rings growing out over [`LIFE_RING`], the second smaller and
//!   later. Lit as the streaks: the fog colour lifted in its blend space, back to it by the fog's
//!   share, a lightning flash and the lamps' light (rain_light.rs, `nvf_rain_light_facing` times
//!   `LAMP_GAIN`, the streaks' gain; one evaluation at the splash's foot with its surface's normal
//!   for every part of it, crown, foot, droplets and secondary droplets alike, so they agree, and
//!   no lamp under the surface's plane) on top, premultiplied, at the covered samples under MSAA
//!   with every share clamped at 0 (no black fringes at 8x). A part under [`MIN_PIXELS`] is
//!   widened and made fainter alike. Phase 5 [design]: Physical lighting leaves the scene well
//!   under the fog colour, so the old lift read as white specks and the "dark" soil puff as a light
//!   one: the lift is lower (the droplets lower still), the foot a soft disc under its rim carrying
//!   the burst's area, and on soil its core covers the ground without adding light (alpha alone),
//!   a dimple darker than the ground under any exposure with a lighter rim.
//! - **In the frame**: one non-indexed draw of [`draw_vertices`] vertices (the near tier's
//!   [`VERTS_PER_SLOT`] a slot first, then the far tiers' [`VERTS_FAR`]) in the main
//!   pass of the main camera (the one carrying rain_streaks.rs `RainStreaks`, which graphics.rs
//!   gives it with Advanced weather), among the blended draws, sorted as if [`SORT_DISTANCE`] away:
//!   after the distant rain, before the near streaks. Depth tested against the scene (reverse z,
//!   `GreaterEqual`), never written; lifted a little off its surface. No prepass, no motion
//!   vectors.
//! - **Off** (no draw queued): indoors, under water, snow, dry, dust or ash weathers, Advanced
//!   weather off (`crate::wind_field::advanced()`; the component goes with `RainStreaks`), the test
//!   aid `NVF_RAIN_IMPACTS=0`, no depth prepass, no cover texture (rain_cover_gpu.rs), no light
//!   table (rain_light.rs `RainLightGpu`), no ground map texture (rain_ground.rs `GroundGpu`).
//!
//! Log lines: `rain impacts: N slots, storm S` when they turn on and when the share that strikes
//! changes by a tenth; `rain impacts: off (reason)`; `rain impacts: first draw (...)` once. With
//! the test aid `NVF_RAIN_IMPACTS=count`, every [`COUNT_SECS`] the strikes of the cycle then
//! ([`tally`]): candidates in reach, and of them not known, out of the rain, rings and by kind
//! (metal apart), and the secondary droplets the hard and metal ones throw with their cap: an
//! estimate on the CPU, before the shader's depth checks (what shows, the slope, a rim); moving
//! receivers are found by the depth alone and are not in it. The first draw's line says whether
//! the surface buffer is bound (else moving receivers are all neutral).
//!
//! Cost [design, counted, not measured]: 2,916 × 54 + 5,832 × 12 = 227,448 vertices
//! ([`draw_vertices`]; 157,464 before phase 5, 87,480 before phase 4). A far slot that strikes
//! reads the depth some 2 + 8 times for its column past the cover grid, 5 for its shelter, 6 and
//! 4 for the surface and the rim as a near one, in each of its 12 vertices; at most some 2,800 far
//! splashes live at once, each a few pixels. A near slot that does not strike this cycle (most of
//! them) stops after a few hashes, a secondary droplet's vertex past its count, its tier or a
//! cover class that is not hard after one more cover read; one that strikes reads the depth two
//! more times for the column search (eight more and two cover reads where something stands over
//! it) on top of six (ten on the ground: the rim's four) and the cover texture a few to some dozens of times (a slanted path; a
//! few where the cover's wind-aligned layer holds), on the ground one filtered read of the
//! ground's map while it holds anything, and on wet ground the puddle noise (eight hashes), on a
//! moving receiver one or two reads of the surface buffer, in each of its live vertices. At most
//! about [`TIER_SLOTS`] × [`STORM_RATE`] × [`LIFE_SPLASH`] / [`PERIOD`] ≈ 1,050 near splashes live at
//! once, each a few dozen pixels, and at most [`MAX_SECONDARY`] secondary droplets each (a few
//! pixels): overdraw is small. The count aid's tally: one pass over the slots every
//! [`COUNT_SECS`], only with the aid set.

use crate::fly::FlyCam;
use crate::sky::SkyState;
use bevy::camera::MainPassResolutionOverride;
use bevy::core_pipeline::core_3d::{NvfSurfaceBuffer, Transparent3d, TransparentSortingInfo3d, CORE_3D_DEPTH_FORMAT};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::ecs::query::ROQueryItem;
use bevy::ecs::system::SystemParamItem;
use bevy::math::DVec2;
use bevy::pbr::DistanceFog;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::camera::TemporalJitter;
use bevy::render::extract_component::{ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin};
use bevy::render::render_phase::{AddRenderCommand, DrawFunctions, PhaseItemExtraIndex, RenderCommand, RenderCommandResult, SetItemPipeline, TrackedRenderPass, ViewSortedRenderPhases};
use bevy::render::render_resource::binding_types::{sampler, texture_2d, texture_depth_2d, texture_depth_2d_multisampled, uniform_buffer};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendState, CachedRenderPipelineId, ColorTargetState, ColorWrites, CompareFunction,
    DepthBiasState, DepthStencilState, Extent3d, FragmentState, PipelineCache, RenderPipelineDescriptor, SamplerBindingType, ShaderStages, ShaderType, StencilState,
    TextureDataOrder, TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor, VertexState,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::sync_world::MainEntity;
use bevy::render::view::ExtractedView;
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};

/// Lattice cells along each side of a tier's region about the camera, a tier's slots (one a cell)
/// and the near lattice's spacing (units) [design: some 2,900 slots a tier, a near cell of about
/// 43 cm, the near region 1,620 units across].
pub const SIDE: u32 = 54;
pub const TIER_SLOTS: u32 = SIDE * SIDE;
/// The tiers: the near lattice and two coarser ones, tier `t` of spacing [`SPACING`] × 2^t out to
/// [`REACH`] × 2^t, each only where the finer one ends (phase 5) [design: some 45 m in all; an
/// NVForever adaptation, each far slot standing for the 4^t near cells of its larger cell].
pub const TIERS: u32 = 3;
pub const MAX_SLOTS: u32 = TIER_SLOTS * TIERS;
pub const SPACING: f32 = 30.0;
/// How far across from the camera the near tier's impacts are drawn, and where they start to show
/// (units) [design: within the region; none in the player's face].
pub const REACH: f32 = 780.0;
pub const NEAR: f32 = 60.0;
/// Vertices a near slot: nine quads (rain_impacts.wesl `VERTS`): the crown, the foot, three
/// droplets and [`MAX_SECONDARY`] secondary droplets.
pub const VERTS_PER_SLOT: u32 = 54;
/// Vertices a far slot: two quads (rain_impacts.wesl `VERTS_FAR`): the crown and the foot, or a
/// ring's two; the near tier's vertices come first in the draw (`NEAR_VERTS`).
pub const VERTS_FAR: u32 = 12;
pub const NEAR_VERTS: u32 = TIER_SLOTS * VERTS_PER_SLOT;
/// The draw's vertices with every slot drawn ([`draw_vertices`]).
#[cfg(test)]
pub const MAX_VERTS: u32 = NEAR_VERTS + (MAX_SLOTS - TIER_SLOTS) * VERTS_FAR;
/// The seeds' salt a tier apart (rain_impacts.wesl `TIER_SALT`): tier `t`'s phase is salt
/// 1 + 8t, its strike 2 + 8t, so no far cell strikes in step with a near one of the same
/// coordinates; the near tier's seeds are those before phase 5.
pub const TIER_SALT: u32 = 8;
/// A tier fades in over the last this share of the finer tier's reach as that one fades out
/// (rain_impacts.wesl `TIER_BLEND`) [design].
pub const TIER_BLEND: f32 = 0.8;
/// A far tier's splash and ring size against the near one's, by tier, and a far crown's height
/// share (rain_impacts.wesl `FAR_SIZE_1`, `FAR_SIZE_2`, `FAR_FLAT`) [design: larger, flatter, about
/// 1.5 render pixels or more at its outer reach at 1706 x 960].
#[cfg(test)]
pub const FAR_SIZE: [f32; 3] = [1.0, 1.7, 2.6];
#[cfg(test)]
pub const FAR_FLAT: f32 = 0.55;
/// A far column's search where the cover grid does not reach (rain_impacts.wesl
/// `imp_far_ground`): from `FAR_UP` over the camera to `FAR_DOWN` under it (units) in `FAR_STEPS`
/// halvings; its shelter by the depth (`imp_far_open`): the column shows at `FAR_OPEN_STEPS`
/// heights from `FAR_OPEN_FIRST`, each twice the last (units); a far surface's silhouette share
/// [design].
#[cfg(test)]
pub const FAR_UP: f32 = 600.0;
#[cfg(test)]
pub const FAR_DOWN: f32 = 1600.0;
#[cfg(test)]
pub const FAR_STEPS: i32 = 8;
#[cfg(test)]
pub const FAR_SILHOUETTE: f32 = 0.12;
#[cfg(test)]
pub const FAR_OPEN_FIRST: f32 = 32.0;
#[cfg(test)]
pub const FAR_OPEN_STEPS: i32 = 5;
/// The secondary droplets a strike throws at most, and the first one's part (rain_impacts.wesl
/// `MAX_SECONDARY`, `FIRST_SECONDARY`) [design: restrained, a few].
pub const MAX_SECONDARY: u32 = 4;
#[cfg(test)]
pub const FIRST_SECONDARY: u32 = 5;
/// Secondary droplets: all of a strike's within this far across from the camera, at most two out
/// to the second, none beyond (units; rain_impacts.wesl) [design: distance tiers, some 4 and 6.4 m].
pub const SECONDARY_MID: f32 = 300.0;
pub const SECONDARY_FAR: f32 = 450.0;
/// A secondary droplet's life (seconds, varied as a splash's) [design].
#[cfg(test)]
pub const SECONDARY_LIFE: f32 = 0.36;
/// The visible surface may lie this far from the cover's known top, and a face less steep than
/// this (its normal's height) takes no splash (rain_impacts.wesl `TOP_TOL`, `STEEP_FROM`).
#[cfg(test)]
pub const TOP_TOL: f32 = 48.0;
#[cfg(test)]
pub const STEEP_FROM: f32 = 0.45;
/// Moving receivers (rain_impacts.wesl `imp_dynamic`): the column above the static top searched
/// from `DYN_MARGIN` to `DYN_HIGH` (units) in `DYN_STEPS` halvings; what shows at the change must lie
/// within `DYN_ACROSS` of the column (units, a pixel more), half the margin above the top, and not
/// within `DYN_STATIC_TOL` of a top the cover grid knows there [design: the margin is the static
/// path's `TOP_TOL`, so a step of a stair is the static path's; some 2.7 m covers a standing
/// actor]. Their material from the surface buffer: smooth to `DYN_SMOOTH_ROUGH`, metal from
/// `DYN_METAL`, rough from `DYN_ROUGH_FROM`.
#[cfg(test)]
pub const DYN_MARGIN: f32 = 48.0;
#[cfg(test)]
pub const DYN_HIGH: f32 = 192.0;
#[cfg(test)]
pub const DYN_STEPS: i32 = 4;
#[cfg(test)]
pub const DYN_ACROSS: f32 = 12.0;
#[cfg(test)]
pub const DYN_STATIC_TOL: f32 = 32.0;
#[cfg(test)]
pub const DYN_SMOOTH_ROUGH: f32 = 0.3;
#[cfg(test)]
pub const DYN_ROUGH_FROM: f32 = 0.75;
#[cfg(test)]
pub const DYN_METAL: f32 = 0.5;
/// The column search's verdicts (rain_impacts.wesl `RECEIVER_*`).
#[cfg(test)]
pub const RECEIVER_STATIC: u32 = 0;
#[cfg(test)]
pub const RECEIVER_DYNAMIC: u32 = 1;
#[cfg(test)]
pub const RECEIVER_REJECTED: u32 = 2;
/// The receiver's kinds as the shader codes them (rain_impacts.wesl `KIND_*`): the cover's class
/// (0 not told, 1 absorbent, 2 hard), a puddle, water, metal, and a moving receiver: neutral,
/// smooth, rough.
#[cfg(test)]
pub const KIND_HARD: u32 = 2;
#[cfg(test)]
pub const KIND_PUDDLE: u32 = 3;
#[cfg(test)]
pub const KIND_WATER: u32 = 4;
#[cfg(test)]
pub const KIND_METAL: u32 = 5;
#[cfg(test)]
pub const KIND_DYN: u32 = 6;
#[cfg(test)]
pub const KIND_DYN_SMOOTH: u32 = 7;
#[cfg(test)]
pub const KIND_DYN_ROUGH: u32 = 8;
/// The shader's kinds by name, for the tests that tie the two.
#[cfg(test)]
pub const SHADER_KINDS: [(&str, u32); 8] = [
    ("KIND_ABSORBENT", 1),
    ("KIND_HARD", KIND_HARD),
    ("KIND_PUDDLE", KIND_PUDDLE),
    ("KIND_WATER", KIND_WATER),
    ("KIND_METAL", KIND_METAL),
    ("KIND_DYN", KIND_DYN),
    ("KIND_DYN_SMOOTH", KIND_DYN_SMOOTH),
    ("KIND_DYN_ROUGH", KIND_DYN_ROUGH),
];
/// A cycle's length, a splash's life and a ring's (seconds; each life varied by a fifth either
/// way) [design: a splash is gone in about a third of a second, a ring lasts a little longer;
/// phase 5: 0.28 -> 0.32, so a splash is seen].
pub const PERIOD: f32 = 0.8;
#[cfg_attr(not(test), allow(dead_code))]
pub const LIFE_SPLASH: f32 = 0.32;
#[cfg_attr(not(test), allow(dead_code))]
pub const LIFE_RING: f32 = 0.62;
/// The clock wraps after this many periods, so it stays exact in the shader's f32 [design].
pub const WRAP_PERIODS: f64 = 4096.0;
/// The share of slots that strike in a period in a light shower in full and in a full
/// thunderstorm [design].
pub const SHOWER_RATE: f32 = 0.12;
pub const STORM_RATE: f32 = 0.9;
/// How much the gust at a place moves that share, either way [design].
pub const GUST_SHARE: f32 = 0.5;
/// Rings started in a period at most, about [design].
pub const RING_CAP: f32 = 1_600.0;
/// Opacity in a shower and in a full storm, before the fades [design].
pub const OPACITY_SHOWER: f32 = 0.7;
pub const OPACITY_STORM: f32 = 0.95;
/// A near splash's size and a ring's largest radius (units), and the fewest render pixels a part
/// is drawn wide, its opacity scaled down alike [design: some 13 cm of spray, rings of some 11 cm;
/// phase 5: size 7 -> 9 and pixels 1.2 -> 1.5, as rain_streaks.wesl keeps its drops].
pub const SPLASH_SIZE: f32 = 9.0;
pub const RING_SIZE: f32 = 8.0;
pub const MIN_PIXELS: f32 = 1.5;
/// A lightning flash's light on the spray, times its opacity [design].
pub const FLASH_GAIN: f32 = 0.4;
/// The sort distance: as if the impacts were this far away, behind the near streaks
/// (rain_streaks.rs `SORT_DISTANCE`) [design].
pub const SORT_DISTANCE: f32 = 800.0;
/// A water surface below this is none (rain_impacts.wesl `NO_WATER`).
pub const NO_WATER: f32 = -1.0e8;
/// Cells whose water surface is read for the first time in a frame, at most (a landscape read)
/// [design].
pub const WATER_READS: usize = 1;
/// The cover's known top may stand this far above the water and still be its bottom (units;
/// rain_impacts.wesl `WATER_TOL`).
pub const WATER_TOL: f32 = 0.5;
/// The puddles' noise as rain_puddle.wesl has it (the tests tie it to these): its two scales and
/// the larger's weight, the level filled to when dry and at full water, the shore's width; how far
/// out puddles fade and end (units; rain_wet.wesl and rain_impacts.wesl).
pub const PUDDLE_LARGE: f32 = 700.0;
pub const PUDDLE_SMALL: f32 = 170.0;
pub const PUDDLE_LARGE_SHARE: f32 = 0.7;
pub const PUDDLE_EMPTY: f32 = 1.02;
pub const PUDDLE_FULL: f32 = 0.56;
pub const PUDDLE_SHORE: f32 = 0.03;
#[cfg(test)]
pub const PUDDLE_FADE: f32 = 900.0;
#[cfg(test)]
pub const PUDDLE_FAR: f32 = 1300.0;
/// How often the count aid logs its tally (seconds) [design].
pub const COUNT_SECS: f32 = 2.0;
/// The receiver's kinds the tally counts, as rain_impacts.wesl tells them: rain_cover.rs
/// `Surface::code` (not told, absorbent, hard), a puddle, then metal (code 3, its own since phase
/// 4). Moving receivers are told by the depth alone and are not in the CPU's estimate.
pub const KIND_NAMES: [&str; 5] = ["not told", "absorbent", "hard", "puddle", "metal"];

/// How many secondary droplets a hard or metal strike throws (rain_impacts.wesl
/// `imp_secondary_count`): two to four by `u` (the seed's draw 30, 0..1), at most two past
/// [`SECONDARY_MID`] across from the camera (`across`, units), none past [`SECONDARY_FAR`]; never
/// more than [`MAX_SECONDARY`].
pub fn secondary_count(u: f32, across: f32) -> u32 {
    if across > SECONDARY_FAR || across.is_nan() {
        return 0;
    }
    let n = 2 + ((u.max(0.0) * 3.0) as u32).min(2);
    if across > SECONDARY_MID {
        return n.min(2);
    }
    n
}

/// rain_impacts.wesl `imp_dynamic_rule`: what shows where the column search changed is a moving
/// receiver ([`RECEIVER_DYNAMIC`]) when it stands at least half [`DYN_MARGIN`] above the static top
/// (`rise`, units), within `reach` of the column (`across`), past where impacts start (`dist` from
/// the camera, `near`) and not on a top the cover grid knows (`on_static`); a steep face there (the
/// normal's height `up` under [`STEEP_FROM`], or no normal `ok`) rejects the strike
/// ([`RECEIVER_REJECTED`]: slope rejection); anything else leaves the strike to the static path
/// ([`RECEIVER_STATIC`]).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn dynamic_rule(rise: f32, across: f32, reach: f32, dist: f32, near: f32, on_static: bool, ok: bool, up: f32) -> u32 {
    if dist < near || across > reach || rise < 0.5 * DYN_MARGIN || on_static {
        return RECEIVER_STATIC;
    }
    if !ok || up < STEEP_FROM {
        return RECEIVER_REJECTED;
    }
    RECEIVER_DYNAMIC
}

/// rain_impacts.wesl `imp_dynamic`'s search of a strike's column: `shows(h)` says whether the
/// column's point `h` units above the static top shows (`Some(true)`: nothing nearer along its
/// ray; `Some(false)`: something nearer or at it; `None`: off the screen). Nothing unless the top
/// of the search ([`DYN_HIGH`]) shows and its foot ([`DYN_MARGIN`]) does not; then the change,
/// halved [`DYN_STEPS`] times: the height just below it (within (`DYN_HIGH` - `DYN_MARGIN`) /
/// 2^`DYN_STEPS` units). Bounded: 2 + `DYN_STEPS` calls.
#[cfg(test)]
pub fn column_transition(mut shows: impl FnMut(f32) -> Option<bool>) -> Option<f32> {
    if shows(DYN_HIGH) != Some(true) || shows(DYN_MARGIN) != Some(false) {
        return None;
    }
    let (mut hi, mut lo) = (DYN_HIGH, DYN_MARGIN);
    for _ in 0..DYN_STEPS {
        let mid = 0.5 * (hi + lo);
        if shows(mid) == Some(true) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(lo)
}

/// rain_impacts.wesl `imp_dynamic_material` and `imp_material_kind`: a moving receiver's kind from
/// the thin surface buffer (`data`: bound and holding data there; `rough` the perceptual
/// roughness, `metal` the metallic the forward shading lit it with); neutral without.
#[cfg(test)]
pub fn material_kind(data: bool, rough: f32, metal: f32) -> u32 {
    if !data {
        return KIND_DYN;
    }
    if metal >= DYN_METAL || rough <= DYN_SMOOTH_ROUGH {
        return KIND_DYN_SMOOTH;
    }
    if rough >= DYN_ROUGH_FROM {
        return KIND_DYN_ROUGH;
    }
    KIND_DYN
}

/// rain_impacts.wesl `imp_kind`: a moving receiver by its material, then water's ring, a puddle,
/// the cover's class (`cover_class`: rain_cover.rs `Surface::code`, metal apart).
#[cfg(test)]
pub fn kind_of(state: u32, ring: bool, material: u32, cover_class: u32, in_puddle: bool) -> u32 {
    if state == RECEIVER_DYNAMIC {
        return material;
    }
    if ring {
        return KIND_WATER;
    }
    if in_puddle {
        return KIND_PUDDLE;
    }
    if cover_class == 3 {
        return KIND_METAL;
    }
    cover_class.min(KIND_HARD)
}

/// rain_impacts.wesl `imp_kind_look`: x the crown's share, y its height, z the foot's share, w
/// the droplets thrown.
#[cfg(test)]
pub fn kind_look(kind: u32) -> Vec4 {
    match kind {
        1 => Vec4::new(0.72, 0.45, 0.8, 1.0),
        KIND_HARD => Vec4::new(1.2, 1.15, 0.7, 3.0),
        KIND_PUDDLE => Vec4::new(0.5, 0.5, 0.0, 1.0),
        KIND_METAL => Vec4::new(1.3, 1.0, 0.6, 3.0),
        KIND_DYN => Vec4::new(0.6, 0.6, 0.0, 0.0),
        KIND_DYN_SMOOTH => Vec4::new(0.9, 0.75, 0.0, 0.0),
        KIND_DYN_ROUGH => Vec4::new(0.0, 0.0, 0.5, 0.0),
        _ => Vec4::new(1.0, 1.0, 1.0, 3.0),
    }
}

/// rain_impacts.wesl `imp_kind_tone`: x the light a kind's spray takes against a hard face's
/// (linear, times the fog colour), y how far its colour goes toward the ground's tone
/// ([`EARTH`]), z its size against a hard face's.
#[cfg(test)]
pub fn kind_tone(kind: u32) -> Vec4 {
    match kind {
        1 => Vec4::new(0.35, 0.75, 0.75, 0.0),
        KIND_METAL => Vec4::new(1.15, 0.0, 0.8, 0.0),
        _ => Vec4::new(1.0, 0.0, 1.0, 0.0),
    }
}

/// rain_impacts.wesl `EARTH`: the ground's tone a soil splash takes, times the fog colour's
/// luminance (linear, luminance about 1 by [`LUMA`]).
#[cfg(test)]
pub const EARTH: Vec3 = Vec3::new(1.13, 0.98, 0.79);
/// rain_impacts.wesl `LUMA`: Rec. 709 luminance weights.
#[cfg(test)]
pub const LUMA: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);

/// The spray's own light before its lift, as rain_impacts.wesl takes it (linear): the fog colour
/// `fog`, toward the ground's tone by the kind, times the kind's light and the scene's share
/// `scene` (rain_streaks.rs `scene_light`).
#[cfg(test)]
pub fn spray_light(kind: u32, fog: Vec3, scene: f32) -> Vec3 {
    let tone = kind_tone(kind);
    fog.lerp(fog.dot(LUMA) * EARTH, tone.y) * (tone.x * scene.max(0.0))
}

/// The parts (quads) a slot of `kind` draws besides water's rings (rain_impacts.wesl's gate):
/// crown, foot, primary droplets and, from a hard or metal strike, `secondary` of the secondary
/// droplets; at most nine.
#[cfg(test)]
pub fn parts_drawn(kind: u32, secondary: u32) -> u32 {
    let look = kind_look(kind);
    let hard = kind == KIND_HARD || kind == KIND_METAL;
    u32::from(look.x > 0.0) + u32::from(look.z > 0.0) + (look.w as u32).min(3) + if hard { secondary.min(MAX_SECONDARY) } else { 0 }
}

/// The test aid `NVF_RAIN_IMPACTS`: `0` or `off` draws none, `count` logs [`tally`] every
/// [`COUNT_SECS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aid {
    Plain,
    Off,
    Count,
}

pub fn parse_aid(value: Option<&str>) -> Aid {
    match value.map(str::trim) {
        Some("0" | "off") => Aid::Off,
        Some("count") => Aid::Count,
        _ => Aid::Plain,
    }
}

static AID: std::sync::LazyLock<Aid> = std::sync::LazyLock::new(|| parse_aid(std::env::var("NVF_RAIN_IMPACTS").ok().as_deref()));

/// The share of slots that strike in a period: by the intensity (0-1) and the storm (0-1).
pub fn impact_rate(intensity: f32, storm: f32) -> f32 {
    let i = if intensity.is_finite() { intensity.clamp(0.0, 1.0) } else { 0.0 };
    let s = if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 };
    (i * (SHOWER_RATE + (STORM_RATE - SHOWER_RATE) * s)).clamp(0.0, STORM_RATE)
}

/// [`impact_rate`]'s `rate` where the rain falls `share` times the weather's own (rain_haze.rs
/// `LOCAL_RANGE`), never past [`STORM_RATE`]; a share not finite counts as 1.
pub fn local_rate(rate: f32, share: f32) -> f32 {
    let share = if share.is_finite() { share.max(0.0) } else { 1.0 };
    let rate = if rate.is_finite() { rate.max(0.0) } else { 0.0 };
    (rate * share).min(STORM_RATE)
}

/// The rain's local share at the camera as rain_haze.rs publishes it (`LocalRain`: the field's
/// share against the weather's mean, eased, snapped on a jump, another world or a travel); 1
/// while it is not known or not finite. The impacts keep no eased copy of their own.
pub fn local_share(local: Option<&crate::rain_haze::LocalRain>) -> f32 {
    match local {
        Some(l) if l.known && l.share.is_finite() => l.share,
        _ => 1.0,
    }
}

/// The standing water a receiver holds, as the wet pass mixes it (rain_wet.wesl, rain_impacts.wesl
/// through rain_puddle.wesl `wet_ground_map`): the weather-wide `global` towards the ground map's
/// `held` water by the share the map stands for there (`held` from rain_ground.rs
/// `RainGround::held_at`; share 0 off the map or with it empty: `global` alone).
pub fn receiver_water(global: f32, held: (f32, f32)) -> f32 {
    let g = if global.is_finite() { global.clamp(0.0, 1.0) } else { 0.0 };
    let (water, share) = held;
    if !water.is_finite() || !share.is_finite() {
        return g;
    }
    (g + (water - g) * share.clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

/// The ground map's water for an upward face at `world` (Bevy) whose cover-grid top is `top`,
/// and the share it stands for (rain_ground.rs `RainGround::held_at`), off the map's own surface
/// scaled by the strike's own `open` share (rain_ground.rs `yielded`, rain_puddle.wesl
/// `wet_ground_map`'s `own`), for [`receiver_water`].
fn held_water(ground: &crate::rain_ground::RainGround, world: Vec3, top: f32, open: f32) -> (f32, f32) {
    let (held, share) = ground.held_at(world, Some(top));
    (held.water, crate::rain_ground::yielded(share, world.y - top, open))
}

/// The impacts' opacity: a shower's, less at a trace of rain, rising with the storm.
pub fn impact_opacity(intensity: f32, storm: f32) -> f32 {
    let i = if intensity.is_finite() { intensity.clamp(0.0, 1.0) } else { 0.0 };
    let s = if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 };
    (OPACITY_SHOWER * (0.4 + 0.6 * i) + (OPACITY_STORM - OPACITY_SHOWER) * s).clamp(0.0, 1.0)
}

/// The share of strikes over water that ring, so that about [`RING_CAP`] start in a period at
/// most.
pub fn ring_share(slots: u32, rate: f32) -> f32 {
    let starts = slots as f32 * rate;
    if !starts.is_finite() || starts <= 0.0 {
        return 0.0;
    }
    (RING_CAP / starts).min(1.0)
}

/// The clock moved on by `dt` seconds, wrapped on [`WRAP_PERIODS`] whole periods: the same for
/// one long step as for many short ones; no step for a time not finite or not forward.
pub fn advance_clock(clock: f64, dt: f64) -> f64 {
    if !dt.is_finite() || dt <= 0.0 || !clock.is_finite() {
        return if clock.is_finite() { clock } else { 0.0 };
    }
    (clock + dt).rem_euclid(f64::from(PERIOD) * WRAP_PERIODS)
}

/// The near lattice's cell (Bevy x, z) at the low corner of the region about a camera at `cam`.
pub fn lattice_base(cam: Vec3) -> IVec2 {
    tier_base(cam, 0)
}

/// Tier `tier`'s spacing (units): [`SPACING`] × 2^tier.
pub fn tier_spacing(tier: u32) -> f32 {
    SPACING * (1u32 << tier.min(TIERS - 1)) as f32
}

/// Tier `tier`'s lattice cell (Bevy x, z, in its own spacing) at the low corner of its region
/// about a camera at `cam`: snapped by the tier's own spacing, so each tier is fixed in the world.
pub fn tier_base(cam: Vec3, tier: u32) -> IVec2 {
    let c = (Vec2::new(cam.x, cam.z) / tier_spacing(tier)).floor();
    let c = if c.is_finite() { c.clamp(Vec2::splat(-1.0e7), Vec2::splat(1.0e7)) } else { Vec2::ZERO };
    c.as_ivec2() - IVec2::splat(SIDE as i32 / 2)
}

/// Tier `tier`'s ring across from the camera (units): from where it starts to fade in (0 for the
/// near tier; [`TIER_BLEND`] of the finer tier's reach) to its reach, [`REACH`] × 2^tier
/// (rain_impacts.wesl `outer`, `inner`).
pub fn tier_band(tier: u32) -> (f32, f32) {
    let outer = REACH * (1u32 << tier.min(TIERS - 1)) as f32;
    (if tier == 0 { 0.0 } else { TIER_BLEND * 0.5 * outer }, outer)
}

/// The share of tier `tier`'s slots that strike in a period at the near tier's `rate`
/// (rain_impacts.wesl `imp_tier_rate`): a far slot strikes when any of the 4^tier near cells of its
/// larger cell would; the near tier's is `rate` itself.
pub fn tier_rate(rate: f32, tier: u32) -> f32 {
    if tier == 0 {
        return rate;
    }
    let r = if rate.is_finite() { rate.clamp(0.0, 0.999) } else { 0.0 };
    1.0 - (1.0 - r).powf((1u32 << (2 * tier.min(TIERS - 1))) as f32)
}

/// The draw's vertices for `slots` slots drawn: the near tier's [`VERTS_PER_SLOT`] a slot first,
/// then the far tiers' [`VERTS_FAR`] (rain_impacts.wesl's order).
pub fn draw_vertices(slots: u32) -> u32 {
    let slots = slots.min(MAX_SLOTS);
    if slots <= TIER_SLOTS {
        slots * VERTS_PER_SLOT
    } else {
        NEAR_VERTS + (slots - TIER_SLOTS) * VERTS_FAR
    }
}

/// rain_impacts.wesl's vertex: its tier, its slot in the tier and its part (quad).
#[cfg(test)]
pub fn vertex_slot(vertex: u32) -> (u32, u32, u32) {
    if vertex < NEAR_VERTS {
        return (0, vertex / VERTS_PER_SLOT, (vertex % VERTS_PER_SLOT) / 6);
    }
    let v = vertex - NEAR_VERTS;
    let j = v / VERTS_FAR;
    (1 + j / TIER_SLOTS, j % TIER_SLOTS, (v % VERTS_FAR) / 6)
}

/// rain_impacts.wesl `imp_far_ground`'s search of a far column: `shows(h)` at local height `h`
/// (1 shows or above the screen, 0 hidden or below it, -1 off the screen to a side or behind).
/// Nothing unless the top ([`FAR_UP`]) shows and the foot (-[`FAR_DOWN`]) does not, or a step lands
/// off the screen; else the middle of the last bracket, within (`FAR_UP` + `FAR_DOWN`) /
/// 2^(`FAR_STEPS` + 1) of the change. Bounded: 2 + `FAR_STEPS` calls.
#[cfg(test)]
pub fn far_ground(mut shows: impl FnMut(f32) -> i32) -> Option<f32> {
    let (mut hi, mut lo) = (FAR_UP, -FAR_DOWN);
    if shows(hi) != 1 || shows(lo) != 0 {
        return None;
    }
    for _ in 0..FAR_STEPS {
        let mid = 0.5 * (hi + lo);
        match shows(mid) {
            1 => hi = mid,
            0 => lo = mid,
            _ => return None,
        }
    }
    Some(0.5 * (hi + lo))
}

/// rain_impacts.wesl `imp_far_open`: open unless the column over the place is hidden at one of
/// [`FAR_OPEN_STEPS`] heights from [`FAR_OPEN_FIRST`], each twice the last (`shows` as
/// [`far_ground`]'s, at the height over the place).
#[cfg(test)]
pub fn far_open(mut shows: impl FnMut(f32) -> i32) -> bool {
    let mut h = FAR_OPEN_FIRST;
    for _ in 0..FAR_OPEN_STEPS {
        if shows(h) == 0 {
            return false;
        }
        h *= 2.0;
    }
    true
}

/// Why no impacts are drawn ("" when they are).
pub fn off_reason(aid_off: bool, advanced: bool, sky: &SkyState, under_water: bool) -> &'static str {
    if aid_off {
        return "NVF_RAIN_IMPACTS=0";
    }
    if !advanced {
        return "Advanced weather off";
    }
    crate::rain_streaks::off_reason(false, sky, under_water)
}

// rain_impacts.wesl's lattice, cycle and puddles, line for line (the count aid and the tests). ----

fn hash(n: u32) -> u32 {
    let state = n.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

/// rain_impacts.wesl `imp_seed`.
pub fn seed(cell: IVec2, n: i32, salt: u32) -> u32 {
    hash(cell.x as u32 ^ hash(cell.y as u32 ^ hash(n as u32 ^ salt.wrapping_mul(2_654_435_769))))
}

/// rain_impacts.wesl `imp_unit`.
pub fn unit(seed: u32, k: u32) -> f32 {
    (hash(seed.wrapping_add(k.wrapping_mul(1_663_821_227))) >> 8) as f32 / 16_777_216.0
}

/// Slot `i`'s home cell in the region whose low corner is `base`.
pub fn slot_cell(i: u32, base: IVec2) -> IVec2 {
    let side = IVec2::splat(SIDE as i32);
    let k = IVec2::new((i % SIDE) as i32, (i / SIDE) as i32);
    base + (k - base).rem_euclid(side)
}

/// A near cell's cycle and the age in it at `clock` (the shader's f32 arithmetic).
pub fn cycle(cell: IVec2, clock: f32) -> (i32, f32) {
    cycle_in(cell, clock, 0)
}

/// Tier `tier`'s cell's cycle and the age in it at `clock` (its seeds salted by [`TIER_SALT`]).
pub fn cycle_in(cell: IVec2, clock: f32, tier: u32) -> (i32, f32) {
    let t = clock + unit(seed(cell, 0, 1 + TIER_SALT * tier), 0) * PERIOD;
    let c = (t / PERIOD).floor();
    (c as i32 % WRAP_PERIODS as i32, t - c * PERIOD)
}

/// Where in the world (Bevy x, z) a near cell strikes in cycle `n`.
pub fn strike_place(cell: IVec2, n: i32) -> Vec2 {
    strike_place_in(cell, n, 0)
}

/// Where in the world (Bevy x, z) tier `tier`'s cell strikes in cycle `n`.
pub fn strike_place_in(cell: IVec2, n: i32, tier: u32) -> Vec2 {
    let s = seed(cell, n, 2 + TIER_SALT * tier);
    (cell.as_vec2() + Vec2::new(unit(s, 2), unit(s, 3))) * tier_spacing(tier)
}

/// The water's height over Bevy (x, z) `at` from the table (rain_impacts.wesl `imp_water`).
pub fn water_at(cells: Vec4, table: &[Vec4; 3], at: Vec2) -> f32 {
    let cell = (Vec2::new(at.x, -at.y) / cells.z.max(1.0)).floor() - Vec2::new(cells.x, cells.y);
    if !(0.0..=2.0).contains(&cell.x) || !(0.0..=2.0).contains(&cell.y) {
        return NO_WATER * 2.0;
    }
    let k = cell.y as usize * 3 + cell.x as usize;
    table[k / 4][k % 4]
}

/// Whether a place rings on water (else it may splash): its cell's water stands above the known
/// top there (rain_impacts.wesl, `on_water`).
pub fn on_water(top: f32, water: f32) -> bool {
    water > NO_WATER && top < water + WATER_TOL
}

/// rain_puddle.wesl `wet_cell_hash` (its `wet_hash` is [`hash`]'s lines).
fn pool_cell_hash(c: IVec2, seed: u32) -> u32 {
    hash(c.x as u32 ^ hash(c.y as u32 ^ hash(seed)))
}

/// rain_puddle.wesl `wet_unit`.
fn pool_unit(h: u32) -> f32 {
    (h >> 8) as f32 / 16_777_216.0
}

/// rain_puddle.wesl `wet_noise`: value noise 0..1 on a unit lattice.
fn pool_noise(p: Vec2, seed: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let c = i.as_ivec2();
    let at = |d: IVec2| pool_unit(pool_cell_hash(c + d, seed));
    let (a, b, d, e) = (at(IVec2::ZERO), at(IVec2::X), at(IVec2::Y), at(IVec2::ONE));
    let mix = |x: f32, y: f32, t: f32| x * (1.0 - t) + y * t;
    mix(mix(a, b, u.x), mix(d, e, u.x), u.y)
}

/// How much of the ground at Bevy (x, z) `xz` lies under a puddle for standing water `w`
/// (rain_puddle.wesl `wet_puddle`'s x, which both the wet pass and the impacts ask).
pub fn puddle(xz: Vec2, w: f32) -> f32 {
    let w = if w.is_finite() { w.clamp(0.0, 1.0) } else { 0.0 };
    let n = PUDDLE_LARGE_SHARE * pool_noise(xz / PUDDLE_LARGE, 61) + (1.0 - PUDDLE_LARGE_SHARE) * pool_noise(xz / PUDDLE_SMALL, 62);
    let level = PUDDLE_EMPTY + (PUDDLE_FULL - PUDDLE_EMPTY) * w;
    let t = ((n - level) / PUDDLE_SHORE).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The strikes of the cycle at the uniform's clock, as the count aid tallies them ([`tally`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Slots striking within the reach (the gust's push on the share left out).
    pub candidates: u32,
    /// Of them: on a square not known (no impact), out of the rain, ringing on water.
    pub unknown: u32,
    pub sheltered: u32,
    pub rings: u32,
    /// The rest, splashing, by [`KIND_NAMES`].
    pub kinds: [u32; 5],
    /// The secondary droplets the hard and metal splashes throw ([`secondary_count`]); at most
    /// [`MAX_SECONDARY`] times those splashes.
    pub secondary: u32,
    /// The far tiers' slots striking within their rings this cycle ([`tier_rate`], [`tier_band`];
    /// the gust's push left out), before any cover or depth check: past the cover grid they are
    /// found by the depth alone, which the CPU cannot see.
    pub far: u32,
}

impl Tally {
    /// The strikes that would be drawn, before the shader's depth checks.
    pub fn accepted(&self) -> u32 {
        self.rings + self.kinds.iter().sum::<u32>()
    }
}

/// The count aid's estimate of what the shader does with this cycle's strikes, from `imp` and
/// the CPU's cover: the lattice, the strike, the reach, the known top, the water, the shelter
/// (`RainCover::exposure` along the slant) and the kind, its standing water as the shader mixes
/// it ([`receiver_water`]: the ground's map `ground` where it stands for the place, else
/// `imp.wet.x`); not the depth's checks (what shows, the slope, a rim), and every ground taken
/// level, at the known top, for its puddles.
pub fn tally(imp: &RainImpacts, cover: &crate::rain_cover::RainCover, ground: Option<&crate::rain_ground::RainGround>) -> Tally {
    let mut t = Tally::default();
    let base = IVec2::new(imp.lattice.x as i32, imp.lattice.y as i32);
    let cam = Vec2::new(imp.origin.x, imp.origin.z);
    let slant = Vec2::new(imp.air.x, imp.air.y);
    // The far tiers: their strikes in their rings alone.
    for tier in 1..TIERS {
        let far_base = imp.tier_base(tier);
        let rate = tier_rate(imp.clock.z, tier);
        let (from, to) = tier_band(tier);
        for i in 0..TIER_SLOTS.min(imp.count().saturating_sub(tier * TIER_SLOTS)) {
            let cell = slot_cell(i, far_base);
            let (n, _) = cycle_in(cell, imp.clock.x, tier);
            if unit(seed(cell, n, 2 + TIER_SALT * tier), 1) >= rate {
                continue;
            }
            let across = strike_place_in(cell, n, tier).distance(cam);
            if (from..=to).contains(&across) {
                t.far += 1;
            }
        }
    }
    // The near tier, as the shader decides it short of the depth.
    for i in 0..imp.count().min(TIER_SLOTS) {
        let cell = slot_cell(i, base);
        let (n, _) = cycle(cell, imp.clock.x);
        let s = seed(cell, n, 2);
        if unit(s, 1) >= imp.clock.z {
            continue;
        }
        let home = strike_place(cell, n);
        if home.distance(cam) > REACH {
            continue;
        }
        t.candidates += 1;
        let (gx, gy) = (home.x, -home.y);
        let Some(top) = cover.height(gx, gy) else {
            t.unknown += 1;
            continue;
        };
        let water = water_at(imp.water_cells, &imp.water, home);
        let wet = on_water(top, water);
        if wet && unit(s, 6) >= imp.clock.w {
            continue;
        }
        let y = if wet { water } else { top };
        // The shader's `nvf_rain_open`: the blend, as it is drawn.
        let open = cover.exposure(Vec3::new(home.x, y + 1.0, home.y), slant).open;
        if open <= 0.02 {
            t.sheltered += 1;
        } else if wet {
            t.rings += 1;
        } else if unit(s, 7) < puddle(home, receiver_water(imp.wet.x, ground.map_or((0.0, 0.0), |g| held_water(g, Vec3::new(home.x, top, home.y), top, open)))) {
            t.kinds[3] += 1;
        } else {
            let code = cover.surface(gx, gy).code();
            t.kinds[tally_index(code)] += 1;
            if code >= 2 {
                t.secondary += secondary_count(unit(s, 30), home.distance(cam));
            }
        }
    }
    t
}

/// The tally's place ([`KIND_NAMES`]) of rain_cover.rs `Surface::code` `code`: metal (3) after the
/// puddle.
fn tally_index(code: u32) -> usize {
    match code {
        0..=2 => code as usize,
        _ => 4,
    }
}

/// Close-by impacts on a camera, kept up to date by [`follow_weather`] (rain_impacts.wesl
/// `Impacts`, the same fields in the same order).
#[derive(Component, ExtractComponent, Clone, Copy, Default, ShaderType)]
#[extract_app(bevy::render::RenderApp)]
pub struct RainImpacts {
    /// Clip space from world offsets about the camera: the view's (jittered) projection and its
    /// rotation, no translation; and its inverse (the render world's, [`fit_view`]).
    pub clip_from_local: Mat4,
    pub local_from_clip: Mat4,
    /// xyz: the camera's place; w: the slots drawn.
    pub origin: Vec4,
    /// xy: [`lattice_base`]; z: [`SPACING`]; w: [`SIDE`].
    pub lattice: Vec4,
    /// x: the clock ([`advance_clock`]); y: [`PERIOD`]; z: [`impact_rate`]; w: [`ring_share`].
    pub clock: Vec4,
    /// xy: the drops' slant (Bevy x, z across per unit of fall); zw: the wind's velocity.
    pub air: Vec4,
    /// x: [`impact_opacity`]; y: [`SPLASH_SIZE`]; z: [`RING_SIZE`]; w: [`MIN_PIXELS`].
    pub look: Vec4,
    /// x: [`REACH`]; y: [`NEAR`]; z: the projection's y scale (render world); w: 1 while the view
    /// has the thin surface buffer (render world, [`fit_view`]; bindings 6 and 7 hold its targets),
    /// else 0 (a texel of 0 bound, never read: moving receivers neutral).
    pub near: Vec4,
    /// xy: the main pass's origin in the target (pixels); zw: its size (render world).
    pub viewport: Vec4,
    /// rgb: the fog colour (linear); w: 1 to blend in display values.
    pub colour: Vec4,
    /// rgb: the flash times [`FLASH_GAIN`] (linear); w: the scene's share of the fog colour in the
    /// spray's light, the drops' own (rain_streaks.rs `scene_light`: 0.9 under Physical lighting,
    /// else 1).
    pub flash: Vec4,
    /// The game's fog: near, far, power, strength.
    pub fog: Vec4,
    /// xy: the gusts' carried displacement (within their period); z: the wind's strength; w:
    /// [`GUST_SHARE`].
    pub gust: Vec4,
    /// xy: the game cell at the low corner of the water table; z: a cell's side.
    pub water_cells: Vec4,
    /// x: the standing water 0..1 (rain_wet.rs `RainWetness::water`: the puddles); yzw: unused.
    pub wet: Vec4,
    /// The ground's map (rain_ground.rs `RainGround::uniform`): xy its ring's middle (Bevy x, z);
    /// z 1 while it holds anything (0: the weather-wide water alone, as before the map).
    pub ground: Vec4,
    /// The far tiers' [`tier_base`]: xy the second tier's, zw the third's.
    pub tiers: Vec4,
    /// The water surface's height (Bevy y) of the table's 3 x 3 cells, x fastest, or
    /// 10 × [`NO_WATER`].
    pub water: [Vec4; 3],
}

impl RainImpacts {
    /// The slots drawn, every tier's (the near tier's first).
    pub fn count(&self) -> u32 {
        if self.origin.w.is_finite() && self.origin.w >= 1.0 {
            (self.origin.w as u32).min(MAX_SLOTS)
        } else {
            0
        }
    }

    /// Tier `tier`'s lattice base as the uniform carries it.
    pub fn tier_base(&self, tier: u32) -> IVec2 {
        let b = match tier {
            0 => self.lattice.truncate().truncate(),
            1 => Vec2::new(self.tiers.x, self.tiers.y),
            _ => Vec2::new(self.tiers.z, self.tiers.w),
        };
        b.as_ivec2()
    }
}

pub struct RainImpactsPlugin;

impl Plugin for RainImpactsPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "rain_impacts.wesl");
        app.add_plugins((ExtractComponentPlugin::<RainImpacts>::default(), UniformComponentPlugin::<RainImpacts>::default())).add_systems(
            PostUpdate,
            // After the rain field: the local share read is this frame's. After the ground's map:
            // its uniform (ring, presence) is this frame's, the one the texture extracted after it
            // holds (haze → ground → impacts → the lamps' choice; the wet camera after the ground).
            (attach, follow_weather)
                .chain()
                .after(bevy::camera::CameraUpdateSystems)
                .after(bevy::transform::TransformSystems::Propagate)
                .after(crate::rain_haze::follow_weather)
                .after(crate::rain_ground::update_ground),
        );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app.add_render_command::<Transparent3d, DrawImpacts>().add_systems(RenderStartup, init_pipelines).add_systems(
            Render,
            (
                fit_view.in_set(RenderSystems::PrepareViews).after(crate::upscaler::prep::prepare),
                queue_impacts.in_set(RenderSystems::Queue),
                prepare_bind_groups.in_set(RenderSystems::PrepareBindGroups),
            ),
        );
    }
}

/// The impacts go on the camera that has the near rain (graphics.rs puts it there with Advanced
/// weather) and come off with it.
#[allow(clippy::type_complexity)]
fn attach(
    mut commands: Commands,
    add: Query<Entity, (With<crate::rain_streaks::RainStreaks>, Without<RainImpacts>)>,
    gone: Query<Entity, (With<RainImpacts>, Without<crate::rain_streaks::RainStreaks>)>,
) {
    for e in &add {
        commands.entity(e).insert(RainImpacts::default());
    }
    for e in &gone {
        commands.entity(e).remove::<RainImpacts>();
    }
}

/// What [`follow_weather`] keeps between frames.
#[derive(Default)]
pub(crate) struct Follow {
    /// [`advance_clock`]'s.
    clock: f64,
    /// What was last logged: the share that strikes in tenths, the reason it is off.
    told: Option<(i32, &'static str)>,
    /// Seconds since the count aid last logged.
    counted: f32,
}

/// The water table about game place `eye`: the corner cell and the 3 x 3 heights (Bevy y, or
/// 10 × [`NO_WATER`]); at most [`WATER_READS`] cells read for the first time.
fn water_table(world: Option<&crate::world::WorldData>, water: Option<&mut crate::water::DistantWater>, eye: Vec2) -> (Vec4, [Vec4; 3]) {
    let none = NO_WATER * 10.0;
    let mut table = [Vec4::splat(none); 3];
    let size = fnv_world::CELL_SIZE;
    let cell = (eye / size).floor();
    let corner = if cell.is_finite() { cell.clamp(Vec2::splat(-1.0e6), Vec2::splat(1.0e6)) - Vec2::ONE } else { Vec2::ZERO };
    let cells = Vec4::new(corner.x, corner.y, size, 0.0);
    let (Some(world), Some(water)) = (world, water) else { return (cells, table) };
    let mut reads = 0;
    for k in 0..9 {
        let g = (corner.x as i32 + (k % 3) as i32, corner.y as i32 + (k / 3) as i32);
        if !water.surface_known(g) {
            if reads >= WATER_READS {
                continue;
            }
            reads += 1;
        }
        if let Some((h, _)) = water.near_surface(world, g) {
            table[k / 4][k % 4] = h;
        }
    }
    (cells, table)
}

/// Each frame: the clock, the rain (and its local share at the camera), the storm, the wind, the
/// standing water, the water about the camera and the camera into the camera's [`RainImpacts`];
/// a log line when they turn on or off and when the share that strikes changes by a tenth, and
/// the count aid's tally.
#[allow(clippy::type_complexity)]
pub(crate) fn follow_weather(
    (sky, wind, submerged): (Option<Res<SkyState>>, Option<Res<crate::wind_field::WindState>>, Option<Res<crate::underwater::CameraSubmerged>>),
    (world, mut water): (Option<Res<crate::world::WorldData>>, Option<ResMut<crate::water::DistantWater>>),
    (local, wetness, cover, ground): (
        Option<Res<crate::rain_haze::LocalRain>>,
        Option<Res<crate::rain_wet::RainWetness>>,
        Option<Res<crate::rain_cover::RainCover>>,
        Option<Res<crate::rain_ground::RainGround>>,
    ),
    time: Res<Time<Virtual>>,
    mut cams: Query<(&GlobalTransform, Option<&DistanceFog>, &mut RainImpacts), With<FlyCam>>,
    mut state: Local<Follow>,
) {
    // The clock runs whether or not they are drawn, so a shower comes in mid-cycle.
    state.clock = advance_clock(state.clock, time.delta_secs_f64());
    let (Some(sky), Ok((gt, fog, mut imp))) = (sky, cams.single_mut()) else {
        state.told = None;
        return;
    };
    let under = submerged.is_some_and(|s| s.0);
    let off = off_reason(*AID == Aid::Off, crate::wind_field::advanced(), &sky, under);
    let intensity = if off.is_empty() { crate::rain_streaks::rain_intensity(&sky) } else { 0.0 };
    let storm = wind.as_deref().map_or(0.0, crate::wind_field::WindState::storm);
    let cam = gt.translation();
    // The rain field's own eased share at the camera, published this frame (rain_haze.rs).
    let share = local_share(local.as_deref());
    let rate = local_rate(impact_rate(intensity, storm), share);
    let off = if off.is_empty() && rate <= 0.0 { "nothing falls" } else { off };
    let now = (if off.is_empty() { (rate * 10.0).round() as i32 } else { 0 }, off);
    if state.told != Some(now) {
        if off.is_empty() {
            info!(
                "rain impacts: {MAX_SLOTS} slots, storm {storm:.2}, striking {rate:.2} a period ({TIERS} tiers out to {:.0} units, far tiers {:.2}, {:.2})",
                tier_band(TIERS - 1).1,
                tier_rate(rate, 1),
                tier_rate(rate, 2)
            );
        } else {
            info!("rain impacts: off ({off})");
        }
        state.told = Some(now);
    }
    if !off.is_empty() {
        if imp.origin.w != 0.0 {
            imp.origin.w = 0.0;
        }
        return;
    }

    let air = wind.as_deref().map_or(Vec2::ZERO, crate::wind_field::WindState::velocity);
    // The cover's own slant, so its wind-aligned layer holds for the shelter test.
    let slant = crate::rain_cover::rain_slant(&sky, wind.as_deref());
    let base = lattice_base(cam);
    // The far tiers' bases, each snapped by its own spacing.
    let (second, third) = (tier_base(cam, 1), tier_base(cam, 2));
    let eye = crate::world::bevy_to_game(cam).truncate();
    let (water_cells, water) = water_table(world.as_deref(), water.as_deref_mut(), eye);
    let (air_fog, colour, display) = crate::medium_air_grid::camera_air_fog(fog);
    let flash = Vec3::from_array(sky.flash) * FLASH_GAIN;
    let (carried, strength) = wind.as_deref().map_or((Vec2::ZERO, 0.0), |w| (w.drift().rem_euclid(DVec2::splat(crate::rain_haze::NOISE_PERIOD)).as_vec2(), w.strength()));
    // The render world's ([`fit_view`]).
    let (clip_from_local, local_from_clip) = (imp.clip_from_local, imp.local_from_clip);
    *imp = RainImpacts {
        clip_from_local,
        local_from_clip,
        origin: cam.extend(MAX_SLOTS as f32),
        lattice: Vec4::new(base.x as f32, base.y as f32, SPACING, SIDE as f32),
        // The ring share by the near tier's starts (the far tiers' rings at most two a slot).
        clock: Vec4::new(state.clock as f32, PERIOD, rate, ring_share(TIER_SLOTS, rate)),
        air: Vec4::new(slant.x, slant.y, air.x, air.y),
        look: Vec4::new(impact_opacity(intensity, storm), SPLASH_SIZE, RING_SIZE, MIN_PIXELS),
        near: Vec4::new(REACH, NEAR, 1.0, 0.0),
        viewport: Vec4::new(0.0, 0.0, 1.0, 1.0),
        colour: colour.extend(if display { 1.0 } else { 0.0 }),
        flash: flash.extend(crate::rain_streaks::scene_light(nvf_assets::authored::physical_pbr())),
        fog: Vec4::new(air_fog.near, air_fog.far, air_fog.power, air_fog.strength),
        gust: Vec4::new(carried.x, carried.y, strength, GUST_SHARE),
        water_cells,
        wet: Vec4::new(wetness.as_deref().map_or(0.0, |w| w.water.clamp(0.0, 1.0)), wetness.as_deref().map_or(0.0, |w| w.film.clamp(0.0, 1.0)), 0.0, 0.0),
        ground: ground.as_deref().map_or(Vec4::ZERO, crate::rain_ground::RainGround::uniform),
        tiers: Vec4::new(second.x as f32, second.y as f32, third.x as f32, third.y as f32),
        water,
    };
    if *AID == Aid::Count {
        state.counted += time.delta_secs();
        if let (true, Some(cover)) = (state.counted >= COUNT_SECS, cover.as_deref()) {
            state.counted = 0.0;
            let t = tally(&imp, cover, ground.as_deref());
            let kinds: Vec<String> = KIND_NAMES.iter().zip(t.kinds).map(|(name, n)| format!("{name} {n}")).collect();
            info!(
                "rain impacts (count, CPU estimate before the depth checks): {} candidates, {} accepted; not known {}, sheltered {}, rings {}, {}; secondary droplets {} (cap {}); far tiers striking {}; moving receivers: GPU only; share {:.2}, layer lines {}",
                t.candidates,
                t.accepted(),
                t.unknown,
                t.sheltered,
                t.rings,
                kinds.join(", "),
                t.secondary,
                TIER_SLOTS * MAX_SECONDARY,
                t.far,
                share,
                cover.layer.known()
            );
        }
    }
}

/// The view's jittered projection and rotation and their inverse, its main pass's rectangle (the
/// render size under an upscaler), its y scale and whether it has the thin surface buffer, before
/// the uniform is written (`PrepareResources`).
#[allow(clippy::type_complexity)]
fn fit_view(mut views: Query<(&mut RainImpacts, &ExtractedView, Option<&TemporalJitter>, Option<&MainPassResolutionOverride>, Has<NvfSurfaceBuffer>)>) {
    for (mut imp, view, jitter, resolution, surface) in &mut views {
        imp.near.w = if surface { 1.0 } else { 0.0 };
        let viewport = view.main_pass_viewport(resolution).as_vec4().max(Vec4::new(0.0, 0.0, 1.0, 1.0));
        let mut clip_from_view = view.clip_from_view;
        if let Some(jitter) = jitter {
            jitter.jitter_projection(&mut clip_from_view, viewport.zw());
        }
        let mut view_from_world = Mat4::from(view.world_from_view.affine().inverse());
        // Offsets about the camera: the rotation alone.
        view_from_world.w_axis = Vec4::W;
        let clip_from_local = clip_from_view * view_from_world;
        imp.clip_from_local = clip_from_local;
        imp.local_from_clip = clip_from_local.inverse();
        imp.viewport = viewport;
        imp.near.z = clip_from_view.y_axis.y.abs().max(1e-4);
    }
}

#[derive(Resource)]
pub(crate) struct ImpactPipelines {
    /// The layouts with a single-sampled and a multisampled depth.
    layouts: [BindGroupLayoutDescriptor; 2],
    base: RenderPipelineDescriptor,
    /// By the target's format and its samples.
    ids: HashMap<(TextureFormat, u32), CachedRenderPipelineId>,
    /// The draw's own key in the phase, which keeps one item to a key (the distant rain's is the
    /// camera's own, the streaks' the placeholder's).
    key: Entity,
    /// One texel of 0 ("no data"), bound for the surface buffer's targets where the view has none
    /// (as rain_wet.rs binds its own).
    blank: TextureView,
}

/// The draw's bindings for a view this frame; absent while it draws nothing.
#[derive(Component)]
pub(crate) struct ImpactBind {
    group: BindGroup,
}

fn init_pipelines(mut commands: Commands, assets: Res<AssetServer>, (device, queue): (Res<RenderDevice>, Res<RenderQueue>)) {
    // rain_impacts.wesl's bindings 0-7, in order: the uniform, the scene's depth, the cover
    // texture, the light table (rain_light.rs), all three read with textureLoad; the ground's
    // map (rain_ground.rs `GroundGpu`) and its filtering sampler, read with an explicit level; the
    // thin surface buffer's two targets (single-sample: the resolved ones under MSAA, so both
    // layouts take the same entries), read with textureLoad. All in the vertex stage; no storage
    // buffer.
    let layout = |multi: bool| {
        let depth = if multi { texture_depth_2d_multisampled() } else { texture_depth_2d() };
        BindGroupLayoutDescriptor::new(
            "rain_impacts_layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::VERTEX_FRAGMENT,
                (
                    uniform_buffer::<RainImpacts>(true),
                    depth,
                    texture_2d(TextureSampleType::Float { filterable: false }),
                    texture_2d(TextureSampleType::Float { filterable: false }),
                    texture_2d(TextureSampleType::Float { filterable: true }),
                    sampler(SamplerBindingType::Filtering),
                    texture_2d(TextureSampleType::Float { filterable: false }),
                    texture_2d(TextureSampleType::Float { filterable: false }),
                ),
            ),
        )
    };
    let blank = device
        .create_texture_with_data(
            &queue,
            &TextureDescriptor {
                label: Some("rain_impacts_blank"),
                size: Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            },
            TextureDataOrder::LayerMajor,
            &[0u8; 4],
        )
        .create_view(&TextureViewDescriptor::default());
    let layouts = [layout(false), layout(true)];
    let shader = assets.load("embedded://nvforever/rain_impacts.wesl");
    let base = RenderPipelineDescriptor {
        label: Some("rain_impacts_pipeline".into()),
        layout: vec![layouts[0].clone()],
        vertex: VertexState { shader: shader.clone(), entry_point: Some("rain_impacts_vertex".into()), ..default() },
        fragment: Some(FragmentState { shader, entry_point: Some("rain_impacts_fragment".into()), ..default() }),
        // Tested against the scene's depth (reverse z), never written.
        depth_stencil: Some(DepthStencilState {
            format: CORE_3D_DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(CompareFunction::GreaterEqual),
            stencil: StencilState::default(),
            bias: DepthBiasState::default(),
        }),
        ..default()
    };
    let key = commands.spawn_empty().id();
    commands.insert_resource(ImpactPipelines { layouts, base, ids: HashMap::default(), key, blank });
}

/// One draw for each view the impacts fall in; none otherwise.
fn queue_impacts(
    draws: Res<DrawFunctions<Transparent3d>>,
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<ImpactPipelines>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    views: Query<(Entity, &ExtractedView, &Msaa, &RainImpacts), With<ViewPrepassTextures>>,
) {
    for (entity, view, msaa, imp) in &views {
        if imp.count() == 0 {
            continue;
        }
        let Some(phase) = phases.get_mut(&view.retained_view_entity) else { continue };
        let (format, samples) = (view.target_format, msaa.samples());
        let pipeline = match pipelines.ids.get(&(format, samples)) {
            Some(id) => *id,
            None => {
                let mut d = pipelines.base.clone();
                d.layout = vec![pipelines.layouts[usize::from(samples > 1)].clone()];
                d.multisample.count = samples;
                // The depth is read in both stages: both are composed with the same condition.
                if samples > 1 {
                    d.vertex.shader_defs.push("MULTISAMPLED".into());
                }
                if let Some(f) = d.fragment.as_mut() {
                    f.targets = vec![Some(ColorTargetState { format, blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: ColorWrites::ALL })];
                    if samples > 1 {
                        f.shader_defs.push("MULTISAMPLED".into());
                    }
                }
                let id = cache.queue_render_pipeline(d);
                pipelines.ids.insert((format, samples), id);
                id
            }
        };
        phase.add_transient(Transparent3d {
            // At the camera, so its sort key is the bias alone: as if SORT_DISTANCE away.
            sorting_info: TransparentSortingInfo3d::Sorted { mesh_center: view.world_from_view.translation(), depth_bias: -SORT_DISTANCE },
            distance: -SORT_DISTANCE,
            pipeline,
            entity: (entity, MainEntity::from(pipelines.key)),
            draw_function: draws.read().id::<DrawImpacts>(),
            batch_range: 0..1,
            extra_index: PhaseItemExtraIndex::None,
            indexed: false,
        });
    }
}

#[allow(clippy::type_complexity)]
fn prepare_bind_groups(
    mut commands: Commands,
    (pipelines, cover, light, ground): (
        Res<ImpactPipelines>,
        Option<Res<crate::rain_cover_gpu::CoverGpu>>,
        Option<Res<crate::rain_light::RainLightGpu>>,
        Option<Res<crate::rain_ground::GroundGpu>>,
    ),
    (cache, device, uniforms): (Res<PipelineCache>, Res<RenderDevice>, Res<ComponentUniforms<RainImpacts>>),
    views: Query<(Entity, &RainImpacts, &Msaa, &ViewPrepassTextures, Option<&NvfSurfaceBuffer>, Has<ImpactBind>)>,
) {
    for (entity, imp, msaa, prepass, surface, bound) in &views {
        let multi = msaa.samples() > 1;
        // In the frame the multisampling switches, the depth and the view can disagree.
        let depth = prepass.depth_only_view().filter(|_| imp.count() > 0 && crate::ssao::depth_multisampled(prepass) == Some(multi));
        // The ground's map is made at the render world's start (rain_ground.rs); while it holds
        // nothing (the uniform's z 0) the shader never reads it.
        let (Some(depth), Some(uniform), Some(cover), Some(light), Some(ground)) = (depth, uniforms.uniforms().binding(), cover.as_deref(), light.as_deref(), ground.as_deref()) else {
            if bound {
                commands.entity(entity).remove::<ImpactBind>();
            }
            continue;
        };
        // The surface buffer's targets where its textures are made this frame, else no data (the
        // uniform's near.w then 0 too, or the texel's mark 0: neutral either way).
        let target = |i: usize| surface.and_then(|s| s.reader_view(i)).unwrap_or(&pipelines.blank);
        let layout = cache.get_bind_group_layout(&pipelines.layouts[usize::from(multi)]);
        let group = device.create_bind_group(
            "rain_impacts_bind_group",
            &layout,
            &BindGroupEntries::sequential((uniform, depth, &cover.view, &light.view, &ground.view, &ground.sampler, target(0), target(1))),
        );
        commands.entity(entity).insert(ImpactBind { group });
    }
}

type DrawImpacts = (SetItemPipeline, DrawImpactQuads);

/// [`draw_vertices`] for the slots drawn, pulled by index.
struct DrawImpactQuads;

impl RenderCommand<Transparent3d> for DrawImpactQuads {
    type Param = ();
    type ViewQuery = (Option<&'static ImpactBind>, Option<&'static DynamicUniformIndex<RainImpacts>>, Option<&'static RainImpacts>);
    type ItemQuery = ();

    fn render<'w>(
        _: &Transparent3d,
        (bind, index, imp): ROQueryItem<'w, '_, Self::ViewQuery>,
        _: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        _: SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let (Some(bind), Some(index), Some(imp)) = (bind, index, imp) else { return RenderCommandResult::Skip };
        let n = imp.count();
        if n == 0 {
            return RenderCommandResult::Skip;
        }
        pass.set_bind_group(0, &bind.group, &[index.index()]);
        pass.draw(0..draw_vertices(n), 0..1);
        if !DRAWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
            let surface = if imp.near.w > 0.5 { "surface buffer bound" } else { "no surface buffer: moving receivers neutral" };
            info!("rain impacts: first draw ({n} slots, {}x{}, {surface})", imp.viewport.z, imp.viewport.w);
        }
        RenderCommandResult::Success
    }
}

/// It has drawn once in this run (its one-time log line).
static DRAWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rain_cover_gpu::{rain_known, rain_open, rain_top};
    use fnv_world::sky::Weather;

    const RAINY: u8 = 4;
    const SNOW: u8 = 8;

    fn sky_with(w: Weather) -> SkyState {
        let mut sky = SkyState::default();
        sky.weather = w;
        sky.fade = 1.0;
        sky
    }

    fn storm_weather() -> Weather {
        Weather { rainy: true, lightning_frequency: 140, ..default() }
    }

    /// The slots fill the region about the camera once each, and a camera that moves (across the
    /// lattice's origin too) keeps every cell that stays in the region in the same slot, with the
    /// same cycle, place and seed. A turn of the camera does not enter at all: the region follows
    /// its place alone. Every tier alike (phase 5), each snapped by its own spacing.
    #[test]
    fn a_slot_keeps_its_place_and_cycle_while_the_camera_moves() {
        let clock = 1234.567_f32;
        assert_eq!(lattice_base(Vec3::new(-81_000.0, 0.0, 40_500.0)), tier_base(Vec3::new(-81_000.0, 0.0, 40_500.0), 0));
        for tier in 0..TIERS {
            let spacing = tier_spacing(tier);
            let reach = tier_band(tier).1;
            for (from, to) in [(Vec3::new(20.0, 100.0, 30.0), Vec3::new(-400.0, 90.0, 250.0)), (Vec3::new(-81_000.0, 0.0, 40_500.0), Vec3::new(-80_100.0, 0.0, 39_000.0)), (Vec3::new(5.0, 0.0, 5.0), Vec3::new(-5.0, 0.0, -5.0))] {
                let (a, b) = (tier_base(from, tier), tier_base(to, tier));
                let mut seen = std::collections::HashSet::new();
                let mut kept = 0;
                for i in 0..TIER_SLOTS {
                    let ca = slot_cell(i, a);
                    assert!(ca.cmpge(a).all() && ca.cmplt(a + IVec2::splat(SIDE as i32)).all(), "{tier} {i}: {ca} outside the region at {a}");
                    assert!(seen.insert(ca), "{ca} twice");
                    let cb = slot_cell(i, b);
                    let stays = ca.cmpge(b).all() && ca.cmplt(b + IVec2::splat(SIDE as i32)).all();
                    assert_eq!(stays, ca == cb, "{tier} {i}: a cell that stays keeps its slot");
                    if stays {
                        kept += 1;
                        let (n, age) = cycle_in(ca, clock, tier);
                        assert_eq!(cycle_in(cb, clock, tier), (n, age));
                        assert_eq!(strike_place_in(ca, n, tier), strike_place_in(cb, n, tier));
                    }
                }
                assert!(kept > 0);
                // The region holds the tier's reach about the camera.
                for c in [from, to] {
                    let base = tier_base(c, tier).as_vec2() * spacing;
                    let far = base + Vec2::splat(SIDE as f32 * spacing);
                    assert!(c.x - base.x >= reach && c.z - base.y >= reach && far.x - c.x >= reach - spacing && far.y - c.z >= reach - spacing, "{tier} {c}");
                }
            }
        }
        // The near tier's seeds are those before the tiers.
        let cell = IVec2::new(-3, 7);
        assert_eq!(cycle_in(cell, clock, 0), cycle(cell, clock));
        assert_eq!(strike_place_in(cell, 5, 0), strike_place(cell, 5));
        assert_ne!(cycle_in(cell, clock, 1), cycle(cell, clock), "a far cell keeps its own phase");
    }

    /// The clock is the same at any frame rate and after a hitch, and each cell's cycle with it;
    /// the wrap leaves every age as it was.
    #[test]
    fn the_life_cycle_does_not_depend_on_the_frame_rate() {
        let run = |fps: f64, secs: f64| {
            let mut c = 0.0;
            let n = (secs * fps).round() as usize;
            for _ in 0..n {
                c = advance_clock(c, 1.0 / fps);
            }
            c
        };
        let secs = 3600.0 * 1.5 + 0.5;
        let (a, b, c) = (run(30.0, secs), run(144.0, secs), advance_clock(0.0, secs));
        let hitch = advance_clock(advance_clock(run(60.0, secs - 2.0), 1.999), 0.001);
        for x in [b, c, hitch] {
            assert!((a - x).abs() < 1e-6, "{a} {x}");
        }
        assert!(a < f64::from(PERIOD) * WRAP_PERIODS);
        for cell in [IVec2::new(0, 0), IVec2::new(-17, 40), IVec2::new(123_456, -98_765)] {
            let ((n0, a0), (n1, a1)) = (cycle(cell, a as f32), cycle(cell, c as f32));
            assert!(n0 == n1 && (a0 - a1).abs() < 1e-3, "{cell}: {n0} {a0} {n1} {a1}");
            // Across the wrap: the age is continuous, and a strike under way keeps its number and so
            // its place.
            let wrap = f64::from(PERIOD) * WRAP_PERIODS;
            let (n0, before) = cycle(cell, (wrap - 0.01) as f32);
            let (n1, after) = cycle(cell, advance_clock(wrap - 0.01, 0.02) as f32);
            assert!(after < before || n0 == n1, "{cell}: {n0} -> {n1}");
            let step = (after - before).rem_euclid(PERIOD);
            assert!((step - 0.02).abs() < 2e-3, "{cell}: {before} -> {after}");
        }
        // Nothing for no time, a time going back or not finite.
        assert_eq!(advance_clock(5.0, 0.0), 5.0);
        assert_eq!(advance_clock(5.0, -1.0), 5.0);
        assert_eq!(advance_clock(5.0, f64::NAN), 5.0);
        assert_eq!(advance_clock(f64::NAN, 1.0), 0.0);
    }

    /// Cells strike at their own phases: no two neighbours in lockstep across the lattice, and
    /// the share of strikes follows the rate.
    #[test]
    fn strikes_are_spread_in_time_and_follow_the_rate() {
        let mut phases = std::collections::HashSet::new();
        let mut strikes = 0;
        let rate = impact_rate(1.0, 0.5);
        let cells: Vec<IVec2> = (0..TIER_SLOTS).map(|i| slot_cell(i, IVec2::new(-30, -30))).collect();
        for &cell in &cells {
            phases.insert((cycle(cell, 0.0).1 * 100.0) as i32);
            let (n, _) = cycle(cell, 10.0);
            if unit(seed(cell, n, 2), 1) < rate {
                strikes += 1;
            }
        }
        assert!(phases.len() > 70, "phases spread over the period: {}", phases.len());
        let share = strikes as f32 / cells.len() as f32;
        assert!((share - rate).abs() < 0.04, "{share} {rate}");
        // Places differ cycle to cycle and stay in their cell.
        let cell = IVec2::new(-3, 7);
        let (p, q) = (strike_place(cell, 10), strike_place(cell, 11));
        assert_ne!(p, q);
        for x in [p, q] {
            assert!((x / SPACING).floor().as_ivec2() == cell, "{x}");
        }
    }

    /// The budget: about 3,000 slots a tier, at most some 1,400 near splashes (some 2,800 far ones
    /// more) or 1,600 near rings live at once, the shares within 0..1 and rising with the rain and
    /// the storm.
    #[test]
    fn the_counts_are_capped() {
        const { assert!(TIER_SLOTS <= 3000 && MAX_SLOTS == TIER_SLOTS * TIERS) };
        // Six vertices a quad: crown, foot, three droplets, then the secondary droplets.
        assert_eq!(VERTS_PER_SLOT, 6 * (FIRST_SECONDARY + MAX_SECONDARY));
        assert_eq!(VERTS_PER_SLOT, 54);
        let mut last = (0.0, 0.0);
        for k in 0..=10 {
            let x = k as f32 / 10.0;
            let now = (impact_rate(x, x), impact_opacity(x, x));
            assert!(now.0 >= last.0 && now.1 >= last.1 && now.0 <= 1.0 && now.1 <= 1.0, "{x}");
            last = now;
        }
        assert_eq!(impact_rate(0.0, 1.0), 0.0, "no rain, no impacts");
        assert_eq!(impact_rate(f32::NAN, 1.0), 0.0);
        assert!(impact_rate(5.0, 5.0) <= STORM_RATE);
        let live = TIER_SLOTS as f32 * (STORM_RATE * (1.0 + GUST_SHARE)).min(1.0) * LIFE_SPLASH * 1.2 / PERIOD;
        assert!(live < 1500.0, "{live}");
        // The far tiers strike at most every period, each slot.
        let far = (MAX_SLOTS - TIER_SLOTS) as f32 * LIFE_SPLASH * 1.2 / PERIOD;
        assert!(far < 3000.0, "{far}");
        for rate in [0.01, 0.1, STORM_RATE] {
            let rings = TIER_SLOTS as f32 * rate * ring_share(TIER_SLOTS, rate);
            assert!(rings <= RING_CAP + 1e-3 && ring_share(TIER_SLOTS, rate) <= 1.0, "{rate}");
        }
        assert_eq!(ring_share(TIER_SLOTS, 0.0), 0.0);
        const { assert!(LIFE_RING * 1.2 < PERIOD && LIFE_SPLASH * 1.2 < PERIOD, "a life within its cycle") };
        // The secondary droplets live within the cycle and within the slot's first age test (the
        // ring's), so no strike's droplets reach into the next strike of its slot.
        const { assert!(SECONDARY_LIFE * 1.2 < PERIOD && SECONDARY_LIFE * 1.2 <= LIFE_RING * 1.2) };
        // The reach lies inside the region, the cover grid's ring and its refined edges.
        const { assert!(REACH <= SIDE as f32 * SPACING / 2.0) };
        const { assert!(REACH <= (crate::rain_cover::SIDE / 2 - 1) as f32 * crate::rain_cover::SQUARE) };
        const { assert!(REACH <= crate::rain_cover::REFINE_REACH as f32 * crate::rain_cover::SQUARE) };
    }

    #[test]
    fn no_impacts_where_no_rain_falls() {
        let storm = sky_with(storm_weather());
        assert_eq!(off_reason(false, true, &storm, false), "");
        assert_eq!(off_reason(true, true, &storm, false), "NVF_RAIN_IMPACTS=0");
        assert_eq!(off_reason(false, false, &storm, false), "Advanced weather off");
        assert_eq!(off_reason(false, true, &storm, true), "under water");
        let mut indoors = storm.clone();
        indoors.interior = Some(fnv_world::lighting::CellLighting::default());
        assert_eq!(off_reason(false, true, &indoors, false), "indoors");
        assert_eq!(off_reason(false, true, &sky_with(Weather { classification: 2, ..default() }), false), "nothing falls");
        let ash = sky_with(Weather { classification: 1, precipitation_model: Some("effects\\ash.nif".into()), ..default() });
        assert_eq!(off_reason(false, true, &ash, false), "nothing falls");
        let snow = sky_with(Weather { classification: SNOW, precipitation_model: Some("snow.nif".into()), ..default() });
        assert_eq!(off_reason(false, true, &snow, false), "snow");
        let shower = sky_with(Weather { classification: RAINY, precipitation_model: Some("effects\\rain.nif".into()), ..default() });
        assert_eq!(off_reason(false, true, &shower, false), "");
        assert!(impact_rate(crate::rain_streaks::rain_intensity(&shower), 0.0) > 0.0);
        assert_eq!(impact_rate(crate::rain_streaks::rain_intensity(&snow), 0.0), 0.0);
    }

    /// The water table: a place reads its own cell's surface, negative cells too; outside the
    /// table, none. A place rings only where its water stands above the known top: never a splash
    /// and a ring for one slot.
    #[test]
    fn water_is_its_own_surface_and_one_kind_a_slot() {
        let size = fnv_world::CELL_SIZE;
        let cells = Vec4::new(-3.0, 4.0, size, 0.0);
        let none = NO_WATER * 10.0;
        let mut table = [Vec4::splat(none); 3];
        // Cell (-2, 5) (the middle, k = 4) has water at 1200, cell (-1, 6) (k = 8) at -50.
        table[1][0] = 1200.0;
        table[2][0] = -50.0;
        let bevy = |gx: f32, gy: f32| Vec2::new(gx, -gy);
        assert_eq!(water_at(cells, &table, bevy(-2.0 * size + 10.0, 5.0 * size + 10.0)), 1200.0);
        assert_eq!(water_at(cells, &table, bevy(-size + 10.0, 6.0 * size + 4000.0)), -50.0);
        assert!(water_at(cells, &table, bevy(-3.0 * size + 1.0, 4.0 * size + 1.0)) <= NO_WATER, "a cell without");
        assert!(water_at(cells, &table, bevy(5.0 * size, 5.0 * size)) <= NO_WATER, "outside the table");
        // The bottom under the water rings; a bank above it, a bridge's deck over it and a cell
        // without water may splash.
        assert!(on_water(1100.0, 1200.0));
        assert!(on_water(1200.2, 1200.0), "the top at the water itself");
        assert!(!on_water(1203.0, 1200.0), "a low bank");
        assert!(!on_water(1210.0, 1200.0), "a bank");
        assert!(!on_water(1600.0, 1200.0), "a deck over it");
        assert!(!on_water(-9000.0, none), "no water");
    }

    /// The shelter the shader asks of the cover (rain_cover_gpu.rs twins): a splash place on a
    /// porch's boards is out of the rain and one in the yard is in it; a ring under a bridge's
    /// deck is out of it and one beside the bridge in it; a place on the deck splashes. A square
    /// not known gets no impact.
    #[test]
    fn porches_and_bridges_keep_their_impacts_off() {
        use crate::rain_cover::{CoverGrid, RAYS_PER_FRAME, SQUARES};
        // Game space: a porch roof at 280 over x in [0, 384), y in [0, 256), ground at 0; a bridge
        // deck at 500 over x in [-1024, -640), the river bed at -200 under water at 0.
        let height = |p: Vec2| {
            if (0.0..384.0).contains(&p.x) && (0.0..256.0).contains(&p.y) {
                280.0
            } else if (-1024.0..-640.0).contains(&p.x) {
                500.0
            } else if p.x < -400.0 {
                -200.0
            } else {
                0.0
            }
        };
        let mut g = CoverGrid::default();
        for _ in 0..SQUARES * 3 {
            if g.sample(Vec2::new(10.0, 10.0), RAYS_PER_FRAME, |at| Some(height(at))) == 0 {
                break;
            }
        }
        let texels = g.fine_texels();
        let at = |gx: f32, gy: f32, z: f32| Vec3::new(gx, z, -gy);
        let slant = Vec2::new(0.2, -0.1);
        let water = 0.0;
        // Porch boards (the ground under the roof): the top is the roof, the visible boards are
        // 280 below it: the shader rejects them by the top; the cover rejects them too.
        let boards = at(200.0, 100.0, 0.6);
        assert_eq!(rain_top(&texels, boards), 280.0);
        assert!((rain_top(&texels, boards) - 0.0).abs() > 48.0, "the visible surface disagrees with the top");
        assert_eq!(rain_open(&texels, boards, slant), 0.0);
        // The yard.
        let yard = at(600.0, 100.0, 0.6);
        assert_eq!(rain_top(&texels, yard), 0.0);
        assert_eq!(rain_open(&texels, yard, slant), 1.0);
        // The deck: splashes (its top is far above the water).
        let deck = at(-800.0, 100.0, 500.6);
        assert!(!on_water(rain_top(&texels, deck), water));
        assert_eq!(rain_open(&texels, deck, slant), 1.0);
        // The river beside the bridge: rings, in the rain.
        let river = at(-500.0, 100.0, water + 0.6);
        assert!(on_water(rain_top(&texels, river), water));
        assert_eq!(rain_open(&texels, river, slant), 1.0);
        // Under the deck's middle: the top is the deck, so no ring is tried; and the water there is
        // out of the rain whatever is tried.
        let under = at(-832.0, 100.0, water + 0.6);
        assert!(!on_water(rain_top(&texels, under), water));
        assert_eq!(rain_open(&texels, under, slant), 0.0);
        // Not known: nothing.
        assert_eq!(rain_known(&texels, at(9000.0, 0.0, 0.0)), 0.0);
    }

    /// After the distant rain, before the near streaks, outside the sky's and the first band.
    #[test]
    fn the_impacts_sort_between_the_haze_and_the_streaks() {
        use nvf_assets::nif_material::sorts_first;
        const { assert!(-SORT_DISTANCE > crate::rain_haze::SORT_BIAS) };
        const { assert!(-SORT_DISTANCE < -crate::rain_streaks::SORT_DISTANCE) };
        assert!(!sorts_first(-SORT_DISTANCE) && !crate::sky::sorts_with_sky(-SORT_DISTANCE));
    }

    /// The uniform's fields, in order, as rain_impacts.wesl declares `Impacts`, the constants the
    /// CPU side shares with it, and what a regression would break.
    #[test]
    fn the_shader_holds_the_uniform_and_the_constants_as_the_cpu_side_has_them() {
        let source = include_str!("rain_impacts.wesl").replace("\r\n", "\n");
        let start = source.find("struct Impacts {").expect("struct Impacts");
        let end = start + source[start..].find("\n}").expect("the struct's end");
        let fields: Vec<&str> = source[start..end].lines().skip(1).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect();
        let names = ["origin", "lattice", "clock", "air", "look", "near", "viewport", "colour", "flash", "fog", "gust", "water_cells", "wet", "ground", "tiers"];
        let mut expected = vec!["clip_from_local: mat4x4<f32>,".to_string(), "local_from_clip: mat4x4<f32>,".to_string()];
        expected.extend(names.iter().map(|n| format!("{n}: vec4<f32>,")));
        expected.push("water: array<vec4<f32>, 3>,".into());
        assert_eq!(fields, expected);
        assert_eq!(RainImpacts::min_size().get(), 2 * 64 + names.len() as u64 * 16 + 3 * 16);
        assert!(source.contains(&format!("const VERTS: u32 = {VERTS_PER_SLOT}u;")));
        assert!(source.contains(&format!("const LIFE_SPLASH: f32 = {LIFE_SPLASH:?};")));
        assert!(source.contains(&format!("const LIFE_RING: f32 = {LIFE_RING:?};")));
        assert!(source.contains(&format!("const WATER_TOL: f32 = {WATER_TOL:?};")));
        assert!(source.contains(&format!("const WRAP_PERIODS: i32 = {WRAP_PERIODS};")));
        assert!(source.contains("const NO_WATER: f32 = -1.0e8;") && NO_WATER == -1.0e8);
        // The hashes the CPU twins mirror.
        assert!(source.contains("imp_hash(bitcast<u32>(cell.x) ^ imp_hash(bitcast<u32>(cell.y) ^ imp_hash(bitcast<u32>(n) ^ (salt * 2654435769u))))"));
        assert!(source.contains("f32(imp_hash(seed + k * 1663821227u) >> 8u) / 16777216.0"));
        assert!(source.contains("let cell = base + (((k - base) % sides) + sides) % sides;"));
        assert!(source.contains("let seed = imp_seed(cell, i32(cycle) % WRAP_PERIODS, 2u + salt);") && source.contains("imp_unit(imp_seed(cell, 0, 1u + salt), 0u) * period"));
        assert!(source.contains("let salt = TIER_SALT * tier;") && source.contains(&format!("const TIER_SALT: u32 = {TIER_SALT}u;")));
        // The bindings and the entries.
        assert!(source.contains("@group(0) @binding(0) var<uniform> imp: Impacts;"));
        assert!(source.contains("@if(MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_multisampled_2d;"));
        assert!(source.contains("@if(!MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_2d;"));
        assert!(source.contains("@group(0) @binding(2) var cover_image: texture_2d<f32>;"));
        assert!(source.contains("@group(0) @binding(3) var light_table: texture_2d<f32>;"));
        assert!(source.contains("@group(0) @binding(4) var ground_map: texture_2d<f32>;"));
        assert!(source.contains("@group(0) @binding(5) var ground_sampler: sampler;"));
        assert!(source.contains("@group(0) @binding(6) var surface_0: texture_2d<f32>;"));
        assert!(source.contains("@group(0) @binding(7) var surface_1: texture_2d<f32>;"));
        assert!(source.contains("fn rain_impacts_vertex(@builtin(vertex_index) vertex: u32) -> ImpactOut"));
        assert!(source.contains("fn rain_impacts_fragment(in: ImpactOut) -> @location(0) vec4<f32>"));
        // The cover's interface, the shelter test and the receiver checks.
        for f in ["nvf_rain_open", "nvf_rain_open_coarse", "nvf_rain_known", "nvf_rain_top", "nvf_rain_surface"] {
            assert!(source.contains(&format!("import nvforever::rain_cover::{f};")), "{f}");
        }
        assert!(source.contains("nvf_rain_open(cover_image, at + imp.origin.xyz, imp.air.xy)"));
        assert!(source.contains("let known = nvf_rain_known(cover_image, probe) >= 0.5;"));
        assert!(source.contains("if !far || (water <= NO_WATER && age >= LIFE_SPLASH * vary) {\n            return out;"), "not known: no near splash guessed");
        assert!(source.contains("if abs(y - guess.y) > TOP_TOL"));
        assert!(source.contains("if !first.ok || first.n.y < STEEP_FROM"));
        assert!(source.contains("let on_water = water > NO_WATER && top < water + WATER_TOL;"));
        // Under MSAA the edge would extrapolate to negative light: black spray at 8x.
        assert!(source.contains("@interpolate(perspective, centroid) at"));
        assert!(source.contains("return in.colour * clamp(v, 0.0, 1.0);"));
        assert!(!source.contains("var<storage"), "no storage buffers: weak devices lack them in the vertex stage");
        assert!(!source.contains("textureSample"), "textureLoad here; the ground's map is read through rain_puddle.wesl alone, at an explicit level");
        // The kinds: the class from the cover (metal apart), the puddle as the wet pass has it,
        // no splash past a rim; rings only on water (the wet pass rings its puddles); the lamps.
        assert!(source.contains("cover_class = u32(clamp(round(nvf_rain_surface(cover_image, probe)), 0.0, 3.0));"));
        assert!(source.contains("let kind = imp_kind(receiver.state, ring, material, cover_class, in_puddle);"));
        assert!(source.contains("import nvforever::rain_puddle::wet_puddle;") && !source.contains("fn pool_") && !source.contains("const PUDDLE_LARGE"));
        // The receiver's water as the wet pass mixes it: the ground's map by its share, else the
        // weather-wide water.
        assert!(source.contains("import nvforever::rain_puddle::wet_ground_map;"));
        assert!(source.contains("held = wet_ground_map(ground_map, ground_sampler, imp.ground, p + imp.origin.xyz, n, top, open);"));
        // The strike's own shelter, asked before the kind: off the map's own surface the map
        // yields to it (rain_ground.rs `yielded`).
        let asked = source.find("open = nvf_rain_open(cover_image, at + imp.origin.xyz, imp.air.xy);").expect("the strike's shelter");
        assert!(asked < source.find("held = wet_ground_map(").expect("the map's lookup"));
        assert!(source.contains("let w = clamp(mix(clamp(imp.wet.x, 0.0, 1.0), held.y, held.z), 0.0, 1.0);"));
        assert!(source.contains("let pool = wet_puddle(home, w).x * smoothstep(FLAT_FROM, FLAT_TO, n.y) * (1.0 - smoothstep(PUDDLE_FADE, PUDDLE_FAR, dist));"));
        assert!(source.contains("in_puddle = imp_unit(seed, 7u) < pool;"));
        assert!(source.contains("if imp_at_rim(p, n, tu0, cross(tu0, n), imp.look.y * tier_size) {"));
        assert!(source.contains("let life = select(LIFE_SPLASH, LIFE_RING, on_water) * (0.8 + 0.4 * imp_unit(seed, 4u));"));
        assert!(source.contains("    if ring {\n        // Thin rings") && !source.contains("RIPPLE_FAR") && !source.contains("PUDDLE_RING"), "no ring on a puddle");
        assert!(source.contains("let ring = on_water && !moving;"), "no ring under a moving receiver");
        assert!(source.contains("return vec4<f32>(0.5, 0.5, 0.0, 1.0);") && source.contains("(part == 1u && kind_look.z <= 0.0)"), "a puddle: crown and droplet");
        assert!(source.contains("import nvforever::rain_light::nvf_rain_light_facing;"));
        assert!(source.contains("let local_light = nvf_rain_light_facing(light_table, at + imp.origin.xyz, -at / max(length(at), 1.0e-3), n).colour * LAMP_GAIN;"));
        assert!(source.contains("+ max(local_light, vec3<f32>(0.0))) * over, over);"));
        let streaks = include_str!("rain_streaks.wesl").replace("\r\n", "\n");
        let gain = "const LAMP_GAIN: f32 = 0.35;";
        assert!(source.contains(gain) && streaks.contains(gain), "the spray takes the lamps as the drops do");
        let wet = include_str!("rain_wet.wesl").replace("\r\n", "\n");
        assert!(wet.contains("let shore = wet_puddle_shore(world.xz, water_here, footprint, level01, shade);"), "the puddles at the world's (x, z), as the impacts ask");
    }

    /// The puddles the impacts ask are the wet pass's: the noise is rain_puddle.wesl's own, its
    /// constants and lines are the CPU twin's, and the flatness and reach are the wet pass's.
    #[test]
    fn the_puddles_are_the_wet_passs() {
        let imp = include_str!("rain_impacts.wesl").replace("\r\n", "\n");
        let wet = include_str!("rain_wet.wesl").replace("\r\n", "\n");
        let pool = include_str!("rain_puddle.wesl").replace("\r\n", "\n");
        let rust = [
            ("PUDDLE_LARGE", PUDDLE_LARGE),
            ("PUDDLE_SMALL", PUDDLE_SMALL),
            ("PUDDLE_LARGE_SHARE", PUDDLE_LARGE_SHARE),
            ("PUDDLE_EMPTY", PUDDLE_EMPTY),
            ("PUDDLE_FULL", PUDDLE_FULL),
            ("PUDDLE_SHORE", PUDDLE_SHORE),
        ];
        for (name, value) in rust {
            let line = format!("const {name}: f32 = {value:?};");
            assert!(pool.contains(&line), "{line}");
        }
        for (name, value) in [("PUDDLE_FADE", PUDDLE_FADE), ("PUDDLE_FAR", PUDDLE_FAR)] {
            let line = format!("const {name}: f32 = {value:?};");
            assert!(imp.contains(&line) && wet.contains(&line), "{line}");
        }
        for name in ["FLAT_FROM", "FLAT_TO"] {
            let start = wet.find(&format!("const {name}: f32 = ")).unwrap_or_else(|| panic!("{name} in rain_wet.wesl"));
            let line = &wet[start..start + wet[start..].find('\n').unwrap()];
            assert!(imp.contains(line), "{line}");
        }
        assert_eq!(crate::rain_wet::PUDDLE_EMPTY, PUDDLE_EMPTY);
        assert_eq!(crate::rain_wet::PUDDLE_FULL, PUDDLE_FULL);
        assert_eq!(crate::rain_wet::PUDDLE_FAR, PUDDLE_FAR);
        // The twin's lines: the hash is the impacts' own (`hash`), the rest as written below.
        let hash_body = |src: &str, name: &str| {
            let start = src.find(&format!("fn {name}(n: u32) -> u32 {{")).unwrap_or_else(|| panic!("{name}"));
            let open = start + src[start..].find('{').unwrap();
            src[open..open + src[open..].find("\n}\n").unwrap()].to_string()
        };
        assert_eq!(hash_body(&pool, "wet_hash"), hash_body(&imp, "imp_hash"));
        for line in [
            "return wet_hash(bitcast<u32>(c.x) ^ wet_hash(bitcast<u32>(c.y) ^ wet_hash(seed)));",
            "return f32(h >> 8u) / 16777216.0;",
            "let u = f * f * (3.0 - 2.0 * f);",
            "return mix(mix(a, b, u.x), mix(d, e, u.x), u.y);",
            "return mix(PUDDLE_EMPTY, PUDDLE_FULL, clamp(w, 0.0, 1.0));",
            "let n = PUDDLE_LARGE_SHARE * wet_noise(xz / PUDDLE_LARGE, 61u) + (1.0 - PUDDLE_LARGE_SHARE) * wet_noise(xz / PUDDLE_SMALL, 62u);",
            "return vec2<f32>(smoothstep(level, level + PUDDLE_SHORE, n), smoothstep(level - PUDDLE_DAMP, level, n));",
        ] {
            assert!(pool.contains(line), "{line}");
        }
        // The CPU twin: dry, none; filled, some of the ground and not all, more with more water.
        let places: Vec<Vec2> = (0..40).flat_map(|i| (0..40).map(move |j| Vec2::new(i as f32 * 97.0 - 1900.0, j as f32 * 89.0 - 1700.0))).collect();
        let share = |w: f32| places.iter().map(|&p| puddle(p, w)).sum::<f32>() / places.len() as f32;
        assert_eq!(share(0.0), 0.0);
        let (half, full) = (share(0.5), share(1.0));
        assert!(full > 0.05 && full < 0.9 && half <= full, "{half} {full}");
        assert_eq!(puddle(Vec2::ZERO, f32::NAN), 0.0);
    }

    /// The aid's values, and the rate by the rain's local share.
    #[test]
    fn the_aid_and_the_local_rate() {
        assert_eq!(parse_aid(None), Aid::Plain);
        assert_eq!(parse_aid(Some(" 0 ")), Aid::Off);
        assert_eq!(parse_aid(Some("off")), Aid::Off);
        assert_eq!(parse_aid(Some("count")), Aid::Count);
        assert_eq!(parse_aid(Some("1")), Aid::Plain);
        let rate = impact_rate(0.6, 0.2);
        assert_eq!(local_rate(rate, 1.0), rate);
        assert!(local_rate(rate, 0.7) < rate && local_rate(rate, 1.3) > rate);
        assert_eq!(local_rate(STORM_RATE, 1.6), STORM_RATE, "never past the storm's");
        assert_eq!(local_rate(rate, f32::NAN), rate);
        assert_eq!(local_rate(f32::NAN, 1.0), 0.0);
        // The haze's published share, never an eased copy: as it is when known, else the
        // weather's own (the derived default's 0 is not a share).
        use crate::rain_haze::LocalRain;
        assert_eq!(local_share(None), 1.0, "no rain field: the weather's own");
        assert_eq!(local_share(Some(&LocalRain::NEUTRAL)), 1.0);
        assert_eq!(local_share(Some(&LocalRain::default())), 1.0, "not known");
        assert_eq!(local_share(Some(&LocalRain { share: 1.37, known: true })), 1.37);
        assert_eq!(local_share(Some(&LocalRain { share: f32::NAN, known: true })), 1.0);
    }

    /// After a travel the impacts take the new place's rain at once, as the haze does: they read
    /// its published share, which snaps on another world (rain_haze.rs `starts_again`), where a
    /// copy eased over LOCAL_EASE_SECS would still carry the old place's.
    #[test]
    fn a_travel_leaves_no_old_rain_in_the_impacts() {
        use crate::rain_haze::{next_local, starts_again, LocalRain};
        use crate::rain_wet::{Place, PlaceTrack};
        let mut track = PlaceTrack::default();
        let outdoors = |worldspace: u32, travel: u64| Place { outdoors: true, worldspace, travel };
        // A heavy shaft over the first world, settled.
        assert!(!starts_again(0.0, 0.0, &mut track, Some(outdoors(0xDA726, 3))));
        let mut share = Some(1.55);
        // Another worldspace at like coordinates: no jump of the camera or the cells, still a
        // new start; the share there is the new place's at once.
        let again = starts_again(0.0, 10.0, &mut track, Some(outdoors(0x0013_B308, 4)));
        assert!(again);
        share = Some(next_local(share, 0.75, 1.0 / 60.0, again));
        let rate = impact_rate(0.8, 0.5);
        let local = LocalRain { share: share.unwrap_or(1.0), known: true };
        assert_eq!(local_rate(rate, local_share(Some(&local))), local_rate(rate, 0.75));
        // Without the travel it would have eased: still near the old shaft a frame on.
        let eased = next_local(Some(1.55), 0.75, 1.0 / 60.0, false);
        assert!(eased > 1.5, "{eased}");
    }

    /// The count aid's tally on a yard with a roof (game x in [0, 256), z 280-300) and the wind
    /// blowing west: hard splashes on the roof, soil in the yard, the roof's lee out of the rain;
    /// water standing over the yard rings there; with standing water, puddles.
    #[test]
    fn the_tally_counts_each_kind() {
        use crate::rain_cover::slant::scene::Scene;
        use crate::rain_cover::{RainCover, Surface};
        let scene = Scene::new(0.0).with(Vec3::new(0.0, -256.0, 280.0), Vec3::new(256.0, 256.0, 300.0));
        let eye = Vec3::new(0.0, 0.0, 150.0);
        let west = Vec2::new(-0.5, 0.0);
        let mut cover = RainCover::default();
        for _ in 0..3000 {
            if cover.sample(eye, west, |a, b| scene.cast(a, b).map(|h| (h, if h > 1.0 { Surface::Hard } else { Surface::Absorbent }))) == 0 {
                break;
            }
        }
        let cam = Vec3::new(eye.x, eye.z, -eye.y);
        let base = lattice_base(cam);
        let (water_cells, dry) = water_table(None, None, eye.truncate());
        let imp = |water: [Vec4; 3], wet: f32| RainImpacts {
            origin: cam.extend(MAX_SLOTS as f32),
            lattice: Vec4::new(base.x as f32, base.y as f32, SPACING, SIDE as f32),
            clock: Vec4::new(0.3, PERIOD, STORM_RATE, 1.0),
            air: Vec4::new(west.x, west.y, 0.0, 0.0),
            water_cells,
            wet: Vec4::new(wet, 0.0, 0.0, 0.0),
            water,
            ..default()
        };
        let t = tally(&imp(dry, 0.0), &cover, None);
        assert!(t.candidates > 1000, "{t:?}");
        assert_eq!(t.unknown, 0, "the reach lies inside the cover's ring: {t:?}");
        assert_eq!(t.candidates, t.unknown + t.sheltered + t.accepted(), "{t:?}");
        assert!(t.kinds[2] > 0 && t.kinds[1] > t.kinds[2] && t.sheltered > 0, "{t:?}");
        assert_eq!((t.kinds[0], t.kinds[3], t.kinds[4], t.rings), (0, 0, 0, 0), "{t:?}");
        // The roof over the camera (hard, within the secondary droplets' reach) throws them, two
        // to four a strike; the soil none.
        assert!(t.secondary >= 2 && t.secondary <= MAX_SECONDARY * t.kinds[2], "{t:?}");
        assert!(t.secondary <= TIER_SLOTS * MAX_SECONDARY);
        // Water standing over the yard: rings there, the roof still splashes.
        let flooded = tally(&imp([Vec4::splat(10.0); 3], 0.0), &cover, None);
        assert!(flooded.rings > 0 && flooded.kinds[1] == 0 && flooded.kinds[2] == t.kinds[2], "{flooded:?}");
        assert_eq!(flooded.secondary, t.secondary, "no secondary droplets from water");
        // Standing water on the ground: some strikes fall in puddles.
        let wet = tally(&imp(dry, 1.0), &cover, None);
        assert!(wet.kinds[3] > 0 && wet.accepted() == t.accepted(), "{wet:?}");
        // Nothing drawn: nothing counted.
        assert_eq!(tally(&RainImpacts::default(), &cover, None), Tally::default());
    }

    /// The splash's kind follows the water the wet pass shows, where the weather-wide stores and
    /// the ground's own map disagree (a band passed by): the map wet and the weather dry, puddle
    /// splashes as with full water; the map dry and the weather wet, none; an empty map, the
    /// weather's alone, as before the map. The shader's mix is the CPU's.
    #[test]
    fn the_splash_follows_the_ground_maps_water() {
        use crate::rain_cover::slant::scene::Scene;
        use crate::rain_cover::{Exposure, RainCover, Surface};
        use crate::rain_ground::{Probe, RainGround, CELLS};
        use crate::rain_wet::RainWetness;
        // Open flat ground about the camera, all known.
        let scene = Scene::new(0.0);
        let eye = Vec3::new(0.0, 0.0, 150.0);
        let mut cover = RainCover::default();
        for _ in 0..3000 {
            if cover.sample(eye, Vec2::ZERO, |a, b| scene.cast(a, b).map(|h| (h, Surface::Hard))) == 0 {
                break;
            }
        }
        let cam = Vec3::new(eye.x, eye.z, -eye.y);
        let base = lattice_base(cam);
        let (water_cells, dry) = water_table(None, None, eye.truncate());
        // A map of every cell, made from weather-wide water `w` in the open (each new cell takes
        // the stores times its exposure, rain_ground.rs).
        let map = |w: f32| {
            let mut g = RainGround::default();
            let open = Probe { exposure: Exposure::new(1.0, 1.0), share: 1.0 };
            g.step(Vec2::new(cam.x, cam.z), (0.0, 0.0, 1.0), (RainWetness { film: w, water: w }, Vec2::ZERO), CELLS, |_| open);
            g
        };
        let (soaked, parched) = (map(1.0), map(0.0));
        let imp = |wet: f32| RainImpacts {
            origin: cam.extend(MAX_SLOTS as f32),
            lattice: Vec4::new(base.x as f32, base.y as f32, SPACING, SIDE as f32),
            clock: Vec4::new(0.3, PERIOD, STORM_RATE, 1.0),
            water_cells,
            wet: Vec4::new(wet, 0.0, 0.0, 0.0),
            water: dry,
            ..default()
        };
        let weather_dry = tally(&imp(0.0), &cover, None);
        let weather_wet = tally(&imp(1.0), &cover, None);
        assert!(weather_dry.kinds[3] == 0 && weather_wet.kinds[3] > 0, "{weather_dry:?} {weather_wet:?}");
        // The map soaked, the weather dry: the puddles the wet pass draws, the splashes theirs.
        let local_wet = tally(&imp(0.0), &cover, Some(&soaked));
        assert_eq!(local_wet, weather_wet, "the map's full water, as the weather's would be");
        // The map dry, the weather soaked: no puddle shows, no puddle splash.
        let local_dry = tally(&imp(1.0), &cover, Some(&parched));
        assert_eq!(local_dry, weather_dry);
        // An empty map holds nothing (uniform z 0): the weather-wide water alone.
        let empty = RainGround::default();
        assert_eq!(empty.uniform().z, 0.0);
        assert_eq!(tally(&imp(1.0), &cover, Some(&empty)), weather_wet);
        assert_eq!(tally(&imp(0.0), &cover, Some(&empty)), weather_dry);
        // The mix itself, as the shader's `mix(global, held.y, held.z)`.
        assert_eq!(receiver_water(0.3, (0.9, 0.0)), 0.3);
        assert_eq!(receiver_water(0.3, (0.9, 1.0)), 0.9);
        assert!((receiver_water(0.2, (1.0, 0.5)) - 0.6).abs() < 1e-6);
        assert_eq!(receiver_water(f32::NAN, (f32::NAN, 1.0)), 0.0);
        // The uniform carries the map's middle and its flag.
        assert_eq!(soaked.uniform().z, 1.0);
    }

    /// The impacts copy the ground map's uniform only after the map stepped this frame (the
    /// texture extracted after both is the same frame's), and after the rain field: haze →
    /// ground → impacts → the lamps' choice, the wet camera after the ground too; the ground
    /// orders after neither the impacts nor the lamps, so there is no cycle.
    #[test]
    fn the_impacts_follow_the_ground_maps_step() {
        let source = include_str!("rain_impacts.rs").replace("\r\n", "\n");
        let start = source.find("(attach, follow_weather)\n").expect("the impacts' systems");
        let end = start + source[start..].find("let Some(render_app)").expect("the plugin's render part");
        let chain = &source[start..end];
        for after in [".after(crate::rain_haze::follow_weather)", ".after(crate::rain_ground::update_ground)"] {
            assert!(chain.contains(after), "{after}");
        }
        let ground = include_str!("rain_ground.rs");
        assert!(ground.contains(".add_systems(PostUpdate, update_ground.after(crate::rain_haze::follow_weather).before(crate::rain_wet::follow_camera));"));
        assert!(!ground.contains("rain_impacts::follow_weather") && !ground.contains("rain_light::"), "the ground after nothing that follows it");
        assert!(include_str!("rain_light.rs").contains(".after(crate::rain_impacts::follow_weather)"), "the lamps' choice after the impacts");
    }

    /// The ground map's lookup the impacts share with the wet pass (rain_puddle.wesl
    /// `wet_ground_map`) holds the map's constants as rain_ground.rs has them and rain_wet.wesl
    /// `wet_ground`'s lines.
    #[test]
    fn the_ground_map_lookup_is_the_maps() {
        let pool = include_str!("rain_puddle.wesl").replace("\r\n", "\n");
        for (name, value) in [
            ("GROUND_MAP_CELL", crate::rain_ground::CELL),
            ("GROUND_MAP_SIDE", crate::rain_ground::SIDE as f32),
            ("GROUND_MAP_RIM_FROM", crate::rain_ground::RIM_FROM),
            ("GROUND_MAP_RIM_TO", crate::rain_ground::RIM_TO),
            ("GROUND_MAP_LAYER_NEAR", crate::rain_ground::LAYER_NEAR),
            ("GROUND_MAP_LAYER_FAR", crate::rain_ground::LAYER_FAR),
            ("GROUND_MAP_LEAST", crate::rain_ground::LEAST),
        ] {
            let line = format!("const {name}: f32 = {value:?};");
            assert!(pool.contains(&line), "{line}");
        }
        assert!(pool.contains("fn wet_ground_map(map: texture_2d<f32>, map_sampler: sampler, centre: vec4<f32>, world: vec3<f32>, n: vec3<f32>, top: f32, own: f32) -> vec3<f32> {"));
        for line in [
            "if centre.z < 0.5 {",
            "let up = smoothstep(0.5, 0.8, n.y);",
            "let reach = max(abs(world.x - centre.x), abs(world.z - centre.y)) / GROUND_MAP_CELL;",
            "let layer = 1.0 - smoothstep(GROUND_MAP_LAYER_NEAR, GROUND_MAP_LAYER_FAR, abs(world.y - top));",
            "let s = textureSampleLevel(map, map_sampler, world.xz / (GROUND_MAP_CELL * GROUND_MAP_SIDE), 0.0);",
            "let held = clamp(s.rg / known, vec2<f32>(0.0), vec2<f32>(1.0));",
            // Whole on the map's own surface, else as far as the place's own test lets the rain
            // in (rain_ground.rs `yielded`, rain_wet.wesl `wet_ground`'s w).
            "let whole = abs(world.y - top) <= GROUND_MAP_LAYER_NEAR;",
            "return vec3<f32>(held, up * rim * layer * known * select(clamp(own, 0.0, 1.0), 1.0, whole));",
        ] {
            assert!(pool.contains(line), "{line}");
        }
        // The CPU twin the count aid takes: a strike on the top whole; under a wet top, past the
        // map's own surface, nothing for a blocked strike and the raw share for an open one.
        let mut ground = crate::rain_ground::RainGround::default();
        let open = crate::rain_ground::Probe { exposure: crate::rain_cover::Exposure::new(1.0, 1.0), share: 1.0 };
        ground.step(Vec2::ZERO, (0.0, 0.0, 1.0), (crate::rain_wet::RainWetness { film: 1.0, water: 1.0 }, Vec2::ZERO), crate::rain_ground::CELLS, |_| open);
        let on_top = super::held_water(&ground, Vec3::new(10.0, 0.0, 10.0), 0.0, 0.0);
        assert!(on_top.0 > 0.99 && on_top.1 > 0.99, "on the map's own surface: whole, whatever the strike: {on_top:?}");
        let below = |own: f32| super::held_water(&ground, Vec3::new(10.0, -32.0, 10.0), 0.0, own).1;
        assert_eq!(below(0.0), 0.0, "a blocked strike 32 under a wet top takes none of it");
        assert!((below(1.0) - 0.5).abs() < 0.02, "an open one the fade's half: {}", below(1.0));
        assert!(!pool.contains("@group") && !pool.contains("@binding"), "no bindings of its own");
    }

    /// rain_impacts.wesl composed as Bevy composes it (its wind_field.wesl, rain_cover.wesl,
    /// rain_light.wesl and rain_puddle.wesl imports resolved, either depth) validates with naga
    /// and binds what the layout has.
    #[test]
    fn the_shader_composes_and_validates_with_either_depth() {
        use crate::mesh_blend_shader_tests::{compose, vendored_modules};
        use bevy::shader::ShaderDefVal;
        let mut modules = vendored_modules();
        for (name, source) in [
            ("nvforever/rain_impacts", include_str!("rain_impacts.wesl")),
            ("nvforever/wind_field", include_str!("wind_field.wesl")),
            ("nvforever/rain_cover", include_str!("rain_cover.wesl")),
            ("nvforever/rain_light", include_str!("rain_light.wesl")),
            ("nvforever/rain_puddle", include_str!("rain_puddle.wesl")),
            ("nvf_assets/surface_buffer", include_str!("../../nvf-assets/src/surface_buffer.wesl")),
        ] {
            modules.push((format!("embedded://{name}.wesl"), source.into()));
        }
        for multi in [false, true] {
            let defs = vec![ShaderDefVal::Bool("MULTISAMPLED".into(), multi)];
            let source = compose(&modules, "embedded://nvforever/rain_impacts.wesl", &defs);
            let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("multi={multi}: {}", e.emit_to_string(&source)));
            for entry in ["rain_impacts_vertex", "rain_impacts_fragment"] {
                assert!(module.entry_points.iter().any(|e| e.name == entry), "multi={multi} {entry}");
            }
            wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::empty())
                .validate(&module)
                .unwrap_or_else(|e| panic!("multi={multi}: {e:?}"));
            // The layout's eight entries, in order (bindings 6 and 7 the surface buffer's targets).
            let bound: std::collections::BTreeSet<_> = module.global_variables.iter().filter_map(|(_, v)| v.binding.as_ref().map(|b| (b.group, b.binding))).collect();
            assert_eq!(bound, (0..8).map(|b| (0, b)).collect(), "multi={multi}");
        }
    }

    /// Phase 4's constants and rules as the shader has them: the CPU twins below are its lines.
    #[test]
    fn the_shader_holds_the_moving_receivers_and_secondary_droplets_as_the_cpu_side_has_them() {
        let source = include_str!("rain_impacts.wesl").replace("\r\n", "\n");
        for (name, value) in [
            ("TOP_TOL", TOP_TOL),
            ("STEEP_FROM", STEEP_FROM),
            ("DYN_MARGIN", DYN_MARGIN),
            ("DYN_HIGH", DYN_HIGH),
            ("DYN_ACROSS", DYN_ACROSS),
            ("DYN_STATIC_TOL", DYN_STATIC_TOL),
            ("DYN_SMOOTH_ROUGH", DYN_SMOOTH_ROUGH),
            ("DYN_ROUGH_FROM", DYN_ROUGH_FROM),
            ("DYN_METAL", DYN_METAL),
            ("SECONDARY_MID", SECONDARY_MID),
            ("SECONDARY_FAR", SECONDARY_FAR),
            ("SECONDARY_LIFE", SECONDARY_LIFE),
        ] {
            let line = format!("const {name}: f32 = {value:?};");
            assert!(source.contains(&line), "{line}");
        }
        assert!(source.contains(&format!("const DYN_STEPS: i32 = {DYN_STEPS};")));
        let codes = [
            ("FIRST_SECONDARY", FIRST_SECONDARY),
            ("MAX_SECONDARY", MAX_SECONDARY),
            ("RECEIVER_STATIC", RECEIVER_STATIC),
            ("RECEIVER_DYNAMIC", RECEIVER_DYNAMIC),
            ("RECEIVER_REJECTED", RECEIVER_REJECTED),
        ];
        for (name, value) in codes.into_iter().chain(SHADER_KINDS) {
            let line = format!("const {name}: u32 = {value}u;");
            assert!(source.contains(&line), "{line}");
        }
        // The kinds' looks: `kind_look`'s values, line for line; water has none (its rings).
        for (name, kind) in SHADER_KINDS.into_iter().filter(|&(_, k)| k != KIND_WATER) {
            let l = kind_look(kind);
            let line = format!("if kind == {name} {{\n        return vec4<f32>({:?}, {:?}, {:?}, {:?});", l.x, l.y, l.z, l.w);
            assert!(source.contains(&line), "{line}");
        }
        let l = kind_look(0);
        assert!(source.contains(&format!("    return vec4<f32>({:?}, {:?}, {:?}, {:?});\n}}", l.x, l.y, l.z, l.w)), "not told: as before kinds");
        // The twins' lines: the rule, the search, the material, the kind, the count.
        for line in [
            "if dist < near || across > reach || rise < 0.5 * DYN_MARGIN || on_static {",
            "if !ok || up < STEEP_FROM {\n        return RECEIVER_REJECTED;",
            "if imp_column(vec3<f32>(offset.x, floor_y + DYN_HIGH, offset.y)) != 1 || imp_column(vec3<f32>(offset.x, floor_y + DYN_MARGIN, offset.y)) != 0 {",
            "for (var k = 0; k < DYN_STEPS; k += 1) {",
            "if imp_column(vec3<f32>(offset.x, floor_y + mid, offset.y)) == 1 {\n            hi = mid;\n        } else {\n            lo = mid;",
            "let pix = imp_pixel(vec3<f32>(offset.x, floor_y + lo, offset.y));",
            // The static surface under the receiver is the level-aware one (rain_cover.rs
            // `RainCover::receiver_at`): a lower floor under a measured second level counts.
            "let static_under = nvf_rain_receiver(cover_image, world);",
            "let on_static = static_under.z > 0.5 && abs(world.y - static_under.x) <= DYN_STATIC_TOL;",
            "import nvforever::rain_cover::nvf_rain_receiver;",
            "r.state = imp_dynamic_rule(c.y - floor_y, length(c.xz - offset), DYN_ACROSS + imp_pixel_size(dist), dist, imp.near.y, on_static, s.ok, s.n.y);",
            "if metal >= DYN_METAL || rough <= DYN_SMOOTH_ROUGH {\n        return KIND_DYN_SMOOTH;",
            "if rough >= DYN_ROUGH_FROM {\n        return KIND_DYN_ROUGH;",
            "if imp.near.w < 0.5 {\n        return KIND_DYN;",
            "if nvf_surface_mark(t0) == 0u {\n        return KIND_DYN;",
            "if state == RECEIVER_DYNAMIC {\n        return material;",
            "if cover_class == 3u {\n        return KIND_METAL;",
            "return min(cover_class, KIND_HARD);",
            "if across > SECONDARY_FAR {\n        return 0u;",
            "let n = 2u + min(u32(max(u, 0.0) * 3.0), 2u);",
            "if across > SECONDARY_MID {\n        return min(n, 2u);",
        ] {
            assert!(source.contains(line), "{line}");
        }
        // The vertex stage: the search before any receiver (water's too), its verdicts, the
        // secondary droplets' cheap refusals, the parts each kind draws.
        for line in [
            "receiver = imp_dynamic(offset, select(top, water, on_water) - imp.origin.y);",
            "var receiver = imp_no_receiver();\n    if !far {",
            "if receiver.state == RECEIVER_REJECTED {\n        return out;",
            "if moving && (part > 1u || age >= dyn_life) {",
            "if on_water || age >= SECONDARY_LIFE * vary || part - FIRST_SECONDARY >= imp_secondary_count(imp_unit(seed, 30u), across) {",
            "if u32(clamp(round(nvf_rain_surface(cover_image, probe)), 0.0, 3.0)) < KIND_HARD {",
            "material = imp_dynamic_material(receiver.px);",
            "(part == 0u && kind_look.x <= 0.0)",
            "(part >= 2u && part < FIRST_SECONDARY && f32(part - 2u) >= kind_look.w)",
            "(secondary && !hard)",
            "if imp_at_rim(p, n, tu0, cross(tu0, n), imp.look.y * DYN_SIZE * 0.5) {",
        ] {
            assert!(source.contains(line), "{line}");
        }
        let search = source.find("receiver = imp_dynamic(").expect("the search");
        assert!(search < source.find("} else if ring {").expect("the water's receiver") && search < source.find("let guess = ").expect("the ground's"));
        // One lamp evaluation a splash, at its foot: every part takes the same light.
        assert_eq!(source.matches("nvf_rain_light_facing(").count(), 1, "the lamps once, for every part");
        assert!(!source.contains("nvf_rain_light("), "no side-less call for the spray");
    }

    /// A moving receiver over the column takes the drop before anything under it; a steep face
    /// of one rejects the strike; what is not one (a passer-by in front, a stair's step, an
    /// awning's edge the cover knows, a first-person shape) is the static path's. Under a
    /// receiver: no ring, no puddle, no dust; a ring only where nothing stands over the water.
    #[test]
    fn moving_receivers_take_the_drop_first_and_steep_faces_reject_it() {
        let reach = DYN_ACROSS + 0.5;
        // A companion's shoulder seen from a little above: 100 over the ground at the column.
        assert_eq!(dynamic_rule(100.0, 3.0, reach, 400.0, NEAR, false, true, 0.9), RECEIVER_DYNAMIC);
        // Its arm's side: steep, or no normal across its silhouette: rejected.
        assert_eq!(dynamic_rule(100.0, 3.0, reach, 400.0, NEAR, false, true, 0.2), RECEIVER_REJECTED);
        assert_eq!(dynamic_rule(100.0, 3.0, reach, 400.0, NEAR, false, false, 0.9), RECEIVER_REJECTED);
        // A passer-by between the camera and the column: what shows lies away from it.
        assert_eq!(dynamic_rule(100.0, 40.0, reach, 400.0, NEAR, false, true, 0.9), RECEIVER_STATIC);
        // A stair's step above the top (within the static path's TOP_TOL), and an awning's edge
        // the cover grid knows beside the column: the static path's.
        assert_eq!(dynamic_rule(20.0, 3.0, reach, 400.0, NEAR, false, true, 1.0), RECEIVER_STATIC);
        const { assert!(20.0 <= TOP_TOL && DYN_MARGIN >= TOP_TOL && DYN_HIGH > DYN_MARGIN) };
        assert_eq!(dynamic_rule(150.0, 3.0, reach, 400.0, NEAR, true, true, 1.0), RECEIVER_STATIC);
        // The first-person shapes' squeezed depth lies nearer than NEAR: never a receiver.
        assert_eq!(dynamic_rule(100.0, 3.0, reach, 20.0, NEAR, false, true, 1.0), RECEIVER_STATIC);
        // What a receiver gets: its material's kind whatever lies under it.
        for material in [KIND_DYN, KIND_DYN_SMOOTH, KIND_DYN_ROUGH] {
            for ring in [false, true] {
                for in_puddle in [false, true] {
                    for cover_class in 0..=3 {
                        assert_eq!(kind_of(RECEIVER_DYNAMIC, ring, material, cover_class, in_puddle), material);
                    }
                }
            }
            let l = kind_look(material);
            assert!(l.w <= 0.0, "nothing thrown from a moving receiver");
            assert_eq!(parts_drawn(material, MAX_SECONDARY), u32::from(l.x > 0.0) + u32::from(l.z > 0.0), "crown and fleck at most");
        }
        // The edge of water: a ring with nothing over it.
        assert_eq!(kind_of(RECEIVER_STATIC, true, KIND_DYN, 0, false), KIND_WATER);
        // The static kinds as before, metal apart, a puddle over any class.
        assert_eq!(kind_of(RECEIVER_STATIC, false, KIND_DYN, 1, false), 1);
        assert_eq!(kind_of(RECEIVER_STATIC, false, KIND_DYN, 2, false), KIND_HARD);
        assert_eq!(kind_of(RECEIVER_STATIC, false, KIND_DYN, 3, false), KIND_METAL);
        assert_eq!(kind_of(RECEIVER_STATIC, false, KIND_DYN, 3, true), KIND_PUDDLE);
        assert_eq!(kind_of(RECEIVER_STATIC, false, KIND_DYN, 0, false), 0);
    }

    /// The column search finds a standing receiver's top within one halving step, is bounded,
    /// and finds nothing where nothing stands, where everything is hidden or off the screen.
    #[test]
    fn the_column_search_finds_the_top_within_a_step() {
        let step = (DYN_HIGH - DYN_MARGIN) / (1 << DYN_STEPS) as f32;
        for top in [60.0, 100.0, 128.0, 180.0] {
            let mut calls = 0;
            let h = column_transition(|h| {
                calls += 1;
                Some(h > top)
            })
            .expect("a receiver");
            assert!((top - step..=top).contains(&h), "{top}: {h}");
            assert!(calls <= 2 + DYN_STEPS as usize, "{calls}");
        }
        assert_eq!(column_transition(|_| Some(true)), None, "nothing stands there");
        assert_eq!(column_transition(|_| Some(false)), None, "taller than the search, or hidden");
        assert_eq!(column_transition(|_| None), None, "off the screen");
        // Off the screen within the search: counted as hidden; the answer stays within it.
        let mut k = 0;
        let h = column_transition(|h| {
            k += 1;
            (k <= 2).then_some(h > 100.0)
        })
        .expect("ends known");
        assert!((DYN_MARGIN..DYN_HIGH).contains(&h), "{h}");
    }

    /// Receivers side by side: the surface buffer tells smooth (glass-like, polished, metal),
    /// rough (cloth) and between; without it (or no data at the pixel) every one is neutral. Dry
    /// cloth takes only a faint fleck and the same cloth lit smoother when wet a crown.
    #[test]
    fn receivers_are_told_by_their_material_with_a_neutral_fallback() {
        assert_eq!(material_kind(false, 0.05, 1.0), KIND_DYN, "no surface buffer: neutral");
        assert_eq!(material_kind(false, 0.95, 0.0), KIND_DYN);
        assert_eq!(material_kind(true, 0.1, 0.0), KIND_DYN_SMOOTH, "glass-like");
        assert_eq!(material_kind(true, 0.6, 1.0), KIND_DYN_SMOOTH, "metal armour");
        assert_eq!(material_kind(true, 0.9, 0.0), KIND_DYN_ROUGH, "cloth");
        assert_eq!(material_kind(true, 0.5, 0.0), KIND_DYN, "between: leather");
        // Dry and wet side by side [hypothesis: wet gear is shaded smoother, which the buffer
        // records]: a fleck on the dry one, a crown on the wet one.
        let (dry, wet) = (kind_look(material_kind(true, 0.9, 0.0)), kind_look(material_kind(true, 0.25, 0.0)));
        assert!(dry.x <= 0.0 && dry.z > 0.0 && wet.x > 0.0, "{dry} {wet}");
        // Smooth brighter than neutral; a receiver's crown fainter than a hard face's.
        assert!(kind_look(KIND_DYN_SMOOTH).x > kind_look(KIND_DYN).x && kind_look(KIND_DYN).x < kind_look(KIND_HARD).x);
        // Metal brighter than hard, both throwing their droplets.
        assert!(kind_look(KIND_METAL).x > kind_look(KIND_HARD).x);
        assert_eq!(kind_look(KIND_METAL).w, kind_look(KIND_HARD).w);
    }

    /// What a strike looks like follows what it hits (the fork owner's second play test): a table
    /// of kind -> crown share, crown height, light, tone and size. Soil a low dull spray toward the
    /// ground's tone at 0.35 of a hard face's light and 0.6 of its crown, three quarters the size;
    /// metal brighter, smaller, tighter; hard ground, puddles, water, not told and moving receivers
    /// as before; a far place with no class known takes soil's look; every kind the drops' scene
    /// share; the shader holds the same values and lines.
    #[test]
    fn a_strike_looks_like_what_it_hits() {
        // kind, crown share, crown height, light (x a hard face's), share toward the ground's tone,
        // size (x a hard face's).
        let table: [(u32, f32, f32, f32, f32, f32); 8] = [
            (0, 1.0, 1.0, 1.0, 0.0, 1.0),
            (1, 0.72, 0.45, 0.35, 0.75, 0.75),
            (KIND_HARD, 1.2, 1.15, 1.0, 0.0, 1.0),
            (KIND_PUDDLE, 0.5, 0.5, 1.0, 0.0, 1.0),
            (KIND_METAL, 1.3, 1.0, 1.15, 0.0, 0.8),
            (KIND_DYN, 0.6, 0.6, 1.0, 0.0, 1.0),
            (KIND_DYN_SMOOTH, 0.9, 0.75, 1.0, 0.0, 1.0),
            (KIND_DYN_ROUGH, 0.0, 0.0, 1.0, 0.0, 1.0),
        ];
        for (kind, crown, height, light, earth, size) in table {
            let (l, t) = (kind_look(kind), kind_tone(kind));
            assert_eq!((l.x, l.y), (crown, height), "{kind}");
            assert_eq!(t, Vec4::new(light, earth, size, 0.0), "{kind}");
        }
        assert_eq!(kind_tone(KIND_WATER), kind_tone(KIND_HARD), "water's rings: their light as before");
        // Soil against the road: 0.6 of its crown, lower, smaller, far darker.
        let (soil, hard) = (kind_look(1), kind_look(KIND_HARD));
        assert!((soil.x / hard.x - 0.6).abs() < 1e-6 && soil.y < hard.y && soil.z < 1.0, "{soil}");
        // Metal: brighter and smaller than a hard face.
        assert!(kind_tone(KIND_METAL).x > 1.0 && kind_tone(KIND_METAL).z < 1.0);
        // The ground's tone: a brownish grey of luminance 1, so soil's spray is 0.35 of the light.
        assert!((EARTH.dot(LUMA) - 1.0).abs() < 0.01 && EARTH.x > EARTH.y && EARTH.y > EARTH.z, "{EARTH}");
        for fog in [Vec3::new(0.5, 0.52, 0.6), Vec3::new(0.08, 0.09, 0.12), Vec3::splat(1.0)] {
            // A hard face without Physical lighting: the fog colour itself, as before.
            assert_eq!(spray_light(KIND_HARD, fog, 1.0), fog);
            assert_eq!(spray_light(0, fog, 1.0), fog);
            let s = spray_light(1, fog, 1.0);
            assert!((s.dot(LUMA) / fog.dot(LUMA) - 0.35).abs() < 0.01, "{fog}: {s}");
            assert!(s.x > s.z, "toward brown even under a bluish fog: {s}");
            // Physical lighting: every kind at the drops' share.
            let physical = crate::rain_streaks::scene_light(true);
            for kind in [0, 1, KIND_HARD, KIND_PUDDLE, KIND_WATER, KIND_METAL, KIND_DYN] {
                let (a, b) = (spray_light(kind, fog, physical), spray_light(kind, fog, 1.0) * physical);
                assert!((a - b).abs().max_element() < 1e-6, "{kind}");
            }
        }
        assert!(crate::rain_streaks::scene_light(true) < 1.0 && crate::rain_streaks::scene_light(false) == 1.0);
        // The shader: the values and the lines.
        let source = include_str!("rain_impacts.wesl").replace("\r\n", "\n");
        for (name, kind) in [("KIND_ABSORBENT", 1), ("KIND_METAL", KIND_METAL)] {
            let t = kind_tone(kind);
            let line = format!("if kind == {name} {{\n        return vec4<f32>({:?}, {:?}, {:?}, {:?});", t.x, t.y, t.z, t.w);
            assert!(source.contains(&line), "{line}");
        }
        let t = kind_tone(KIND_HARD);
        assert!(source.contains(&format!("    return vec4<f32>({:?}, {:?}, {:?}, {:?});\n}}", t.x, t.y, t.z, t.w)), "the rest: as before");
        for (name, v) in [("EARTH", EARTH), ("LUMA", LUMA)] {
            let line = format!("const {name}: vec3<f32> = vec3<f32>({:?}, {:?}, {:?});", v.x, v.y, v.z);
            assert!(source.contains(&line), "{line}");
        }
        for line in [
            "let tone = imp_kind_tone(kind);",
            "* tier_size * tone.z;",
            "select(1.0, DYN_TIGHT, kind == KIND_DYN_SMOOTH || kind == KIND_METAL)",
            "let own = mix(imp.colour.rgb, dot(imp.colour.rgb, LUMA) * EARTH, tone.y) * (tone.x * max(imp.flash.w, 0.0));",
            "let c = imp_from_space(mix(imp_to_space(own) * tint, fog_c, fog));",
            // A far place past the grid: soil's dull look; inside it, the cover's class.
            "cover_class = KIND_ABSORBENT;\n        if known {\n            cover_class = u32(clamp(round(nvf_rain_surface(cover_image, probe)), 0.0, 3.0));",
            // The hard crown's lift is the drops' lit body (rain_streaks.wesl DROP_BODY), and both
            // take the same scene share: no brighter than the drops.
            "const TINT: f32 = 1.45;",
        ] {
            assert!(source.contains(line), "{line}");
        }
        assert!(include_str!("rain_streaks.wesl").contains("const DROP_BODY: f32 = 1.45;"));
    }

    /// Secondary droplets: two to four a hard or metal strike near by, at most two past the
    /// middle tier, none past the far one; never more than the slot's quads; none from soil,
    /// puddles, water or a moving receiver; the draw's vertex count stated.
    #[test]
    fn secondary_droplets_are_few_tiered_and_capped() {
        for k in 0..=100 {
            let u = k as f32 / 100.0;
            let mut last = MAX_SECONDARY;
            for across in [0.0, 100.0, SECONDARY_MID, SECONDARY_MID + 1.0, SECONDARY_FAR, SECONDARY_FAR + 1.0, REACH] {
                let n = secondary_count(u, across);
                assert!(n <= MAX_SECONDARY && n <= last, "{u} {across}: {n}");
                last = n;
                if across > SECONDARY_FAR {
                    assert_eq!(n, 0);
                } else if across > SECONDARY_MID {
                    assert_eq!(n, 2);
                } else {
                    assert!((2..=MAX_SECONDARY).contains(&n), "{u} {across}: {n}");
                }
            }
        }
        // Every count occurs near by, from the slots' own draws.
        let counts: std::collections::HashSet<u32> = (0..300).map(|i| secondary_count(unit(seed(IVec2::new(i, 3), 7, 2), 30), 50.0)).collect();
        assert_eq!(counts, [2, 3, 4].into());
        assert_eq!(secondary_count(0.5, f32::NAN), 0);
        // The parts a kind draws fit the slot's quads; the secondary ones only from hard or metal.
        for kind in [0, 1, KIND_HARD, KIND_PUDDLE, KIND_METAL, KIND_DYN, KIND_DYN_SMOOTH, KIND_DYN_ROUGH] {
            let full = parts_drawn(kind, MAX_SECONDARY);
            assert!(full * 6 <= VERTS_PER_SLOT, "{kind}");
            assert_eq!(full > parts_drawn(kind, 0), kind == KIND_HARD || kind == KIND_METAL, "{kind}");
        }
        // The near tier's draw: slots × 54 vertices; the secondary droplets at most slots ×
        // MAX_SECONDARY (the far tiers throw none).
        assert_eq!(TIER_SLOTS * VERTS_PER_SLOT, 157_464);
        assert_eq!(TIER_SLOTS * MAX_SECONDARY, 11_664);
        // Nothing drawn: nothing counted.
        assert_eq!(RainImpacts::default().count(), 0);
        assert_eq!(Tally::default().secondary, 0);
    }

    /// Phase 5's far tiers: the draw's vertices (the near tier's first, two quads a far slot)
    /// within twice the near tier's alone, each vertex one slot's; the rings contiguous out to
    /// four times the reach (some 45 m); a far slot strikes at least as often as a near one and
    /// never more than every period; the shader holds the constants and the lines.
    #[test]
    fn the_far_tiers_reach_out_cheaply() {
        // Vertices: before and after.
        assert_eq!(MAX_VERTS, 227_448);
        const { assert!(MAX_VERTS <= 2 * NEAR_VERTS, "at most about twice the vertices") };
        assert_eq!(draw_vertices(MAX_SLOTS), MAX_VERTS);
        assert_eq!(draw_vertices(TIER_SLOTS), NEAR_VERTS);
        assert_eq!(draw_vertices(0), 0);
        assert_eq!(draw_vertices(u32::MAX), MAX_VERTS);
        const { assert!(NEAR_VERTS.is_multiple_of(6) && VERTS_FAR.is_multiple_of(6), "whole quads: the corner is the vertex's own modulo 6") };
        let mut seen = std::collections::HashSet::new();
        for v in 0..MAX_VERTS {
            let (tier, slot, part) = vertex_slot(v);
            assert!(tier < TIERS && slot < TIER_SLOTS, "{v}");
            assert!(part < if tier == 0 { VERTS_PER_SLOT / 6 } else { VERTS_FAR / 6 }, "{v}");
            if v % 6 == 0 {
                assert!(seen.insert((tier, slot, part)), "{v}: a quad twice");
            }
        }
        assert_eq!(seen.len() as u32, MAX_VERTS / 6);
        assert_eq!(vertex_slot(NEAR_VERTS), (1, 0, 0));
        assert_eq!(vertex_slot(MAX_VERTS - 1), (2, TIER_SLOTS - 1, 1));
        // The rings: the near one from the camera, each next one from where the last starts to
        // fade, out to four times the reach.
        assert_eq!(tier_band(0), (0.0, REACH));
        for tier in 1..TIERS {
            let (from, to) = tier_band(tier);
            assert_eq!(from, TIER_BLEND * tier_band(tier - 1).1);
            assert_eq!(to, 2.0 * tier_band(tier - 1).1);
            assert_eq!(tier_spacing(tier), 2.0 * tier_spacing(tier - 1));
        }
        assert!(tier_band(TIERS - 1).1 >= 3000.0, "some 45 m at 70 units a metre");
        // The cross-fade: the coarser tier's share rises as the finer one's falls, summing to 1.
        let smooth = |a: f32, b: f32, x: f32| {
            let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        for k in 0..=20 {
            let x = REACH * (TIER_BLEND + (1.0 - TIER_BLEND) * k as f32 / 20.0);
            let sum = (1.0 - smooth(TIER_BLEND * REACH, REACH, x)) + smooth(TIER_BLEND * REACH, REACH, x);
            assert!((sum - 1.0).abs() < 1e-5, "{x}");
        }
        // The rates: the near tier's own; a far slot at least as often, at most every period.
        for rate in [0.0, 0.05, 0.12, 0.5, STORM_RATE, 1.0] {
            assert_eq!(tier_rate(rate, 0), rate);
            let mut last = rate;
            for tier in 1..TIERS {
                let r = tier_rate(rate, tier);
                assert!(r >= last && r <= 1.0, "{rate} {tier}: {r}");
                last = r;
            }
        }
        assert_eq!(tier_rate(0.0, 2), 0.0, "no rain, no far impacts");
        assert_eq!(tier_rate(f32::NAN, 1), 0.0);
        // A far place stays in its larger cell.
        let cell = IVec2::new(-3, 7);
        for tier in 0..TIERS {
            let x = strike_place_in(cell, 10, tier);
            assert!((x / tier_spacing(tier)).floor().as_ivec2() == cell, "{tier}: {x}");
        }
        // The column search: the ground within a step, nothing when the top is hidden or the
        // foot shows, or a step lands off the screen.
        let step = (FAR_UP + FAR_DOWN) / (1u32 << (FAR_STEPS + 1)) as f32;
        for ground in [-1500.0, -300.0, -120.0, 0.0, 250.0, 580.0] {
            let mut calls = 0;
            let h = far_ground(|h| {
                calls += 1;
                i32::from(h > ground)
            })
            .expect("found");
            assert!((h - ground).abs() <= step + 1e-3, "{ground}: {h}");
            assert!(calls <= 2 + FAR_STEPS, "{calls}");
        }
        assert_eq!(far_ground(|_| 0), None, "hidden at the top");
        assert_eq!(far_ground(|_| 1), None, "showing at the foot");
        let mut k = 0;
        assert_eq!(
            far_ground(|h| {
                k += 1;
                if k > 3 {
                    -1
                } else {
                    i32::from(h > 0.0)
                }
            }),
            None,
            "off the screen mid-search"
        );
        // Its shelter: open where the column shows all the way up, not under a roof seen from
        // above (the low heights hidden) or from below (the high ones hidden).
        assert!(far_open(|_| 1));
        assert!(!far_open(|h| i32::from(h > 100.0)), "a roof seen from above");
        assert!(!far_open(|h| i32::from(h < 300.0)), "a roof seen from under it");
        assert!(far_open(|h| if h > 400.0 { 1 } else { -1 }), "off the screen is not hidden");
        // The shader's constants and lines.
        let source = include_str!("rain_impacts.wesl").replace("\r\n", "\n");
        for (name, value) in [("TIERS", TIERS), ("TIER_SLOTS", TIER_SLOTS), ("NEAR_VERTS", NEAR_VERTS), ("VERTS_FAR", VERTS_FAR)] {
            let line = format!("const {name}: u32 = {value}u;");
            assert!(source.contains(&line), "{line}");
        }
        for (name, value) in [
            ("TIER_BLEND", TIER_BLEND),
            ("FAR_SIZE_1", FAR_SIZE[1]),
            ("FAR_SIZE_2", FAR_SIZE[2]),
            ("FAR_FLAT", FAR_FLAT),
            ("FAR_UP", FAR_UP),
            ("FAR_DOWN", FAR_DOWN),
            ("FAR_SILHOUETTE", FAR_SILHOUETTE),
            ("FAR_OPEN_FIRST", FAR_OPEN_FIRST),
        ] {
            let line = format!("const {name}: f32 = {value:?};");
            assert!(source.contains(&line), "{line}");
        }
        for (name, value) in [("FAR_STEPS", FAR_STEPS), ("FAR_OPEN_STEPS", FAR_OPEN_STEPS)] {
            let line = format!("const {name}: i32 = {value};");
            assert!(source.contains(&line), "{line}");
        }
        for line in [
            // The vertex's slot (`vertex_slot`).
            "let v = vertex - NEAR_VERTS;\n        let j = v / VERTS_FAR;\n        tier = 1u + j / TIER_SLOTS;\n        i = j % TIER_SLOTS;\n        part = (v % VERTS_FAR) / 6u;",
            "if tier >= TIERS || f32(tier * TIER_SLOTS + i) >= imp.origin.w {",
            // The lattice by the tier's own base and spacing (`tier_base`, `strike_place_in`).
            "base = vec2<i32>(imp.tiers.xy);",
            "base = vec2<i32>(imp.tiers.zw);",
            "* (imp.lattice.z * scale);",
            // The rate (`tier_rate`) and the band (`tier_band`).
            "let r = clamp(rate, 0.0, 0.999);\n    return 1.0 - pow(1.0 - r, f32(1u << (2u * tier)));",
            "let outer = imp.near.x * scale;\n    let inner = 0.5 * outer;",
            "if across > outer || (far && across < TIER_BLEND * inner) {",
            "let band = (1.0 - smoothstep(TIER_BLEND * outer, outer, across)) * select(1.0, smoothstep(TIER_BLEND * inner, inner, across), far);",
            // The search and the shelter (`far_ground`, `far_open`).
            "if imp_far_shows(vec3<f32>(offset.x, hi, offset.y)) != 1 || imp_far_shows(vec3<f32>(offset.x, lo, offset.y)) != 0 {",
            "for (var k = 0; k < FAR_STEPS; k += 1) {",
            "if s < 0 {\n            return NO_WATER * 2.0;",
            "return 0.5 * (hi + lo);",
            "if imp_far_shows(p + vec3<f32>(0.0, h, 0.0)) == 0 {\n            return 0.0;\n        }\n        h = h * 2.0;",
            // The far tiers: the static top's coarse shelter, else the depth's.
            "open = nvf_rain_open_coarse(cover_image, at + imp.origin.xyz, imp.air.xy);",
            "open = imp_far_open(p);",
        ] {
            assert!(source.contains(line), "{line}");
        }
        // The uniform carries the far bases as the CPU computes them.
        let cam = Vec3::new(-81_000.0, 120.0, 40_500.0);
        let (b1, b2) = (tier_base(cam, 1), tier_base(cam, 2));
        let imp = RainImpacts { tiers: Vec4::new(b1.x as f32, b1.y as f32, b2.x as f32, b2.y as f32), lattice: lattice_base(cam).as_vec2().extend(SPACING).extend(SIDE as f32), ..default() };
        assert_eq!((imp.tier_base(0), imp.tier_base(1), imp.tier_base(2)), (lattice_base(cam), b1, b2));
    }
}
