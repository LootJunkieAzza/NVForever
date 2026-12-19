//! Localized storm fronts (Advanced weather; docs/design/weather-wind.md). An engineering choice
//! of NVForever's own, not a fact about the original game [design].
//!
//! While the engine's own weather change fades a rain weather in over a dry one (or out to one),
//! the rain no longer comes and goes everywhere at once: it arrives as a front crossing the land
//! with the wind and leaves the same way. The change itself (its timing, its target, the weather's
//! intensity `rain_haze::sky_fall` gives) is untouched; the front only says where, at this moment
//! of the change, that rain falls. Everything that reads the local rain share
//! (`rain_haze::RainField::share_at` / `rate_at`, `rain_haze::LocalRain`: the drops by distance,
//! the haze curtains seen from afar, the ground map, splashes, runoff, open water, the gear and
//! the actors) sees it through that one API [design; after Weick and Zhou, "Simulating Tropical
//! Weather in Far Cry 6", GDC 2022, guide section 05 (share final weather signals, slide 28) and
//! section 30 (a world-space weather map carried by the weather's wind, slide 81); the talk's
//! weather is regional and forecast-driven (sections 01-04), a moving local front is an NVForever
//! adaptation; no code or numbers taken].
//!
//! - **The front** ([`FrontNow::share`], storm_front.wesl `nvf_front_share`, the same arithmetic):
//!   a line across the wind, bent by a low sine across it ([`BEND`], per change from a hash of its
//!   own, [`seed_of`], never the lightning RNG), at `d` units downwind of where the change began
//!   ([`Latch::anchor`], the camera's place then). Ahead of the leading edge no rain; across
//!   [`EDGE_WIDTH`] it rises (sprinkles first); behind it the weather's full rain, and in a
//!   thunderstorm a band [`CORE_GAIN`] heavier just behind the edge ([`CORE_WIDTH`]). Fading out,
//!   a trailing edge moves the same way and leaves dry land upwind.
//! - **Where the edge stands** is a pure function of how much of the weather's fall shows now
//!   (`rain_haze::fall_share`, the engine's ramp): at none it lies upwind of the band of land the
//!   change crosses ([`Latch::half`] each side of the anchor), at all of it downwind past the core
//!   band ([`lead_edge`], [`trail_edge`]). So the front crosses that band within the change's
//!   own ramp, at [`Latch::speed`] (the band's width over the ramp's real seconds), and once the
//!   change is over the share is exactly 1 again: the weather's own mean, no rain added or lost.
//! - **The band's width** comes from the wind: its speed times the ramp's seconds
//!   ([`half_span`], held to [`HALF_SPAN`]), so a strong wind brings a fast, wide front and a calm
//!   a slow, narrow one that still covers what the camera sees.
//! - **The share** behind the front is the weather's full rain over its rain now (1 over the
//!   ramp, at most [`SHARE_MOST`]), so `intensity x share` (what every consumer takes) is the full
//!   rain behind the front and nothing ahead of it.
//! - **Latched** ([`FrontTrack`]): the anchor, the heading (the wind's, else the clouds') and the
//!   band's width are taken when the change starts and kept; a turn or a reversal of the wind
//!   later never moves the front. A change first seen already under way (a load, Advanced weather
//!   switched on), a travel, another world or a jump ([`FrontTrack::step`]'s `again`:
//!   rain_haze.rs `starts_again`) count the front as passed: the share is 1 and the rain fades as
//!   the engine's own ramp has it. A trip indoors and back keeps the front.
//! - **Not**: snow, ash and dust (rain only, `rain_haze::fall_kind`); a change between two
//!   falling weathers (the rain goes on); a Code Mods precipitation layer; Advanced weather off
//!   (rain_haze.rs publishes [`FrontNow::default`]: 1 everywhere). The engine's own precipitation
//!   particles (weather_fx.rs) are not changed.
//!
//! Test aid `NVF_STORM_FRONT=0`: no front (the share 1, the rain fading in everywhere at once), to
//! compare. With `NVF_RAIN_HAZE=log` the rain's log line carries the front's share at the camera.

use crate::rain_haze::{fall_kind, fall_share, Kind};
use crate::sky::SkyState;
use crate::weather_fx::Role;
use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::prelude::*;
use fnv_world::sky::{smoothstep, Weather};

/// storm_front.wesl, imported by rain_haze.wesl as `nvforever::storm_front`.
pub(crate) const SHADER: Handle<Shader> = uuid_handle!("c3a1f2d4-7b8e-4e61-9a2f-5d0b6e3c8f17");

/// The soft leading (and trailing) edge's width (game units) [design: about 90 m at the engine's
/// ~70 units a metre; a companion a few metres ahead is reached a moment later, not at once].
pub const EDGE_WIDTH: f32 = 6_144.0;
/// The core band behind the leading edge (game units) and how much heavier it is in a full
/// thunderstorm (`WindState::storm` 1; a shower has none) [design].
pub const CORE_WIDTH: f32 = 8_192.0;
pub const CORE_GAIN: f32 = 0.6;
/// The bend's amplitude (game units) and the range of its wavelength across the wind [design: a
/// broad curve, not a ruler line].
pub const BEND: f32 = 4_096.0;
pub const BEND_WAVE: (f32, f32) = (49_152.0, 98_304.0);
/// Half the width of the band of land the front crosses, along the wind (game units) [design: at
/// least some 350 m, so what the camera's drops and near haze cover is crossed even in a calm; at
/// most some 940 m, so the land far beyond does not wait long for the change's end].
pub const HALF_SPAN: (f32, f32) = (24_576.0, 65_536.0);
/// The most the share may reach (the weather's full rain over a ramp just begun) [design].
pub const SHARE_MOST: f32 = 64.0;
/// An edge that is not there: far enough that the share is 1 on its side everywhere.
const NO_EDGE: f32 = 1.0e8;
/// A fade that fell back by more than this between frames is a new change with the same weathers.
const RESTART: f32 = 0.25;
/// A wind slower than this (units a second) has no heading of its own: the clouds' is taken.
const CALM: f32 = 1.0;

/// Which edge crosses the land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// A rain weather fading in over a dry one: the rain arrives.
    Lead,
    /// A rain weather fading out to a dry one: the rain leaves.
    Trail,
}

/// A weather change that has a front this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    /// The weathers' form IDs (outgoing, incoming): the change's identity.
    pub key: (u32, u32),
    pub edge: Edge,
    /// How much of the rain weather's fall shows now (0..1, `rain_haze::fall_share`).
    pub share: f32,
    /// The change's progress (`SkyState::fade`, 0..1).
    pub fade: f32,
    /// Real seconds the rain's ramp takes (the change's length times the share of it the fall
    /// ramps over) [documented: fnv_world::sky::Weather::transition_seconds, at TimeScale 30].
    pub ramp_secs: f32,
}

/// The change with a front, if this frame has one: a rain weather fading in over one where
/// nothing falls ([`Edge::Lead`]) or out to one ([`Edge::Trail`]). `None` in steady weather,
/// between two falling weathers, for snow or ash, and under a Code Mods precipitation layer.
/// Indoors too the change is reported, so a trip inside keeps the front's latch.
pub fn change_of(sky: &SkyState) -> Option<Change> {
    if sky.codemod_override.as_deref().and_then(|o| o.precipitation.as_ref()).is_some() {
        return None;
    }
    let prev = sky.prev.as_ref()?;
    let fade = if sky.fade.is_finite() { sky.fade.clamp(0.0, 1.0) } else { 1.0 };
    let rain = |w: &Weather| fall_kind(w) == Some(Kind::Rain);
    let dry = |w: &Weather| fall_kind(w).is_none();
    let (edge, share, ramp) = if rain(&sky.weather) && dry(prev) {
        (Edge::Lead, fall_share(&sky.weather, Role::Incoming(fade)), ramp_share(&sky.weather, Edge::Lead))
    } else if rain(prev) && dry(&sky.weather) {
        (Edge::Trail, fall_share(prev, Role::Outgoing(fade)), ramp_share(prev, Edge::Trail))
    } else {
        return None;
    };
    let secs = sky.weather_visual_overrides.transition_seconds.filter(|s| s.is_finite() && *s > 0.0).unwrap_or_else(|| sky.weather.transition_seconds());
    let ramp_secs = if (secs * ramp).is_finite() { (secs * ramp).max(0.0) } else { 0.0 };
    Some(Change { key: (prev.form_id, sky.weather.form_id), edge, share, fade, ramp_secs })
}

/// The share of the change over which a weather's fall ramps (`rain_haze::fall_share`): from its
/// begin byte to the end coming in, from the start to its end byte going out; all of it without a
/// precipitation model.
fn ramp_share(w: &Weather, edge: Edge) -> f32 {
    if w.precipitation_model.is_none() {
        return 1.0;
    }
    match edge {
        Edge::Lead => 1.0 - f32::from(w.precipitation_fade.0) / 255.0,
        Edge::Trail => f32::from(w.precipitation_fade.1) / 255.0,
    }
}

/// Half the band's width for a wind of `speed` units a second over a ramp of `secs`: half the way
/// the wind goes in that time, held to [`HALF_SPAN`].
pub fn half_span(speed: f32, secs: f32) -> f32 {
    let w = 0.5 * speed * secs;
    if w.is_finite() { w.clamp(HALF_SPAN.0, HALF_SPAN.1) } else { HALF_SPAN.0 }
}

/// Where an edge stands at the ramp's start, upwind of the anchor (game units): past the band,
/// its bend and the soft edge, with half a soft edge to spare so no rounding leaves a trace.
fn reach(half: f32) -> f32 {
    half + BEND + EDGE_WIDTH
}

/// How far the leading edge goes over the ramp (game units): across the band and its core band
/// behind it, with half a soft edge to spare.
pub fn lead_travel(half: f32) -> f32 {
    2.0 * reach(half) + 0.5 * EDGE_WIDTH + CORE_WIDTH
}

/// How far the trailing edge goes over the ramp (game units).
pub fn trail_travel(half: f32) -> f32 {
    2.0 * reach(half)
}

/// The leading edge's distance downwind of the anchor with `share` of the fall showing: at none,
/// upwind of all the band (bend and soft edge included); at all, downwind of it by the core band
/// too, so nothing of the front is left over it when the change ends.
pub fn lead_edge(share: f32, half: f32) -> f32 {
    -reach(half) + share.clamp(0.0, 1.0) * lead_travel(half)
}

/// The trailing edge's distance downwind of the anchor: upwind of all the band while all the
/// fall shows, downwind of it when none does; rain stays downwind of it.
pub fn trail_edge(share: f32, half: f32) -> f32 {
    -reach(half) + (1.0 - share.clamp(0.0, 1.0)) * trail_travel(half)
}

/// The heading the front moves on: the wind's, else (a calm or no wind) the clouds', else +x.
pub fn heading_of(velocity: Vec2, cloud: Vec2) -> Vec2 {
    if velocity.is_finite() && velocity.length() > CALM {
        velocity.normalize()
    } else {
        cloud.try_normalize().unwrap_or(Vec2::X)
    }
}

/// The change's own seed: FNV-1a over its weathers' form IDs and the anchor's 4,096-unit cell. A
/// hash of its own, never the lightning RNG (weather_fx.rs `step_lightning` draws are untouched).
pub fn seed_of(key: (u32, u32), anchor: Vec2) -> u32 {
    let cell = (anchor / 4_096.0).floor();
    let cell = if cell.is_finite() { cell.as_ivec2() } else { IVec2::ZERO };
    let bytes = key.0.to_le_bytes().into_iter().chain(key.1.to_le_bytes()).chain(cell.x.to_le_bytes()).chain(cell.y.to_le_bytes());
    bytes.fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// The bend from a seed: its wavenumber across the wind (per unit) and its phase.
fn bend_of(seed: u32) -> (f32, f32) {
    let u = (seed & 0xffff) as f32 / 65_536.0;
    let v = (seed >> 16) as f32 / 65_536.0;
    let wave = BEND_WAVE.0 + (BEND_WAVE.1 - BEND_WAVE.0) * u;
    (std::f32::consts::TAU / wave, std::f32::consts::TAU * v)
}

/// What a change's front keeps from its start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Latch {
    pub key: (u32, u32),
    /// Where the change began (world x, z: the camera's place then).
    pub anchor: Vec2,
    /// The way the front moves (unit, world x, z).
    pub heading: Vec2,
    /// Half the band's width along the wind (game units, [`half_span`]).
    pub half: f32,
    pub seed: u32,
    /// The front counts as passed (seen first under way, a travel, a jump): no front.
    pub passed: bool,
    /// The ramp's real seconds ([`Change::ramp_secs`]).
    pub ramp_secs: f32,
    /// The change's progress last frame (a restart: [`RESTART`]).
    fade: f32,
}

impl Latch {
    /// The leading edge's speed (game units a second): its travel over the ramp's seconds; 0 for a
    /// ramp of no length.
    pub fn speed(&self) -> f32 {
        if self.ramp_secs > 0.0 { lead_travel(self.half) / self.ramp_secs } else { 0.0 }
    }
}

/// The front's latch between frames: one owner, rain_haze.rs `follow_weather`'s state, reset with
/// it when Advanced weather goes off; not saved.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrontTrack {
    latch: Option<Latch>,
    /// What the frame before saw: `None` nothing yet, `Some(None)` no change with a front,
    /// `Some(Some(key))` that change.
    seen: Option<Option<(u32, u32)>>,
}

impl FrontTrack {
    /// This frame: `change` ([`change_of`]), the camera's place `cam` (world x, z), the wind's
    /// velocity and the clouds' heading (world x, z), and `again` (a travel, another world or a
    /// jump: rain_haze.rs `starts_again`). A change whose start this track saw is latched there;
    /// one first seen under way, or any after `again`, counts as passed. Returns the latch and
    /// whether it was made this frame.
    pub fn step(&mut self, change: Option<&Change>, cam: Vec2, velocity: Vec2, cloud: Vec2, again: bool) -> (Option<Latch>, bool) {
        let seen = self.seen.replace(change.map(|c| c.key));
        let Some(c) = change else {
            self.latch = None;
            return (None, false);
        };
        let restarted = self.latch.is_some_and(|l| l.key == c.key && c.fade + RESTART < l.fade);
        let fresh = restarted || self.latch.is_none_or(|l| l.key != c.key);
        if fresh {
            // Its start was seen: the frame before had no such change (or this is a new one).
            let saw_start = restarted || matches!(seen, Some(before) if before != Some(c.key));
            let speed = if velocity.is_finite() { velocity.length() } else { 0.0 };
            let anchor = if cam.is_finite() { cam } else { Vec2::ZERO };
            self.latch = Some(Latch {
                key: c.key,
                anchor,
                heading: heading_of(velocity, cloud),
                half: half_span(speed, c.ramp_secs),
                seed: seed_of(c.key, anchor),
                passed: !saw_start,
                ramp_secs: c.ramp_secs,
                fade: c.fade,
            });
        }
        if let Some(l) = self.latch.as_mut() {
            l.passed |= again;
            l.fade = c.fade;
        }
        (self.latch, fresh)
    }
}

/// The front this frame, as the shader takes it (rain_haze.rs `RainHaze::front_at`, `front`,
/// `front_bend`; storm_front.wesl `nvf_front_share`'s `at`, `edge`, `bend`). The default is no
/// front: the share 1 everywhere.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrontNow {
    /// xy: the anchor (world x, z); zw: the heading (unit).
    pub at: Vec4,
    /// x: the leading edge, y: the trailing edge (units downwind of the anchor); z: the scale (the
    /// full rain over the rain now; 0 no front); w: the core band's gain.
    pub edge: Vec4,
    /// x: the bend's wavenumber across the wind, y: its phase, z: its amplitude (units).
    pub bend: Vec4,
}

impl FrontNow {
    /// The front of `latch` with `share` of the rain weather's fall showing ([`Change::share`]),
    /// in a thunderstorm of `storm` (0-1, the core band's weight). None when the front has passed
    /// or nothing falls yet.
    pub fn new(latch: &Latch, edge: Edge, share: f32, storm: f32) -> FrontNow {
        if latch.passed || !share.is_finite() || share <= 0.0 || !latch.half.is_finite() {
            return FrontNow::default();
        }
        let share = share.min(1.0);
        let storm = if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 };
        let (lead, trail, core) = match edge {
            Edge::Lead => (lead_edge(share, latch.half), -NO_EDGE, CORE_GAIN * storm),
            Edge::Trail => (NO_EDGE, trail_edge(share, latch.half), 0.0),
        };
        let (k, phase) = bend_of(latch.seed);
        FrontNow {
            at: Vec4::new(latch.anchor.x, latch.anchor.y, latch.heading.x, latch.heading.y),
            edge: Vec4::new(lead, trail, 1.0 / share.max(1.0 / SHARE_MOST), core),
            bend: Vec4::new(k, phase, BEND, 0.0),
        }
    }

    /// The share of the weather's rain now at `xz` (world x, z) (storm_front.wesl
    /// `nvf_front_share`, the same arithmetic in the same order): 0 ahead of the leading edge, the
    /// scale behind it, heavier in the core band; 0 upwind of the trailing edge; 1 exactly with no
    /// front.
    pub fn share(&self, xz: Vec2) -> f32 {
        let (at, edge, bend) = (self.at, self.edge, self.bend);
        if edge.z <= 0.0 {
            return 1.0;
        }
        if !xz.is_finite() {
            return 1.0;
        }
        let rel = xz - Vec2::new(at.x, at.y);
        let along = rel.x * at.z + rel.y * at.w;
        let across = rel.x * -at.w + rel.y * at.z;
        let d = along + bend.z * (across * bend.x + bend.y).sin();
        let behind = edge.x - d;
        let soft = 0.5 * EDGE_WIDTH;
        let lead = smoothstep(-soft, soft, behind);
        let band = smoothstep(0.0, EDGE_WIDTH, behind) * (1.0 - smoothstep(EDGE_WIDTH, EDGE_WIDTH + CORE_WIDTH, behind));
        let trail = smoothstep(-soft, soft, d - edge.y);
        (lead * (1.0 + edge.w * band) * trail * edge.z).min(SHARE_MOST)
    }

    /// How far the rain of this change has reached `xz` (world x, z), 0..1: 0 ahead of a leading
    /// edge (the rain has not come yet), 1 behind it, the same soft edge as [`Self::share`]; 1
    /// with no front and everywhere about a trailing edge (the land the rain leaves was rained
    /// on). For the stores a place newly looked at starts from (rain_ground.rs): ahead of an
    /// arriving front dry, behind it the regional stores [design: an NVForever adaptation].
    pub fn reached(&self, xz: Vec2) -> f32 {
        let (at, edge, bend) = (self.at, self.edge, self.bend);
        if edge.z <= 0.0 || !xz.is_finite() {
            return 1.0;
        }
        let rel = xz - Vec2::new(at.x, at.y);
        let along = rel.x * at.z + rel.y * at.w;
        let across = rel.x * -at.w + rel.y * at.z;
        let d = along + bend.z * (across * bend.x + bend.y).sin();
        let soft = 0.5 * EDGE_WIDTH;
        smoothstep(-soft, soft, edge.x - d)
    }
}

/// The test aid `NVF_STORM_FRONT=0` (or `off`): no front.
pub fn switched_off() -> bool {
    *OFF
}

static OFF: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| matches!(std::env::var("NVF_STORM_FRONT").ok().map(|v| v.trim().to_ascii_lowercase()).as_deref(), Some("0" | "off")));

/// Registers storm_front.wesl for rain_haze.wesl's import (called from rain_haze.rs
/// `RainHazePlugin`).
pub(crate) fn load_shader(app: &mut App) {
    load_internal_asset!(app, SHADER, "storm_front.wesl", |s, _| Shader::from_wesl(s, "embedded://nvforever/storm_front.wesl"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rain() -> Weather {
        Weather { form_id: 0x10, classification: 4, precipitation_model: Some("effects\\rain.nif".into()), precipitation_fade: (52, 128), ..default() }
    }

    fn clear() -> Weather {
        Weather { form_id: 0x20, classification: 1, ..default() }
    }

    fn snow() -> Weather {
        Weather { form_id: 0x30, classification: 8, precipitation_model: Some("snow.nif".into()), ..default() }
    }

    /// A latch as a change seen from its start would have.
    fn latch(heading: Vec2) -> Latch {
        let mut t = FrontTrack::default();
        let c = Change { key: (1, 2), edge: Edge::Lead, share: 0.0, fade: 0.0, ramp_secs: 120.0 };
        t.step(None, Vec2::ZERO, Vec2::ZERO, Vec2::X, false);
        let (l, made) = t.step(Some(&c), Vec2::new(1_000.0, -2_000.0), heading * 600.0, Vec2::Y, false);
        assert!(made);
        let l = l.expect("latched");
        assert!(!l.passed, "its start was seen");
        l
    }

    /// The place `d` units downwind of the anchor, on the line through it (no bend there beyond a
    /// constant offset).
    fn downwind(l: &Latch, d: f32) -> Vec2 {
        l.anchor + l.heading * d
    }

    #[test]
    fn no_front_is_one_everywhere() {
        let none = FrontNow::default();
        for k in 0..200 {
            let p = Vec2::new(k as f32 * 977.0 - 90_000.0, k as f32 * -613.0 + 40_000.0);
            assert_eq!(none.share(p), 1.0);
        }
        assert_eq!(none.share(Vec2::NAN), 1.0);
        // A passed front, a share of nothing or no number: none.
        let mut l = latch(Vec2::X);
        assert_eq!(FrontNow::new(&l, Edge::Lead, 0.0, 0.0), FrontNow::default());
        assert_eq!(FrontNow::new(&l, Edge::Lead, f32::NAN, 0.0), FrontNow::default());
        l.passed = true;
        assert_eq!(FrontNow::new(&l, Edge::Lead, 0.5, 1.0), FrontNow::default());
    }

    /// Ahead of the leading edge nothing, behind it the full rain over the rain now (so the rate,
    /// intensity x share, is the weather's full rain), rising monotonically across the soft edge.
    #[test]
    fn the_leading_edge_rises_from_nothing_to_the_full_rain() {
        let l = latch(Vec2::new(0.6, 0.8));
        for share in [0.1, 0.35, 0.7, 0.95] {
            let f = FrontNow::new(&l, Edge::Lead, share, 0.0);
            let edge = f.edge.x;
            let offset = BEND * f.bend.y.sin();
            // Along the line through the anchor the bend is a constant offset.
            let at = |d: f32| f.share(downwind(&l, d - offset));
            assert_eq!(at(edge + EDGE_WIDTH), 0.0, "{share}: ahead");
            let behind = at(edge - EDGE_WIDTH);
            assert!((behind - 1.0 / share).abs() < 1e-4 * behind, "{share}: behind {behind}");
            assert!((share * behind - 1.0).abs() < 1e-4, "{share}: the full rain behind");
            let mut last = f32::MAX;
            for k in 0..=200 {
                let d = edge - EDGE_WIDTH + k as f32 * EDGE_WIDTH * 2.0 / 200.0;
                let v = at(d);
                assert!(v <= last + 1e-5, "{share} {d}: not monotone");
                last = v;
            }
        }
        // The scale is held below SHARE_MOST.
        let f = FrontNow::new(&l, Edge::Lead, 1.0e-6, 0.0);
        assert!(f.edge.z <= SHARE_MOST);
    }

    /// Two places along the wind are reached in order, the second later by their distance over
    /// the front's speed; the front has crossed all the band within the ramp.
    #[test]
    fn places_downwind_are_reached_in_order_at_the_fronts_speed() {
        let l = latch(Vec2::new(-0.8, 0.6));
        let ramp = l.ramp_secs;
        let speed = l.speed();
        assert!((speed - lead_travel(l.half) / ramp).abs() < 1e-3);
        // The time (seconds into the ramp) the share at `d` first reaches half the scale.
        let reached = |d: f32| {
            let steps = 20_000;
            (0..=steps)
                .map(|k| k as f32 / steps as f32 * ramp)
                .find(|t| {
                    let f = FrontNow::new(&l, Edge::Lead, (t / ramp).max(1e-6), 0.0);
                    let offset = BEND * f.bend.y.sin();
                    f.share(downwind(&l, d - offset)) >= 0.5 * f.edge.z
                })
                .expect("reached within the ramp")
        };
        let (near, far) = (-700.0, 2_800.0);
        let (a, b) = (reached(near), reached(far));
        assert!(a < b, "{a} {b}");
        let want = (far - near) / speed;
        assert!(((b - a) - want).abs() < 2.0 * ramp / 20_000.0 + 1e-3, "{} against {want}", b - a);
        // All the band (bend included) is behind the front, past its core band, at the ramp's end.
        let end = FrontNow::new(&l, Edge::Lead, 1.0, 1.0);
        for k in 0..=100 {
            for across in [-30_000.0, 0.0, 41_000.0] {
                let d = -l.half + k as f32 * 2.0 * l.half / 100.0;
                let p = l.anchor + l.heading * d + Vec2::new(-l.heading.y, l.heading.x) * across;
                assert_eq!(end.share(p), 1.0, "{d} {across}");
            }
        }
        // And none of it at the ramp's start.
        let start = FrontNow::new(&l, Edge::Lead, 1e-6, 0.0);
        for k in 0..=100 {
            let d = -l.half + k as f32 * 2.0 * l.half / 100.0;
            assert_eq!(start.share(downwind(&l, d)), 0.0, "{d}");
        }
    }

    /// In a thunderstorm a heavier core band follows just behind the leading edge; a shower has
    /// none, and fading out has none.
    #[test]
    fn a_storm_has_a_core_band_behind_the_edge() {
        let l = latch(Vec2::X);
        let (shower, storm) = (FrontNow::new(&l, Edge::Lead, 0.5, 0.0), FrontNow::new(&l, Edge::Lead, 0.5, 1.0));
        let offset = BEND * storm.bend.y.sin();
        let at = |f: &FrontNow, behind: f32| f.share(downwind(&l, f.edge.x - behind - offset));
        let core = at(&storm, EDGE_WIDTH);
        assert!((core - 2.0 * (1.0 + CORE_GAIN)).abs() < 1e-3, "{core}");
        assert!((at(&shower, EDGE_WIDTH) - 2.0).abs() < 1e-4);
        assert!((at(&storm, EDGE_WIDTH + CORE_WIDTH + 100.0) - 2.0).abs() < 1e-4, "the core band ends");
        assert_eq!(FrontNow::new(&l, Edge::Trail, 0.5, 1.0).edge.w, 0.0);
    }

    /// How far the rain has reached: 0 ahead of a leading edge, 1 behind it, rising with the
    /// share; 1 with no front and about a trailing edge (that land was rained on).
    #[test]
    fn the_rain_has_reached_the_land_behind_the_leading_edge_only() {
        let l = latch(Vec2::new(0.6, 0.8));
        let f = FrontNow::new(&l, Edge::Lead, 0.4, 1.0);
        let offset = BEND * f.bend.y.sin();
        let at = |d: f32| downwind(&l, d - offset);
        assert_eq!(f.reached(at(f.edge.x + EDGE_WIDTH)), 0.0, "ahead");
        assert_eq!(f.reached(at(f.edge.x - EDGE_WIDTH)), 1.0, "behind");
        for d in [-30_000.0, -5_000.0, 0.0, 5_000.0, 30_000.0] {
            let (r, s) = (f.reached(at(d)), f.share(at(d)));
            assert!((0.0..=1.0).contains(&r), "{d}: {r}");
            assert_eq!(r == 0.0, s == 0.0, "{d}: reached where it rains");
        }
        assert_eq!(FrontNow::default().reached(Vec2::new(1.0e4, -3.0e4)), 1.0);
        assert_eq!(f.reached(Vec2::NAN), 1.0);
        let trail = FrontNow::new(&l, Edge::Trail, 0.3, 0.0);
        for d in [-60_000.0, 0.0, 60_000.0] {
            assert_eq!(trail.reached(downwind(&l, d)), 1.0, "{d}");
        }
    }

    /// Fading out, the rain leaves downwind: upwind places dry first, and at the start of the ramp
    /// all the band still has the full rain.
    #[test]
    fn the_trailing_edge_leaves_downwind() {
        let l = latch(Vec2::new(0.0, -1.0));
        let start = FrontNow::new(&l, Edge::Trail, 1.0, 0.0);
        for k in 0..=50 {
            let d = -l.half + k as f32 * 2.0 * l.half / 50.0;
            assert_eq!(start.share(downwind(&l, d)), 1.0, "{d}");
        }
        let dry_at = |d: f32| {
            (0..=10_000)
                .map(|k| 1.0 - k as f32 / 10_000.0)
                .find(|&s| {
                    let f = FrontNow::new(&l, Edge::Trail, s.max(1e-6), 0.0);
                    let offset = BEND * f.bend.y.sin();
                    f.share(downwind(&l, d - offset)) < 0.5 * f.edge.z
                })
                .expect("dries within the ramp")
        };
        // A share falling over the ramp: the upwind place dries at a larger share (earlier).
        assert!(dry_at(-3_000.0) > dry_at(3_000.0));
        let mid = FrontNow::new(&l, Edge::Trail, 0.5, 0.0);
        assert!(mid.edge.y > start.edge.y, "the edge moves downwind");
    }

    /// The change's front: a rain weather into a dry one or out to one; none for steady weather,
    /// rain into rain, snow, or a Code Mods layer; its share is the engine's own ramp.
    #[test]
    fn only_a_rain_weather_meeting_a_dry_one_has_a_front() {
        let mut sky = SkyState::default();
        sky.weather = rain();
        sky.fade = 1.0;
        assert_eq!(change_of(&sky), None, "steady");
        sky.prev = Some(clear());
        sky.fade = 0.6;
        let c = change_of(&sky).expect("rain arriving");
        assert_eq!((c.edge, c.key), (Edge::Lead, (0x20, 0x10)));
        assert_eq!(c.share, fall_share(&sky.weather, Role::Incoming(0.6)));
        assert!((c.ramp_secs - sky.weather.transition_seconds() * (1.0 - 52.0 / 255.0)).abs() < 1e-3);
        sky.weather = clear();
        sky.prev = Some(rain());
        let c = change_of(&sky).expect("rain leaving");
        assert_eq!(c.edge, Edge::Trail);
        assert_eq!(c.share, fall_share(&rain(), Role::Outgoing(0.6)));
        sky.weather = rain();
        assert_eq!(change_of(&sky), None, "rain into rain goes on");
        sky.weather = snow();
        sky.prev = Some(clear());
        assert_eq!(change_of(&sky), None, "snow");
        sky.weather_visual_overrides.transition_seconds = Some(30.0);
        sky.weather = rain();
        assert!((change_of(&sky).expect("a front").ramp_secs - 30.0 * (1.0 - 52.0 / 255.0)).abs() < 1e-3, "the override's length");
    }

    /// A change first seen under way (a load into it), a travel or a jump: the front has passed.
    /// A change whose start was seen keeps its latch, and a new change latches anew.
    #[test]
    fn a_load_or_a_travel_finds_the_front_passed() {
        let c = |fade: f32| Change { key: (1, 2), edge: Edge::Lead, share: fade, fade, ramp_secs: 100.0 };
        let mut loaded = FrontTrack::default();
        let (l, made) = loaded.step(Some(&c(0.5)), Vec2::ZERO, Vec2::X * 300.0, Vec2::X, false);
        assert!(made && l.expect("latched").passed, "loaded into the change");
        let mut seen = FrontTrack::default();
        seen.step(None, Vec2::ZERO, Vec2::ZERO, Vec2::X, false);
        let (l, _) = seen.step(Some(&c(0.01)), Vec2::ZERO, Vec2::X * 300.0, Vec2::X, false);
        assert!(!l.expect("latched").passed);
        let (l, made) = seen.step(Some(&c(0.3)), Vec2::new(5_000.0, 0.0), Vec2::X * 300.0, Vec2::X, false);
        assert!(!made && !l.expect("kept").passed);
        assert_eq!(l.expect("kept").anchor, Vec2::ZERO, "the anchor stays where the change began");
        let (l, _) = seen.step(Some(&c(0.31)), Vec2::ZERO, Vec2::X * 300.0, Vec2::X, true);
        assert!(l.expect("kept").passed, "a travel");
        let (l, _) = seen.step(Some(&c(0.32)), Vec2::ZERO, Vec2::X * 300.0, Vec2::X, false);
        assert!(l.expect("kept").passed, "stays passed for the rest of the change");
        // The change ends; a new one (other weathers) is seen from its start.
        assert_eq!(seen.step(None, Vec2::ZERO, Vec2::ZERO, Vec2::X, false), (None, false));
        let other = Change { key: (2, 1), edge: Edge::Trail, share: 1.0, fade: 0.0, ramp_secs: 100.0 };
        let (l, made) = seen.step(Some(&other), Vec2::ZERO, Vec2::X * 300.0, Vec2::X, false);
        assert!(made && !l.expect("latched").passed);
        // The same weathers again with the fade restarted: a new change.
        let (_, made) = seen.step(Some(&Change { fade: 0.9, ..other }), Vec2::ZERO, Vec2::X, Vec2::X, false);
        assert!(!made);
        let (l, made) = seen.step(Some(&Change { fade: 0.05, ..other }), Vec2::new(70.0, 0.0), Vec2::X, Vec2::X, false);
        assert!(made && !l.expect("latched").passed && l.expect("latched").anchor == Vec2::new(70.0, 0.0));
    }

    /// A reversal of the wind after the start moves nothing: the front is the latch's.
    #[test]
    fn a_wind_reversal_does_not_move_the_front() {
        let c = |fade: f32| Change { key: (1, 2), edge: Edge::Lead, share: fade, fade, ramp_secs: 100.0 };
        let mut t = FrontTrack::default();
        t.step(None, Vec2::ZERO, Vec2::ZERO, Vec2::X, false);
        let (a, _) = t.step(Some(&c(0.2)), Vec2::new(10.0, 20.0), Vec2::new(500.0, 0.0), Vec2::X, false);
        let mut other = t;
        let (b, _) = t.step(Some(&c(0.4)), Vec2::new(10.0, 20.0), Vec2::new(500.0, 0.0), Vec2::X, false);
        let (r, _) = other.step(Some(&c(0.4)), Vec2::new(900.0, 20.0), Vec2::new(-2_000.0, 50.0), -Vec2::X, false);
        let (a, b, r) = (a.expect("a"), b.expect("b"), r.expect("r"));
        assert_eq!(a.heading, Vec2::X);
        assert_eq!(b, r, "the reversed wind and a moved camera change no latch");
        assert_eq!(FrontNow::new(&b, Edge::Lead, 0.4, 0.5), FrontNow::new(&r, Edge::Lead, 0.4, 0.5));
    }

    /// The front is a pure function of the change's progress: as many frames as you like to reach
    /// the same progress give the same front.
    #[test]
    fn the_front_is_independent_of_the_frame_rate() {
        let run = |frames: u32| {
            let mut t = FrontTrack::default();
            t.step(None, Vec2::ZERO, Vec2::ZERO, Vec2::X, false);
            let mut last = None;
            for k in 1..=frames {
                let fade = 0.7 * k as f32 / frames as f32;
                let c = Change { key: (3, 4), edge: Edge::Lead, share: fade, fade, ramp_secs: 90.0 };
                last = t.step(Some(&c), Vec2::new(-3.0, 4.0), Vec2::new(0.0, 400.0), Vec2::X, false).0;
            }
            FrontNow::new(&last.expect("latched"), Edge::Lead, 0.7, 0.3)
        };
        assert_eq!(run(7), run(700));
    }

    /// The wind's speed sets the band's width within its bounds; the heading falls back to the
    /// clouds' in a calm; the seed is the change's own.
    #[test]
    fn the_band_follows_the_wind_and_the_seed_is_the_changes() {
        assert_eq!(half_span(0.0, 120.0), HALF_SPAN.0);
        assert_eq!(half_span(1.0e6, 120.0), HALF_SPAN.1);
        assert_eq!(half_span(500.0, 120.0), 30_000.0);
        assert_eq!(half_span(f32::NAN, 1.0), HALF_SPAN.0);
        assert_eq!(heading_of(Vec2::new(0.0, 300.0), Vec2::X), Vec2::Y);
        assert_eq!(heading_of(Vec2::new(0.5, 0.0), Vec2::new(0.0, -2.0)), -Vec2::Y);
        assert_eq!(heading_of(Vec2::NAN, Vec2::ZERO), Vec2::X);
        assert_eq!(seed_of((1, 2), Vec2::new(100.0, 100.0)), seed_of((1, 2), Vec2::new(200.0, 300.0)), "the same cell");
        assert_ne!(seed_of((1, 2), Vec2::ZERO), seed_of((2, 1), Vec2::ZERO));
        let (k, phase) = bend_of(seed_of((5, 6), Vec2::ZERO));
        let wave = std::f32::consts::TAU / k;
        assert!((BEND_WAVE.0 - 1.0..=BEND_WAVE.1 + 1.0).contains(&wave) && (0.0..std::f32::consts::TAU).contains(&phase));
    }

    /// The shader's constants are the CPU's.
    #[test]
    fn the_shader_has_the_cpu_constants() {
        let source = include_str!("storm_front.wesl").replace("\r\n", "\n");
        assert!(source.contains(&format!("const NVF_FRONT_EDGE: f32 = {EDGE_WIDTH:?};")));
        assert!(source.contains(&format!("const NVF_FRONT_CORE: f32 = {CORE_WIDTH:?};")));
        assert!(source.contains(&format!("const NVF_FRONT_MOST: f32 = {SHARE_MOST:?};")));
        assert!(source.contains("fn nvf_front_share(xz: vec2<f32>, at: vec4<f32>, edge: vec4<f32>, bend: vec4<f32>) -> f32 {"));
        let from = source.find("// front: begin").expect("begin");
        let to = source.find("// front: end").expect("end");
        assert!(source[from..to].lines().filter(|l| !l.trim_start().starts_with("//")).all(|l| !l.contains("@group") && !l.contains("import")));
    }

    /// storm_front.wesl's `nvf_front_share` run on this machine's GPU against [`FrontNow::share`],
    /// at fixed places across a leading front in a storm and a trailing one. Passes with a note
    /// where there is no adapter (CI).
    #[test]
    fn the_gpu_has_the_same_front() {
        use bevy::tasks::block_on;
        use wgpu::util::DeviceExt;
        let l = latch(Vec2::new(0.6, -0.8));
        let fronts = [FrontNow::new(&l, Edge::Lead, 0.45, 0.8), FrontNow::new(&l, Edge::Trail, 0.3, 0.0)];
        let instance = wgpu::Instance::default();
        let Ok(adapter) = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
            eprintln!("no GPU adapter: the shader is not compared");
            return;
        };
        let Ok((device, queue)) = block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: adapter.limits(), ..Default::default() })) else {
            eprintln!("no GPU device: the shader is not compared");
            return;
        };
        let places: Vec<[f32; 4]> = (0..256)
            .map(|k| {
                let k = k as f32;
                let p = l.anchor + l.heading * (k * 337.0 - 40_000.0) + Vec2::new(-l.heading.y, l.heading.x) * (k * 211.0 - 27_000.0);
                [p.x, p.y, 0.0, 0.0]
            })
            .collect();
        let v4 = |v: Vec4| format!("vec4<f32>({:?}, {:?}, {:?}, {:?})", v.x, v.y, v.z, v.w);
        for front in fronts {
            let source = format!(
                "{}\n@group(0) @binding(0) var<storage, read> places: array<vec4<f32>>;\n@group(0) @binding(1) var<storage, read_write> shares: array<f32>;\n@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3<u32>) {{\n    shares[id.x] = nvf_front_share(places[id.x].xy, {}, {}, {});\n}}\n",
                include_str!("storm_front.wesl"),
                v4(front.at),
                v4(front.edge),
                v4(front.bend)
            );
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(source.into()) });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout: None, module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
            let bytes: Vec<u8> = places.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
            let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: &bytes, usage: wgpu::BufferUsages::STORAGE });
            let size = (places.len() * 4) as u64;
            let output = device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
            let read = device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: input.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: output.as_entire_binding() }],
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(places.len() as u32, 1, 1);
            }
            encoder.copy_buffer_to_buffer(&output, 0, &read, 0, size);
            queue.submit([encoder.finish()]);
            read.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("mapped"));
            device.poll(wgpu::PollType::wait_indefinitely()).expect("the work finishes");
            let data = read.slice(..).get_mapped_range().expect("mapped");
            for (p, g) in places.iter().zip(data.as_chunks::<4>().0) {
                let gpu = f32::from_le_bytes(*g);
                let cpu = front.share(Vec2::new(p[0], p[1]));
                assert!((gpu - cpu).abs() < 2e-3 * cpu.max(1.0), "{p:?}: the GPU has {gpu}, the CPU {cpu}");
            }
        }
    }
}
