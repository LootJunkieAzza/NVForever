//! Wet ground raises no dust (weather phase 4, package 13; docs/design/weather-wind.md §4 "Dust on
//! wet ground"). One shared query, [`DustWet::dust_factor`]: how much of its dry-weather dust a
//! place on the ground still raises, 0..1, read from the ground's own moisture.
//!
//! [design; an NVForever adaptation: the talk has no dust. Its idea that consumers read one shared
//! final wetness signal, kept apart from the rain falling now, is Weick and Zhou, "Simulating
//! Tropical Weather in Far Cry 6", GDC 2022, slide 28 / guide section 05; no code or numbers taken.]
//!
//! - **What it reads**: the ground's map about the camera (rain_ground.rs
//!   [`RainGround::wetness_at`]: the topmost surface's film and standing water where the map stands
//!   for the place, else the weather-wide stores by the place's own shelter, the level-aware answer
//!   the actors, effects and sound share), so ground under a roof stays dusty while the open ground
//!   beside it is suppressed. With the map empty, or no cover grid, the weather-wide stores
//!   (rain_wet.rs [`RainWetness`]) at the share taken where nothing is known
//!   ([`UNKNOWN_OPEN`]). The whole air about the camera ([`DustWet::air_factor`]) takes the open
//!   ground's stores.
//! - **The curve** ([`curve`]): the moisture (the larger of film and water) through a threshold:
//!   1 up to [`DAMP_FROM`], 0 from [`DAMP_FULL`], smooth between. Damp ground already lays most
//!   dust. Counted from rain_wet.rs's laws [design, not measured]: open ground under full rain
//!   reaches the film 0.3 in about 7 s (`FILM_WET_SECS` 20), so dust is gone some seconds after
//!   the rain arrives; a soaked film falls to 0.3 after about 108 s and to 0.02 after about 350 s
//!   dry (`FILM_DRY_SECS` 90), and puddled ground holds longer (`WATER_DRAIN_SECS` 420), so dust
//!   comes back over minutes, at the ground's rate, not the leaves', clothes' or air's.
//! - **State**: none. A pure function of the moisture stores, which have exactly one owner each
//!   (rain_wet.rs, rain_ground.rs) and already reset on travel, hold indoors and integrate exactly
//!   over real time; so no hysteresis, nothing to save, and frame-rate independent by construction.
//! - **Off**: Advanced weather off (or `NVF_DUST_WET=0`): exactly 1, no lookup. Rain only: the
//!   stores take rain alone (snow, ash and dust weathers wet nothing), and only emitters that
//!   are dust by their role in code are hooked (never snow, ash, smoke, fire, blood or sparks).
//! - **Cost** [counted, not measured]: dry outdoors (the weather-wide film and water under
//!   [`DAMP_FROM`] and the map showing nothing) a factor is two compares and no lookup. Otherwise
//!   one map read (bilinear, four texels), one cover-grid top and one level-aware shelter query
//!   (the layer's line, or the grid's fine path: a handful of steps of two lookups, at most 35)
//!   per spawn event, never per particle.
//!
//! Hooks (each multiplies a rate or a density by the factor; see each file): shot_fx.rs (a
//! shot's impact on soil: its particle births), particles.rs (an emitter's share of its births),
//! medium_air_local.rs (the ground-hugging dust in the air), tumble.rs (gusts wake only
//! tumbleweeds on dry ground), wind_dust.rs ([`crate::wind_dust::DustFrame::on_ground`]).
//!
//! Test aid: `NVF_DUST_WET=0|off` (every factor 1, to compare), `NVF_DUST_WET=log` (the hooks
//! log what they scaled).

use crate::rain_cover::{RainCover, Surface};
use crate::rain_ground::RainGround;
use crate::rain_wet::{RainWetness, UNKNOWN_OPEN};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

/// The moisture (0..1, the larger of film and standing water) up to which ground raises all its
/// dust, and from which it raises none [design: under the film the wet pass shows as damp; a
/// third of the way to soaked, dust is laid].
pub const DAMP_FROM: f32 = 0.02;
pub const DAMP_FULL: f32 = 0.3;
/// How far (game units) a hit may lie from the cover grid's top and still be on the surface whose
/// class the grid knows [design: about a third of a metre, within the grid's edge accuracy].
pub const SOIL_REACH: f32 = 24.0;

/// The test aid `NVF_DUST_WET`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aid {
    None,
    Off,
    Log,
}

pub fn parse_aid(value: Option<&str>) -> Aid {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off") => Aid::Off,
        Some("log") => Aid::Log,
        _ => Aid::None,
    }
}

static AID: std::sync::LazyLock<Aid> = std::sync::LazyLock::new(|| parse_aid(std::env::var("NVF_DUST_WET").ok().as_deref()));

/// Whether the hooks log what they scaled (`NVF_DUST_WET=log`).
pub fn logging() -> bool {
    *AID == Aid::Log
}

/// Whether the suppression runs: Advanced weather on and the aid not off.
pub fn on() -> bool {
    *AID != Aid::Off && crate::wind_field::advanced()
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The moisture of a wetness: the larger of its film and its water, 0..1; a value not finite
/// counts as dry.
pub fn moisture(w: RainWetness) -> f32 {
    let unit = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    unit(w.film).max(unit(w.water))
}

/// The share of its dust ground of `moisture` raises (module notes): 1 to [`DAMP_FROM`], 0 from
/// [`DAMP_FULL`], never rising with the moisture.
pub fn curve(moisture: f32) -> f32 {
    let m = if moisture.is_finite() { moisture.clamp(0.0, 1.0) } else { 0.0 };
    1.0 - smoothstep(DAMP_FROM, DAMP_FULL, m)
}

/// Whether nothing anywhere about the camera is damp enough to lay dust: the weather-wide stores
/// under [`DAMP_FROM`] and the map showing nothing (its cells can outlast the stores under a
/// heavier band of rain). Then every factor is 1 without a lookup.
fn all_dry(global: RainWetness, ground: Option<&RainGround>) -> bool {
    moisture(global) < DAMP_FROM && !ground.is_some_and(RainGround::shows)
}

/// [`DustWet::dust_factor`] with its inputs given: `on` ([`on`]), `world` a place on the ground
/// (Bevy units), the ground's map and the cover grid where they exist, `global` the weather-wide
/// stores (the resource, which resets on travel at once; the map's own copy of them is only
/// read while the map holds cells, so is never older than its last step).
pub fn factor_at(on: bool, world: Vec3, ground: Option<&RainGround>, cover: Option<&RainCover>, global: RainWetness) -> f32 {
    if !on || all_dry(global, ground) {
        return 1.0;
    }
    match (ground.filter(|g| g.holds()), cover) {
        (Some(g), Some(c)) if world.is_finite() => curve(moisture(g.wetness_at(world, c))),
        _ => curve(moisture(global) * UNKNOWN_OPEN),
    }
}

/// [`DustWet::air_factor`] with its inputs given: the open ground's stores.
pub fn air_factor_of(on: bool, global: RainWetness) -> f32 {
    if !on {
        return 1.0;
    }
    curve(moisture(global))
}

/// Whether a point (game units) lies on soil the cover grid knows: its top there is absorbent
/// (rain_cover.rs [`Surface::Absorbent`]: soil, sand, grass, from the ray's Havok material or the
/// landscape) and the point is within [`SOIL_REACH`] of that top. Never by a name.
pub fn on_soil(cover: &RainCover, game: Vec3) -> bool {
    game.is_finite() && cover.surface(game.x, game.y) == Surface::Absorbent && cover.height(game.x, game.y).is_some_and(|top| (game.z - top).abs() <= SOIL_REACH)
}

/// Bevy (x, y up, z) of a game-space point (x, y, z up): (x, z, -y).
pub fn bevy_of_game(game: Vec3) -> Vec3 {
    Vec3::new(game.x, game.z, -game.y)
}

/// The shared query (module notes), as a system parameter.
#[derive(SystemParam)]
pub struct DustWet<'w> {
    ground: Option<Res<'w, RainGround>>,
    cover: Option<Res<'w, RainCover>>,
    wetness: Option<Res<'w, RainWetness>>,
}

impl DustWet<'_> {
    fn global(&self) -> RainWetness {
        self.wetness.as_deref().copied().unwrap_or(RainWetness::DRY)
    }

    /// The share of its dust the ground at `world` (Bevy units) raises now, 0..1; exactly 1 with
    /// Advanced weather off.
    pub fn dust_factor(&self, world: Vec3) -> f32 {
        factor_at(on(), world, self.ground.as_deref(), self.cover.as_deref(), self.global())
    }

    /// The share of its dust the air about the camera carries: the open ground's (the
    /// weather-wide stores); exactly 1 with Advanced weather off.
    pub fn air_factor(&self) -> f32 {
        air_factor_of(on(), self.global())
    }

    /// The factor for a burst of dust at a point (game units) on a surface: the ground's
    /// [`Self::dust_factor`] where the point lies on soil the cover grid knows ([`on_soil`]),
    /// else 1 (a hard, metal or unknown surface, or off the known top: left as it is).
    pub fn soil_factor(&self, game: Vec3) -> f32 {
        if !on() || all_dry(self.global(), self.ground.as_deref()) {
            return 1.0;
        }
        match self.cover.as_deref() {
            Some(c) if on_soil(c, game) => self.dust_factor(bevy_of_game(game)),
            _ => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rain_cover::{Exposure, RAYS_PER_FRAME, SQUARES};
    use crate::rain_ground::{budget, Probe, LIFT};

    /// Game (x, y): a roof 300 high over x in [0, 480), soil at 0 elsewhere (rain_ground.rs's
    /// test scene), every top absorbent.
    fn roofed_cover() -> RainCover {
        let mut cover = RainCover::default();
        let roof = |p: Vec2| if (0.0..480.0).contains(&p.x) { 300.0 } else { 0.0 };
        for _ in 0..SQUARES * 2 {
            cover.grid.sample_classed(Vec2::new(10.0, 10.0), RAYS_PER_FRAME, |p| Some((roof(p), Surface::Absorbent)));
        }
        cover
    }

    /// `secs` of `rain` at `fps` about the camera: the map and the weather-wide stores after,
    /// starting from `global`.
    fn weather(g: &mut RainGround, cover: &RainCover, mut global: RainWetness, (fps, secs, rain): (f32, f32, f32)) -> RainWetness {
        let dt = 1.0 / fps;
        let probe = |xz: Vec2| Probe { exposure: cover.height(xz.x, -xz.y).map_or(Exposure::UNKNOWN, |top| cover.exposure(Vec3::new(xz.x, top + LIFT, xz.y), Vec2::ZERO)), share: 1.0 };
        for _ in 0..(secs * fps).round() as usize {
            global = global.step(rain, 0.0, dt);
            g.step(Vec2::new(10.0, -10.0), (rain, 0.0, dt), (global, Vec2::ZERO), budget(dt), &probe);
        }
        global
    }

    #[test]
    fn off_is_exactly_one_and_dry_ground_raises_all_its_dust() {
        let soaked = RainWetness::FULL;
        let cover = roofed_cover();
        let mut g = RainGround::default();
        let global = weather(&mut g, &cover, RainWetness::DRY, (60.0, 60.0, 1.0));
        for at in [Vec3::new(-300.0, 0.0, 0.0), Vec3::new(200.0, 0.0, 0.0), Vec3::new(f32::NAN, 0.0, 0.0)] {
            assert_eq!(factor_at(false, at, Some(&g), Some(&cover), global), 1.0, "off");
        }
        assert_eq!(air_factor_of(false, soaked), 1.0);
        // Dry: no store, no map.
        assert_eq!(factor_at(true, Vec3::ZERO, None, None, RainWetness::DRY), 1.0);
        assert_eq!(factor_at(true, Vec3::ZERO, Some(&RainGround::default()), Some(&cover), RainWetness::DRY), 1.0);
        assert_eq!(air_factor_of(true, RainWetness::DRY), 1.0);
        assert_eq!(curve(0.0), 1.0);
        assert_eq!(curve(DAMP_FROM), 1.0, "a trace of film lays nothing");
    }

    #[test]
    fn the_factor_falls_monotonically_with_the_film_and_is_near_none_when_soaked() {
        let mut last = curve(0.0);
        for k in 1..=1000 {
            let m = k as f32 / 1000.0;
            let f = curve(m);
            assert!(f <= last && (0.0..=1.0).contains(&f), "{m}: {last} -> {f}");
            last = f;
        }
        assert!(curve(0.1) < 1.0 && curve(0.2) < curve(0.1));
        assert!(curve(0.15) < 0.6, "damp ground lays most of it: {}", curve(0.15));
        assert!(curve(1.0) < 1e-6 && curve(DAMP_FULL) < 1e-6, "soaked");
        // Water counts as much as film; values not finite count as dry.
        assert_eq!(moisture(RainWetness { film: 0.1, water: 0.6 }), 0.6);
        assert_eq!(moisture(RainWetness { film: f32::NAN, water: f32::INFINITY }), 0.0);
        assert_eq!(curve(f32::NAN), 1.0);
        assert_eq!(curve(-1.0), 1.0);
        assert_eq!(curve(7.0), curve(1.0));
        // The air, from the stores alone.
        assert!(air_factor_of(true, RainWetness { film: 0.9, water: 0.0 }) < 1e-6);
    }

    #[test]
    fn a_sheltered_place_stays_dusty_beside_suppressed_open_ground() {
        let cover = roofed_cover();
        let mut g = RainGround::default();
        let global = weather(&mut g, &cover, RainWetness::DRY, (60.0, 60.0, 1.0));
        // Bevy (x, y up, z) = game (x, z, -y).
        let open = factor_at(true, Vec3::new(-300.0, 0.0, 0.0), Some(&g), Some(&cover), global);
        let under = factor_at(true, Vec3::new(200.0, 0.0, 0.0), Some(&g), Some(&cover), global);
        let roof = factor_at(true, Vec3::new(200.0, 300.0, 0.0), Some(&g), Some(&cover), global);
        assert!(open < 0.01 && roof < 0.01, "open ground and the roof's top are wet: {open} {roof}");
        assert!(under > 0.99, "the floor under the roof stays dry: {under}");
        // Without the map or the grid: the stores at the unknown share, everywhere alike.
        let blind = factor_at(true, Vec3::new(200.0, 0.0, 0.0), None, Some(&cover), global);
        assert_eq!(blind, curve(moisture(global) * UNKNOWN_OPEN));
    }

    #[test]
    fn suppression_lags_the_rain_and_dust_returns_as_the_ground_dries() {
        let cover = roofed_cover();
        let mut g = RainGround::default();
        let at = Vec3::new(-300.0, 0.0, 0.0);
        let f = |g: &RainGround, global| factor_at(true, at, Some(g), Some(&cover), global);
        // A second of rain: barely damp, nearly all the dust.
        let global = weather(&mut g, &cover, RainWetness::DRY, (60.0, 1.0, 1.0));
        assert!(f(&g, global) > 0.8, "{}", f(&g, global));
        // Half a minute on: laid.
        let global = weather(&mut g, &cover, global, (60.0, 30.0, 1.0));
        assert!(f(&g, global) < 0.01);
        // Dry again: back progressively, not at once.
        let mut last = f(&g, global);
        let mut global = global;
        for _ in 0..12 {
            global = weather(&mut g, &cover, global, (30.0, 30.0, 0.0));
            let now = f(&g, global);
            assert!(now >= last - 1e-4, "{last} -> {now}");
            last = now;
        }
        assert!(last > 0.9, "six minutes dry: {last}");
        let early = {
            let mut g2 = RainGround::default();
            let wet = weather(&mut g2, &cover, RainWetness::DRY, (60.0, 31.0, 1.0));
            let dried = weather(&mut g2, &cover, wet, (30.0, 60.0, 0.0));
            f(&g2, dried)
        };
        assert!(early < 0.5, "a minute after the rain most is still laid: {early}");
    }

    #[test]
    fn the_same_rain_gives_the_same_factor_at_any_frame_rate() {
        let cover = roofed_cover();
        let at = Vec3::new(-300.0, 0.0, 0.0);
        let run = |fps: f32| {
            let mut g = RainGround::default();
            let wet = weather(&mut g, &cover, RainWetness::DRY, (fps, 4.0, 1.0));
            let dried = weather(&mut g, &cover, wet, (fps, 30.0, 0.0));
            (factor_at(true, at, Some(&g), Some(&cover), dried), air_factor_of(true, dried))
        };
        let (a, b) = (run(30.0), run(144.0));
        // The stores are exact at any step; a map cell lags its last visit by at most a sweep.
        assert!((a.1 - b.1).abs() < 1e-4, "{a:?} {b:?}");
        assert!((a.0 - b.0).abs() < 1e-2, "{a:?} {b:?}");
        assert!(a.0 > 0.0 && a.0 < 1.0, "in the curve's middle, where a lag would show: {a:?}");
        // A pure function: asked twice, the same answer.
        let mut g = RainGround::default();
        let global = weather(&mut g, &cover, RainWetness::DRY, (60.0, 5.0, 1.0));
        assert_eq!(factor_at(true, at, Some(&g), Some(&cover), global), factor_at(true, at, Some(&g), Some(&cover), global));
    }

    #[test]
    fn soil_is_told_by_the_grids_class_and_height_alone() {
        let cover = roofed_cover();
        assert!(on_soil(&cover, Vec3::new(-300.0, 0.0, 5.0)));
        assert!(on_soil(&cover, Vec3::new(-300.0, 0.0, -SOIL_REACH)));
        assert!(!on_soil(&cover, Vec3::new(-300.0, 0.0, SOIL_REACH + 40.0)), "above the known top: a wall or a body");
        assert!(!on_soil(&cover, Vec3::new(200.0, 0.0, 0.0)), "the floor under the roof: not the surface the grid classed");
        assert!(!on_soil(&cover, Vec3::new(f32::NAN, 0.0, 0.0)));
        let mut hard = RainCover::default();
        for _ in 0..SQUARES * 2 {
            hard.grid.sample_classed(Vec2::new(10.0, 10.0), RAYS_PER_FRAME, |_| Some((0.0, Surface::Hard)));
        }
        assert!(!on_soil(&hard, Vec3::new(-300.0, 0.0, 0.0)), "hard ground raises no soil dust");
        assert!(!on_soil(&RainCover::default(), Vec3::ZERO), "nothing known: left alone");
        assert_eq!(bevy_of_game(Vec3::new(1.0, 2.0, 3.0)), Vec3::new(1.0, 3.0, -2.0));
    }

    #[test]
    fn the_aid_reads_its_words() {
        assert_eq!(parse_aid(None), Aid::None);
        assert_eq!(parse_aid(Some("0")), Aid::Off);
        assert_eq!(parse_aid(Some(" OFF ")), Aid::Off);
        assert_eq!(parse_aid(Some("log")), Aid::Log);
        assert_eq!(parse_aid(Some("1")), Aid::None);
    }
}
