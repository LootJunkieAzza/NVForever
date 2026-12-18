//! A visible lightning bolt for the weather's own flash (Advanced weather; phase 4 package 3).
//! An engineering choice of NVForever's own for the enhanced look, not a fact about the original
//! game, and never used to explain a difference from it [design].
//!
//! - **The flashes stay the weather's own** (weather_fx.rs): this module never schedules a strike
//!   or a thunder and never draws from the lightning's random numbers (a test reads this file's
//!   text for it). A strike is seen when a flash begins: `WeatherFx::flashes` moved on while the
//!   sky's flash light is on ([`new_strike`]); held through the flash and its return stroke, so
//!   one flash is one strike and two flashes are two. Without that count (no weather module), a
//!   rise of the light after [`REARM_SECS`] dark. A code mod's own flash (no count) draws none.
//! - **Cloud-to-ground or cloud-to-cloud**: [`CLOUD_TO_CLOUD`] of the strikes draw no bolt and
//!   show only as the clouds' glow (cloud_flash.rs, as in phase 3).
//! - **The place** ([`place_strike`]): from a hash of this module's own strike count, the
//!   weather's form id and the camera's [`CELL`] ([`strike_seed`]; cloud_flash.rs's mix), never
//!   the game's random numbers. [`CANDIDATES`] places [`REACH`] from the camera; of those, the one
//!   where the rain field says it rains hardest (rain_haze.rs `RainField::rate_at`, read only),
//!   the first when it rains nowhere or the field is not known. From the cloud base the cloud
//!   flash stands on (cloud_flash.rs `strike_base`: the rain's, the cover's plane, else above the
//!   camera) down to [`ground_below`] the camera: [`GROUND_SINK`] under the camera's ground, so
//!   the foot ends behind the land and the depth test cuts it where the land really is
//!   (a conservative endpoint: the cover grid reaches some hundreds of units, a bolt is tens of
//!   thousands away). The foot leans by up to [`BOTTOM_LEAN`] of the height.
//! - **The shape** ([`bolt_shape`]) [design; after Weick and Zhou, "Simulating Tropical Weather in
//!   Far Cry 6", GDC 2022, slide 121 / guide section 45: one connected trail of linked points from
//!   top to bottom, more turbulent in the middle and tapering at the ends, ribbons between
//!   successive points; no code or numbers taken]: the main channel is a polyline of
//!   [`CHANNEL_SEGMENTS`] by midpoint displacement in closed form (each level's new midpoints get a
//!   hashed offset across the line, interpolated in between, [`ROUGH_DECAY`] smaller each level; the
//!   fine levels are strongest mid-way), so every point comes straight from the seed; then
//!   [`BRANCHES`] branches forking downward from its middle, each [`BRANCH_SEGMENTS`] long,
//!   narrowing to [`BRANCH_TIP`]. At most [`MAX_SEGMENTS`] segments, worked out once a strike.
//! - **The draw** (bolt.wesl): one instanced draw of six vertices a segment in the main camera's
//!   blended phase (the camera with the near rain, [`BoltDraw`]), sorted as if [`SORT_DISTANCE`]
//!   away: after the distant rain, before every nearer blended draw. Camera-facing ribbons, a core
//!   [`CORE_WIDTH`] wide (never under [`MIN_PIXELS`]) and a soft glow six times as wide,
//!   added to the picture (no alpha), tested against the scene's depth and never writing it,
//!   faded by the game's fog at its distance (the same inputs rain_streaks.rs reads, times
//!   [`FOG_SHARE`]). No prepass and no motion vectors, as the streaks.
//! - **The light** ([`channel_light`], [`branch_light`]): the flash's own light this frame (the sky's
//!   `flash`, its colour and its curve) times [`CORE_GAIN`] on the channel and [`BRANCH_GAIN`] on
//!   the branches; the channel keeps an afterglow of [`AFTERGLOW_SHARE`] of the peak, falling over
//!   [`AFTERGLOW_SECS`] and cut at the flash's end (`weather_fx::FLASH_SECONDS`), so it bridges
//!   the dark gap before the return stroke. When the flash is over nothing is drawn and the strike
//!   is dropped; it never outlives [`MAX_LIFE`].
//! - **The clouds** (cloud_flash.rs): while a bolt stands for the flash, the clouds' glow is placed
//!   over its top ([`Bolt::top_for`]); its timing is the flash's. The glow is still added after the
//!   clouds' history, so the flash leaves no trace there [design; guide section 46]. No omni light
//!   is added: the flash already lights the scene as the original does.
//! - **Off** (no bolt, cloud_flash.rs as in phase 3): Advanced weather off (one test of the switch
//!   a frame, nothing kept), indoors, `NVF_BOLT=0`. Under water nothing is drawn. Reset (no bolt,
//!   the strike count from zero) on a travel or another worldspace (`rain_wet::PlaceTrack`).
//!   Nothing here is saved.
//!
//! Test aids: `NVF_BOLT=0` (off), `NVF_BOLT=always` (every flash a cloud-to-ground bolt, for
//! pictures), `NVF_BOLT=log` (a line a strike). Log lines: `lightning bolt: first bolt ...` once;
//! `lightning bolt: first draw ...` once; with `log`, `lightning bolt: strike N ...` a strike.
//!
//! Cost [design; counted, not measured]: a strike works out at most [`MAX_SEGMENTS`] points' worth
//! of hashes (some 1,500 mixes) once, and [`CANDIDATES`] rain field reads; while a bolt shows
//! (about a third of a second) one draw of at most 576 vertices, a few dozen pixels' width of
//! additive fill along a line across the screen. Between flashes no draw is queued; Bevy writes the
//! camera's 3,232-byte uniform slot each frame while Advanced weather is on, as it does for the
//! runoff's.
//!
//! Units: Bevy (x, y up, z); about 70 units to a metre.

use crate::fly::FlyCam;
use crate::rain_wet::{Place, PlaceTrack};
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
use bevy::render::render_resource::binding_types::uniform_buffer;
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendState, CachedRenderPipelineId, ColorTargetState, ColorWrites, CompareFunction,
    DepthBiasState, DepthStencilState, FragmentState, PipelineCache, RenderPipelineDescriptor, ShaderStages, ShaderType, StencilState, TextureFormat, VertexState,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::sync_world::MainEntity;
use bevy::render::view::ExtractedView;
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use nvf_play::phys::cells::Space;
use nvf_play::phys::PhysState;
use std::f32::consts::{PI, TAU};

/// The share of strikes that stay in the clouds: no bolt, the cloud glow alone [design].
pub const CLOUD_TO_CLOUD: f32 = 0.4;
/// How far from the camera a bolt strikes (horizontal), game units [design: about 290 m to 910 m,
/// a skyline event, within what weather_fx.rs `THUNDER_DELAY` implies at about 343 m/s].
pub const REACH: (f32, f32) = (20_000.0, 64_000.0);
/// Places tried for a strike, the rainiest taken [design].
pub const CANDIDATES: u64 = 6;
/// The least height from the cloud base to the ground for a bolt, units; below it the strike
/// stays in the clouds [design].
pub const MIN_DROP: f32 = 4_000.0;
/// The camera's height over its ground, and how far under that the foot is placed, units [design:
/// a standing eye; the sink so the land, not the bolt's end, shows where it meets the ground].
pub const EYE_HEIGHT: f32 = 128.0;
pub const GROUND_SINK: f32 = 3_000.0;
/// The foot's lean, at most this share of the height [design].
pub const BOTTOM_LEAN: f32 = 0.25;
/// The main channel's midpoint levels and segments.
pub const CHANNEL_LEVELS: u32 = 5;
pub const CHANNEL_SEGMENTS: usize = 1 << CHANNEL_LEVELS;
/// A branch's midpoint levels and segments.
pub const BRANCH_LEVELS: u32 = 3;
pub const BRANCH_SEGMENTS: usize = 1 << BRANCH_LEVELS;
/// The fewest and most branches [design].
pub const BRANCHES: (u32, u32) = (2, 4);
/// The channel's points a branch may fork at (its middle) [design].
pub const FORK_AT: (usize, usize) = (6, 22);
/// A branch's length, as a share of the channel's, and how far it leans out (horizontal per unit
/// down) [design].
pub const BRANCH_LENGTH: (f32, f32) = (0.15, 0.35);
pub const BRANCH_SPREAD: (f32, f32) = (0.5, 1.3);
/// The most segments a bolt draws (the uniform's slots, two a segment).
pub const MAX_SEGMENTS: usize = 96;
pub const SEG_SLOTS: usize = 2 * MAX_SEGMENTS;
/// The first level's offset across the line, as a share of its length, and each next level's
/// against the one before [design].
pub const CHANNEL_ROUGH: f32 = 0.10;
pub const BRANCH_ROUGH: f32 = 0.12;
pub const ROUGH_DECAY: f32 = 0.55;
/// The core's width on the channel and at a branch's fork, units, and a branch's at its tip
/// against its fork's [design: wider than a real channel; seen at a distance as a line of a pixel
/// or two].
pub const CORE_WIDTH: f32 = 60.0;
pub const BRANCH_WIDTH: f32 = 27.0;
pub const BRANCH_TIP: f32 = 0.15;
/// The fewest pixels a core is drawn wide; a narrower one is widened and made fainter alike.
pub const MIN_PIXELS: f32 = 1.5;
/// The ribbon's width against its core's, and the glow's light in the middle (bolt.wesl's, the
/// CPU's copy for its test) [design].
#[cfg(test)]
pub const GLOW_SCALE: f32 = 6.0;
#[cfg(test)]
pub const GLOW_SHARE: f32 = 0.3;
/// The flash's light on the channel and on the branches [design: by eye, white-hot against the
/// flash-lit sky].
pub const CORE_GAIN: f32 = 8.0;
pub const BRANCH_GAIN: f32 = 3.0;
/// The channel's afterglow: its share of the peak and how fast it falls, seconds [design].
pub const AFTERGLOW_SHARE: f32 = 0.35;
pub const AFTERGLOW_SECS: f32 = 0.09;
/// The longest a bolt shows, seconds, whatever the flash does [design: a bound].
pub const MAX_LIFE: f32 = 1.0;
/// Without the flash count: how long the light must be dark before a rise is a new strike, seconds
/// [design: longer than the gap before the return stroke, weather_fx.rs `flash_strength`].
pub const REARM_SECS: f32 = 0.05;
/// The share of the fog's veil taken against the bolt [design: its light outshines the haze more
/// than a lit surface's].
pub const FOG_SHARE: f32 = 0.85;
/// The sort distance: as if the bolt were this far away [design].
pub const SORT_DISTANCE: f32 = 150_000.0;
/// The camera's cell in the seed, units [design].
pub const CELL: f32 = 4_096.0;

/// The hash's keys for its draws.
const KIND_KEY: u64 = 1;
const PLACE_KEY: u64 = 16;
const LEAN_KEY: u64 = 64;
const BRANCH_KEY: u64 = 128;
const PLACE_SALT: u64 = 0x5bd1_e995_c3a5_c85c;

/// The test aid `NVF_BOLT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aid {
    Plain,
    Off,
    Always,
    Log,
}

pub fn parse_aid(value: Option<&str>) -> Aid {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off") => Aid::Off,
        Some("always") => Aid::Always,
        Some("log") => Aid::Log,
        _ => Aid::Plain,
    }
}

static AID: std::sync::LazyLock<Aid> = std::sync::LazyLock::new(|| {
    let aid = parse_aid(std::env::var("NVF_BOLT").ok().as_deref());
    if aid != Aid::Plain {
        info!("test aid: NVF_BOLT: {aid:?}");
    }
    aid
});

/// A value in [0, 1) from `seed` and `key`, with no state.
fn unit(seed: u64, key: u64) -> f32 {
    let h = crate::cloud_flash::mix64(seed ^ crate::cloud_flash::mix64(key));
    (h >> 40) as f32 / 16_777_216.0
}

/// `range.0` to `range.1` at `t` (0..1).
fn within(range: (f32, f32), t: f32) -> f32 {
    range.0 + (range.1 - range.0) * t
}

/// A strike's seed: this module's strike count, the weather's form id and the camera's
/// [`CELL`]. The same for the same inputs.
pub fn strike_seed(strikes: u32, weather: u32, cam: Vec3) -> u64 {
    let cell = (Vec2::new(cam.x, cam.z) / CELL).floor();
    let cell = if cell.is_finite() { cell.clamp(Vec2::splat(-1.0e6), Vec2::splat(1.0e6)).as_ivec2() } else { IVec2::ZERO };
    let place = (u64::from(cell.x as u32) << 32) | u64::from(cell.y as u32);
    crate::cloud_flash::mix64(u64::from(strikes) | (u64::from(weather) << 32)) ^ crate::cloud_flash::mix64(place ^ PLACE_SALT)
}

/// The height a bolt's foot is placed at for a camera at `cam` (Bevy y).
pub fn ground_below(cam: Vec3) -> f32 {
    cam.y - EYE_HEIGHT - GROUND_SINK
}

/// A strike's top (at the cloud base `base`) and foot (at `ground`) for seed `seed` and a camera at
/// `cam`, or `None`: a cloud-to-cloud strike (unless `always`), too little room under the clouds,
/// or a place that is no number. In the rain where the field says where it rains.
pub fn place_strike(seed: u64, cam: Vec3, base: f32, ground: f32, rain: Option<&crate::rain_haze::RainField>, always: bool) -> Option<(Vec3, Vec3)> {
    if !always && unit(seed, KIND_KEY) < CLOUD_TO_CLOUD {
        return None;
    }
    if !cam.is_finite() || !base.is_finite() || !ground.is_finite() || base - ground < MIN_DROP {
        return None;
    }
    let mut best: Option<(f32, Vec3)> = None;
    for c in 0..CANDIDATES {
        let turn = unit(seed, PLACE_KEY + 2 * c) * TAU;
        let d = within(REACH, unit(seed, PLACE_KEY + 2 * c + 1));
        let at = Vec3::new(cam.x + turn.cos() * d, ground, cam.z + turn.sin() * d);
        let rate = rain.map_or(0.0, |r| r.rate_at(at));
        let rate = if rate.is_finite() { rate } else { 0.0 };
        if best.is_none_or(|(r, _)| rate > r) {
            best = Some((rate, at));
        }
    }
    let (_, at) = best?;
    let turn = unit(seed, LEAN_KEY) * TAU;
    let lean = unit(seed, LEAN_KEY + 1) * BOTTOM_LEAN * (base - ground);
    Some((Vec3::new(at.x, base, at.z), Vec3::new(at.x + turn.cos() * lean, ground, at.z + turn.sin() * lean)))
}

/// A midpoint's hashed offset across a line (each way -1..1): level `level`'s node `j` of line
/// `line`; the even nodes are the coarser levels' (no offset of this level).
fn node(seed: u64, line: u32, level: u32, j: u32) -> Vec2 {
    if j.is_multiple_of(2) {
        return Vec2::ZERO;
    }
    let key = (u64::from(line) << 40) | (u64::from(level) << 32) | u64::from(j);
    Vec2::new(unit(seed, key << 1) * 2.0 - 1.0, unit(seed, (key << 1) | 1) * 2.0 - 1.0)
}

/// The points of line `line` from `a` to `b` by midpoint displacement in closed form, `2^levels`
/// segments into `out` (`2^levels + 1` points): point i is the straight line's plus, for each
/// level, that level's midpoint offsets interpolated at i, the first level's `rough` times the
/// length, each next [`ROUGH_DECAY`] of the one before; from the third level on strongest
/// mid-way. The ends are `a` and `b` exactly.
fn polyline(seed: u64, line: u32, levels: u32, a: Vec3, b: Vec3, rough: f32, out: &mut [Vec3]) {
    let n = 1_u32 << levels;
    let len = (b - a).length();
    let (u, v) = (b - a).try_normalize().unwrap_or(Vec3::NEG_Y).any_orthonormal_pair();
    for (i, p) in out.iter_mut().enumerate().take(n as usize + 1) {
        let i = i as u32;
        let t = i as f32 / n as f32;
        let middle = 0.4 + 0.6 * (PI * t).sin();
        let mut d = Vec2::ZERO;
        let mut amp = rough * len;
        for level in 1..=levels {
            let pos = i << level;
            let (j, f) = (pos / n, (pos % n) as f32 / n as f32);
            let o = node(seed, line, level, j).lerp(node(seed, line, level, j + 1), f);
            d += o * amp * if level >= 3 { middle } else { 1.0 };
            amp *= ROUGH_DECAY;
        }
        *p = a.lerp(b, t) + u * d.x + v * d.y;
    }
    out[0] = a;
    out[n as usize] = b;
}

/// A bolt's segments: two slots a segment, xyz an end from the anchor (the top), w the width there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// The top (Bevy world).
    pub anchor: Vec3,
    pub segs: [Vec4; SEG_SLOTS],
    /// The channel's segments (the first ones), all of them, and the branches.
    pub channel: u32,
    pub total: u32,
    pub branches: u32,
}

impl Shape {
    fn push(&mut self, a: Vec3, wa: f32, b: Vec3, wb: f32) {
        let k = self.total as usize;
        if k >= MAX_SEGMENTS {
            return;
        }
        self.segs[2 * k] = (a - self.anchor).extend(wa);
        self.segs[2 * k + 1] = (b - self.anchor).extend(wb);
        self.total += 1;
    }

    /// Segment `k`'s ends (Bevy world).
    #[cfg(test)]
    fn ends(&self, k: usize) -> (Vec3, Vec3) {
        (self.anchor + self.segs[2 * k].truncate(), self.anchor + self.segs[2 * k + 1].truncate())
    }
}

/// The bolt of seed `seed` from `top` to `bottom`, nothing under `ground` (module notes).
pub fn bolt_shape(seed: u64, top: Vec3, bottom: Vec3, ground: f32) -> Shape {
    let mut shape = Shape { anchor: top, segs: [Vec4::ZERO; SEG_SLOTS], channel: 0, total: 0, branches: 0 };
    let mut main = [Vec3::ZERO; CHANNEL_SEGMENTS + 1];
    polyline(seed, 0, CHANNEL_LEVELS, top, bottom, CHANNEL_ROUGH, &mut main);
    for p in &mut main {
        p.y = p.y.max(ground);
    }
    for w in main.windows(2) {
        shape.push(w[0], CORE_WIDTH, w[1], CORE_WIDTH);
    }
    shape.channel = shape.total;
    let length = (bottom - top).length();
    let spread = BRANCHES.1 - BRANCHES.0;
    let count = BRANCHES.0 + ((unit(seed, BRANCH_KEY) * (spread + 1) as f32) as u32).min(spread);
    let mut twig = [Vec3::ZERO; BRANCH_SEGMENTS + 1];
    for k in 0..count {
        let key = BRANCH_KEY + 1 + u64::from(k) * 8;
        let span = FORK_AT.1 - FORK_AT.0;
        let at = FORK_AT.0 + ((unit(seed, key) * (span + 1) as f32) as usize).min(span);
        let start = main[at];
        let turn = unit(seed, key + 1) * TAU;
        let out = within(BRANCH_SPREAD, unit(seed, key + 2));
        let dir = Vec3::new(turn.cos() * out, -1.0, turn.sin() * out).normalize();
        // Never into the ground: at most half the way down to it.
        let room = 0.5 * (start.y - ground);
        if room <= 0.0 || length <= 0.0 {
            continue;
        }
        let reach = (length * within(BRANCH_LENGTH, unit(seed, key + 3))).min(room / -dir.y);
        polyline(seed, 1 + k, BRANCH_LEVELS, start, start + dir * reach, BRANCH_ROUGH, &mut twig);
        for p in &mut twig {
            p.y = p.y.max(ground);
        }
        let last = BRANCH_SEGMENTS as f32;
        let width = |s: usize| BRANCH_WIDTH * (1.0 - (1.0 - BRANCH_TIP) * s as f32 / last);
        for (s, w) in twig.windows(2).enumerate() {
            shape.push(w[0], width(s), w[1], width(s + 1));
        }
        shape.branches += 1;
    }
    shape
}

/// Whether a light (the sky's flash) is on.
fn lit(light: Vec3) -> bool {
    light.is_finite() && light.max_element() > crate::cloud_flash::FLASH_EPSILON
}

/// The main channel's light `age` seconds into a strike for the flash's light now (`light`) and its
/// brightest so far (`peak`): the light, or the afterglow while it is the brighter, times
/// [`CORE_GAIN`]. None once the flash is over and dark.
pub fn channel_light(light: Vec3, peak: Vec3, age: f32) -> Vec3 {
    let light = if light.is_finite() { light.max(Vec3::ZERO) } else { Vec3::ZERO };
    let glow = if (0.0..crate::weather_fx::FLASH_SECONDS).contains(&age) && peak.is_finite() {
        peak.max(Vec3::ZERO) * AFTERGLOW_SHARE * (-age / AFTERGLOW_SECS).exp()
    } else {
        Vec3::ZERO
    };
    light.max(glow) * CORE_GAIN
}

/// The branches' light at their forks for the flash's light now: none while it is dark.
pub fn branch_light(light: Vec3) -> Vec3 {
    if light.is_finite() { light.max(Vec3::ZERO) * BRANCH_GAIN } else { Vec3::ZERO }
}

/// What tells a new strike from the same flash going on ([`new_strike`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edge {
    /// The weather's flash count last seen.
    seen: Option<u32>,
    /// The light was on last frame.
    lit: bool,
    /// Seconds the light has been dark (up to twice [`REARM_SECS`]).
    dark_for: f32,
}

/// Whether a strike begins this frame: with the weather's flash count (`serial`), the count moved
/// on while the light is `on` (a count that moves while it is dark is taken as seen); without it,
/// the light rising after [`REARM_SECS`] dark. A held flash, its return stroke and the frames
/// after a reset are no new strike.
pub fn new_strike(edge: &mut Edge, on: bool, serial: Option<u32>, dt: f32) -> bool {
    let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
    let fresh = match serial {
        Some(n) => {
            let fresh = on && edge.seen.is_some_and(|s| s != n);
            edge.seen = Some(n);
            fresh
        }
        None => {
            edge.seen = None;
            on && !edge.lit && edge.dark_for >= REARM_SECS
        }
    };
    edge.dark_for = if on { 0.0 } else { (edge.dark_for + dt).min(2.0 * REARM_SECS) };
    edge.lit = on;
    fresh
}

/// A bolt showing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Strike {
    shape: Shape,
    /// Seconds since it began.
    age: f32,
    /// The flash's light now and its brightest in this strike.
    light: Vec3,
    peak: Vec3,
    /// The weather's flash count it was made for.
    flash: Option<u32>,
}

impl Strike {
    /// Over: past [`MAX_LIFE`], or the flash's time gone by and its light dark.
    fn over(&self) -> bool {
        self.age >= MAX_LIFE || (self.age >= crate::weather_fx::FLASH_SECONDS && !lit(self.light))
    }
}

/// One frame's inputs to [`Life::step`].
pub(crate) struct Frame<'a> {
    pub advanced: bool,
    /// Every strike a bolt (the aid `always`).
    pub always: bool,
    /// The sky's flash light (zero indoors).
    pub light: Vec3,
    /// `WeatherFx::flashes`, when the weather module runs.
    pub serial: Option<u32>,
    pub dt: f32,
    pub place: Option<Place>,
    pub cam: Vec3,
    /// The cloud base (cloud_flash.rs `strike_base`).
    pub base: f32,
    pub weather: u32,
    pub rain: Option<&'a crate::rain_haze::RainField>,
}

/// What a frame of [`Life::step`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Struck {
    Nothing,
    Bolt,
    CloudToCloud,
}

/// The bolt's state, its one owner ([`strike`]); not saved.
#[derive(Resource, Default)]
pub(crate) struct Life {
    strike: Option<Strike>,
    edge: Edge,
    track: PlaceTrack,
    /// Strikes seen since the start or the last reset (the seed's count).
    strikes: u32,
}

impl Life {
    fn is_clear(&self) -> bool {
        self.strike.is_none() && self.strikes == 0 && self.edge == Edge::default()
    }

    /// No bolt, the count from zero (the place kept, to tell the next travel).
    fn reset(&mut self) {
        self.strike = None;
        self.edge = Edge::default();
        self.strikes = 0;
    }

    /// One frame: the travel, the switch, the bolt aged and dropped when over, and a new one when a
    /// flash begins.
    pub(crate) fn step(&mut self, f: &Frame) -> Struck {
        if f.place.is_some_and(|p| self.track.moved(p)) {
            self.reset();
        }
        if !f.advanced {
            if !self.is_clear() {
                self.reset();
            }
            return Struck::Nothing;
        }
        let on = lit(f.light);
        let dt = if f.dt.is_finite() && f.dt > 0.0 { f.dt } else { 0.0 };
        if let Some(s) = self.strike.as_mut() {
            s.age += dt;
            s.light = if on { f.light } else { Vec3::ZERO };
            s.peak = s.peak.max(s.light);
            if s.over() {
                self.strike = None;
            }
        }
        if !new_strike(&mut self.edge, on, f.serial, dt) {
            return Struck::Nothing;
        }
        self.strikes = self.strikes.wrapping_add(1);
        let seed = strike_seed(self.strikes, f.weather, f.cam);
        let ground = ground_below(f.cam);
        match place_strike(seed, f.cam, f.base, ground, f.rain, f.always) {
            Some((top, bottom)) => {
                self.strike = Some(Strike { shape: bolt_shape(seed, top, bottom, ground), age: 0.0, light: f.light, peak: f.light.max(Vec3::ZERO), flash: f.serial });
                Struck::Bolt
            }
            None => {
                self.strike = None;
                Struck::CloudToCloud
            }
        }
    }

    /// What other systems read ([`Bolt`]).
    fn published(&self) -> Bolt {
        Bolt { flash: self.strike.and_then(|s| s.flash), top: self.strike.map(|s| s.shape.anchor) }
    }
}

/// The bolt showing now, for other systems (cloud_flash.rs places its glow over the top). The
/// default: none.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Bolt {
    /// The weather's flash count the bolt was made for.
    pub flash: Option<u32>,
    /// Its top (Bevy world), at the cloud base.
    pub top: Option<Vec3>,
}

impl Bolt {
    /// The top of the bolt made for flash number `count`, if one shows.
    pub fn top_for(&self, count: u32) -> Option<Vec3> {
        self.top.filter(|_| self.flash == Some(count))
    }
}

/// A bolt has been drawn up once in this run (its one-time log line).
static STRUCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Each frame, after the weather's lightning and before the clouds' flash: the bolt's state
/// ([`Life::step`]) and what it publishes ([`Bolt`]). Advanced weather off: nothing but the test.
#[allow(clippy::type_complexity)]
pub(crate) fn strike(
    (sky, fx, phys): (Option<Res<SkyState>>, Option<Res<crate::weather_fx::WeatherFx>>, Option<Res<PhysState>>),
    (rain, cover): (Option<Res<crate::rain_haze::RainField>>, Option<Res<crate::cloud_shadows::CloudCoverPublished>>),
    cam: Query<&GlobalTransform, With<FlyCam>>,
    time: Res<Time<Virtual>>,
    mut life: ResMut<Life>,
    mut bolt: ResMut<Bolt>,
) {
    let advanced = crate::wind_field::advanced() && *AID != Aid::Off;
    if !advanced && life.is_clear() {
        bolt.set_if_neq(Bolt::default());
        return;
    }
    let sky = sky.as_deref();
    let light = sky.filter(|s| s.interior.is_none()).map_or(Vec3::ZERO, |s| Vec3::from_array(s.flash));
    let cam = cam.single().map_or(Vec3::NAN, GlobalTransform::translation);
    let plane = cover.as_deref().and_then(|c| c.0.as_ref()).map(|c| c.plane_height);
    let frame = Frame {
        advanced,
        always: *AID == Aid::Always,
        light,
        serial: fx.as_deref().map(|f| f.flashes),
        dt: time.delta_secs(),
        place: phys.as_deref().map(|p| Place { outdoors: matches!(p.space, Space::Exterior), worldspace: p.worldspace, travel: p.travel_serial }),
        cam,
        base: crate::cloud_flash::strike_base(rain.as_deref(), plane, cam),
        weather: sky.map_or(0, |s| s.weather.form_id),
        rain: rain.as_deref(),
    };
    let struck = life.step(&frame);
    let first = struck == Struck::Bolt && !STRUCK.swap(true, std::sync::atomic::Ordering::Relaxed);
    if struck != Struck::Nothing && (first || *AID == Aid::Log) {
        let word = if first { "first bolt" } else { "strike" };
        match life.strike.as_ref().filter(|_| struck == Struck::Bolt) {
            Some(s) => {
                let to = s.shape.anchor - cam;
                info!(
                    "lightning bolt: {word} {} cloud-to-ground, {:.0} units off, {} segments ({} branches), height {:.0}",
                    life.strikes,
                    Vec2::new(to.x, to.z).length(),
                    s.shape.total,
                    s.shape.branches,
                    frame.base - ground_below(cam)
                );
            }
            None => info!("lightning bolt: strike {} cloud-to-cloud (the cloud glow alone)", life.strikes),
        }
    }
    bolt.set_if_neq(life.published());
}

/// The bolt on a camera, kept up to date by [`follow_camera`] (bolt.wesl `Bolt`, the same fields in
/// the same order).
#[derive(Component, ExtractComponent, Clone, Copy, ShaderType)]
#[extract_app(bevy::render::RenderApp)]
pub struct BoltDraw {
    /// Clip space from world offsets about the camera: the view's (jittered) projection and its
    /// rotation, no translation (the render world's, [`fit_view`]).
    pub clip_from_local: Mat4,
    /// xyz: the bolt's anchor (top) from the camera; w: the segments drawn.
    pub origin: Vec4,
    /// x: the projection's y scale (render world); y: [`MIN_PIXELS`]; z: [`FOG_SHARE`]; w:
    /// [`BRANCH_WIDTH`].
    pub look: Vec4,
    /// xy: the main pass's origin in the target (pixels); zw: its size (render world).
    pub viewport: Vec4,
    /// rgb: [`channel_light`]; w: the channel's segments.
    pub channel: Vec4,
    /// rgb: [`branch_light`]; w: unused.
    pub branch: Vec4,
    /// The game's fog: near, far, power, strength.
    pub fog: Vec4,
    /// [`Shape::segs`].
    pub segs: [Vec4; SEG_SLOTS],
}

impl Default for BoltDraw {
    fn default() -> Self {
        BoltDraw {
            clip_from_local: Mat4::IDENTITY,
            origin: Vec4::ZERO,
            look: Vec4::new(1.0, MIN_PIXELS, FOG_SHARE, BRANCH_WIDTH),
            viewport: Vec4::new(0.0, 0.0, 1.0, 1.0),
            channel: Vec4::ZERO,
            branch: Vec4::ZERO,
            fog: Vec4::ZERO,
            segs: [Vec4::ZERO; SEG_SLOTS],
        }
    }
}

impl BoltDraw {
    /// The segments drawn.
    pub fn count(&self) -> u32 {
        if self.origin.w.is_finite() && self.origin.w >= 1.0 {
            (self.origin.w as u32).min(MAX_SEGMENTS as u32)
        } else {
            0
        }
    }
}

/// The segments a strike draws now: all while the flash lights the branches, the channel alone in
/// its afterglow, none when its channel is dark.
pub fn drawn(channel: Vec3, branch: Vec3, shape: &Shape) -> u32 {
    if !lit(channel) {
        0
    } else if lit(branch) {
        shape.total
    } else {
        shape.channel
    }
}

pub struct BoltPlugin;

impl Plugin for BoltPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "bolt.wesl");
        app.init_resource::<Bolt>()
            .init_resource::<Life>()
            .add_plugins((ExtractComponentPlugin::<BoltDraw>::default(), UniformComponentPlugin::<BoltDraw>::default()))
            .add_systems(Update, strike.after(crate::weather_fx::weather_fx).before(crate::cloud_flash::follow_flash))
            .add_systems(PostUpdate, (attach, follow_camera).chain().after(bevy::camera::CameraUpdateSystems).after(bevy::transform::TransformSystems::Propagate));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app.add_render_command::<Transparent3d, DrawBolt>().add_systems(RenderStartup, init_pipelines).add_systems(
            Render,
            (
                fit_view.in_set(RenderSystems::PrepareViews).after(crate::upscaler::prep::prepare),
                queue_bolt.in_set(RenderSystems::Queue),
                prepare_bind_groups.in_set(RenderSystems::PrepareBindGroups),
            ),
        );
    }
}

/// The bolt goes on the camera that has the near rain (graphics.rs puts it there with Advanced
/// weather) and comes off with it.
#[allow(clippy::type_complexity)]
fn attach(
    mut commands: Commands,
    add: Query<Entity, (With<crate::rain_streaks::RainStreaks>, Without<BoltDraw>)>,
    gone: Query<Entity, (With<BoltDraw>, Without<crate::rain_streaks::RainStreaks>)>,
) {
    for e in &add {
        commands.entity(e).insert(BoltDraw::default());
    }
    for e in &gone {
        commands.entity(e).remove::<BoltDraw>();
    }
}

/// Each frame: the bolt showing, its light, the fog and the camera into the camera's [`BoltDraw`];
/// nothing drawn under water or with no bolt (only the count is cleared, once).
#[allow(clippy::type_complexity)]
pub(crate) fn follow_camera(
    life: Res<Life>,
    submerged: Option<Res<crate::underwater::CameraSubmerged>>,
    mut cams: Query<(&GlobalTransform, Option<&DistanceFog>, &mut BoltDraw), With<FlyCam>>,
) {
    let Ok((gt, fog, mut draw)) = cams.single_mut() else { return };
    let under = submerged.is_some_and(|s| s.0);
    let Some(s) = life.strike.as_ref().filter(|_| !under) else {
        if draw.origin.w != 0.0 {
            draw.origin.w = 0.0;
        }
        return;
    };
    let channel = channel_light(s.light, s.peak, s.age);
    let branch = branch_light(s.light);
    let n = drawn(channel, branch, &s.shape);
    let (air_fog, _, _) = crate::medium_air_grid::camera_air_fog(fog);
    let draw = &mut *draw;
    draw.origin = (s.shape.anchor - gt.translation()).extend(n as f32);
    // x: the render world's ([`fit_view`]).
    draw.look = Vec4::new(draw.look.x, MIN_PIXELS, FOG_SHARE, BRANCH_WIDTH);
    draw.channel = channel.extend(s.shape.channel as f32);
    draw.branch = branch.extend(0.0);
    draw.fog = Vec4::new(air_fog.near, air_fog.far, air_fog.power, air_fog.strength);
    draw.segs = s.shape.segs;
}

/// The view's jittered projection and rotation, its main pass's rectangle (the render size under an
/// upscaler) and its y scale, before the uniform is written (`PrepareResources`).
fn fit_view(mut views: Query<(&mut BoltDraw, &ExtractedView, Option<&TemporalJitter>, Option<&MainPassResolutionOverride>)>) {
    for (mut draw, view, jitter, resolution) in &mut views {
        if draw.count() == 0 {
            continue;
        }
        let viewport = view.main_pass_viewport(resolution).as_vec4().max(Vec4::new(0.0, 0.0, 1.0, 1.0));
        let mut clip_from_view = view.clip_from_view;
        if let Some(jitter) = jitter {
            jitter.jitter_projection(&mut clip_from_view, viewport.zw());
        }
        let mut view_from_world = Mat4::from(view.world_from_view.affine().inverse());
        // Offsets about the camera: the rotation alone.
        view_from_world.w_axis = Vec4::W;
        draw.clip_from_local = clip_from_view * view_from_world;
        draw.viewport = viewport;
        draw.look.x = clip_from_view.y_axis.y.abs().max(1e-4);
    }
}

#[derive(Resource)]
pub(crate) struct BoltPipelines {
    layout: BindGroupLayoutDescriptor,
    base: RenderPipelineDescriptor,
    /// By the target's format and its samples.
    ids: HashMap<(TextureFormat, u32), CachedRenderPipelineId>,
    /// The draw's own key in the phase, which keeps one item to a key.
    key: Entity,
}

/// The draw's bindings for a view this frame; absent while it draws nothing.
#[derive(Component)]
pub(crate) struct BoltBind {
    group: BindGroup,
}

fn init_pipelines(mut commands: Commands, assets: Res<AssetServer>) {
    // bolt.wesl's binding 0: the uniform (no texture, no storage buffer).
    let layout = BindGroupLayoutDescriptor::new("bolt_layout", &BindGroupLayoutEntries::single(ShaderStages::VERTEX_FRAGMENT, uniform_buffer::<BoltDraw>(true)));
    let shader = assets.load("embedded://nvforever/bolt.wesl");
    let base = RenderPipelineDescriptor {
        label: Some("bolt_pipeline".into()),
        layout: vec![layout.clone()],
        vertex: VertexState { shader: shader.clone(), entry_point: Some("bolt_vertex".into()), ..default() },
        fragment: Some(FragmentState { shader, entry_point: Some("bolt_fragment".into()), ..default() }),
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
    commands.insert_resource(BoltPipelines { layout, base, ids: HashMap::default(), key });
}

/// One draw for each view a bolt shows in; none otherwise.
fn queue_bolt(
    draws: Res<DrawFunctions<Transparent3d>>,
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<BoltPipelines>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    views: Query<(Entity, &ExtractedView, &Msaa, &BoltDraw)>,
) {
    for (entity, view, msaa, draw) in &views {
        if draw.count() == 0 {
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
                    // Premultiplied with alpha 0 from the shader: added to what is there.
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
            draw_function: draws.read().id::<DrawBolt>(),
            batch_range: 0..1,
            extra_index: PhaseItemExtraIndex::None,
            indexed: false,
        });
    }
}

fn prepare_bind_groups(
    mut commands: Commands,
    pipelines: Res<BoltPipelines>,
    (cache, device, uniforms): (Res<PipelineCache>, Res<RenderDevice>, Res<ComponentUniforms<BoltDraw>>),
    views: Query<(Entity, &BoltDraw, Has<BoltBind>)>,
) {
    for (entity, draw, bound) in &views {
        let Some(uniform) = uniforms.uniforms().binding().filter(|_| draw.count() > 0) else {
            if bound {
                commands.entity(entity).remove::<BoltBind>();
            }
            continue;
        };
        let layout = cache.get_bind_group_layout(&pipelines.layout);
        let group = device.create_bind_group("bolt_bind_group", &layout, &BindGroupEntries::single(uniform));
        commands.entity(entity).insert(BoltBind { group });
    }
}

type DrawBolt = (SetItemPipeline, DrawBoltRibbons);

/// Six vertices a segment, one instance a segment.
struct DrawBoltRibbons;

impl RenderCommand<Transparent3d> for DrawBoltRibbons {
    type Param = ();
    type ViewQuery = (Option<&'static BoltBind>, Option<&'static DynamicUniformIndex<BoltDraw>>, Option<&'static BoltDraw>);
    type ItemQuery = ();

    fn render<'w>(
        _: &Transparent3d,
        (bind, index, draw): ROQueryItem<'w, '_, Self::ViewQuery>,
        _: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        _: SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let (Some(bind), Some(index), Some(draw)) = (bind, index, draw) else { return RenderCommandResult::Skip };
        let n = draw.count();
        if n == 0 {
            return RenderCommandResult::Skip;
        }
        pass.set_bind_group(0, &bind.group, &[index.index()]);
        pass.draw(0..6, 0..n);
        if !DRAWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
            info!("lightning bolt: first draw ({n} segments, {}x{})", draw.viewport.z, draw.viewport.w);
        }
        RenderCommandResult::Success
    }
}

/// It has drawn once in this run (its one-time log line).
static DRAWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather_fx::{flash_strength, FLASH_SECONDS};

    const DT: f32 = 1.0 / 60.0;
    const WEATHER: u32 = 0x0001_2345;

    fn cam() -> Vec3 {
        Vec3::new(1_000.0, 300.0, -2_000.0)
    }

    fn base() -> f32 {
        cam().y + crate::cloud_shadows::PLANE_ABOVE_GROUND
    }

    /// A frame with the sky's flash `strength` (white light) and the weather's count `serial`.
    fn frame(strength: f32, serial: Option<u32>, dt: f32) -> Frame<'static> {
        Frame {
            advanced: true,
            always: true,
            light: Vec3::splat(strength),
            serial,
            dt,
            place: Some(Place { outdoors: true, worldspace: 1, travel: 0 }),
            cam: cam(),
            base: base(),
            weather: WEATHER,
            rain: None,
        }
    }

    /// The weather's flashes as weather_fx.rs makes them: flash k begins at `starts[k]` seconds
    /// (its count moves on then) and lights by `flash_strength`; `frames` frames of `dt`. The
    /// bolts made, and the frames a bolt shows.
    fn run(life: &mut Life, starts: &[f32], frames: usize, dt: f32, serial: bool) -> (usize, usize) {
        let (mut bolts, mut shown) = (0, 0);
        for k in 0..frames {
            let t = k as f32 * dt;
            let begun: Vec<f32> = starts.iter().copied().filter(|s| *s <= t + 1e-6).collect();
            let count = begun.len() as u32;
            let strength = begun.last().map_or(0.0, |s| flash_strength(t - s));
            let f = frame(strength, serial.then_some(count), dt);
            if life.step(&f) == Struck::Bolt {
                bolts += 1;
            }
            shown += usize::from(life.strike.is_some());
        }
        (bolts, shown)
    }

    /// No flash, no strike; a held flash with its return stroke is one bolt; two flashes are two;
    /// a new flash while one shows is another.
    #[test]
    fn a_bolt_for_each_flash_and_none_without_one() {
        let mut life = Life::default();
        assert_eq!(run(&mut life, &[], 600, DT, true), (0, 0), "no flash");
        let mut life = Life::default();
        let (bolts, shown) = run(&mut life, &[1.0], 120, DT, true);
        assert_eq!(bolts, 1, "one flash, its return stroke and all");
        assert!(shown > 0 && life.strike.is_none(), "drawn, then gone");
        let mut life = Life::default();
        assert_eq!(run(&mut life, &[1.0, 5.0], 600, DT, true).0, 2, "two flashes");
        let mut life = Life::default();
        assert_eq!(run(&mut life, &[1.0, 1.2], 200, DT, true).0, 2, "a flash over a flash");
        // Without the count: the rise of the light, the return stroke's gap no new strike.
        let mut life = Life::default();
        assert_eq!(run(&mut life, &[1.0, 5.0], 600, DT, false).0, 2, "no count");
        let mut life = Life::default();
        assert_eq!(run(&mut life, &[1.0], 480, 1.0 / 240.0, false).0, 1, "no count, fine frames");
        // A count that moves while dark (indoors) is no strike when the light comes on with it unchanged.
        let mut edge = Edge::default();
        assert!(!new_strike(&mut edge, false, Some(0), DT));
        assert!(!new_strike(&mut edge, false, Some(1), DT));
        assert!(!new_strike(&mut edge, true, Some(1), DT));
        assert!(new_strike(&mut edge, true, Some(2), DT));
        // The first frame after a reset, mid-flash: no strike.
        let mut edge = Edge::default();
        assert!(!new_strike(&mut edge, true, Some(9), DT));
    }

    /// The same flashes at 30, 60 and 144 frames a second: the same bolts, shown for the same time
    /// within a frame.
    #[test]
    fn frame_rate_does_not_change_the_bolts() {
        let mut times = Vec::new();
        for fps in [30.0_f32, 60.0, 144.0] {
            let dt = 1.0 / fps;
            let mut life = Life::default();
            let frames = (4.0 * fps) as usize;
            let (bolts, shown) = run(&mut life, &[1.0, 2.5], frames, dt, true);
            assert_eq!(bolts, 2, "{fps}");
            times.push((shown as f32 * dt, dt));
        }
        for (t, dt) in &times {
            // Two flashes, each ending within a frame of either rate.
            assert!((t - times[1].0).abs() <= 4.0 * dt.max(times[1].1) + 1e-4, "{times:?}");
            assert!(*t <= 2.0 * FLASH_SECONDS + 4.0 * dt, "{times:?}");
        }
    }

    /// This file never names the lightning's random numbers: its type, its field or its draws.
    #[test]
    fn the_module_never_touches_the_games_random_numbers() {
        let source = include_str!("bolt.rs");
        for needle in [concat!("Split", "Mix"), concat!(".", "rng"), concat!("fnv_combat::", "rng"), concat!("next_", "f32"), concat!("next_", "u64")] {
            assert!(!source.contains(needle), "{needle}");
        }
        assert!(source.contains("f.flashes"), "only the count is read from the weather's lightning");
    }

    /// The same seed, the same bolt; another seed, another; within its bounds: segments within the
    /// cap, the channel from the top to the foot, nothing under the ground, the branches forking
    /// downward from the channel's points.
    #[test]
    fn the_shape_is_deterministic_and_bounded() {
        let ground = ground_below(cam());
        let mut tops = Vec::new();
        for strikes in 1..200 {
            let seed = strike_seed(strikes, WEATHER, cam());
            let (top, bottom) = place_strike(seed, cam(), base(), ground, None, true).expect("always a bolt");
            let shape = bolt_shape(seed, top, bottom, ground);
            assert_eq!(shape, bolt_shape(seed, top, bottom, ground));
            tops.push(top);
            assert_eq!(top.y, base());
            assert_eq!(bottom.y, ground);
            let d = Vec2::new(top.x - cam().x, top.z - cam().z).length();
            assert!(((REACH.0 - 1.0)..=(REACH.1 + 1.0)).contains(&d), "{strikes}: {d}");
            assert!(Vec2::new(bottom.x - top.x, bottom.z - top.z).length() <= BOTTOM_LEAN * (base() - ground) + 1.0);
            // Counts within the cap.
            assert_eq!(shape.channel as usize, CHANNEL_SEGMENTS);
            assert!((BRANCHES.0..=BRANCHES.1).contains(&shape.branches), "{}", shape.branches);
            assert_eq!(shape.total as usize, CHANNEL_SEGMENTS + shape.branches as usize * BRANCH_SEGMENTS);
            assert!(shape.total as usize <= MAX_SEGMENTS);
            // The channel: connected, from the top to the foot.
            assert_eq!(shape.ends(0).0, top);
            assert!((shape.ends(CHANNEL_SEGMENTS - 1).1 - bottom).length() < 1e-2);
            let channel: Vec<Vec3> = (0..CHANNEL_SEGMENTS).map(|k| shape.ends(k).0).collect();
            for k in 1..CHANNEL_SEGMENTS {
                assert_eq!(shape.ends(k - 1).1, shape.ends(k).0, "{strikes}: joint {k}");
            }
            // Within the displacement's reach of the straight line, and never under the ground.
            let length = (bottom - top).length();
            let reach: f32 = (0..CHANNEL_LEVELS).map(|l| ROUGH_DECAY.powi(l as i32)).sum::<f32>() * CHANNEL_ROUGH * length * std::f32::consts::SQRT_2;
            let axis = (bottom - top).normalize();
            for p in &channel {
                let off = (*p - top) - axis * (*p - top).dot(axis);
                assert!(off.length() <= reach + 1.0, "{strikes}: {}", off.length());
                assert!(((ground - 1e-3)..=(top.y + reach)).contains(&p.y));
            }
            // The branches: each forks at a channel point, goes down and stays connected.
            for b in 0..shape.branches as usize {
                let first = CHANNEL_SEGMENTS + b * BRANCH_SEGMENTS;
                let fork = shape.ends(first).0;
                let k = channel.iter().position(|p| *p == fork).expect("forks at a channel point");
                assert!((FORK_AT.0..=FORK_AT.1).contains(&k), "{k}");
                let tip = shape.ends(first + BRANCH_SEGMENTS - 1).1;
                assert!((ground..fork.y).contains(&tip.y), "downward, above the ground");
                for s in 1..BRANCH_SEGMENTS {
                    assert_eq!(shape.ends(first + s - 1).1, shape.ends(first + s).0);
                }
                assert!(shape.segs[2 * first].w > shape.segs[2 * (first + BRANCH_SEGMENTS - 1) + 1].w, "tapering");
            }
        }
        assert_ne!(tops[0], tops[1], "another strike, another place");
        let (a, b) = (strike_seed(7, WEATHER, cam()), strike_seed(8, WEATHER, cam()));
        let (top, bottom) = place_strike(a, cam(), base(), ground, None, true).unwrap();
        assert_ne!(bolt_shape(a, top, bottom, ground), bolt_shape(b, top, bottom, ground), "another seed, another shape");
        assert_ne!(strike_seed(7, WEATHER, cam()), strike_seed(7, WEATHER + 1, cam()), "another weather");
        assert_ne!(strike_seed(7, WEATHER, cam()), strike_seed(7, WEATHER, cam() + Vec3::X * CELL), "another place");
        assert_eq!(strike_seed(7, WEATHER, cam()), strike_seed(7, WEATHER, cam() + Vec3::Y * 500.0), "the height is not in it");
        const { assert!(CHANNEL_SEGMENTS + BRANCHES.1 as usize * BRANCH_SEGMENTS <= MAX_SEGMENTS) };
    }

    /// The cloud-to-cloud share draws no bolt, about its share of the strikes; so does a cloud
    /// base with too little room under it.
    #[test]
    fn cloud_to_cloud_strikes_draw_nothing() {
        let ground = ground_below(cam());
        let n = 2000;
        let inside = (1..=n).filter(|&s| place_strike(strike_seed(s, WEATHER, cam()), cam(), base(), ground, None, false).is_none()).count();
        let share = inside as f32 / n as f32;
        assert!((share - CLOUD_TO_CLOUD).abs() < 0.05, "{share}");
        assert!(place_strike(strike_seed(1, WEATHER, cam()), cam(), ground + MIN_DROP * 0.5, ground, None, true).is_none(), "no room");
        assert!(place_strike(1, Vec3::NAN, base(), ground, None, true).is_none());
        // A cloud-to-cloud strike in the state: no bolt, nothing published, the count moved on.
        let mut life = Life::default();
        let mut f = frame(0.0, Some(0), DT);
        f.always = false;
        life.step(&f);
        let mut made = (0, 0);
        for count in 1..=200u32 {
            f.light = Vec3::ONE;
            f.serial = Some(count);
            match life.step(&f) {
                Struck::Bolt => made.0 += 1,
                Struck::CloudToCloud => {
                    made.1 += 1;
                    assert!(life.strike.is_none() && life.published().top.is_none() && life.published().top_for(count).is_none());
                }
                Struck::Nothing => panic!("{count}: every new count is a strike"),
            }
        }
        assert_eq!(life.strikes, 200);
        assert!(made.0 > 0 && made.1 > 0, "{made:?}");
    }

    /// The rain: of the places tried, the one where it rains; anywhere when it rains nowhere.
    #[test]
    fn the_bolt_strikes_where_it_rains() {
        let ground = ground_below(cam());
        let dry = crate::rain_haze::RainField::default();
        for s in 1..50 {
            let seed = strike_seed(s, WEATHER, cam());
            assert_eq!(place_strike(seed, cam(), base(), ground, Some(&dry), true), place_strike(seed, cam(), base(), ground, None, true), "dry: the first place");
        }
        let rain = crate::rain_haze::RainField { intensity: 1.0, base: base(), ..default() };
        let mut rainier = 0;
        for s in 1..100 {
            let seed = strike_seed(s, WEATHER, cam());
            let (top, _) = place_strike(seed, cam(), base(), ground, Some(&rain), true).unwrap();
            let picked = rain.rate_at(Vec3::new(top.x, ground, top.z));
            let first = place_strike(seed, cam(), base(), ground, None, true).unwrap().0;
            let at_first = rain.rate_at(Vec3::new(first.x, ground, first.z));
            assert!(picked >= at_first, "{s}: {picked} < {at_first}");
            rainier += usize::from(picked > at_first);
        }
        assert!(rainier > 0, "the rain field moves some strikes");
    }

    /// The light follows the flash's: the branches' is none while it is dark, the channel's none
    /// once the flash is over; the afterglow is the channel's alone and fades.
    #[test]
    fn the_light_follows_the_flash() {
        let peak = Vec3::splat(1.0);
        for k in 0..=20 {
            let s = k as f32 / 20.0;
            assert_eq!(branch_light(Vec3::splat(s)), Vec3::splat(s * BRANCH_GAIN));
            assert!(channel_light(Vec3::splat(s), peak, 1.0).abs_diff_eq(Vec3::splat(s * CORE_GAIN), 1e-6), "past the flash, the light alone");
        }
        assert_eq!(branch_light(Vec3::ZERO), Vec3::ZERO);
        assert_eq!(channel_light(Vec3::ZERO, peak, FLASH_SECONDS), Vec3::ZERO, "over and dark");
        assert_eq!(channel_light(Vec3::ZERO, peak, 2.0), Vec3::ZERO);
        assert_eq!(channel_light(Vec3::NAN, Vec3::NAN, 0.1), Vec3::ZERO);
        // In the return stroke's gap the channel glows on, fading; the branches do not.
        let gap = 0.13;
        assert_eq!(flash_strength(gap), 0.0);
        let glow = channel_light(Vec3::ZERO, peak, gap);
        assert!(glow.x > 0.0 && glow.x < channel_light(Vec3::ZERO, peak, 0.05).x);
        let shape = bolt_shape(3, Vec3::new(0.0, 20_000.0, 30_000.0), Vec3::new(500.0, -3_000.0, 30_000.0), -3_000.0);
        assert_eq!(drawn(glow, branch_light(Vec3::ZERO), &shape), shape.channel, "the channel alone");
        assert_eq!(drawn(channel_light(Vec3::ONE, peak, 0.0), branch_light(Vec3::ONE), &shape), shape.total);
        assert_eq!(drawn(Vec3::ZERO, Vec3::ZERO, &shape), 0);
        // In a run: nothing drawn once the flash is over, and no strike kept.
        let mut life = Life::default();
        run(&mut life, &[0.5], 60, DT, true);
        assert!(life.strike.is_none() && life.published().top.is_none());
        // A light that never ends still drops the bolt at MAX_LIFE.
        let mut life = Life::default();
        life.step(&frame(0.0, Some(0), DT));
        life.step(&frame(1.0, Some(1), DT));
        assert!(life.strike.is_some());
        for _ in 0..((MAX_LIFE / DT) as usize + 2) {
            life.step(&frame(1.0, Some(1), DT));
        }
        assert!(life.strike.is_none(), "bounded");
    }

    /// Advanced weather off: no bolt, nothing kept, nothing published; on again, phase 3's flashes
    /// draw bolts again.
    #[test]
    fn off_is_off() {
        let mut life = Life::default();
        life.step(&frame(0.0, Some(0), DT));
        assert_eq!(life.step(&frame(1.0, Some(1), DT)), Struck::Bolt);
        let mut off = frame(1.0, Some(2), DT);
        off.advanced = false;
        for _ in 0..10 {
            assert_eq!(life.step(&off), Struck::Nothing);
        }
        assert!(life.is_clear());
        assert_eq!(life.published(), Bolt::default());
        assert_eq!(life.published().top_for(2), None);
        assert_eq!(parse_aid(Some("0")), Aid::Off);
        assert_eq!(parse_aid(Some(" OFF ")), Aid::Off);
        assert_eq!(parse_aid(Some("always")), Aid::Always);
        assert_eq!(parse_aid(Some("log")), Aid::Log);
        assert_eq!(parse_aid(None), Aid::Plain);
        assert_eq!(parse_aid(Some("x")), Aid::Plain);
        // The draw's count with no bolt.
        assert_eq!(BoltDraw::default().count(), 0);
    }

    /// A travel (another worldspace, or a fast travel outdoors) drops the bolt and starts the count
    /// again; a trip indoors and back does not.
    #[test]
    fn travel_resets_the_bolt() {
        let mut life = Life::default();
        life.step(&frame(0.0, Some(0), DT));
        assert_eq!(life.step(&frame(1.0, Some(1), DT)), Struck::Bolt);
        assert_eq!(life.strikes, 1);
        let mut moved = frame(1.0, Some(1), DT);
        moved.place = Some(Place { outdoors: true, worldspace: 1, travel: 1 });
        life.step(&moved);
        assert!(life.strike.is_none() && life.strikes == 0);
        let mut other = moved;
        other.place = Some(Place { outdoors: true, worldspace: 2, travel: 1 });
        other.serial = Some(2);
        life.step(&other);
        assert_eq!(life.strikes, 0, "the first frame after a travel is no strike");
        // Indoors and back out: no reset.
        let mut life = Life::default();
        life.step(&frame(0.0, Some(0), DT));
        life.step(&frame(1.0, Some(1), DT));
        let mut inside = frame(0.0, Some(1), DT);
        inside.place = Some(Place { outdoors: false, worldspace: 9, travel: 0 });
        life.step(&inside);
        life.step(&frame(0.0, Some(1), DT));
        assert_eq!(life.strikes, 1);
    }

    /// After the distant rain, outside the sky's and the first band.
    #[test]
    fn the_bolt_sorts_after_the_haze() {
        use nvf_assets::nif_material::sorts_first;
        const { assert!(-SORT_DISTANCE > crate::rain_haze::SORT_BIAS) };
        assert!(!sorts_first(-SORT_DISTANCE) && !crate::sky::sorts_with_sky(-SORT_DISTANCE));
    }

    /// The uniform's fields, in order, as bolt.wesl declares `Bolt`, and the constants the CPU side
    /// shares with the shader.
    #[test]
    fn the_shader_declares_the_uniform_and_the_constants_as_the_cpu_side_has_them() {
        let source = include_str!("bolt.wesl").replace("\r\n", "\n");
        let start = source.find("struct Bolt {").expect("struct Bolt");
        let end = start + source[start..].find("\n}").expect("the struct's end");
        let fields: Vec<&str> = source[start..end].lines().skip(1).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect();
        let names = ["origin", "look", "viewport", "channel", "branch", "fog"];
        let mut expected = vec!["clip_from_local: mat4x4<f32>,".to_string()];
        expected.extend(names.iter().map(|n| format!("{n}: vec4<f32>,")));
        expected.push(format!("segs: array<vec4<f32>, {SEG_SLOTS}>,"));
        assert_eq!(fields, expected);
        assert_eq!(BoltDraw::min_size().get(), 64 + (names.len() + SEG_SLOTS) as u64 * 16);
        for (name, v) in [("BOLT_GLOW_SCALE", GLOW_SCALE), ("BOLT_GLOW_SHARE", GLOW_SHARE)] {
            let line = source.lines().find(|l| l.starts_with(&format!("const {name}: f32 = "))).unwrap_or_else(|| panic!("{name}"));
            let value: f32 = line.rsplit(' ').next().and_then(|t| t.trim_end_matches(';').parse().ok()).unwrap_or_else(|| panic!("{line}"));
            assert_eq!(value, v, "{name}");
        }
        assert!(source.contains(&format!("const BOLT_SEG_SLOTS: u32 = {SEG_SLOTS}u;")));
        assert!(source.contains("@group(0) @binding(0) var<uniform> bolt: Bolt;"));
        assert!(source.contains("fn bolt_vertex(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> BoltOut"));
        assert!(source.contains("fn bolt_fragment(in: BoltOut) -> @location(0) vec4<f32>"));
        // Added, never covering: alpha 0 under premultiplied blending.
        assert!(source.contains("return vec4<f32>(max(in.light, vec3<f32>(0.0)) * k, 0.0);"));
        // Under MSAA the edge would extrapolate past the ribbon.
        assert!(source.contains("@interpolate(perspective, centroid) across"));
        assert!(!source.contains("var<storage"), "no storage buffers: weak devices lack them in the vertex stage");
    }

    /// bolt.wesl composed as Bevy composes it validates with naga and binds what the layout has.
    #[test]
    fn the_shader_composes_and_validates() {
        use crate::mesh_blend_shader_tests::{compose, vendored_modules};
        let mut modules = vendored_modules();
        modules.push(("embedded://nvforever/bolt.wesl".to_string(), include_str!("bolt.wesl").into()));
        let source = compose(&modules, "embedded://nvforever/bolt.wesl", &[]);
        let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        for entry in ["bolt_vertex", "bolt_fragment"] {
            assert!(module.entry_points.iter().any(|e| e.name == entry), "{entry}");
        }
        let bound: std::collections::BTreeSet<_> = module.global_variables.iter().filter_map(|(_, v)| v.binding.as_ref().map(|b| (b.group, b.binding))).collect();
        assert_eq!(bound, [(0, 0)].into());
    }
}
