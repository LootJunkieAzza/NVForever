//! Water running off roofs, awnings and decks and dripping from their rims (docs/design/weather-wind.md
//! §4; phase 4 package 7) [design; after Weick and Zhou, "Simulating Tropical Weather in Far Cry 6",
//! GDC 2022, slides 33, 56, 118 and 119 / guide sections 07, 22, 42 and 43 for the rain occlusion that
//! finds "gaps under balconies and rooms", the timed wetting mask and the camera-centred splash
//! fallback; no code or numbers taken. The runoff itself, its stores and its drips are an NVForever
//! adaptation: the talk shows no roof runoff].
//!
//! - **Where water leaves a roof** [design]: only from data the cover already holds, never from a
//!   scan of the scene. A sub-square ([`FINE`] units) whose column the cover measured as a second
//!   level (rain_cover/deep.rs `Under::Gap`: an awning, a deck, a balcony, a bridge over a road) is
//!   under a slab; a side of it whose neighbour is not under that slab and whose known top lies at
//!   least [`MIN_FALL`] under the slab's underside is a rim open to the sky below it: a drip line
//!   ([`examine`]). The drops leave the rim [`EDGE_OUT`] outside it, [`DRIP_HANG`] under the
//!   underside, and fall to that neighbour's known top. Rejected: a solid column (a wall, a building:
//!   the cover says nothing hangs there), a slab thicker than [`THICK_MOST`] (a storey over a
//!   passage: its water leaves at a roof we do not know), a fall under [`MIN_FALL`] (a kerb, a low
//!   table) or over [`MAX_FALL`], a neighbour not known, and a neighbour still under the slab. A
//!   neighbour's known top is the first thing a ray straight down met there, so nothing hangs over
//!   the drops' way down: no drop is drawn through a ceiling.
//! - **Sites** ([`Runoff`]): at most [`MAX_SITES`], one a rim side of a sub-square, anchored in the
//!   world by that sub-square. Found incrementally: [`SCAN_PER_FRAME`] sub-squares a frame are
//!   examined from a cursor over the cover's second-surface reach about the camera
//!   ([`SCAN_REACH`] squares each way, [`SCAN_CELLS`] sub-squares: the whole reach in some 0.7 s at
//!   60 frames), as rain_ground.rs staggers its cells. A site whose column the cover no longer holds
//!   (a door, streamed collision, the ring moving on), or that left the reach, goes in the same
//!   frame; one the cursor finds no longer a rim goes when it is examined. Full, a new site takes the
//!   place of the farthest held when it is nearer by [`REPLACE_MARGIN`].
//! - **The water** ([`Store`]): each site keeps two stores in series [design: a linear reservoir
//!   cascade, the textbook unit hydrograph of two reservoirs; an NVForever adaptation]: the roof's
//!   film, wetted by the rain reaching the roof (the cover's top is the first surface from above, so
//!   it is open to the rain by construction; the rain is the weather's rain intensity times the
//!   field's local share at the camera, snow, ash and dust none), and the water gathered at the rim,
//!   fed by the film. Both are stepped in closed form over the real time elapsed (the film by
//!   [`crate::rain_wet::relax`], the rim exactly from the film's own exponential), so a step of
//!   10 s and a thousand of 0.01 s agree. The rim's store rises as a slow S-curve: the first drips
//!   some seconds after the rain starts ([`ONSET`]), a line of drops in steady rain, thin streams in
//!   a heavy band ([`Store::stream`]); after the rain the rim drains for a minute or so, the drips
//!   thinning out, then they stop. A metal roof wets and sheds fast, soil and cloth slowly
//!   ([`times`]). A site found while it rains starts from a reference store of its class that has
//!   seen the same rain all along, so walking under a dripping awning finds it dripping.
//! - **Recursion**: the drips feed nothing but the draw, the listener summary and, through
//!   [`Runoff::feed_at`], the ground's map; they never feed another site's store or the impacts, so
//!   runoff onto a lower roof never runs off it again.
//! - **The draw** (rain_runoff.wesl): one non-indexed draw of [`VERTS_PER_LANE`] vertices a lane,
//!   [`LANES`] lanes along each dripping site's rim near by, fewer farther ([`lanes_at`]), none past
//!   [`DRAW_FAR`]; each lane's drops are closed-form from the site's hash and the clock (a drop hangs,
//!   falls ballistically under [`GRAVITY`], carried a share of the rain's slant, and splashes for
//!   [`SPLASH_LIFE`] where it lands), with no state a drop. Among the blended draws, depth tested
//!   against the scene (reverse z), never written; both MSAA variants; lit by the fog's colour, the
//!   lightning flash and the lamps near by (rain_light.wesl, as the streaks and splashes are).
//! - **Off** ([`Frame::advanced`] false: Advanced weather off or `NVF_RAIN_RUNOFF=0`): every site and
//!   store dropped once, then no scan, no step and no draw. Dry (nothing falls and no store over
//!   [`ONSET`]): no site held and no scan. A travel or another worldspace starts dry
//!   ([`PlaceTrack`]); a trip indoors keeps the stores (the cover forgets its squares, so the sites
//!   go and are found again outside). Nothing is saved.
//! - **For the sound** (package 10): [`Runoff::listener`], the nearest dripping site's distance from
//!   the camera, its drip share, whether its roof is metal, and how many drip. For the ground:
//!   [`Runoff::feed_at`], read by rain_ground.rs `update_ground` for each cell it visits while a
//!   site drips ([`update_runoff`] is ordered before it), so the landing cells gain water. The
//!   landing is where the draw puts the splashes: one drift ([`drop_drift`]) from the slant the
//!   step took ([`Runoff::slant`]) is packed for the draw and taken for the feed, and each frame a
//!   site's landing is checked against the cover's top there (at most [`MAX_SITES`] lookups); drops
//!   the wind carries over something else (in under the slab, onto a roof) feed nothing.
//! - **Limits** [design]: rims are found only where the cover measured a second level, so a roof's
//!   own edge over a wall (no gap under it), tree branches (not in the static collision the cover
//!   casts against) and rims beyond the second-surface reach drip nothing; a sloped roof drips along
//!   every open side alike; the rain over a site is the camera's local share, not the site's own.
//!
//! Cost a frame [counted, not measured]: [`SCAN_PER_FRAME`] sub-squares, each one cover lookup and,
//! under a slab, four more; a check of each held site (one lookup); four store steps of the
//! references and one a held site (two exponentials each); the listener (one pass over the sites); a
//! pack of at most [`MAX_SITES`] x 4 vectors into the camera's uniform (6,336 bytes). GPU: at most
//! [`MAX_LANES`] x [`VERTS_PER_LANE`] = 4,608 vertices, a lamp-table walk each, quads a few pixels
//! wide. Dry or off: nothing.
//!
//! Test aid `NVF_RAIN_RUNOFF`: `0` off, `log` a line every [`LOG_SECS`] (sites held and dripping, the
//! nearest, the cells examined). Log lines: `rain runoff: dripping at N rims` / `rain runoff: dry`
//! when it starts and stops, `rain runoff: first draw (...)` once.

use crate::fly::FlyCam;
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
/// quad and a splash's), and the uniform's vectors a site (rain_runoff.wesl `SITE_VEC4`) [design].
pub const LANES: u32 = 4;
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
/// The least and most a drop falls from a rim to what receives it, units [design: over a kerb or a
/// table's height, under a tall bridge's].
pub const MIN_FALL: f32 = 48.0;
pub const MAX_FALL: f32 = 1200.0;
/// The thickest slab (top less underside, units) whose underside's rim drips [design: an awning, a
/// deck, a balcony's floor; thicker is a storey over a passage].
pub const THICK_MOST: f32 = 160.0;
/// How far outside the rim, and under the underside, the drops leave (units) [design].
pub const EDGE_OUT: f32 = 2.0;
pub const DRIP_HANG: f32 = 1.0;
/// The rain (intensity times the local share) that fills a store whole [design: the local share
/// runs to 1.6 in a heavy band; a full storm's own rain fills two thirds].
pub const RAIN_MOST: f32 = 1.5;
/// The rim's store over which a site drips at all, at which every lane drips each cycle, and the
/// span over which its drops draw out into thin streams [design].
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
/// scale, docs/design/weather-wind.md)]. A drop from an eave falls well short of its terminal speed.
pub const GRAVITY: f32 = 9.81 * 70.0;
/// A splash's life where a drop lands, seconds [design].
pub const SPLASH_LIFE: f32 = 0.2;
/// The share of the rain's slant a drop from rest takes over its fall, and the most it is carried
/// (units) [design: a drop let go from a rim starts without the wind's speed].
pub const DRIFT_SHARE: f32 = 0.5;
pub const DRIFT_MOST: f32 = 48.0;
/// The drops' clock wraps at this many seconds [design: a drop jumps once in some 68 minutes].
pub const CLOCK_WRAP: f64 = 4096.0;
/// A drop's opacity, width (units), fewest pixels wide, and a splash's size (units) [design].
pub const OPACITY: f32 = 0.8;
pub const WIDTH: f32 = 1.4;
pub const MIN_PIXELS: f32 = 1.2;
pub const SPLASH_SIZE: f32 = 5.0;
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

    /// How far its drops draw out into thin streams (0..1).
    pub fn stream(&self) -> f32 {
        let s = (self.edge - STREAM_FROM) / (STREAM_FULL - STREAM_FROM);
        if s.is_finite() {
            s.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// A rim found by [`examine`] (game space).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Edge {
    /// Where the drops leave: the rim's middle, [`EDGE_OUT`] outside it, [`DRIP_HANG`] under the
    /// underside.
    emit: Vec3,
    /// Along the rim (unit, game x, y).
    along: Vec2,
    /// The known top the drops land on (game z).
    land: f32,
    /// What the roof over it is made of.
    surface: Surface,
}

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

/// The drip lines along the rims of sub-square `fine`, one a side (module notes): from the cover's
/// measured slab over it to the known top beside it.
fn examine(cover: &RainCover, fine: (i32, i32)) -> [Option<Edge>; 4] {
    let mut out = [None; 4];
    let p = fine_centre(fine);
    let Some(Under::Gap { under, .. }) = cover.under(p.x, p.y) else { return out };
    let Some(top) = cover.height(p.x, p.y) else { return out };
    if !under.is_finite() || top - under > THICK_MOST {
        return out;
    }
    let surface = cover.surface(p.x, p.y);
    let from = under - DRIP_HANG;
    for (side, d) in SIDES.into_iter().enumerate() {
        let q = p + d * FINE;
        // Still under the slab (measured so): no rim this way.
        if matches!(cover.under(q.x, q.y), Some(Under::Gap { .. })) {
            continue;
        }
        let Some(ground) = cover.height(q.x, q.y) else { continue };
        if !(MIN_FALL..=MAX_FALL).contains(&(from - ground)) {
            continue;
        }
        let at = p + d * (0.5 * FINE + EDGE_OUT);
        out[side] = Some(Edge { emit: at.extend(from), along: d.perp(), land: ground, surface });
    }
    out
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
}

impl Default for Runoff {
    fn default() -> Self {
        Runoff { listener: Drips::NONE, sites: Vec::with_capacity(MAX_SITES), refs: [Store::DRY; 4], cursor: 0, place: PlaceTrack::default(), slant: Vec2::ZERO }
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

    /// Nothing held, every store dry.
    pub fn is_clear(&self) -> bool {
        self.sites.is_empty() && self.refs == [Store::DRY; 4] && self.listener == Drips::NONE
    }

    /// Every site gone and every store dry (a travel, another world).
    fn reset(&mut self) {
        self.sites.clear();
        self.refs = [Store::DRY; 4];
        self.cursor = 0;
        self.listener = Drips::NONE;
    }

    /// Everything forgotten (Advanced weather off); nothing done when nothing is held.
    pub fn clear(&mut self) {
        if !self.is_clear() {
            self.reset();
        }
        self.place = PlaceTrack::default();
    }

    /// One frame (module notes): the stores stepped, stale sites dropped, [`SCAN_PER_FRAME`]
    /// sub-squares examined about the camera while anything is wet, the listener's summary. The
    /// sub-squares examined.
    pub fn step(&mut self, cover: Option<&RainCover>, f: Frame) -> usize {
        if !f.advanced {
            self.clear();
            return 0;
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
            return 0;
        };
        self.sites.retain(|s| still(cover, s, centre));
        let wet = rain > 0.0 || self.refs.iter().any(|r| r.edge > ONSET) || self.sites.iter().any(|s| s.store.edge > ONSET);
        let examined = if wet {
            self.scan(cover, eye, centre)
        } else {
            self.sites.clear();
            0
        };
        // Where each site's drops land under this frame's slant, checked against the cover's top
        // there: at most MAX_SITES lookups, none while nothing is held.
        let slant = self.slant;
        for s in &mut self.sites {
            s.drop = landing_on(cover, &s.edge, slant);
        }
        self.listener = self.listen(eye);
        examined
    }

    /// [`SCAN_PER_FRAME`] sub-squares from the cursor over the reach about square `centre`.
    fn scan(&mut self, cover: &RainCover, eye: Vec3, centre: (i32, i32)) -> usize {
        let lo = ((centre.0 - SCAN_REACH) * SUB, (centre.1 - SCAN_REACH) * SUB);
        let side = SCAN_SIDE as usize;
        for k in 0..SCAN_PER_FRAME {
            let i = (self.cursor + k) % SCAN_CELLS;
            let fine = (lo.0 + (i % side) as i32, lo.1 + (i / side) as i32);
            for (n, edge) in examine(cover, fine).into_iter().enumerate() {
                self.offer(fine, n as u8, edge, eye);
            }
        }
        self.cursor = (self.cursor + SCAN_PER_FRAME) % SCAN_CELLS;
        SCAN_PER_FRAME
    }

    /// What examining `fine`'s side `side` found: a held site kept (its place made current, its
    /// water kept while its roof's class stays) or dropped; a new one held (from its class's
    /// reference store) while there is room, else in place of the farthest when nearer by
    /// [`REPLACE_MARGIN`].
    fn offer(&mut self, fine: (i32, i32), side: u8, edge: Option<Edge>, eye: Vec3) {
        let held = self.sites.iter().position(|s| s.fine == fine && s.side == side);
        match (held, edge) {
            (Some(n), Some(e)) => {
                let fresh = self.refs[e.surface.code() as usize];
                let s = &mut self.sites[n];
                if s.edge.surface != e.surface {
                    s.store = fresh;
                }
                s.edge = e;
            }
            (Some(n), None) => {
                self.sites.swap_remove(n);
            }
            (None, Some(e)) => {
                let site = Site { fine, side, edge: e, store: self.refs[e.surface.code() as usize], drop: None };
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
            (None, None) => {}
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
            let drift = drop_drift(slant, fall);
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
    matches!(cover.under(p.x, p.y), Some(Under::Gap { under, .. }) if (under - DRIP_HANG - s.edge.emit.z).abs() <= MARGIN)
}

/// How far a drop falling `fall` units is carried by the rain's `slant` (Bevy x, z per unit of
/// fall): [`DRIFT_SHARE`] of it, at most [`DRIFT_MOST`], none for a slant or fall that is no
/// number (a fall under 1 counts as 1). Bevy x, z. The one calculation of the drift: packed for the
/// draw ([`Runoff::pack`], rain_runoff.wesl's `drift`, its splash at `top + drift` less the fall)
/// and taken for the feed (`landing`).
pub fn drop_drift(slant: Vec2, fall: f32) -> Vec2 {
    let fall = fall.max(1.0);
    let drift = (slant * fall * DRIFT_SHARE).clamp_length_max(DRIFT_MOST);
    if drift.is_finite() {
        drift
    } else {
        Vec2::ZERO
    }
}

/// Where the drops of rim `e` land under the rain's `slant` (Bevy x, z per unit of fall), game x,
/// y: the rim's middle carried by [`drop_drift`] (game y is Bevy −z), as the draw puts its splash.
/// The lanes spread along the rim by up to 0.45 of a sub-square either side of it (module notes).
fn landing(e: &Edge, slant: Vec2) -> Vec2 {
    let d = drop_drift(slant, e.emit.z - e.land);
    Vec2::new(e.emit.x + d.x, e.emit.y - d.y)
}

/// [`landing`], while the cover's known top there is the receiver the drops fall to (within
/// [`FEED_LEVEL`] of the rim's landing height); `None` over anything else.
fn landing_on(cover: &RainCover, e: &Edge, slant: Vec2) -> Option<Vec2> {
    let at = landing(e, slant);
    let top = cover.height(at.x, at.y)?;
    ((top - e.land).abs() <= FEED_LEVEL).then_some(at)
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
    /// x: the clock ([`advance_clock`]); y: [`GRAVITY`]; z: [`SPLASH_LIFE`]; w: unused.
    pub clock: Vec4,
    /// x: [`OPACITY`]; y: [`WIDTH`]; z: [`MIN_PIXELS`]; w: [`SPLASH_SIZE`].
    pub look: Vec4,
    /// x: [`DRAW_FAR`]; y: [`NEAR`]; z: the projection's y scale (render world); w: unused.
    pub near: Vec4,
    /// xy: the main pass's origin in the target (pixels); zw: its size (render world).
    pub viewport: Vec4,
    /// rgb: the fog colour (linear); w: 1 to blend in display values.
    pub colour: Vec4,
    /// rgb: the flash times [`FLASH_GAIN`] (linear); w: unused.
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
    (cover, sky, local, phys): (Option<Res<RainCover>>, Option<Res<SkyState>>, Option<Res<crate::rain_haze::LocalRain>>, Option<Res<PhysState>>),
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
    let examined = runoff.step(cover.as_deref(), Frame { advanced, place, rain, eye, dt: time.delta_secs() + skipped, slant });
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
                "rain runoff (log): {} sites held (cap {MAX_SITES}), {} dripping, nearest {:.0} units at {:.2}{}, {examined} cells examined this frame, rain {rain:.2}",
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
    (sky, submerged): (Option<Res<SkyState>>, Option<Res<crate::underwater::CameraSubmerged>>),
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
    ro.origin = cam.extend((n as u32 * LANES) as f32);
    ro.clock = Vec4::new(*clock as f32, GRAVITY, SPLASH_LIFE, 0.0);
    ro.look = Vec4::new(OPACITY, WIDTH, MIN_PIXELS, SPLASH_SIZE);
    ro.near.x = DRAW_FAR;
    ro.near.y = NEAR;
    ro.colour = colour.extend(if display { 1.0 } else { 0.0 });
    ro.flash = (Vec3::from_array(sky.flash) * FLASH_GAIN).extend(0.0);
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

    /// Steps `secs` at `dt` with `rain`, every frame within the scan's budget and the cap.
    fn run(runoff: &mut Runoff, cover: &RainCover, rain: f32, secs: f32, dt: f32) {
        let frames = (secs / dt).round() as usize;
        for _ in 0..frames {
            let examined = runoff.step(Some(cover), frame(rain, dt));
            assert!(examined <= SCAN_PER_FRAME, "{examined}");
            assert!(runoff.held() <= MAX_SITES);
        }
    }

    /// The awning's four rims are found (its six and four sub-squares a side, each drip line just
    /// outside the rim, under the underside, landing on the ground, its roof metal); no site under
    /// its interior, none at the solid block.
    #[test]
    fn the_rims_of_an_awning_are_found_and_nothing_else() {
        let cover = cover_of(&awning(), EYE);
        assert!(matches!(cover.under(576.0, 64.0), Some(Under::Gap { .. })), "the awning is measured");
        assert_eq!(cover.under(-448.0, 64.0), Some(Under::Solid), "the block is solid");
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, 1.0, 2.0 * SCAN_CELLS as f32 / SCAN_PER_FRAME as f32 * DT, DT);
        let sites = runoff.sites();
        assert_eq!(sites.len(), 2 * 6 + 2 * 4, "{sites:?}");
        for s in sites {
            let e = s.edge;
            assert_eq!(e.emit.z, AWNING_UNDER - DRIP_HANG);
            assert_eq!(e.land, 0.0);
            assert_eq!(e.surface, Surface::Metal);
            let (x, y) = (e.emit.x, e.emit.y);
            let on_x_rim = (x - (512.0 - EDGE_OUT)).abs() < 1e-3 || (x - (640.0 + EDGE_OUT)).abs() < 1e-3;
            let on_y_rim = (y - (-32.0 - EDGE_OUT)).abs() < 1e-3 || (y - (160.0 + EDGE_OUT)).abs() < 1e-3;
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
        let cover = cover_of(&long_deck(), EYE);
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, 1.0, 3.0 * SCAN_CELLS as f32 / SCAN_PER_FRAME as f32 * DT, DT);
        assert_eq!(runoff.held(), MAX_SITES, "held up to the cap, never more");
        for s in runoff.sites() {
            let x = s.edge.emit.x;
            assert!((x - 510.0).abs() < 1e-3 || (x - 1026.0).abs() < 1e-3, "{:?}", s.edge);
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
    /// out, then stop; a heavy band draws them out into streams.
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
        let cover = cover_of(&awning(), EYE);
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, 1.0, 60.0, DT);
        assert!(runoff.listener.dripping > 0 && runoff.listener.metal && runoff.listener.nearest.is_finite());
        run(&mut runoff, &cover, 0.0, 15.0, DT);
        assert!(runoff.listener.dripping > 0, "still dripping 15 s after");
        run(&mut runoff, &cover, 0.0, 400.0, DT);
        assert_eq!((runoff.listener, runoff.held()), (Drips::NONE, 0), "dry: nothing held, nothing scanned");
        assert_eq!(runoff.step(Some(&cover), frame(0.0, DT)), 0);
    }

    /// A site found while it rains starts from the reference that saw the rain all along: it drips as
    /// the others do.
    #[test]
    fn a_site_found_in_the_rain_starts_wet() {
        let cover = cover_of(&awning(), EYE);
        let mut runoff = Runoff::default();
        // Rain over no cover first: no site, the references fill.
        for _ in 0..(30.0 / DT) as usize {
            runoff.step(None, frame(1.0, DT));
        }
        assert_eq!(runoff.held(), 0);
        let reference = runoff.refs[Surface::Metal.code() as usize];
        assert!(reference.drips() > 0.5);
        run(&mut runoff, &cover, 1.0, 1.0, DT);
        let metal = runoff.refs[Surface::Metal.code() as usize];
        assert!(!runoff.sites().is_empty());
        for s in runoff.sites() {
            assert!((s.store.edge - metal.edge).abs() < 1e-4, "{:?} {metal:?}", s.store);
        }
    }

    /// A travel (or another worldspace) starts dry; a trip indoors is no new world.
    #[test]
    fn a_travel_resets() {
        let cover = cover_of(&awning(), EYE);
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, 1.0, 30.0, DT);
        assert!(runoff.held() > 0);
        let indoors = Frame { place: Some(Place { outdoors: false, worldspace: 0xDA726, travel: 1 }), rain: 0.0, ..frame(0.0, DT) };
        runoff.step(Some(&cover), indoors);
        assert!(runoff.refs.iter().any(|r| r.edge > 0.0), "indoors keeps the water");
        let back = Frame { place: outdoors(1), ..frame(0.0, DT) };
        runoff.step(Some(&cover), back);
        assert!(runoff.held() > 0, "back out through a door: goes on");
        let travelled = Frame { place: outdoors(2), ..frame(0.0, DT) };
        runoff.step(Some(&cover), travelled);
        assert_eq!((runoff.held(), runoff.refs, runoff.listener), (0, [Store::DRY; 4], Drips::NONE));
    }

    /// Off is off: everything dropped once, nothing scanned or packed after.
    #[test]
    fn off_is_off() {
        let cover = cover_of(&awning(), EYE);
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, 1.0, 20.0, DT);
        assert!(runoff.held() > 0 && !runoff.is_clear());
        let off = Frame { advanced: false, ..frame(1.0, DT) };
        assert_eq!(runoff.step(Some(&cover), off), 0);
        assert!(runoff.is_clear());
        assert_eq!(runoff.step(Some(&cover), off), 0);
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
        let cover = cover_of(&awning(), EYE);
        let mut runoff = Runoff::default();
        run(&mut runoff, &cover, 1.0, 60.0, DT);
        let mut out = [Vec4::ZERO; SITE_SLOTS];
        let n = runoff.pack(to_bevy(EYE), Vec2::new(0.3, 0.0), &mut out);
        assert_eq!(n, runoff.listener.dripping);
        for k in 0..n {
            let (a, b, c, d) = (out[k * SITE_VEC4], out[k * SITE_VEC4 + 1], out[k * SITE_VEC4 + 2], out[k * SITE_VEC4 + 3]);
            assert!((a.w - (AWNING_UNDER - DRIP_HANG)).abs() < 1e-3, "the fall");
            assert!(b.x > 0.0 && b.y == 0.0 && Vec2::new(b.x, b.y).length() <= DRIFT_MOST + 1e-3, "drift downwind {b}");
            assert_eq!(Vec2::new(b.x, b.y), drop_drift(Vec2::new(0.3, 0.0), a.w), "the drift the feed takes");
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
    /// with every cell sheltered from the rain itself and a wind carrying the drops a whole cell
    /// (+x, [`DRIFT_MOST`]), the cell where the draw puts a drip line's splashes gains film and
    /// water through three minutes of rain, while the cell of its emission column and a cell away
    /// from every rim stay dry; drops the wind carries in under the
    /// awning (its top there is no receiver they reach) feed nothing.
    #[test]
    fn a_drip_line_wets_the_cells_it_lands_on_and_no_other() {
        use crate::rain_cover::Exposure;
        use crate::rain_ground::{budget, Arrival, Probe, RainGround, CELL};
        use crate::rain_wet::RainWetness;
        let cover = cover_of(&awning(), EYE);
        let mut runoff = Runoff::default();
        let mut ground = RainGround::default();
        let eye = to_bevy(EYE);
        let eye = Vec2::new(eye.x, eye.z);
        let sheltered = Probe { exposure: Exposure::new(0.0, 1.0), share: 1.0 };
        // Bevy +x is game +x: a slant of 0.5 over a fall of 199 drifts 49.75, held to 48.
        let windy = Frame { slant: Vec2::new(0.5, 0.0), ..frame(1.0, DT) };
        for _ in 0..(180.0 / DT) as usize {
            runoff.step(Some(&cover), windy);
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
        assert!((drop.x - (emit.x + DRIFT_MOST)).abs() < 1e-3 && (drop.y - emit.y).abs() < 1e-3, "{drop} from {emit}");
        assert_eq!(drop, landing(&site.edge, Vec2::new(0.5, 0.0)));
        let d = drop_drift(Vec2::new(0.5, 0.0), emit.z - site.edge.land);
        assert!((d - Vec2::new(DRIFT_MOST, 0.0)).length() < 1e-3, "the draw's drift: {d}");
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
        // slab, where the cover's top is the awning's: no receiver known, no feed.
        let near: Vec<&Site> = runoff.sites().iter().filter(|s| s.edge.emit.x < 511.0).collect();
        assert!(!near.is_empty());
        assert!(near.iter().all(|s| s.drop.is_none()), "{near:?}");
        // The shader takes the packed drift as it is: its splash at the rim plus the drift, less the fall.
        let wesl = include_str!("rain_runoff.wesl").replace("\r\n", "\n");
        for line in ["let drift = vec3<f32>(b.x, 0.0, b.y);", "let fall = max(a.w, 1.0);", "let foot = top + drift - vec3<f32>(0.0, fall, 0.0);"] {
            assert!(wesl.contains(line), "{line}");
        }
        let rs = include_str!("rain_runoff.rs").replace("\r\n", "\n");
        for line in [
            concat!("let drift = drop_drift(slant, ", "fall);"),
            concat!("out[base + 1] = Vec4::new(drift.x, drift.y, ", "along.x, along.y);"),
            concat!("let n = runoff.pack(cam, runoff.slant(), ", "&mut ro.sites);"),
            concat!("s.drop = landing_on(cover, &s.edge, ", "slant);"),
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
}
