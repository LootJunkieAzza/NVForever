//! Water running off roofs, awnings and decks and dripping from their rims (docs/design/weather-wind.md
//! §4; phase 4 package 7) [design; after Weick and Zhou, "Simulating Tropical Weather in Far Cry 6",
//! GDC 2022, slides 33, 56, 118 and 119 / guide sections 07, 22, 42 and 43 for the rain occlusion that
//! finds "gaps under balconies and rooms", the timed wetting mask and the camera-centred splash
//! fallback; no code or numbers taken. The runoff itself, its stores and its drips are an NVForever
//! adaptation: the talk shows no roof runoff].
//!
//! - **Where water leaves a roof** [design]: the cover suggests, a few rays place. A sub-square
//!   ([`FINE`] units) whose column the cover measured as a second level (rain_cover/deep.rs
//!   `Under::Gap`: an awning, a deck, a balcony, a bridge over a road) is under a slab; a side of it
//!   is a candidate rim ([`examine`]) when the neighbour that way is not under the slab and its known
//!   top lies a second level's clear height (`deep::GAP`) or more under the underside, and the
//!   neighbour the other way is under the same slab (an underside within [`UNDER_STEP`]): an
//!   overhang reaches back from its rim, while a lintel or a ruined wall's top over an opening is
//!   one sub-square thick and drips nothing. Rejected before any ray: a solid column (a wall, a
//!   building), a slab thicker than [`THICK_MOST`] (a storey over a passage: its water leaves at a
//!   roof we do not know).
//! - **Placing the rim** ([`refine`], at most [`RAYS_PER_SITE`] rays a candidate, [`REFINE_RAYS`] a
//!   frame) [design: the cover knows a slab only at sub-square centres, so a rim taken at the cell's
//!   side stood up to half a sub-square off the real edge: in the air in front of a wall, or inside
//!   it; play test, "After the first play test" in docs/design/weather-wind.md]: [`REFINE_STEPS`]
//!   halvings along the side's normal, each a ray down from over the slab's top to just under its
//!   underside, put the rim within [`FINE`] / 2^[`REFINE_STEPS`] (2 units); the air past the rim must
//!   be open for [`RIM_CLEAR`] (a slot between two slabs is no rim); one ray up just inside the rim
//!   measures the underside there (within [`UNDER_STEP`] of the column's: the drops start at it,
//!   [`DRIP_HANG`] under it, [`EDGE_OUT`] outside the rim); one ray straight down from there finds
//!   the first surface the drops meet, a ledge or the ground, which is where they stop. The fall must
//!   be a person's height ([`MIN_FALL`]) to [`MAX_FALL`], and the floor under the slab may stand at
//!   most [`FLOOR_STEP`] over the landing (a window's lintel over its sill is no eave). A candidate
//!   any of this refuses is remembered ([`REFUSED`] at most, for [`REFUSE_PASSES`] passes); one whose
//!   ray could not be cast (physics busy, a cell not loaded) is tried again on a later pass.
//! - **Sites** ([`Runoff`]): at most [`MAX_SITES`], one a rim side of a sub-square, anchored in the
//!   world by that sub-square. Found incrementally: up to [`SCAN_PER_FRAME`] sub-squares a frame are
//!   examined from a cursor over the cover's second-surface reach about the camera
//!   ([`SCAN_REACH`] squares each way, [`SCAN_CELLS`] sub-squares: the whole reach in some 0.7 s at
//!   60 frames), as rain_ground.rs staggers its cells; the cursor waits at a sub-square while its
//!   candidates want more rays than the frame has left. A site whose column the cover no longer
//!   holds (a door, streamed collision, the ring moving on), or that left the reach, goes in the same
//!   frame; one the cursor finds no longer a candidate goes when it is examined. Full, a new site
//!   takes the place of the farthest held when it is nearer by [`REPLACE_MARGIN`] (checked before
//!   any ray is cast).
//! - **The water** ([`Store`]): each site keeps two stores in series [design: a linear reservoir
//!   cascade, the textbook unit hydrograph of two reservoirs; an NVForever adaptation]: the roof's
//!   film, wetted by the rain reaching the roof (the cover's top is the first surface from above, so
//!   it is open to the rain by construction; the rain is the weather's rain intensity times the
//!   field's local share at the camera, snow, ash and dust none), and the water gathered at the rim,
//!   fed by the film. Both are stepped in closed form over the real time elapsed (the film by
//!   [`crate::rain_wet::relax`], the rim exactly from the film's own exponential), so a step of
//!   10 s and a thousand of 0.01 s agree. The rim's store rises as a slow S-curve: the first drips
//!   some seconds after the rain starts ([`ONSET`]), a line of drops in steady rain, the larger
//!   drops in a heavy band ([`Store::stream`]); after the rain the rim drains for a minute or so, the drips
//!   thinning out, then they stop. A metal roof wets and sheds fast, soil and cloth slowly
//!   ([`times`]). A site found while it rains starts from a reference store of its class that has
//!   seen the same rain all along, so walking under a dripping awning finds it dripping.
//! - **Recursion**: the drips feed nothing but the draw, the listener summary and, through
//!   [`Runoff::feed_at`], the ground's map; they never feed another site's store or the impacts, so
//!   runoff onto a lower roof never runs off it again.
//! - **The draw** (rain_runoff.wesl): one non-indexed draw of [`VERTS_PER_LANE`] vertices a lane,
//!   [`LANES`] lanes along each dripping site's rim near by, fewer farther ([`lanes_at`]), none past
//!   [`DRAW_FAR`]; each lane's drops are closed-form from the site's hash and the clock, with no state
//!   a drop: in each cycle a bead swells at the rim, lets go at a time hashed anew each cycle (an eave
//!   drips at irregular intervals, a few drops a metre falling at once in a storm), falls from rest
//!   under [`GRAVITY`] up to the rain's own fall speed and no faster, and splashes for
//!   [`SPLASH_LIFE`] where it lands. [design: after the play test a drip looks like the rain's own
//!   drop, slightly heavier: the rain's colour model (its shades `DROP_*` against the fog's colour
//!   times rain_streaks.rs `scene_light`, the lamps and the flash), its width rule (the rain's
//!   [`crate::rain_streaks::WIDTH`] to [`DRIP_WIDEN`] times it, never under the upscaler's fewest
//!   pixels, `rain_streaks::min_pixels`, the opacity by the root of the widening share), its opacity
//!   (`rain_streaks::streak_opacity`), and a streak as long as it falls in the rain's
//!   [`crate::rain_streaks::EXPOSURE`] at its own speed, so a round drop near the rim, a short streak
//!   lower down, never longer than the rain's; it leans with the rain ([`drop_drift`]). Before: a
//!   white dash 1.4 units wide at 1.5 times the fog colour in display values, up to seven times the
//!   streak length in a heavy band, carried half the rain's slant.] Among the blended draws, depth
//!   tested against the scene (reverse z), never written; both MSAA variants.
//! - **Off** ([`Frame::advanced`] false: Advanced weather off or `NVF_RAIN_RUNOFF=0`): every site and
//!   store dropped once, then no scan, no step and no draw. Dry (nothing falls and no store over
//!   [`ONSET`]): no site held and no scan. A travel or another worldspace starts dry
//!   ([`PlaceTrack`]); a trip indoors keeps the stores (the cover forgets its squares, so the sites
//!   go and are found again outside). Nothing is saved.
//! - **For the sound** (package 10): [`Runoff::listener`], the nearest dripping site's distance from
//!   the camera, its drip share, whether its roof is metal, and how many drip. For the ground:
//!   [`Runoff::feed_at`], read by rain_ground.rs `update_ground` for each cell it visits while a
//!   site drips ([`update_runoff`] is ordered before it), so the landing cells gain water. The
//!   landing is where the draw puts the splashes: one drift ([`drop_drift`]: the rain's own slant,
//!   `rain_cover::rain_slant`, the streaks' wind velocity over their fall speed, times the height
//!   fallen) from the slant the step took ([`Runoff::slant`]) is packed for the draw and taken for the
//!   feed. Each frame a site takes the most of [`LEANS`] that does not carry its drops into something
//!   ([`settle`], at most three cover lookups and a column read a site): a landing on the receiver
//!   feeds it, one in under a slab over the same floor is drawn and feeds nothing, one onto a wall or
//!   a roof or off a ledge takes a smaller lean (plumb, the way the landing ray found clear, at last).
//! - **Limits** [design]: rims are found only where the cover measured a second level, so a roof's
//!   own edge over a wall (no gap under it), tree branches (not in the static collision the cover
//!   casts against) and rims beyond the second-surface reach drip nothing; a slab must reach back
//!   over two sub-squares' centres (some 32 to 64 units), so an awning shallower than that drips
//!   nothing, and a doorway's lintel in a wall thicker than a sub-square (two columns under it) still
//!   drips; the cover's columns are one ray up a sub-square centre, so a slab with a hole or a grate
//!   between centres can mislead a halving (the open-past-the-rim ray catches a slot, not a hole
//!   inside the slab); only the drift's end is checked, not its way down; a sloped roof drips along
//!   every open side alike; the rain over a site is the camera's local share, not the site's own.
//!
//! Cost a frame [counted, not measured]: up to [`SCAN_PER_FRAME`] sub-squares, each one cover lookup
//! and, under a slab, up to twelve more; at most [`REFINE_RAYS`] physics rays (two candidates), none
//! once every rim about is held or refused; a check of each held site (one lookup) and its lean (at
//! most three lookups and a column read); four store steps of the references and one a held site
//! (two exponentials each); the listener (one pass over the sites); a pack of at most [`MAX_SITES`] x
//! 4 vectors into the camera's uniform (6,336 bytes). GPU: at most [`MAX_LANES`] x
//! [`VERTS_PER_LANE`] = 2,304 vertices (4,608 before), a lamp-table walk each, quads a pixel or two
//! wide. Dry or off: nothing.
//!
//! Test aid `NVF_RAIN_RUNOFF`: `0` off, `log` a line every [`LOG_SECS`] (sites held and dripping, the
//! nearest, the cells examined). Log lines: `rain runoff: dripping at N rims` / `rain runoff: dry`
//! when it starts and stops, `rain runoff: first draw (...)` once.

use crate::fly::FlyCam;
use crate::rain_cover::deep::GAP;
use crate::rain_cover::{RainCover, Surface, Under, FINE, MARGIN, SQUARE, SUB};
use crate::rain_wet::{relax, Place, PlaceTrack};
use crate::sky::SkyState;
use bevy::camera::MainPassResolutionOverride;
use bevy::core_pipeline::core_3d::{Transparent3d, TransparentSortingInfo3d, CORE_3D_DEPTH_FORMAT};
use bevy::ecs::query::ROQueryItem;
use bevy::ecs::system::SystemParamItem;
use bevy::pbr::DistanceFog;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::camera::TemporalJitter;
use bevy::render::extract_component::{ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin};
use bevy::render::render_phase::{AddRenderCommand, DrawFunctions, PhaseItemExtraIndex, RenderCommand, RenderCommandResult, SetItemPipeline, TrackedRenderPass, ViewSortedRenderPhases};
use bevy::render::render_resource::binding_types::{texture_2d, uniform_buffer};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendState, CachedRenderPipelineId, ColorTargetState, ColorWrites, CompareFunction,
    DepthBiasState, DepthStencilState, FragmentState, PipelineCache, RenderPipelineDescriptor, ShaderStages, ShaderType, StencilState, TextureFormat, TextureSampleType, VertexState,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::sync_world::MainEntity;
use bevy::render::view::ExtractedView;
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use nvf_play::phys::cells::Space;
use nvf_play::phys::PhysState;

/// Sites held at most [design: some ten metres of rim on each side of a deck about the camera].
pub const MAX_SITES: usize = 96;
/// Lanes of drops along a near site's rim (rain_runoff.wesl `LANES`), the vertices a lane (a drop's
/// quad and a splash's), and the uniform's vectors a site (rain_runoff.wesl `SITE_VEC4`) [design:
/// two drip points on a sub-square's 32 units of rim, some four a metre, each letting go at hashed
/// times: one to two and a half drops a metre falling at once with every cycle dripping
/// (`falling_per_metre` in the tests); four at first, whose lanes read as a curtain].
pub const LANES: u32 = 2;
pub const VERTS_PER_LANE: u32 = 12;
pub const SITE_VEC4: usize = 4;
/// The uniform's site vectors (rain_runoff.wesl `sites`), and the lanes drawn at most.
pub const SITE_SLOTS: usize = MAX_SITES * SITE_VEC4;
pub const MAX_LANES: u32 = MAX_SITES as u32 * LANES;
/// Sub-squares examined a frame [design: the reach in some 43 frames].
pub const SCAN_PER_FRAME: usize = 64;
/// Squares each way from the camera's the sites are looked for in: the second surfaces' own reach
/// (rain_cover/deep.rs `DEEP_REACH`), past which no slab is measured.
pub const SCAN_REACH: i32 = crate::rain_cover::deep::DEEP_REACH;
/// Sub-squares along each side of the reach, and in it.
pub const SCAN_SIDE: i32 = (2 * SCAN_REACH + 1) * SUB;
pub const SCAN_CELLS: usize = (SCAN_SIDE * SCAN_SIDE) as usize;
/// The least and most a drop falls from a rim to what receives it, units [design: open air under
/// the rim for a person's height (some 1.7 m), under a tall bridge's; 48 at first, a kerb's, which
/// let lintels over openings drip].
pub const MIN_FALL: f32 = 120.0;
pub const MAX_FALL: f32 = 1200.0;
/// The thickest slab (top less underside, units) whose underside's rim drips [design: an awning, a
/// deck, a balcony's floor; thicker is a storey over a passage].
pub const THICK_MOST: f32 = 160.0;
/// How far outside the rim, and under the underside at the rim, the drops leave (units) [design].
pub const EDGE_OUT: f32 = 2.0;
pub const DRIP_HANG: f32 = 1.0;
/// Placing a rim ([`refine`]) [design]: the halvings of a sub-square's side (the rim to within
/// [`FINE`] / 2^4 = 2 units), the open air a rim needs past it ([`FINE`] / 4: a narrower opening is
/// a slot between two slabs), how far in from the rim its underside is measured, how far under the
/// column's underside that ray starts (inside the column's clear height, `deep::GAP`), the most the
/// underside at the rim (and the next column's) may differ from the column's, the most the floor
/// under the slab may stand over where the drops land, and how far over the cover's top and under
/// the column's underside a halving's ray looks for the slab (units).
pub const REFINE_STEPS: u32 = 4;
pub const RIM_CLEAR: f32 = FINE / 4.0;
pub const UNDER_IN: f32 = 4.0;
pub const UNDER_LOOK: f32 = 48.0;
pub const UNDER_STEP: f32 = 24.0;
pub const FLOOR_STEP: f32 = 48.0;
pub const PROBE_RISE: f32 = 32.0;
pub const PROBE_BELOW: f32 = 16.0;
/// How near the true rim a placed one lies at worst (units): half the last halving's span.
#[cfg(test)]
pub const RIM_TOL: f32 = FINE / 32.0;
/// The rays a candidate costs at most (the halvings, the open air past the rim, the underside, the
/// landing), and a frame's at most [design: two candidates a frame, some 120 a second at 60 frames].
pub const RAYS_PER_SITE: usize = REFINE_STEPS as usize + 3;
pub const REFINE_RAYS: usize = 2 * RAYS_PER_SITE;
/// Refused candidates remembered at most (by sub-square, side and the column's underside), and the
/// passes of the scan after which they are tried again (a door, streamed collision) [design].
pub const REFUSED: usize = 256;
pub const REFUSE_PASSES: u32 = 8;
/// A hit nearer a ray's start than this: it began inside something (rain_cover.rs `INSIDE`).
pub const RAY_INSIDE: f32 = 1.0;
/// The rain (intensity times the local share) that fills a store whole [design: the local share
/// runs to 1.6 in a heavy band; a full storm's own rain fills two thirds].
pub const RAIN_MOST: f32 = 1.5;
/// The rim's store over which a site drips at all, at which every lane drips each cycle, and the
/// span over which its drops grow to the largest drip's width (the stream; they drew out into
/// streaks up to seven times longer before the play test) [design].
pub const ONSET: f32 = 0.04;
pub const DRIPS_FULL: f32 = 0.5;
pub const STREAM_FROM: f32 = 0.5;
pub const STREAM_FULL: f32 = 0.9;
/// How much nearer (units) a new site must be than the farthest held to take its place when full
/// [design: no trading of places back and forth].
pub const REPLACE_MARGIN: f32 = 64.0;
/// Distance tiers from the camera (units): [`LANES`] lanes within the first, two within the second,
/// one to [`DRAW_FAR`], none past it; drops fade in from [`NEAR`] [design].
pub const TIER_NEAR: f32 = 600.0;
pub const TIER_MID: f32 = 1100.0;
pub const DRAW_FAR: f32 = 1600.0;
pub const NEAR: f32 = 40.0;
/// Gravity, units a second squared [documented: 9.81 m/s²; about 70 units a metre (the project's
/// scale, docs/design/weather-wind.md)]. A drop from an eave falls short of the rain's speed (900
/// units a second, rain_haze.rs `RAIN_FALL_SPEED`) over any fall under some 590 units; the shader
/// holds it to the rain's speed past that.
pub const GRAVITY: f32 = 9.81 * 70.0;
/// A splash's life where a drop lands, seconds [design].
pub const SPLASH_LIFE: f32 = 0.2;
/// The most a drop is carried across over its fall (units) [design: about 7 m; under it a drop
/// takes the rain's whole lean, the streaks' slant times the height fallen].
pub const DRIFT_MOST: f32 = 480.0;
/// The shares of the rain's lean a site's drops may take, the most first ([`settle`]) [design].
pub const LEANS: [f32; 3] = [1.0, 0.5, 0.0];
/// The drops' clock wraps at this many seconds [design: a drop jumps once in some 68 minutes].
pub const CLOCK_WRAP: f64 = 4096.0;
/// The widest drip against the rain's middling drop (rain_streaks.rs `WIDTH`; the shader's drips run
/// from rain_runoff.wesl `DRIP_SMALL` of this, the rain's own width, to all of it) [design: a drip
/// is a larger drop, slightly heavier only; 1.4 units at first, over three times the rain's].
pub const DRIP_WIDEN: f32 = 1.5;
/// A splash's size (units) [design: 5 at first, a bright crown beside the rain's].
pub const SPLASH_SIZE: f32 = 3.0;
/// A lightning flash's light on the drops (rain_streaks.rs `FLASH_GAIN`).
pub const FLASH_GAIN: f32 = 0.4;
/// The sort distance: between the streaks' and the splashes' [design].
pub const SORT_DISTANCE: f32 = 700.0;
/// The puddle feed: how far (units, up or down) the drops' landing height may lie from the
/// receiving surface's top and still feed it (rain_ground.rs `LAYER_NEAR`: the map's own surface,
/// never a deck over it or a floor under it), and the drips' share of the feed [design].
pub const FEED_LEVEL: f32 = 16.0;
pub const FEED_GAIN: f32 = 0.5;
/// The kind of a site's roof in the uniform (rain_runoff.wesl `KIND_*`): hard (and not told),
/// metal, soft.
pub const KIND_HARD: f32 = 0.0;
pub const KIND_METAL: f32 = 1.0;
pub const KIND_SOFT: f32 = 2.0;
/// Seconds between the aid's log lines.
pub const LOG_SECS: f32 = 2.0;

/// The surfaces in [`Surface::code`] order: the reference stores' classes.
const SURFACES: [Surface; 4] = [Surface::Unknown, Surface::Absorbent, Surface::Hard, Surface::Metal];
/// A sub-square's four sides (game x, y).
const SIDES: [Vec2; 4] = [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y];

/// The test aid `NVF_RAIN_RUNOFF`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aid {
    Plain,
    Off,
    Log,
}

pub fn parse_aid(value: Option<&str>) -> Aid {
    match value.map(str::trim) {
        Some("0" | "off") => Aid::Off,
        Some("log") => Aid::Log,
        _ => Aid::Plain,
    }
}

static AID: std::sync::LazyLock<Aid> = std::sync::LazyLock::new(|| parse_aid(std::env::var("NVF_RAIN_RUNOFF").ok().as_deref()));

/// Seconds for a roof's film to come within 1/e of the rain's level, and for the rim's store to
/// follow the film, by what the roof is made of [design: metal sheds fast and holds little; soil,
/// cloth and thatch soak first and give slowly; the two always differ, which the closed form needs].
pub fn times(surface: Surface) -> (f32, f32) {
    match surface {
        Surface::Metal => (3.0, 10.0),
        Surface::Absorbent => (20.0, 45.0),
        Surface::Hard | Surface::Unknown => (8.0, 25.0),
    }
}

/// A roof's kind in the uniform.
pub fn kind_code(surface: Surface) -> f32 {
    match surface {
        Surface::Metal => KIND_METAL,
        Surface::Absorbent => KIND_SOFT,
        Surface::Hard | Surface::Unknown => KIND_HARD,
    }
}

/// A site's water (module notes): the roof's film and the rim's store, 0..1 of a store filled by
/// [`RAIN_MOST`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Store {
    pub film: f32,
    pub edge: f32,
}

impl Store {
    pub const DRY: Store = Store { film: 0.0, edge: 0.0 };

    /// `dt` seconds on with `rain` (intensity times the local share) held, the film and the rim
    /// following in series with the class's `times` (film, rim): `F' = (r − F)/a`,
    /// `S' = (F − S)/b`, solved exactly over the step (`r` = rain / [`RAIN_MOST`]). No time, or a
    /// time not finite: as it was.
    pub fn step(self, rain: f32, (wet, gather): (f32, f32), dt: f32) -> Store {
        let usable = dt.is_finite() && dt > 0.0 && wet.is_finite() && wet > 0.0 && gather.is_finite() && gather > 0.0;
        if !usable {
            return self;
        }
        let unit = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        let r = if rain.is_finite() { (rain / RAIN_MOST).clamp(0.0, 1.0) } else { 0.0 };
        let (f0, s0) = (unit(self.film), unit(self.edge));
        let (film, _) = relax(f0, r / wet, (1.0 - r) / wet, dt);
        // The rim's store driven by the film's own exponential over the step: S = r + c1 e^(−t/a)
        // + (S0 − r − c1) e^(−t/b), c1 = (F0 − r) a / (a − b).
        let a = f64::from(wet);
        let b = f64::from(gather);
        let b = if (b - a).abs() < 1.0e-3 { a + 1.0e-3 } else { b };
        let (t, r64) = (f64::from(dt), f64::from(r));
        let c1 = (f64::from(f0) - r64) * a / (a - b);
        let edge = r64 + c1 * (-t / a).exp() + (f64::from(s0) - r64 - c1) * (-t / b).exp();
        Store { film, edge: if edge.is_finite() { edge.clamp(0.0, 1.0) as f32 } else { 0.0 } }
    }

    /// The share of a lane's cycles that drip (0..1): none at or under [`ONSET`], every one from
    /// [`DRIPS_FULL`].
    pub fn drips(&self) -> f32 {
        let d = (self.edge - ONSET) / (DRIPS_FULL - ONSET);
        if d.is_finite() {
            d.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// How far its drops grow towards the largest drip (0..1): a heavy band's.
    pub fn stream(&self) -> f32 {
        let s = (self.edge - STREAM_FROM) / (STREAM_FULL - STREAM_FROM);
        if s.is_finite() {
            s.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// A rim the cover suggests ([`examine`]), before the rays place it ([`refine`]); game space.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Candidate {
    /// The column's middle (x, y) and the way out over the rim (unit).
    centre: Vec2,
    out: Vec2,
    /// The column's measured underside and floor, and the cover's top over it (z).
    under: f32,
    floor: f32,
    top: f32,
    /// What the roof over it is made of.
    surface: Surface,
}

/// A rim placed by [`refine`] (game space).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Edge {
    /// Where the drops leave: the rim's middle as the rays placed it, [`EDGE_OUT`] outside it,
    /// [`DRIP_HANG`] under the underside measured there.
    emit: Vec3,
    /// Along the rim (unit, game x, y).
    along: Vec2,
    /// The first surface straight under `emit`: where the drops stop (z).
    land: f32,
    /// What the roof over it is made of.
    surface: Surface,
    /// The column's underside it was placed under (z): the site stands while the cover holds it
    /// ([`still`]).
    under: f32,
}

/// What [`refine`] made of a candidate.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Refined {
    Placed(Edge),
    /// No rim to drip from (module notes): remembered for some passes.
    Refused,
    /// A ray could not be cast (physics busy, a cell not loaded): tried again on a later pass.
    Unknown,
}

/// A refused candidate: its sub-square, side and the column's underside (bits).
type Refusal = ((i32, i32), u8, u32);

/// A held drip site (module notes).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Site {
    /// Its sub-square on the world's lattice of [`FINE`] steps (game x, y), and which side
    /// (index into [`SIDES`]).
    fine: (i32, i32),
    side: u8,
    edge: Edge,
    store: Store,
    /// Where its drops land now (game x, y: the rim's middle carried by [`drop_drift`] under this
    /// frame's slant, as the draw puts them), while the cover's known top there is the receiver
    /// they fall to (within [`FEED_LEVEL`] of [`Edge::land`]); `None` when the drift carries them
    /// over something else (a roof, the slab's own top, nothing known). Kept by [`Runoff::step`].
    drop: Option<Vec2>,
    /// The share of the rain's lean its drops take this frame (one of [`LEANS`], [`settle`]).
    lean: f32,
}

/// The middle of sub-square `fine` (game x, y).
fn fine_centre(fine: (i32, i32)) -> Vec2 {
    Vec2::new((fine.0 as f32 + 0.5) * FINE, (fine.1 as f32 + 0.5) * FINE)
}

/// The cover square holding game `eye`; `None` for a place not finite or out of range.
fn square_of(eye: Vec3) -> Option<(i32, i32)> {
    let c = (eye.truncate() / SQUARE).floor();
    let range = -1.0e8..1.0e8;
    (c.is_finite() && range.contains(&c.x) && range.contains(&c.y)).then_some((c.x as i32, c.y as i32))
}

/// The candidate rims of sub-square `fine`, one a side (module notes): from the cover's measured
/// slab over it towards a known top well under it, the slab reaching back over the next sub-square.
fn examine(cover: &RainCover, fine: (i32, i32)) -> [Option<Candidate>; 4] {
    let mut out = [None; 4];
    let p = fine_centre(fine);
    let Some(Under::Gap { under, floor, .. }) = cover.under(p.x, p.y) else { return out };
    let Some(top) = cover.height(p.x, p.y) else { return out };
    if !under.is_finite() || !floor.is_finite() || top - under > THICK_MOST {
        return out;
    }
    let surface = cover.surface(p.x, p.y);
    for (side, d) in SIDES.into_iter().enumerate() {
        let q = p + d * FINE;
        // Still under the slab (measured so): no rim this way.
        if matches!(cover.under(q.x, q.y), Some(Under::Gap { .. })) {
            continue;
        }
        // Open beside it at the slab's height: its known top a second level's clear height or more
        // under the underside (the landing ray decides the fall).
        let Some(beside) = cover.height(q.x, q.y) else { continue };
        if !(GAP..=MAX_FALL + DRIP_HANG).contains(&(under - beside)) {
            continue;
        }
        // An overhang reaches back from its rim: the slab is over the next sub-square too, at about
        // the same underside. A lintel or a ruined wall's top over an opening is one column thick.
        let b = p - d * FINE;
        let reaches_back = matches!(cover.under(b.x, b.y), Some(Under::Gap { under: back, .. }) if (back - under).abs() <= UNDER_STEP);
        if !reaches_back {
            continue;
        }
        out[side] = Some(Candidate { centre: p, out: d, under, floor, top, surface });
    }
    out
}

/// One ray from `from` to `to` (game space) by `cast`, counted in `rays` when cast: `Some(Some(z))`
/// the height of its first hit, `Some(None)` nothing met, `None` no ray cast.
fn probe(cast: &mut impl FnMut(Vec3, Vec3) -> Option<Option<f32>>, rays: &mut usize, from: Vec3, to: Vec3) -> Option<Option<f32>> {
    let hit = cast(from, to);
    if hit.is_some() {
        *rays += 1;
    }
    hit
}

/// Candidate `c` placed by rays (module notes, "Placing the rim"): at most [`RAYS_PER_SITE`],
/// counted in `rays`.
fn refine(c: &Candidate, cast: &mut impl FnMut(Vec3, Vec3) -> Option<Option<f32>>, rays: &mut usize) -> Refined {
    let at = |t: f32| c.centre + c.out * t;
    // The slab over the place `t` out from the column's middle: a ray down from over its top to
    // just under its underside meets something.
    let (high, low) = (c.top + PROBE_RISE, c.under - PROBE_BELOW);
    let (mut inside, mut outside) = (0.0_f32, FINE);
    for _ in 0..REFINE_STEPS {
        let mid = 0.5 * (inside + outside);
        let p = at(mid);
        match probe(cast, rays, p.extend(high), p.extend(low)) {
            None => return Refined::Unknown,
            Some(Some(_)) => inside = mid,
            Some(None) => outside = mid,
        }
    }
    let rim = 0.5 * (inside + outside);
    // Open air past the rim, not a slot between two slabs.
    let p = at(rim + RIM_CLEAR);
    match probe(cast, rays, p.extend(high), p.extend(low)) {
        None => return Refined::Unknown,
        Some(Some(_)) => return Refined::Refused,
        Some(None) => {}
    }
    // The underside just inside the rim, about the column's.
    let p = at(rim - UNDER_IN);
    let underside = match probe(cast, rays, p.extend(c.under - UNDER_LOOK), p.extend(c.top + MARGIN)) {
        None => return Refined::Unknown,
        Some(None) => return Refined::Refused,
        Some(Some(h)) => h,
    };
    if (underside - c.under).abs() > UNDER_STEP {
        return Refined::Refused;
    }
    // The first surface straight under where the drops leave: where they stop.
    let from = underside - DRIP_HANG;
    let emit = at(rim + EDGE_OUT);
    let land = match probe(cast, rays, emit.extend(from), emit.extend(from - MAX_FALL - 1.0)) {
        None => return Refined::Unknown,
        Some(None) => return Refined::Refused,
        Some(Some(h)) => h,
    };
    // A person's height of open air under the rim, and the space under the slab reaching down to
    // about the landing (not a window's lintel over its sill).
    if !(MIN_FALL..=MAX_FALL).contains(&(from - land)) || c.floor - land > FLOOR_STEP {
        return Refined::Refused;
    }
    Refined::Placed(Edge { emit: emit.extend(from), along: c.out.perp(), land, surface: c.surface, under: c.under })
}

/// What the sound reads (module notes): the nearest dripping site's distance from the camera
/// (units, infinite with none), its drip share (0..1), whether its roof is metal, and how many drip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drips {
    pub nearest: f32,
    pub strength: f32,
    pub metal: bool,
    pub dripping: usize,
}

impl Drips {
    pub const NONE: Drips = Drips { nearest: f32::INFINITY, strength: 0.0, metal: false, dripping: 0 };
}

/// One frame's input to [`Runoff::step`].
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Advanced weather on and the aid not off.
    pub advanced: bool,
    /// Where the player is (`None`: no physics yet).
    pub place: Option<Place>,
    /// The rain reaching the roofs: intensity (rain only) times the local share; 0 indoors.
    pub rain: f32,
    /// The camera (game space).
    pub eye: Option<Vec3>,
    /// Seconds on (a wait's skipped seconds in it).
    pub dt: f32,
    /// The rain's slant (Bevy x, z per unit of fall, `rain_cover::rain_slant`): the drops' drift,
    /// the same for the draw ([`Runoff::pack`]) and the feed ([`Runoff::feed_at`]).
    pub slant: Vec2,
}

/// The runoff sites and their water (module notes); the one owner of both.
#[derive(Resource, Debug, Clone)]
pub struct Runoff {
    /// For the sound: the dripping near the camera this frame.
    pub listener: Drips,
    sites: Vec<Site>,
    /// A store of each roof class that saw the same rain all along: a new site starts from it.
    refs: [Store; 4],
    cursor: usize,
    place: PlaceTrack,
    /// The rain's slant of the last step ([`Frame::slant`], 0 when it was no number): the draw packs
    /// with it ([`Runoff::slant`]) so drawn and fed landings agree.
    slant: Vec2,
    /// Candidates [`refine`] refused, a ring ([`REFUSED`]); the next slot, how many are held, and
    /// the scan's passes since they were last forgotten ([`REFUSE_PASSES`]).
    refused: [Option<Refusal>; REFUSED],
    refused_next: usize,
    refusals: usize,
    passes: u32,
}

impl Default for Runoff {
    fn default() -> Self {
        Runoff {
            listener: Drips::NONE,
            sites: Vec::with_capacity(MAX_SITES),
            refs: [Store::DRY; 4],
            cursor: 0,
            place: PlaceTrack::default(),
            slant: Vec2::ZERO,
            refused: [None; REFUSED],
            refused_next: 0,
            refusals: 0,
            passes: 0,
        }
    }
}

impl Runoff {
    /// The rain's slant the last step took (Bevy x, z per unit of fall): [`follow_camera`] packs
    /// the draw with it, so the splashes stand where [`Runoff::feed_at`] feeds.
    pub fn slant(&self) -> Vec2 {
        self.slant
    }

    /// The sites held now.
    pub fn held(&self) -> usize {
        self.sites.len()
    }

    /// Nothing held, every store dry, no refusal remembered.
    pub fn is_clear(&self) -> bool {
        self.sites.is_empty() && self.refs == [Store::DRY; 4] && self.listener == Drips::NONE && self.refusals == 0
    }

    /// Every site and refusal gone and every store dry (a travel, another world).
    fn reset(&mut self) {
        self.sites.clear();
        self.refs = [Store::DRY; 4];
        self.cursor = 0;
        self.listener = Drips::NONE;
        self.forget_refusals();
    }

    fn forget_refusals(&mut self) {
        if self.refusals > 0 {
            self.refused = [None; REFUSED];
            self.refusals = 0;
        }
        self.refused_next = 0;
        self.passes = 0;
    }

    /// Whether `fine`'s side `side` under a column's underside `under` was refused lately.
    fn was_refused(&self, fine: (i32, i32), side: u8, under: f32) -> bool {
        let key = Some((fine, side, under.to_bits()));
        self.refusals > 0 && self.refused.iter().any(|r| *r == key)
    }

    fn refuse(&mut self, fine: (i32, i32), side: u8, under: f32) {
        self.refused[self.refused_next] = Some((fine, side, under.to_bits()));
        self.refused_next = (self.refused_next + 1) % REFUSED;
        self.refusals = (self.refusals + 1).min(REFUSED);
    }

    /// Whether a site at game `at` (x, y) would be held: room, or nearer than the farthest held by
    /// [`REPLACE_MARGIN`].
    fn room_for(&self, at: Vec2, eye: Vec3) -> bool {
        if self.sites.len() < MAX_SITES {
            return true;
        }
        let far = self.sites.iter().map(|s| s.edge.emit.truncate().distance(eye.truncate())).fold(0.0_f32, f32::max);
        at.distance(eye.truncate()) + REPLACE_MARGIN < far
    }

    /// Everything forgotten (Advanced weather off); nothing done when nothing is held.
    pub fn clear(&mut self) {
        if !self.is_clear() {
            self.reset();
        }
        self.place = PlaceTrack::default();
    }

    /// One frame (module notes): the stores stepped, stale sites dropped, up to [`SCAN_PER_FRAME`]
    /// sub-squares examined about the camera while anything is wet and their new rims placed with
    /// `cast` (a segment's start and end, game space, to `Some` of its first hit's height or of
    /// nothing met, `None` when no ray can be cast), each site's lean and landing, the listener's
    /// summary. The sub-squares examined and the rays cast.
    pub fn step(&mut self, cover: Option<&RainCover>, f: Frame, cast: impl FnMut(Vec3, Vec3) -> Option<Option<f32>>) -> (usize, usize) {
        if !f.advanced {
            self.clear();
            return (0, 0);
        }
        if f.place.is_some_and(|p| self.place.moved(p)) {
            info!("rain runoff: reset (another world or a travel)");
            self.reset();
        }
        let rain = if f.rain.is_finite() { f.rain.max(0.0) } else { 0.0 };
        self.slant = if f.slant.is_finite() { f.slant } else { Vec2::ZERO };
        for (store, surface) in self.refs.iter_mut().zip(SURFACES) {
            *store = store.step(rain, times(surface), f.dt);
        }
        for s in &mut self.sites {
            s.store = s.store.step(rain, times(s.edge.surface), f.dt);
        }
        let (Some(cover), Some(eye), Some(centre)) = (cover, f.eye.filter(|e| e.is_finite()), f.eye.and_then(square_of)) else {
            self.sites.clear();
            self.listener = Drips::NONE;
            return (0, 0);
        };
        self.sites.retain(|s| still(cover, s, centre));
        let wet = rain > 0.0 || self.refs.iter().any(|r| r.edge > ONSET) || self.sites.iter().any(|s| s.store.edge > ONSET);
        let scanned = if wet {
            self.scan(cover, eye, centre, cast)
        } else {
            self.sites.clear();
            (0, 0)
        };
        // How far each site's drops lean under this frame's slant and where they land, checked
        // against the cover there: at most three lookups and a column read a site.
        let slant = self.slant;
        for s in &mut self.sites {
            (s.lean, s.drop) = settle(cover, &s.edge, slant);
        }
        self.listener = self.listen(eye);
        scanned
    }

    /// Up to [`SCAN_PER_FRAME`] sub-squares from the cursor over the reach about square `centre`,
    /// their new candidates placed with `cast` within [`REFINE_RAYS`] (the cursor waits at a
    /// sub-square whose candidates want more rays than are left); the sub-squares examined and the
    /// rays cast.
    fn scan(&mut self, cover: &RainCover, eye: Vec3, centre: (i32, i32), mut cast: impl FnMut(Vec3, Vec3) -> Option<Option<f32>>) -> (usize, usize) {
        let lo = ((centre.0 - SCAN_REACH) * SUB, (centre.1 - SCAN_REACH) * SUB);
        let side = SCAN_SIDE as usize;
        let mut rays = 0;
        let mut examined = 0;
        'cells: while examined < SCAN_PER_FRAME {
            let i = (self.cursor + examined) % SCAN_CELLS;
            let fine = (lo.0 + (i % side) as i32, lo.1 + (i / side) as i32);
            for (n, candidate) in examine(cover, fine).into_iter().enumerate() {
                let n = n as u8;
                let held = self.sites.iter().position(|s| s.fine == fine && s.side == n);
                match (held, candidate) {
                    // Held: its placed rim kept; its water too while its roof's class stays.
                    (Some(h), Some(c)) => {
                        let fresh = self.refs[c.surface.code() as usize];
                        let s = &mut self.sites[h];
                        if s.edge.surface != c.surface {
                            s.store = fresh;
                            s.edge.surface = c.surface;
                        }
                    }
                    (Some(h), None) => {
                        self.sites.swap_remove(h);
                    }
                    (None, Some(c)) => {
                        if !self.room_for(c.centre + c.out * (0.5 * FINE), eye) || self.was_refused(fine, n, c.under) {
                            continue;
                        }
                        if rays + RAYS_PER_SITE > REFINE_RAYS {
                            break 'cells;
                        }
                        match refine(&c, &mut cast, &mut rays) {
                            Refined::Placed(e) => self.take(fine, n, e, eye),
                            Refined::Refused => self.refuse(fine, n, c.under),
                            Refined::Unknown => {}
                        }
                    }
                    (None, None) => {}
                }
            }
            examined += 1;
        }
        if self.cursor + examined >= SCAN_CELLS {
            self.passes += 1;
            if self.passes >= REFUSE_PASSES {
                self.forget_refusals();
            }
        }
        self.cursor = (self.cursor + examined) % SCAN_CELLS;
        (examined, rays)
    }

    /// A placed rim held as a site of `fine`'s side `side` (from its class's reference store) while
    /// there is room, else in place of the farthest when nearer by [`REPLACE_MARGIN`].
    fn take(&mut self, fine: (i32, i32), side: u8, e: Edge, eye: Vec3) {
        let site = Site { fine, side, edge: e, store: self.refs[e.surface.code() as usize], drop: None, lean: 0.0 };
        if self.sites.len() < MAX_SITES {
            self.sites.push(site);
            return;
        }
        let away = |s: &Site| s.edge.emit.truncate().distance(eye.truncate());
        let far = self.sites.iter().enumerate().map(|(n, s)| (n, away(s))).max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((n, d)) = far {
            if away(&site) + REPLACE_MARGIN < d {
                self.sites[n] = site;
            }
        }
    }

    /// The nearest dripping site (its landing place) to game `eye`, and how many drip.
    fn listen(&self, eye: Vec3) -> Drips {
        let mut out = Drips::NONE;
        for s in &self.sites {
            let p = s.store.drips();
            if p <= 0.0 {
                continue;
            }
            out.dripping += 1;
            let d = s.edge.emit.truncate().extend(s.edge.land).distance(eye);
            if d < out.nearest {
                out = Drips { nearest: d, strength: p, metal: s.edge.surface == Surface::Metal, dripping: out.dripping };
            }
        }
        out
    }

    /// The water the drips bring to the square of half-side `half` about game place `at` (x, y)
    /// whose top is at game height `level`, 0..1: the drip share of every site whose drops land
    /// in that square (where the draw puts their splash: the rim carried by the wind's drift,
    /// `Site::drop`, checked against the cover's top there) at that height (within
    /// [`FEED_LEVEL`]: the lower receiver the drops fall to, never the slab they leave), times
    /// [`FEED_GAIN`]. rain_ground.rs adds it to a cell's rain (`update_ground`, its `Arrival`).
    pub fn feed_at(&self, at: Vec2, half: f32, level: f32) -> f32 {
        if !at.is_finite() || !half.is_finite() || half <= 0.0 || !level.is_finite() {
            return 0.0;
        }
        let sum: f32 = self
            .sites
            .iter()
            .filter(|s| {
                s.drop.is_some_and(|l| {
                    let d = (l - at).abs();
                    d.x <= half && d.y <= half
                }) && (s.edge.land - level).abs() <= FEED_LEVEL
            })
            .map(|s| s.store.drips() * FEED_GAIN)
            .sum();
        sum.min(1.0)
    }

    /// The dripping sites near Bevy `cam` into `out` as rain_runoff.wesl reads them, the rain's
    /// `slant` (Bevy x, z per unit of fall; [`Runoff::slant`] in the game, so the drift is the
    /// feed's, [`drop_drift`]) carrying their drops; the sites written (module notes,
    /// [`RainRunoff::sites`]).
    pub fn pack(&self, cam: Vec3, slant: Vec2, out: &mut [Vec4; SITE_SLOTS]) -> usize {
        let mut n = 0;
        for s in &self.sites {
            if n >= MAX_SITES {
                break;
            }
            let p = s.store.drips();
            if p <= 0.0 {
                continue;
            }
            let e = s.edge;
            let emit = to_bevy(e.emit);
            let lanes = lanes_at(emit.distance(cam));
            if lanes == 0 {
                continue;
            }
            let fall = (e.emit.z - e.land).max(1.0);
            let drift = drop_drift(slant, fall) * s.lean;
            // Half the rim's length, its lanes a little in from its ends; game (x, y) is Bevy (x, −z).
            let along = Vec2::new(e.along.x, -e.along.y) * (0.45 * FINE);
            let base = n * SITE_VEC4;
            out[base] = emit.extend(fall);
            out[base + 1] = Vec4::new(drift.x, drift.y, along.x, along.y);
            out[base + 2] = Vec4::new(p, s.store.stream(), lanes as f32, site_seed(s.fine, s.side) as f32);
            out[base + 3] = Vec4::new(kind_code(e.surface), 0.0, 0.0, 0.0);
            n += 1;
        }
        n
    }

    #[cfg(test)]
    fn sites(&self) -> &[Site] {
        &self.sites
    }
}

/// Whether a held site still stands: within the reach of square `centre`, and the cover still
/// holds the same slab over its sub-square (within [`MARGIN`]).
fn still(cover: &RainCover, s: &Site, centre: (i32, i32)) -> bool {
    let at = (s.fine.0.div_euclid(SUB), s.fine.1.div_euclid(SUB));
    if (at.0 - centre.0).abs().max((at.1 - centre.1).abs()) > SCAN_REACH {
        return false;
    }
    let p = fine_centre(s.fine);
    matches!(cover.under(p.x, p.y), Some(Under::Gap { under, .. }) if (under - s.edge.under).abs() <= MARGIN)
}

/// How far a drop falling `fall` units is carried by the rain's `slant` (Bevy x, z per unit of
/// fall, the streaks' own: `rain_cover::rain_slant`): the slant times the fall, so a drop leans as
/// the rain does, at most [`DRIFT_MOST`], none for a slant or fall that is no number (a fall under 1
/// counts as 1). Bevy x, z. The one calculation of the drift: packed for the draw ([`Runoff::pack`],
/// rain_runoff.wesl's `drift`, a drop at `top + drift` times the share fallen, its splash at
/// `top + drift` less the fall) and taken for the feed ([`landing`]), both times the site's lean.
/// [design: the rain's lean whole, as the play test asked; a drop let go from rest would take some
/// fraction of a second to pick up the wind's speed, which is left out.]
pub fn drop_drift(slant: Vec2, fall: f32) -> Vec2 {
    let fall = fall.max(1.0);
    let drift = (slant * fall).clamp_length_max(DRIFT_MOST);
    if drift.is_finite() {
        drift
    } else {
        Vec2::ZERO
    }
}

/// Where the drops of rim `e` land under the rain's `slant` (Bevy x, z per unit of fall) taking
/// `lean` of it, game x, y: the rim's middle carried by [`drop_drift`] (game y is Bevy −z), as the
/// draw puts its splash. The lanes spread along the rim by up to 0.45 of a sub-square either side of
/// it (module notes).
fn landing(e: &Edge, slant: Vec2, lean: f32) -> Vec2 {
    let d = drop_drift(slant, e.emit.z - e.land) * lean;
    Vec2::new(e.emit.x + d.x, e.emit.y - d.y)
}

/// The lean rim `e`'s drops take under `slant` and where they feed (module notes): the most of
/// [`LEANS`] whose landing is the receiver (within [`FEED_LEVEL`] of the landing height: fed there),
/// open air under a slab over the same floor, or nothing known (drawn, feeding nothing); none
/// (plumb, the way the landing ray found clear) when every lean carries them into something (a wall,
/// a roof, off a ledge).
fn settle(cover: &RainCover, e: &Edge, slant: Vec2) -> (f32, Option<Vec2>) {
    for lean in LEANS {
        let at = landing(e, slant, lean);
        let Some(top) = cover.height(at.x, at.y) else { return (lean, None) };
        if (top - e.land).abs() <= FEED_LEVEL {
            return (lean, Some(at));
        }
        let under_a_slab = top > e.land
            && matches!(cover.under(at.x, at.y), Some(Under::Gap { under, floor, .. }) if under >= e.emit.z - MARGIN && (floor - e.land).abs() <= FEED_LEVEL);
        if under_a_slab || lean <= 0.0 {
            return (lean, None);
        }
    }
    (0.0, None)
}

/// Game space to Bevy.
fn to_bevy(g: Vec3) -> Vec3 {
    Vec3::new(g.x, g.z, -g.y)
}

/// The lanes a site `d` units from the camera draws (module notes).
pub fn lanes_at(d: f32) -> u32 {
    if !d.is_finite() || d > DRAW_FAR {
        0
    } else if d > TIER_MID {
        1
    } else if d > TIER_NEAR {
        2
    } else {
        LANES
    }
}

/// An integer hash: PCG [documented: Jarzynski and Olano 2020, "Hash Functions for GPU Rendering",
/// JCGT 9(3)] (rain_runoff.wesl `ro_hash`).
fn hash(n: u32) -> u32 {
    let state = n.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

/// A site's seed: fixed by its place in the world, within 24 bits so a float carries it exactly.
pub fn site_seed(fine: (i32, i32), side: u8) -> u32 {
    hash(fine.0 as u32 ^ hash(fine.1 as u32 ^ hash(u32::from(side).wrapping_add(0x9e37_79b9)))) & 0x00ff_ffff
}

/// The drops' clock moved on by `dt` seconds, wrapped at [`CLOCK_WRAP`]; no step for a time not
/// finite or not forward.
pub fn advance_clock(clock: f64, dt: f64) -> f64 {
    let clock = if clock.is_finite() { clock } else { 0.0 };
    if !dt.is_finite() || dt <= 0.0 {
        return clock;
    }
    (clock + dt).rem_euclid(CLOCK_WRAP)
}

/// The drips on a camera, kept up to date by [`follow_camera`] (rain_runoff.wesl `Runoff`, the same
/// fields in the same order).
#[derive(Component, ExtractComponent, Clone, Copy, ShaderType)]
#[extract_app(bevy::render::RenderApp)]
pub struct RainRunoff {
    /// Clip space from world offsets about the camera: the view's (jittered) projection and its
    /// rotation, no translation (the render world's, [`fit_view`]).
    pub clip_from_local: Mat4,
    /// xyz: the camera's place; w: the lanes drawn (sites x [`LANES`]).
    pub origin: Vec4,
    /// x: the clock ([`advance_clock`]); y: [`GRAVITY`]; z: [`SPLASH_LIFE`]; w: the rain's fall speed
    /// (units a second, rain_streaks.rs `storm_fall_speed`): the fastest a drip falls.
    pub clock: Vec4,
    /// x: the rain's opacity (rain_streaks.rs `streak_opacity`); y: the widest drip (rain_streaks.rs
    /// `WIDTH` times [`DRIP_WIDEN`]); z: the fewest main-pass pixels wide (rain_streaks.rs
    /// `min_pixels`, the render world's, [`fit_view`]); w: [`SPLASH_SIZE`].
    pub look: Vec4,
    /// x: [`DRAW_FAR`]; y: [`NEAR`]; z: the projection's y scale (render world); w: the fog colour's
    /// share in a drop's light (rain_streaks.rs `scene_light`).
    pub near: Vec4,
    /// xy: the main pass's origin in the target (pixels); zw: its size (render world).
    pub viewport: Vec4,
    /// rgb: the fog colour (linear); w: 1 to blend in display values.
    pub colour: Vec4,
    /// rgb: the flash times [`FLASH_GAIN`] (linear); w: the rain's exposure (seconds,
    /// rain_streaks.rs `EXPOSURE`): a drip's streak is as long as it falls in it.
    pub flash: Vec4,
    /// The game's fog: near, far, power, strength.
    pub fog: Vec4,
    /// [`SITE_VEC4`] a site ([`Runoff::pack`]): xyz where its drops leave (Bevy), w their fall
    /// (units); xy their drift at the landing (Bevy x, z), zw half its rim (Bevy x, z); x the drip
    /// share, y the stream, z its lanes, w its seed; x its roof's kind ([`kind_code`]).
    pub sites: [Vec4; SITE_SLOTS],
}

impl Default for RainRunoff {
    fn default() -> Self {
        RainRunoff {
            clip_from_local: Mat4::IDENTITY,
            origin: Vec4::ZERO,
            clock: Vec4::ZERO,
            look: Vec4::ZERO,
            near: Vec4::ZERO,
            viewport: Vec4::new(0.0, 0.0, 1.0, 1.0),
            colour: Vec4::ZERO,
            flash: Vec4::ZERO,
            fog: Vec4::ZERO,
            sites: [Vec4::ZERO; SITE_SLOTS],
        }
    }
}

impl RainRunoff {
    /// The lanes drawn.
    pub fn count(&self) -> u32 {
        if self.origin.w.is_finite() && self.origin.w >= 1.0 {
            (self.origin.w as u32).min(MAX_LANES)
        } else {
            0
        }
    }
}

pub struct RainRunoffPlugin;

impl Plugin for RainRunoffPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "rain_runoff.wesl");
        app.init_resource::<Runoff>().add_plugins((ExtractComponentPlugin::<RainRunoff>::default(), UniformComponentPlugin::<RainRunoff>::default())).add_systems(
            PostUpdate,
            // After the rain field: the local share read is this frame's; the cover is Update's.
            // The stores before the ground's map, which takes their drips (rain_ground.rs
            // `update_ground` reads `Runoff::feed_at`); the ground orders after nothing of ours.
            (attach, update_runoff.before(crate::rain_ground::update_ground), follow_camera)
                .chain()
                .after(bevy::camera::CameraUpdateSystems)
                .after(bevy::transform::TransformSystems::Propagate)
                .after(crate::rain_haze::follow_weather),
        );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app.add_render_command::<Transparent3d, DrawRunoff>().add_systems(RenderStartup, init_pipelines).add_systems(
            Render,
            (
                fit_view.in_set(RenderSystems::PrepareViews).after(crate::upscaler::prep::prepare),
                queue_runoff.in_set(RenderSystems::Queue),
                prepare_bind_groups.in_set(RenderSystems::PrepareBindGroups),
            ),
        );
    }
}

/// The drips go on the camera that has the near rain (graphics.rs puts it there with Advanced
/// weather) and come off with it.
#[allow(clippy::type_complexity)]
fn attach(
    mut commands: Commands,
    add: Query<Entity, (With<crate::rain_streaks::RainStreaks>, Without<RainRunoff>)>,
    gone: Query<Entity, (With<RainRunoff>, Without<crate::rain_streaks::RainStreaks>)>,
) {
    for e in &add {
        commands.entity(e).insert(RainRunoff::default());
    }
    for e in &gone {
        commands.entity(e).remove::<RainRunoff>();
    }
}

/// What [`update_runoff`] keeps between frames.
#[derive(Default)]
pub(crate) struct Track {
    /// The game clock last read (a wait's skipped time).
    clock: Option<(Option<u64>, f64)>,
    /// Whether it dripped when last told.
    told: Option<bool>,
    /// Seconds since the aid's last line.
    logged: f32,
}

/// Each frame: the rain on the roofs into the stores, the sites kept and found (module notes); a log
/// line when the dripping starts and stops, and the aid's.
#[allow(clippy::type_complexity)]
pub(crate) fn update_runoff(
    mut runoff: ResMut<Runoff>,
    (cover, sky, local, mut phys): (Option<Res<RainCover>>, Option<Res<SkyState>>, Option<Res<crate::rain_haze::LocalRain>>, Option<ResMut<PhysState>>),
    camera: Query<&GlobalTransform, With<FlyCam>>,
    (time, wind): (Res<Time<Virtual>>, Option<Res<crate::wind_field::WindState>>),
    mut track: Local<Track>,
) {
    let advanced = crate::wind_field::advanced() && *AID != Aid::Off;
    if !advanced {
        track.clock = None;
        track.told = None;
        if !runoff.is_clear() {
            runoff.clear();
            info!("rain runoff: off");
        }
        return;
    }
    let sky = sky.as_deref();
    let skipped = sky.map_or(0.0, |s| {
        let now = (s.clock_source(), s.clock_hours());
        let secs = crate::rain_wet::skipped_secs(track.clock, now, time.delta_secs());
        track.clock = Some(now);
        secs
    });
    let place = phys.as_deref().map(|p| Place { outdoors: matches!(p.space, Space::Exterior), worldspace: p.worldspace, travel: p.travel_serial });
    let outdoors = place.is_none_or(|p| p.outdoors) && sky.is_some_and(|s| s.interior.is_none());
    // The rain alone: snow, ash and dust run off nothing.
    let rain = match sky {
        Some(s) if outdoors => crate::rain_streaks::rain_intensity(s) * crate::rain_impacts::local_share(local.as_deref()),
        _ => 0.0,
    };
    let eye = camera.single().ok().map(|g| crate::world::bevy_to_game(g.translation()));
    // The streaks' own slant: the drops lean as the rain does, drawn and fed alike.
    let slant = sky.map_or(Vec2::ZERO, |s| crate::rain_cover::rain_slant(s, wind.as_deref()));
    // The rims' rays against the static collision the cover casts against (rain_cover.rs
    // `update_cover`, the same filter); none while the physics step runs off the frame's chain or
    // where a cell is not loaded (the candidate waits for a later pass).
    let busy = phys.as_deref().is_none_or(|p| p.world.pending());
    let filter = fnv_phys::Filter { no_actors: true, no_dynamic: true, exclude_layers: fnv_phys::layers::melee_ignores(), ..Default::default() };
    let cast = |from: Vec3, to: Vec3| -> Option<Option<f32>> {
        let p = phys.as_deref_mut().filter(|_| !busy)?;
        if !p.ready_at(from.to_array()) || !p.ready_at(to.to_array()) {
            return None;
        }
        let d = to - from;
        let hit = p.ray(from.to_array(), d.normalize_or_zero().to_array(), d.length(), filter.clone());
        Some(hit.filter(|h| h.distance > RAY_INSIDE && h.point[2].is_finite()).map(|h| h.point[2]))
    };
    let (examined, rays) = runoff.step(cover.as_deref(), Frame { advanced, place, rain, eye, dt: time.delta_secs() + skipped, slant }, cast);
    let l = runoff.listener;
    let now = l.dripping > 0;
    if track.told != Some(now) {
        if now {
            info!("rain runoff: dripping at {} rims", l.dripping);
        } else if track.told.is_some() {
            info!("rain runoff: dry");
        }
        track.told = Some(now);
    }
    if *AID == Aid::Log {
        track.logged += time.delta_secs();
        if track.logged >= LOG_SECS {
            track.logged = 0.0;
            info!(
                "rain runoff (log): {} sites held (cap {MAX_SITES}), {} dripping, nearest {:.0} units at {:.2}{}, {examined} cells examined and {rays} rays cast this frame, rain {rain:.2}",
                runoff.held(),
                l.dripping,
                l.nearest,
                l.strength,
                if l.metal { " (metal)" } else { "" }
            );
        }
    }
}

/// Each frame: the dripping sites near the camera, the clock, the fog, the flash and the camera into
/// the camera's [`RainRunoff`]; nothing drawn indoors, under water or with nothing dripping.
#[allow(clippy::type_complexity)]
pub(crate) fn follow_camera(
    runoff: Res<Runoff>,
    (sky, submerged, wind): (Option<Res<SkyState>>, Option<Res<crate::underwater::CameraSubmerged>>, Option<Res<crate::wind_field::WindState>>),
    time: Res<Time<Virtual>>,
    mut cams: Query<(&GlobalTransform, Option<&DistanceFog>, &mut RainRunoff), With<FlyCam>>,
    mut clock: Local<f64>,
) {
    *clock = advance_clock(*clock, time.delta_secs_f64());
    let Ok((gt, fog, mut ro)) = cams.single_mut() else { return };
    let outside = sky.as_deref().filter(|s| s.interior.is_none());
    let under = submerged.is_some_and(|s| s.0);
    let (Some(sky), false, true) = (outside, under, runoff.listener.dripping > 0) else {
        if ro.origin.w != 0.0 {
            ro.origin.w = 0.0;
        }
        return;
    };
    let cam = gt.translation();
    // The slant the stores' step took (update_runoff, chained before): the drift packed here is
    // the one the ground's feed lands (`drop_drift`).
    let n = runoff.pack(cam, runoff.slant(), &mut ro.sites);
    let (air_fog, colour, display) = crate::medium_air_grid::camera_air_fog(fog);
    // The rain's own look (rain_streaks.rs `follow_weather`): its opacity, its fall speed (a drip's
    // most), its width (a drip's from it), its exposure and the scene's share in its light.
    let storm = wind.as_deref().map_or(0.0, crate::wind_field::WindState::storm);
    let opacity = crate::rain_streaks::streak_opacity(crate::rain_streaks::rain_intensity(sky), storm);
    let fall_speed = crate::rain_streaks::storm_fall_speed(crate::rain_haze::sky_fall(sky).speed.max(crate::rain_haze::RAIN_FALL_SPEED), storm);
    ro.origin = cam.extend((n as u32 * LANES) as f32);
    ro.clock = Vec4::new(*clock as f32, GRAVITY, SPLASH_LIFE, fall_speed);
    // z: the render world's ([`fit_view`]); this value only until it runs.
    ro.look = Vec4::new(opacity, crate::rain_streaks::WIDTH * DRIP_WIDEN, crate::rain_streaks::MIN_PIXELS, SPLASH_SIZE);
    ro.near.x = DRAW_FAR;
    ro.near.y = NEAR;
    ro.near.w = crate::rain_streaks::scene_light(nvf_assets::authored::physical_pbr());
    ro.colour = colour.extend(if display { 1.0 } else { 0.0 });
    ro.flash = (Vec3::from_array(sky.flash) * FLASH_GAIN).extend(crate::rain_streaks::EXPOSURE);
    ro.fog = Vec4::new(air_fog.near, air_fog.far, air_fog.power, air_fog.strength);
}

/// The view's jittered projection and rotation, its main pass's rectangle (the render size under an
/// upscaler) and its y scale, before the uniform is written (`PrepareResources`).
fn fit_view(mut views: Query<(&mut RainRunoff, &ExtractedView, Option<&TemporalJitter>, Option<&MainPassResolutionOverride>)>) {
    for (mut ro, view, jitter, resolution) in &mut views {
        let viewport = view.main_pass_viewport(resolution).as_vec4().max(Vec4::new(0.0, 0.0, 1.0, 1.0));
        let mut clip_from_view = view.clip_from_view;
        if let Some(jitter) = jitter {
            jitter.jitter_projection(&mut clip_from_view, viewport.zw());
        }
        let mut view_from_world = Mat4::from(view.world_from_view.affine().inverse());
        // Offsets about the camera: the rotation alone.
        view_from_world.w_axis = Vec4::W;
        ro.clip_from_local = clip_from_view * view_from_world;
        ro.viewport = viewport;
        ro.near.z = clip_from_view.y_axis.y.abs().max(1e-4);
        // The rain's fewest pixels: the output's under an upscaler (rain_streaks.rs `fit_view`).
        ro.look.z = crate::rain_streaks::min_pixels(viewport.w, view.viewport.w as f32);
    }
}

#[derive(Resource)]
pub(crate) struct RunoffPipelines {
    layout: BindGroupLayoutDescriptor,
    base: RenderPipelineDescriptor,
    /// By the target's format and its samples.
    ids: HashMap<(TextureFormat, u32), CachedRenderPipelineId>,
    /// The draw's own key in the phase, which keeps one item to a key.
    key: Entity,
}

/// The draw's bindings for a view this frame; absent while it draws nothing.
#[derive(Component)]
pub(crate) struct RunoffBind {
    group: BindGroup,
}

fn init_pipelines(mut commands: Commands, assets: Res<AssetServer>) {
    // rain_runoff.wesl's bindings 0-1, in order: the uniform, the light table (rain_light.rs, read
    // with textureLoad in the vertex stage: no sampler, no storage buffer).
    let layout = BindGroupLayoutDescriptor::new(
        "rain_runoff_layout",
        &BindGroupLayoutEntries::sequential(ShaderStages::VERTEX_FRAGMENT, (uniform_buffer::<RainRunoff>(true), texture_2d(TextureSampleType::Float { filterable: false }))),
    );
    let shader = assets.load("embedded://nvforever/rain_runoff.wesl");
    let base = RenderPipelineDescriptor {
        label: Some("rain_runoff_pipeline".into()),
        layout: vec![layout.clone()],
        vertex: VertexState { shader: shader.clone(), entry_point: Some("rain_runoff_vertex".into()), ..default() },
        fragment: Some(FragmentState { shader, entry_point: Some("rain_runoff_fragment".into()), ..default() }),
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
    commands.insert_resource(RunoffPipelines { layout, base, ids: HashMap::default(), key });
}

/// One draw for each view with drips; none otherwise.
fn queue_runoff(
    draws: Res<DrawFunctions<Transparent3d>>,
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<RunoffPipelines>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    views: Query<(Entity, &ExtractedView, &Msaa, &RainRunoff)>,
) {
    for (entity, view, msaa, ro) in &views {
        if ro.count() == 0 {
            continue;
        }
        let Some(phase) = phases.get_mut(&view.retained_view_entity) else { continue };
        let (format, samples) = (view.target_format, msaa.samples());
        let pipeline = match pipelines.ids.get(&(format, samples)) {
            Some(id) => *id,
            None => {
                let mut d = pipelines.base.clone();
                d.multisample.count = samples;
                if let Some(f) = d.fragment.as_mut() {
                    f.targets = vec![Some(ColorTargetState { format, blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: ColorWrites::ALL })];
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
            draw_function: draws.read().id::<DrawRunoff>(),
            batch_range: 0..1,
            extra_index: PhaseItemExtraIndex::None,
            indexed: false,
        });
    }
}

fn prepare_bind_groups(
    mut commands: Commands,
    (pipelines, light): (Res<RunoffPipelines>, Option<Res<crate::rain_light::RainLightGpu>>),
    (cache, device, uniforms): (Res<PipelineCache>, Res<RenderDevice>, Res<ComponentUniforms<RainRunoff>>),
    views: Query<(Entity, &RainRunoff, Has<RunoffBind>)>,
) {
    for (entity, ro, bound) in &views {
        let (Some(uniform), Some(light)) = (uniforms.uniforms().binding().filter(|_| ro.count() > 0), light.as_deref()) else {
            if bound {
                commands.entity(entity).remove::<RunoffBind>();
            }
            continue;
        };
        let layout = cache.get_bind_group_layout(&pipelines.layout);
        let group = device.create_bind_group("rain_runoff_bind_group", &layout, &BindGroupEntries::sequential((uniform, &light.view)));
        commands.entity(entity).insert(RunoffBind { group });
    }
}

type DrawRunoff = (SetItemPipeline, DrawRunoffQuads);

/// [`VERTS_PER_LANE`] vertices a lane, pulled by index.
struct DrawRunoffQuads;

impl RenderCommand<Transparent3d> for DrawRunoffQuads {
    type Param = ();
    type ViewQuery = (Option<&'static RunoffBind>, Option<&'static DynamicUniformIndex<RainRunoff>>, Option<&'static RainRunoff>);
    type ItemQuery = ();

    fn render<'w>(
        _: &Transparent3d,
        (bind, index, ro): ROQueryItem<'w, '_, Self::ViewQuery>,
        _: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        _: SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let (Some(bind), Some(index), Some(ro)) = (bind, index, ro) else { return RenderCommandResult::Skip };
        let n = ro.count();
        if n == 0 {
            return RenderCommandResult::Skip;
        }
        pass.set_bind_group(0, &bind.group, &[index.index()]);
        pass.draw(0..n * VERTS_PER_LANE, 0..1);
        if !DRAWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
            info!("rain runoff: first draw ({n} lanes, {}x{})", ro.viewport.z, ro.viewport.w);
        }
        RenderCommandResult::Success
    }
}

/// It has drawn once in this run (its one-time log line).
static DRAWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rain_cover::slant::scene::Scene;

    const DT: f32 = 1.0 / 60.0;

    /// The awning's top, made metal by [`kind`]; its underside.
    const AWNING_TOP: f32 = 240.0;
    const AWNING_UNDER: f32 = 200.0;

    fn kind(h: f32) -> Surface {
        if (AWNING_TOP - 1.0..=AWNING_TOP + 1.0).contains(&h) {
            Surface::Metal
        } else if h > 1.0 {
            Surface::Hard
        } else {
            Surface::Absorbent
        }
    }

    /// A metal awning (x 512..640, y −32..160, z 200..240) and a solid block (a building) on flat
    /// ground.
    fn awning() -> Scene {
        Scene::new(0.0)
            .with(Vec3::new(512.0, -32.0, AWNING_UNDER), Vec3::new(640.0, 160.0, AWNING_TOP))
            .with(Vec3::new(-512.0, -32.0, 0.0), Vec3::new(-384.0, 160.0, 300.0))
    }

    /// A deck across the whole reach (x 512..1024), thin enough to drip.
    fn long_deck() -> Scene {
        Scene::new(0.0).with(Vec3::new(512.0, -5000.0, 200.0), Vec3::new(1024.0, 5000.0, 260.0))
    }

    const EYE: Vec3 = Vec3::new(300.0, 0.0, 150.0);

    /// The cover filled from `scene` about `eye`, its second surfaces measured, until nothing is due.
    fn cover_of(scene: &Scene, eye: Vec3) -> RainCover {
        let mut cover = RainCover::default();
        for _ in 0..20_000 {
            if cover.sample(eye, Vec2::ZERO, |a, b| scene.cast(a, b).map(|h| (h, kind(h)))) == 0 {
                break;
            }
        }
        cover
    }

    fn outdoors(travel: u64) -> Option<Place> {
        Some(Place { outdoors: true, worldspace: 0xDA726, travel })
    }

    fn frame(rain: f32, dt: f32) -> Frame {
        Frame { advanced: true, place: outdoors(0), rain, eye: Some(EYE), dt, slant: Vec2::ZERO }
    }

    /// The scene's rays as the game's are taken: a hit at the ray's start (it began inside a box)
    /// is none; every ray is cast.
    fn caster(scene: &Scene) -> impl FnMut(Vec3, Vec3) -> Option<Option<f32>> + '_ {
        move |a, b| Some(scene.cast(a, b).filter(|h| (h - a.z).abs() > RAY_INSIDE))
    }

    /// No ray can be cast (physics busy).
    fn no_rays(_: Vec3, _: Vec3) -> Option<Option<f32>> {
        None
    }

    /// Steps `secs` of frame `f` against `scene`'s rays, every frame within the scan's and the rays'
    /// budgets and the cap.
    fn run(runoff: &mut Runoff, cover: &RainCover, scene: &Scene, f: Frame, secs: f32) {
        let frames = (secs / f.dt).round() as usize;
        for _ in 0..frames {
            let (examined, rays) = runoff.step(Some(cover), f, caster(scene));
            assert!(examined <= SCAN_PER_FRAME && rays <= REFINE_RAYS, "{examined} {rays}");
            assert!(runoff.held() <= MAX_SITES);
        }
    }

    /// Seconds for `passes` whole passes of the scan at [`DT`].
    fn passes(passes: f32) -> f32 {
        passes * SCAN_CELLS as f32 / SCAN_PER_FRAME as f32 * DT
    }

    /// The awning's four rims are found (its six and four sub-squares a side, each drip line just
    /// outside the rim as the rays placed it, under the underside, landing on the ground, its roof
    /// metal); no site under its interior, none at the solid block.
    #[test]
    fn the_rims_of_an_awning_are_found_and_nothing_else() {
        let scene = awning();
        let cover = cover_of(&scene, EYE);
        assert!(matches!(cover.under(576.0, 64.0), Some(Under::Gap { .. })), "the awning is measured");
        assert_eq!(cover.under(-448.0, 64.0), Some(Under::Solid), "the block is solid");
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, &scene, frame(1.0, DT), passes(3.0));
        let sites = runoff.sites();
        assert_eq!(sites.len(), 2 * 6 + 2 * 4, "{sites:?}");
        let near = |v: f32, rim: f32| (v - rim).abs() <= RIM_TOL + 1e-3;
        for s in sites {
            let e = s.edge;
            assert!((e.emit.z - (AWNING_UNDER - DRIP_HANG)).abs() < 1e-3, "at the underside: {e:?}");
            assert!(e.land.abs() < 1e-3, "on the ground: {e:?}");
            assert_eq!(e.surface, Surface::Metal);
            let (x, y) = (e.emit.x, e.emit.y);
            let on_x_rim = near(x, 512.0 - EDGE_OUT) || near(x, 640.0 + EDGE_OUT);
            let on_y_rim = near(y, -32.0 - EDGE_OUT) || near(y, 160.0 + EDGE_OUT);
            assert!(on_x_rim != on_y_rim, "on one rim, outside it: {e:?}");
            assert!((e.along.length() - 1.0).abs() < 1e-6 && e.along.dot(SIDES[usize::from(s.side)]).abs() < 1e-6, "along the rim");
            assert!(!(-520.0..=-376.0).contains(&x), "nothing at the block: {e:?}");
        }
        // The interior's sub-squares (x 544..608, y 0..128) hold none.
        assert!(sites.iter().all(|s| ![17, 18].contains(&s.fine.0) || [-1, 4].contains(&s.fine.1)));
        let edges = examine(&cover, (17, 1));
        assert!(edges.iter().all(Option::is_none), "inside the awning: {edges:?}");
        assert!(examine(&cover, (-14, 1)).iter().all(Option::is_none), "a solid wall drips nothing");
        assert!(examine(&cover, (5, 1)).iter().all(Option::is_none), "open ground drips nothing");
    }

    /// A deck across the reach has more rim than the cap: the sites stop at the cap, every frame
    /// within the scan's budget, every one on a rim.
    #[test]
    fn the_sites_are_capped_and_the_scan_budgeted() {
        let scene = long_deck();
        let cover = cover_of(&scene, EYE);
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, &scene, frame(1.0, DT), passes(4.0));
        assert_eq!(runoff.held(), MAX_SITES, "held up to the cap, never more");
        for s in runoff.sites() {
            let x = s.edge.emit.x;
            assert!((x - 510.0).abs() <= RIM_TOL + 1e-3 || (x - 1026.0).abs() <= RIM_TOL + 1e-3, "{:?}", s.edge);
        }
        let mut out = [Vec4::ZERO; SITE_SLOTS];
        let cam = to_bevy(EYE);
        assert!(runoff.pack(cam, Vec2::ZERO, &mut out) <= MAX_SITES);
    }

    /// The stores are exact: one long step, many short ones and the closed form agree; 30, 60 and
    /// 144 frames a second give the same water through a shower and after it.
    #[test]
    fn the_stores_fill_and_drain_exactly_at_any_frame_rate() {
        let times = times(Surface::Hard);
        let one = Store::DRY.step(1.2, times, 10.0);
        let mut many = Store::DRY;
        for _ in 0..1000 {
            many = many.step(1.2, times, 0.01);
        }
        assert!((one.film - many.film).abs() < 1e-4 && (one.edge - many.edge).abs() < 1e-4, "{one:?} {many:?}");
        // The closed form from dry: S(t) = r (1 − (a e^(−t/a) − b e^(−t/b)) / (a − b)).
        let (a, b, r) = (times.0, times.1, 1.2 / RAIN_MOST);
        let s = r * (1.0 - (a * (-10.0 / a).exp() - b * (-10.0 / b).exp()) / (a - b));
        assert!((one.edge - s).abs() < 1e-5, "{} {s}", one.edge);
        assert!((one.film - r * (1.0 - (-10.0 / a).exp())).abs() < 1e-5);
        let history = |fps: u32| {
            let mut st = Store::DRY;
            let mut at = Vec::new();
            for k in 0..(120 * fps) {
                let rain = if k < 60 * fps { 1.0 } else { 0.0 };
                st = st.step(rain, times, 1.0 / fps as f32);
                if (k + 1) % (10 * fps) == 0 {
                    at.push(st);
                }
            }
            at
        };
        let (h30, h60, h144) = (history(30), history(60), history(144));
        for ((a, b), c) in h30.iter().zip(&h60).zip(&h144) {
            for (x, y) in [(a, b), (b, c)] {
                assert!((x.film - y.film).abs() < 1e-4 && (x.edge - y.edge).abs() < 1e-4, "{x:?} {y:?}");
            }
        }
        // No time, or none finite: as it was.
        assert_eq!(one.step(1.0, times, 0.0), one);
        assert_eq!(one.step(1.0, times, f32::NAN), one);
        assert_eq!(Store::DRY.step(f32::NAN, times, 5.0), Store::DRY);
        for surface in SURFACES {
            let (a, b) = super::times(surface);
            assert!(a > 0.0 && b > a, "{surface:?}: two different times");
        }
        assert!(super::times(Surface::Metal).1 < super::times(Surface::Hard).1, "metal sheds faster");
    }

    /// The first drips come some seconds after the rain starts; they go on after it ends, thinning
    /// out, then stop; a heavy band makes them the larger.
    #[test]
    fn dripping_starts_late_outlasts_the_rain_and_then_stops() {
        let times = times(Surface::Hard);
        let mut st = Store::DRY;
        st = st.step(1.0, times, 1.0);
        assert_eq!(st.drips(), 0.0, "not at once: {st:?}");
        st = st.step(1.0, times, 9.0);
        assert!(st.drips() > 0.0, "after some seconds: {st:?}");
        st = st.step(1.0, times, 110.0);
        assert!(st.drips() >= 0.9 && st.stream() < 0.5, "steady rain: a line of drops {st:?}");
        assert!(Store::DRY.step(1.6, times, 300.0).stream() > 0.5, "a heavy band: streams");
        let mut after = st;
        let mut last = st.drips();
        let mut stopped = None;
        for k in 1..=600 {
            after = after.step(0.0, times, 1.0);
            assert!(after.drips() <= last, "thinning out");
            last = after.drips();
            if stopped.is_none() && last == 0.0 {
                stopped = Some(k);
            }
        }
        let stopped = stopped.expect("it stops");
        assert!((30..=300).contains(&stopped), "drips for a while after the rain: {stopped} s");
        // The same through the sites: dripping after the rain, then dry and nothing held.
        let scene = awning();
        let cover = cover_of(&scene, EYE);
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, &scene, frame(1.0, DT), 60.0);
        assert!(runoff.listener.dripping > 0 && runoff.listener.metal && runoff.listener.nearest.is_finite());
        run(&mut runoff, &cover, &scene, frame(0.0, DT), 15.0);
        assert!(runoff.listener.dripping > 0, "still dripping 15 s after");
        run(&mut runoff, &cover, &scene, frame(0.0, DT), 400.0);
        assert_eq!((runoff.listener, runoff.held()), (Drips::NONE, 0), "dry: nothing held, nothing scanned");
        assert_eq!(runoff.step(Some(&cover), frame(0.0, DT), caster(&scene)), (0, 0));
    }

    /// A site found while it rains starts from the reference that saw the rain all along: it drips as
    /// the others do.
    #[test]
    fn a_site_found_in_the_rain_starts_wet() {
        let scene = awning();
        let cover = cover_of(&scene, EYE);
        let mut runoff = Runoff::default();
        // Rain over no cover first: no site, the references fill.
        for _ in 0..(30.0 / DT) as usize {
            runoff.step(None, frame(1.0, DT), no_rays);
        }
        assert_eq!(runoff.held(), 0);
        let reference = runoff.refs[Surface::Metal.code() as usize];
        assert!(reference.drips() > 0.5);
        // No ray can be cast: nothing placed, nothing refused, the scan goes on.
        assert_eq!(runoff.step(Some(&cover), frame(1.0, DT), no_rays).1, 0);
        run(&mut runoff, &cover, &scene, frame(1.0, DT), 1.0);
        let metal = runoff.refs[Surface::Metal.code() as usize];
        assert!(!runoff.sites().is_empty());
        for s in runoff.sites() {
            assert!((s.store.edge - metal.edge).abs() < 1e-4, "{:?} {metal:?}", s.store);
        }
    }

    /// A travel (or another worldspace) starts dry; a trip indoors is no new world.
    #[test]
    fn a_travel_resets() {
        let scene = awning();
        let cover = cover_of(&scene, EYE);
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, &scene, frame(1.0, DT), 30.0);
        assert!(runoff.held() > 0);
        runoff.refuse((1, 2), 3, 100.0);
        let indoors = Frame { place: Some(Place { outdoors: false, worldspace: 0xDA726, travel: 1 }), rain: 0.0, ..frame(0.0, DT) };
        runoff.step(Some(&cover), indoors, caster(&scene));
        assert!(runoff.refs.iter().any(|r| r.edge > 0.0), "indoors keeps the water");
        let back = Frame { place: outdoors(1), ..frame(0.0, DT) };
        runoff.step(Some(&cover), back, caster(&scene));
        assert!(runoff.held() > 0, "back out through a door: goes on");
        let travelled = Frame { place: outdoors(2), ..frame(0.0, DT) };
        runoff.step(Some(&cover), travelled, caster(&scene));
        assert_eq!((runoff.held(), runoff.refs, runoff.listener), (0, [Store::DRY; 4], Drips::NONE));
        assert!(!runoff.was_refused((1, 2), 3, 100.0) && runoff.refusals == 0, "the refusals forgotten");
    }

    /// Off is off: everything dropped once, nothing scanned, cast or packed after.
    #[test]
    fn off_is_off() {
        let scene = awning();
        let cover = cover_of(&scene, EYE);
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, &scene, frame(1.0, DT), 20.0);
        runoff.refuse((1, 2), 3, 100.0);
        assert!(runoff.held() > 0 && !runoff.is_clear());
        let off = Frame { advanced: false, ..frame(1.0, DT) };
        let mut cast = 0;
        let mut counting = |a: Vec3, b: Vec3| {
            cast += 1;
            Some(scene.cast(a, b))
        };
        assert_eq!(runoff.step(Some(&cover), off, &mut counting), (0, 0));
        assert!(runoff.is_clear());
        assert_eq!(runoff.step(Some(&cover), off, &mut counting), (0, 0));
        assert_eq!(cast, 0, "no ray");
        assert!(runoff.is_clear(), "stays clear: no store stepped");
        let mut out = [Vec4::ZERO; SITE_SLOTS];
        assert_eq!(runoff.pack(to_bevy(EYE), Vec2::ZERO, &mut out), 0);
        assert_eq!(runoff.feed_at(Vec2::new(510.0, 64.0), 24.0, 0.0), 0.0);
        assert_eq!(RainRunoff::default().count(), 0);
    }

    /// The packed sites: lanes by distance, the drift capped and with the wind, the seed exact as a
    /// float, the kind; the puddle feed under the drips only.
    #[test]
    fn the_pack_tiers_and_the_feed() {
        assert_eq!([lanes_at(100.0), lanes_at(800.0), lanes_at(1200.0), lanes_at(2000.0), lanes_at(f32::NAN)], [LANES, 2, 1, 0, 0]);
        let scene = awning();
        let cover = cover_of(&scene, EYE);
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, &scene, frame(1.0, DT), 60.0);
        let mut out = [Vec4::ZERO; SITE_SLOTS];
        let n = runoff.pack(to_bevy(EYE), Vec2::new(0.3, 0.0), &mut out);
        assert_eq!((n, n), (runoff.listener.dripping, runoff.held()), "every site packed, in order");
        for k in 0..n {
            let (a, b, c, d) = (out[k * SITE_VEC4], out[k * SITE_VEC4 + 1], out[k * SITE_VEC4 + 2], out[k * SITE_VEC4 + 3]);
            assert!((a.w - (AWNING_UNDER - DRIP_HANG)).abs() < 1e-3, "the fall");
            assert!(b.x > 0.0 && b.y == 0.0 && Vec2::new(b.x, b.y).length() <= DRIFT_MOST + 1e-3, "drift downwind {b}");
            let lean = runoff.sites()[k].lean;
            assert_eq!(lean, 1.0, "no wind in the step: the whole lean");
            assert_eq!(Vec2::new(b.x, b.y), drop_drift(Vec2::new(0.3, 0.0), a.w) * lean, "the drift the feed takes");
            assert!((0.0..=1.0).contains(&c.x) && c.z == LANES as f32 && c.w == (c.w as u32) as f32 && (c.w as u32) < (1 << 24));
            assert_eq!(d.x, KIND_METAL);
        }
        let (landing, land) = (runoff.sites()[0].edge.emit.truncate(), runoff.sites()[0].edge.land);
        let fed = runoff.feed_at(landing, 24.0, land);
        assert!(fed > 0.0 && fed <= 1.0, "{fed}");
        assert_eq!(runoff.feed_at(Vec2::new(300.0, 0.0), 24.0, land), 0.0, "away from every rim");
        // Only the lower receiver the drops reach: not the slab they leave, nor a floor far under.
        assert_eq!(runoff.feed_at(landing, 24.0, land + 2.0 * FEED_LEVEL), 0.0, "another height");
        assert_eq!(runoff.feed_at(landing, 24.0, AWNING_UNDER), 0.0, "the awning itself");
        assert_eq!(runoff.feed_at(landing, 0.0, land), 0.0, "no square");
        assert_eq!(runoff.feed_at(Vec2::NAN, 24.0, land), 0.0);
        assert_eq!(site_seed((3, -4), 1), site_seed((3, -4), 1));
        assert_ne!(site_seed((3, -4), 1), site_seed((3, -4), 2));
        assert!((advance_clock(CLOCK_WRAP - 0.5, 1.0) - 0.5).abs() < 1e-9);
        assert_eq!(advance_clock(12.0, f64::NAN), 12.0);
    }

    /// The drips wet the ground they land on (rain_ground.rs `update_ground`'s wiring, done here
    /// with the awning's real sites and the cover's real heights, as `update_ground` reads them):
    /// with every cell sheltered from the rain itself and a wind carrying the drops a cell or two
    /// (+x, the rain's whole lean), the cell where the draw puts a drip line's splashes gains film and
    /// water through three minutes of rain, while the cell of its emission column and a cell away
    /// from every rim stay dry; drops the wind carries in under the awning (its top there is no
    /// receiver they reach, the floor under it is the one they fall to) keep their lean and feed
    /// nothing.
    #[test]
    fn a_drip_line_wets_the_cells_it_lands_on_and_no_other() {
        use crate::rain_cover::Exposure;
        use crate::rain_ground::{budget, Arrival, Probe, RainGround, CELL};
        use crate::rain_wet::RainWetness;
        let scene = awning();
        let cover = cover_of(&scene, EYE);
        let mut runoff = Runoff::default();
        let mut ground = RainGround::default();
        let eye = to_bevy(EYE);
        let eye = Vec2::new(eye.x, eye.z);
        let sheltered = Probe { exposure: Exposure::new(0.0, 1.0), share: 1.0 };
        // Bevy +x is game +x: a slant of 0.5 over a fall of 199 drifts 99.5.
        let windy = Frame { slant: Vec2::new(0.5, 0.0), ..frame(1.0, DT) };
        for _ in 0..(180.0 / DT) as usize {
            runoff.step(Some(&cover), windy, caster(&scene));
            ground.step_with(eye, (1.0, 0.0, DT), (RainWetness::DRY, Vec2::ZERO), budget(DT), |xz| {
                // As rain_ground.rs `update_ground`: the cover's top over the cell's middle.
                let top = cover.height(xz.x, -xz.y);
                let feed = top.map_or(0.0, |top| runoff.feed_at(Vec2::new(xz.x, -xz.y), 0.5 * CELL, top));
                (sheltered, Arrival { feed, ..Arrival::NONE })
            });
        }
        assert!(runoff.listener.dripping > 0);
        assert_eq!(runoff.slant(), Vec2::new(0.5, 0.0), "the draw packs the slant the feed took");
        // A site on the far x rim (x 640 + EDGE_OUT), its emission between y 0 and 100.
        let site = *runoff.sites().iter().find(|s| s.edge.emit.x > 641.0 && (0.0..=100.0).contains(&s.edge.emit.y)).expect("a site on the far rim");
        let emit = site.edge.emit;
        let drop = site.drop.expect("its landing is open ground");
        assert_eq!(site.lean, 1.0, "the rain's whole lean");
        let fall = emit.z - site.edge.land;
        assert!((drop.x - (emit.x + 0.5 * fall)).abs() < 1e-3 && (drop.y - emit.y).abs() < 1e-3, "{drop} from {emit}");
        assert_eq!(drop, landing(&site.edge, Vec2::new(0.5, 0.0), site.lean));
        let d = drop_drift(Vec2::new(0.5, 0.0), fall);
        assert!((d - Vec2::new(0.5 * fall, 0.0)).length() < 1e-3, "the draw's drift: {d}");
        // The cells (Bevy x, z from game x, y), each at its real top.
        let cell = |v: f32| ((v / CELL).floor() + 0.5) * CELL;
        let at = |g: Vec2| {
            let (x, z) = (cell(g.x), cell(-g.y));
            let top = cover.height(x, -z).expect("known");
            (ground.held_at(Vec3::new(x, top, z), Some(top)).0, top)
        };
        let (landed, top) = at(drop);
        assert_eq!(top, 0.0, "the ground");
        assert!(landed.film > 0.3 && landed.water > 0.05, "where the splashes are: {landed:?}");
        assert_ne!(cell(drop.x), cell(emit.x), "a whole cell downwind");
        let (column, _) = at(emit.truncate());
        assert_eq!((column.film, column.water), (0.0, 0.0), "the emission column: {column:?}");
        // Beside: the camera's own place, some 200 units from the nearest rim.
        let (beside, _) = at(EYE.truncate());
        assert_eq!((beside.film, beside.water), (0.0, 0.0), "beside the drips: {beside:?}");
        // Drops carried in under the awning from its near x rim (x 512 − EDGE_OUT) land under the
        // slab, over the floor they fall to, where the cover's top is the awning's: drawn with the
        // whole lean, no receiver known, no feed.
        let near: Vec<&Site> = runoff.sites().iter().filter(|s| s.edge.emit.x < 511.0).collect();
        assert!(!near.is_empty());
        assert!(near.iter().all(|s| s.drop.is_none() && s.lean == 1.0), "{near:?}");
        // The shader takes the packed drift as it is: a drop at the rim plus the drift times the
        // share fallen, its splash at the rim plus the drift, less the fall.
        let wesl = include_str!("rain_runoff.wesl").replace("\r\n", "\n");
        for line in [
            "let drift = vec3<f32>(b.x, 0.0, b.y);",
            "let fall = max(a.w, 1.0);",
            "head = top + drift * (fallen / fall) - vec3<f32>(0.0, fallen, 0.0);",
            "let foot = top + drift - vec3<f32>(0.0, fall, 0.0);",
        ] {
            assert!(wesl.contains(line), "{line}");
        }
        let rs = include_str!("rain_runoff.rs").replace("\r\n", "\n");
        for line in [
            concat!("let drift = drop_drift(slant, ", "fall) * s.lean;"),
            concat!("out[base + 1] = Vec4::new(drift.x, drift.y, ", "along.x, along.y);"),
            concat!("let n = runoff.pack(cam, runoff.slant(), ", "&mut ro.sites);"),
            concat!("(s.lean, s.drop) = settle(cover, &s.edge, ", "slant);"),
        ] {
            assert!(rs.contains(line), "{line}");
        }
    }

    #[test]
    fn the_aid_parses() {
        assert_eq!(parse_aid(Some("0")), Aid::Off);
        assert_eq!(parse_aid(Some(" log ")), Aid::Log);
        assert_eq!(parse_aid(None), Aid::Plain);
    }

    /// The uniform's fields, in order, as rain_runoff.wesl declares `Runoff`, and the constants the
    /// CPU side shares with the shader.
    #[test]
    fn the_shader_declares_the_uniform_and_the_constants_as_the_cpu_side_has_them() {
        let source = include_str!("rain_runoff.wesl").replace("\r\n", "\n");
        let start = source.find("struct Runoff {").expect("struct Runoff");
        let end = start + source[start..].find("\n}").expect("the struct's end");
        let fields: Vec<&str> = source[start..end].lines().skip(1).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect();
        let names = ["origin", "clock", "look", "near", "viewport", "colour", "flash", "fog"];
        let mut expected = vec!["clip_from_local: mat4x4<f32>,".to_string()];
        expected.extend(names.iter().map(|n| format!("{n}: vec4<f32>,")));
        expected.push(format!("sites: array<vec4<f32>, {SITE_SLOTS}>,"));
        assert_eq!(fields, expected);
        assert_eq!(RainRunoff::min_size().get(), 64 + (names.len() + SITE_SLOTS) as u64 * 16);
        assert!(source.contains(&format!("const LANES: u32 = {LANES}u;")));
        assert!(source.contains(&format!("const VERTS_PER_LANE: u32 = {VERTS_PER_LANE}u;")));
        assert!(source.contains(&format!("const SITE_VEC4: u32 = {SITE_VEC4}u;")));
        assert!(source.contains(&format!("const KIND_METAL: f32 = {KIND_METAL:?};")));
        assert!(source.contains(&format!("const KIND_SOFT: f32 = {KIND_SOFT:?};")));
        assert!(source.contains("@group(0) @binding(0) var<uniform> runoff: Runoff;"));
        assert!(source.contains("@group(0) @binding(1) var light_table: texture_2d<f32>;"));
        assert!(source.contains("fn rain_runoff_vertex(@builtin(vertex_index) vertex: u32) -> RunoffOut"));
        assert!(source.contains("fn rain_runoff_fragment(in: RunoffOut) -> @location(0) vec4<f32>"));
        assert!(source.contains("let lamp = nvf_rain_light(light_table, world, -view).colour * LAMP_GAIN;"), "lit by the lamps as the drops are");
        // Under MSAA the edge would extrapolate to negative light: shares clamped at 0.
        assert!(source.contains("@interpolate(perspective, centroid) at"));
        assert!(!source.contains("var<storage"), "no storage buffers: weak devices lack them in the vertex stage");
        // The PCG hash, as the CPU's.
        assert!(source.contains("let state = n * 747796405u + 2891336453u;") && source.contains("* 277803737u;"));
    }

    /// rain_runoff.wesl composed as Bevy composes it (rain_light.wesl's import resolved) validates
    /// with naga and binds what the layout has.
    #[test]
    fn the_shader_composes_and_validates() {
        use crate::mesh_blend_shader_tests::{compose, vendored_modules};
        let mut modules = vendored_modules();
        for (name, source) in [("nvforever/rain_runoff", include_str!("rain_runoff.wesl")), ("nvforever/rain_light", include_str!("rain_light.wesl"))] {
            modules.push((format!("embedded://{name}.wesl"), source.into()));
        }
        let source = compose(&modules, "embedded://nvforever/rain_runoff.wesl", &[]);
        let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        for entry in ["rain_runoff_vertex", "rain_runoff_fragment"] {
            assert!(module.entry_points.iter().any(|e| e.name == entry), "{entry}");
        }
        let bound: std::collections::BTreeSet<_> = module.global_variables.iter().filter_map(|(_, v)| v.binding.as_ref().map(|b| (b.group, b.binding))).collect();
        assert_eq!(bound, [(0, 0), (0, 1)].into());
    }

    /// rain_runoff.wesl's `HANG_MIN`, `HANG_SPREAD` and `DRIP_SMALL` (read back from its text).
    const HANG_MIN: f32 = 0.2;
    const HANG_SPREAD: f32 = 1.4;
    const DRIP_SMALL: f32 = 0.67;

    /// How far a drop let go from rest has fallen `tau` seconds on, up to the speed `top`
    /// (rain_runoff.wesl `ro_fallen`).
    fn drip_fallen(tau: f32, g: f32, top: f32) -> f32 {
        let reach = top / g;
        if tau <= reach {
            0.5 * g * tau * tau
        } else {
            0.5 * top * reach + top * (tau - reach)
        }
    }

    /// The seconds such a drop takes to fall `fall` (rain_runoff.wesl `ro_fall_time`).
    fn drip_fall_time(fall: f32, g: f32, top: f32) -> f32 {
        let reach = 0.5 * top * top / g;
        if fall <= reach {
            (2.0 * fall / g).sqrt()
        } else {
            top / g + (fall - reach) / top
        }
    }

    /// A drip's streak `tau` seconds into its fall (rain_runoff.wesl `len`): as far as it falls in
    /// `exposure` at its speed, never more than it has fallen.
    fn drip_length(tau: f32, g: f32, top: f32, exposure: f32) -> f32 {
        ((g * tau).min(top) * exposure).min(drip_fallen(tau, g, top))
    }

    /// Drops falling at once along a metre of rim (about 70 units) with every cycle dripping, a fall
    /// of `fall` at the rain's speed `top`: the lanes a metre times the share of a cycle a drop
    /// falls (its bead and its splash not counted).
    fn falling_per_metre(fall: f32, top: f32) -> f32 {
        let t = drip_fall_time(fall, GRAVITY, top);
        let period = HANG_MIN + HANG_SPREAD + t + SPLASH_LIFE;
        LANES as f32 / (FINE / 70.0) * t / period
    }

    /// A drip looks like the rain's own drop (the play test: thick bright white dashes before):
    /// rain_streaks.wesl's shades, display power, opacity power and lamp gain, its thin drop's
    /// shade, the light it stands in (the fog's colour times the scene's share), its fewest pixels
    /// and the root of the widening share; the rain's opacity, width, scene share and exposure into
    /// the uniform; a drip from the rain's middling drop's width to half again as wide.
    #[test]
    fn a_drip_looks_like_a_rain_drop() {
        let streaks = include_str!("rain_streaks.wesl").replace("\r\n", "\n");
        let wesl = include_str!("rain_runoff.wesl").replace("\r\n", "\n");
        for name in ["DROP_DARK", "DROP_BODY", "DROP_SHINE", "DROP_MOST", "DISPLAY_GAMMA", "DISPLAY_OPACITY", "LAMP_GAIN"] {
            let head = format!("const {name}: f32 = ");
            let line = streaks.lines().find(|l| l.starts_with(head.as_str())).unwrap_or_else(|| panic!("rain_streaks.wesl {name}"));
            assert!(wesl.lines().any(|l| l == line), "the drip's {name} is the rain's: {line}");
        }
        for line in [
            "let far_k = mix(DROP_DARK, DROP_BODY, 0.6) + DROP_SHINE * 0.4 * in.light.w * along * along;",
            "let fog_light = max(streaks.colour.rgb, vec3<f32>(0.0)) * max(streaks.look.w, 0.0);",
            "alpha *= sqrt(drop / width);",
            "let pixel = 2.0 * max(dist, 1.0) / (max(streaks.near.z, 1.0e-4) * max(streaks.viewport.w, 1.0));",
        ] {
            assert!(streaks.contains(line), "rain_streaks.wesl: {line}");
        }
        for line in [
            "let k = mix(DROP_DARK, DROP_BODY, 0.6) + DROP_SHINE * 0.4 * DRIP_GLINT * DRIP_ALONG * DRIP_ALONG;",
            "let fog_light = max(runoff.colour.rgb, vec3<f32>(0.0)) * max(runoff.near.w, 0.0);",
            "let k = mix(ro_shade(gain), 1.0, fog);",
            "let width = max(2.0 * r, runoff.look.z * ro_pixel(dist));",
            "alpha *= sqrt(2.0 * r / width);",
            "return 2.0 * max(dist, 1.0) / (max(runoff.near.z, 1.0e-4) * max(runoff.viewport.w, 1.0));",
            "var alpha = runoff.look.x;",
            "out.colour = ro_colour(head, view, dist, 1.0, alpha);",
        ] {
            assert!(wesl.contains(line), "rain_runoff.wesl: {line}");
        }
        for gone in ["DROP_LIFT", "STREAM_GAIN", "ro_to_space"] {
            assert!(!wesl.contains(gone), "{gone}: the old look");
        }
        let rs = include_str!("rain_runoff.rs").replace("\r\n", "\n");
        for line in [
            concat!("let opacity = crate::rain_streaks::streak_opacity(", "crate::rain_streaks::rain_intensity(sky), storm);"),
            concat!("ro.look = Vec4::new(opacity, crate::rain_streaks::WIDTH * ", "DRIP_WIDEN, crate::rain_streaks::MIN_PIXELS, SPLASH_SIZE);"),
            concat!("ro.look.z = crate::rain_streaks::min_pixels(", "viewport.w, view.viewport.w as f32);"),
            concat!("ro.near.w = crate::rain_streaks::scene_light(", "nvf_assets::authored::physical_pbr());"),
            concat!("ro.flash = (Vec3::from_array(sky.flash) * FLASH_GAIN).extend(", "crate::rain_streaks::EXPOSURE);"),
            concat!("ro.clock = Vec4::new(*clock as f32, GRAVITY, SPLASH_LIFE, ", "fall_speed);"),
        ] {
            assert!(rs.contains(line), "rain_runoff.rs: {line}");
        }
        assert_eq!(FLASH_GAIN, crate::rain_streaks::FLASH_GAIN, "the flash as on the rain");
        assert!(wesl.contains(&format!("const DRIP_SMALL: f32 = {DRIP_SMALL:?};")));
        // Slightly heavier only: from the rain's middling drop to half again as wide.
        const { assert!(crate::rain_streaks::WIDTH * DRIP_WIDEN * DRIP_SMALL >= crate::rain_streaks::WIDTH && DRIP_WIDEN <= 1.5) };
    }

    /// A drip starts at rest and speeds up under gravity, never past the rain's own fall speed: at
    /// every height its streak is no longer than the rain's middling streak (its fall in the
    /// exposure), in a shower and in a full storm; just under the rim it is a round drop (its streak
    /// shorter than the rain's middling width). The CPU twins agree with each other and the shader's
    /// text.
    #[test]
    fn a_drip_starts_round_and_is_never_longer_than_the_rain() {
        use crate::rain_streaks::{storm_fall_speed, EXPOSURE, WIDTH};
        let wesl = include_str!("rain_runoff.wesl").replace("\r\n", "\n");
        for line in [
            "return 0.5 * g * tau * tau;",
            "return 0.5 * top * reach + top * (tau - reach);",
            "return sqrt(2.0 * fall / g);",
            "return top / g + (fall - reach) / top;",
            "let fall_time = ro_fall_time(fall, g, speed_most);",
            "let fallen = min(ro_fallen(tau, g, speed_most), fall);",
            "let len = min(min(g * tau, speed_most) * max(runoff.flash.w, 0.0), fallen);",
        ] {
            assert!(wesl.contains(line), "{line}");
        }
        for storm in [0.0, 1.0] {
            let top = storm_fall_speed(crate::rain_haze::RAIN_FALL_SPEED, storm);
            let rain = top * EXPOSURE;
            for fall in [MIN_FALL, 200.0, 400.0, 800.0, MAX_FALL] {
                let t = drip_fall_time(fall, GRAVITY, top);
                assert!((drip_fallen(t, GRAVITY, top) - fall).abs() < 1e-2 * fall, "the twins agree at {fall}");
                let mut last = 0.0;
                for k in 0..=100 {
                    let tau = t * k as f32 / 100.0;
                    let len = drip_length(tau, GRAVITY, top, EXPOSURE);
                    assert!(len <= rain + 1e-4, "{fall} at {tau} s: {len} over the rain's {rain}");
                    assert!(len >= last - 1e-6, "a longer streak as it speeds up");
                    last = len;
                }
            }
            let tau = (2.0 * 2.0 / GRAVITY).sqrt();
            let len = drip_length(tau, GRAVITY, top, EXPOSURE);
            assert!(len < WIDTH, "2 units under the rim a round drop: {len}");
        }
    }

    /// The drops lean as the rain does: the drift is the streaks' slant times the fall (to
    /// [`DRIFT_MOST`]); in a wind across an awning every packed site carries it times its lean, the
    /// whole lean where nothing is in the way; the step takes the streaks' own slant.
    #[test]
    fn drips_lean_with_the_rain() {
        for slant in [Vec2::new(0.3, 0.0), Vec2::new(-0.2, 0.45), Vec2::new(0.6, -0.6)] {
            for fall in [MIN_FALL, 199.0, 400.0] {
                let d = drop_drift(slant, fall);
                assert!((d / fall - slant).length() < 1e-5, "{slant} over {fall}: {d}");
            }
        }
        assert!((drop_drift(Vec2::new(1.2, 0.0), MAX_FALL).length() - DRIFT_MOST).abs() < 1e-2, "held to the most");
        assert_eq!(drop_drift(Vec2::NAN, 100.0), Vec2::ZERO);
        let scene = awning();
        let cover = cover_of(&scene, EYE);
        let mut runoff = Runoff::default();
        let wind = Vec2::new(0.4, 0.2);
        run(&mut runoff, &cover, &scene, Frame { slant: wind, ..frame(1.0, DT) }, 20.0);
        let mut out = [Vec4::ZERO; SITE_SLOTS];
        let n = runoff.pack(to_bevy(EYE), runoff.slant(), &mut out);
        assert!(n > 0 && n == runoff.held());
        let mut whole = 0;
        for k in 0..n {
            let (a, b) = (out[k * SITE_VEC4], out[k * SITE_VEC4 + 1]);
            let lean = runoff.sites()[k].lean;
            assert!(LEANS.contains(&lean));
            let drift = Vec2::new(b.x, b.y);
            assert!((drift - wind * a.w * lean).length() < 1e-3, "{drift} at lean {lean}");
            if lean >= 1.0 {
                whole += 1;
            }
        }
        assert_eq!(whole, n, "nothing in the way of any: all lean as the rain");
        let rs = include_str!("rain_runoff.rs").replace("\r\n", "\n");
        assert!(rs.contains(concat!("let slant = sky.map_or(Vec2::ZERO, |s| crate::rain_cover::rain_slant(", "s, wind.as_deref()));")));
    }

    /// A lean that would carry the drops into a wall is given up for a smaller one: a wall just
    /// downwind of the awning's far rim leaves those drops plumb.
    #[test]
    fn a_drip_does_not_lean_into_a_wall() {
        let scene = awning().with(Vec3::new(700.0, -200.0, 0.0), Vec3::new(760.0, 300.0, 400.0));
        let cover = cover_of(&scene, EYE);
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, &scene, Frame { slant: Vec2::new(0.5, 0.0), ..frame(1.0, DT) }, 20.0);
        let far: Vec<&Site> = runoff.sites().iter().filter(|s| s.edge.emit.x > 641.0 && (-31.0..=159.0).contains(&s.edge.emit.y)).collect();
        assert!(!far.is_empty());
        for s in far {
            // The whole lean (99.5) lands in the wall, half of it (49.75) short of it.
            assert_eq!(s.lean, 0.5, "{s:?}");
            assert!(s.drop.is_some_and(|d| d.x < 700.0), "{s:?}");
        }
    }

    /// A thin wall's top and a lintel over a doorway in it (one sub-square thick) are no eaves, and
    /// neither is a slab under a person's height; a solid wall is solid.
    #[test]
    fn no_site_on_a_wall_top_or_a_lintel_or_under_a_low_slab() {
        // A wall x 604..628, 300 high, with a doorway y −48..48 under a lintel from 160.
        let wall = Scene::new(0.0)
            .with(Vec3::new(604.0, -200.0, 0.0), Vec3::new(628.0, -48.0, 300.0))
            .with(Vec3::new(604.0, 48.0, 0.0), Vec3::new(628.0, 200.0, 300.0))
            .with(Vec3::new(604.0, -48.0, 160.0), Vec3::new(628.0, 48.0, 300.0));
        let cover = cover_of(&wall, EYE);
        assert!(matches!(cover.under(624.0, 16.0), Some(Under::Gap { .. })), "the lintel is measured as a slab");
        assert_eq!(cover.under(624.0, 120.0), Some(Under::Solid), "the wall itself");
        for fine in [(19, -1), (19, 0)] {
            assert!(examine(&cover, fine).iter().all(Option::is_none), "one column thick: no candidate at {fine:?}");
        }
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, &wall, frame(1.0, DT), passes(2.0));
        assert_eq!(runoff.held(), 0, "{:?}", runoff.sites());
        // An awning 100 over the ground: a candidate, refused for the fall.
        let low = Scene::new(0.0).with(Vec3::new(512.0, -32.0, 100.0), Vec3::new(640.0, 160.0, 140.0));
        let cover = cover_of(&low, EYE);
        assert!(examine(&cover, (16, 1)).iter().any(Option::is_some), "a candidate");
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, &low, frame(1.0, DT), passes(2.0));
        assert_eq!(runoff.held(), 0, "under a person's height: {:?}", runoff.sites());
        assert!(runoff.refusals > 0, "refused, remembered");
    }

    /// Two decks with a slot between them narrower than the rim's clearance: no site in the slot,
    /// while their open rims drip.
    #[test]
    fn no_site_in_a_slot_narrower_than_the_rim_clearance() {
        // Decks y −64..192, z 200..240; the slot x 620..627, over the middle of sub-square 608..640.
        let scene = Scene::new(0.0)
            .with(Vec3::new(512.0, -64.0, 200.0), Vec3::new(620.0, 192.0, 240.0))
            .with(Vec3::new(627.0, -64.0, 200.0), Vec3::new(800.0, 192.0, 240.0));
        const { assert!(627.0 - 620.0 < RIM_CLEAR) };
        let cover = cover_of(&scene, EYE);
        assert!(cover.height(624.0, 16.0).is_some_and(|h| h.abs() < 1e-3), "the slot's sub-square sees the ground");
        assert!(examine(&cover, (18, 1))[0].is_some(), "a candidate towards the slot");
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, &scene, frame(1.0, DT), passes(3.0));
        let sites = runoff.sites();
        assert!(sites.iter().any(|s| (s.edge.emit.x - 510.0).abs() <= RIM_TOL + 1e-3), "the open rims drip: {sites:?}");
        let in_slot = |s: &&Site| (600.0..=650.0).contains(&s.edge.emit.x) && (-60.0..=188.0).contains(&s.edge.emit.y);
        assert!(!sites.iter().any(|s| in_slot(&s)), "none in the slot: {sites:?}");
    }

    /// Drops stop at the first surface under the rim: a ledge narrower than a sub-square right under
    /// the awning's far rim (the cover's top beside the rim is the ground) receives them.
    #[test]
    fn a_drip_stops_at_the_first_surface_below() {
        let scene = awning().with(Vec3::new(640.0, -32.0, 0.0), Vec3::new(650.0, 160.0, 60.0));
        let cover = cover_of(&scene, EYE);
        assert!(cover.height(656.0, 64.0).is_some_and(|h| h.abs() < 1e-3), "the cover beside the rim: the ground");
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, &scene, frame(1.0, DT), passes(3.0));
        let far: Vec<&Site> = runoff.sites().iter().filter(|s| s.edge.emit.x > 641.0 && (-31.0..=159.0).contains(&s.edge.emit.y)).collect();
        assert!(!far.is_empty());
        for s in far {
            assert!((s.edge.land - 60.0).abs() < 1e-3, "on the ledge: {:?}", s.edge);
        }
    }

    /// An eave drips at irregular times, a few drops a metre falling at once in a storm, at every
    /// fall; the draw is half the vertices it was.
    #[test]
    fn a_few_drops_a_metre_and_the_vertex_budget() {
        let wesl = include_str!("rain_runoff.wesl").replace("\r\n", "\n");
        for (name, v) in [("HANG_MIN", HANG_MIN), ("HANG_SPREAD", HANG_SPREAD)] {
            assert!(wesl.contains(&format!("const {name}: f32 = {v:?};")), "{name}");
        }
        assert!(wesl.contains("let period = HANG_MIN + HANG_SPREAD + fall_time + splash_life;"));
        assert!(wesl.contains("let hang = HANG_MIN + HANG_SPREAD * ro_unit(cycle, 1u);"), "drawn anew each cycle");
        let top = crate::rain_streaks::storm_fall_speed(crate::rain_haze::RAIN_FALL_SPEED, 1.0);
        for fall in [MIN_FALL, 200.0, 400.0, 800.0, MAX_FALL] {
            let n = falling_per_metre(fall, top);
            assert!((0.5..=3.0).contains(&n), "{fall}: {n} a metre");
        }
        assert_eq!(MAX_LANES * VERTS_PER_LANE, 2_304);
        const { assert!(MAX_LANES * VERTS_PER_LANE <= 4_608, "within the first draw's budget") };
    }
}
