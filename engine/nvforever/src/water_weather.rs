//! Open water in the weather: lakes, rivers and pools answer the one wind, its gusts and the rain
//! (docs/design/weather-wind.md; Phase 4 package 6). No second weather state: the shader reads the
//! wind from the frame's globals (wind_field.rs `NvfWind`: direction, strength, the gusts' carried
//! displacement, Advanced weather's switch), and this module keeps only the rain on the water, eased,
//! for the water materials' `weather` uniform (water.rs `WaterParams::weather`).
//!
//! **What the water does** (water_weather.wesl, called from water.wesl's fragment):
//! - a sea state: the wind's strength as a continuous Beaufort number ([`twin::beaufort`]: v = 0.836
//!   B^(3/2) m/s [documented: the WMO's empirical Beaufort relation], at 70 units a metre and the
//!   gusts' speed, wind_field.rs `GUST_SPEED`). From it: the gain on the WATR layers' slopes (0.45
//!   in a calm, 1 at a gentle breeze, the usual weather; up to 2.6 in a gale), the fine layer's chop,
//!   a wind wave layer of the type's own noise carried by the gusts' displacement (so the waves run
//!   downwind and never jump when the wind turns), the surf on the shore and the whitecaps [design;
//!   after Weick and Zhou, "Simulating Tropical Weather in Far Cry 6", GDC 2022, slide 123 / guide
//!   section 50: a Beaufort state plus the wind's direction drives the water; no code or numbers
//!   taken];
//! - cat's-paws: the plants' gust field (wind_field.wesl `nvf_wind_gust`, at the same carried
//!   displacement as tree.wesl) roughens the surface in a gust and smooths it in a lull, so a gust
//!   front crosses a lake as a dimmer, rougher band at the speed it crosses the grass [NVForever
//!   adaptation];
//! - roughness beyond what a pixel's normals show (the sea state, the gusts, the rain): it lowers the
//!   reflected share and widens the sun's highlight with its energy kept; the gains on the normals
//!   are drawn only where the pixel resolves the waves (the puddles' 2-4 pixel rule), so detail
//!   fades into roughness with distance and the reflections hold still [NVForever adaptation];
//! - rain: the puddles' own rings and light-wind ripples (rain_optics.wesl `nvf_puddle_slope`, read
//!   only), by the rain on the water; and the ripple grid's drops (ripples.rs) follow the same value;
//! - shore: the existing wash (water.wesl `shoreline_foam`, placed by the bed's depth under the
//!   surface from the depth prepass: guide section 53's shore distance, with no placed meshes)
//!   reaches further up the shallows and foams more with the sea state, most where the wind blows up
//!   the bed's slope onto the shore [design; after guide section 53, slide 135; no code or numbers];
//! - whitecaps on open cell water from Beaufort 3 to 6 ("scattered" to "frequent" white horses
//!   [documented: the Beaufort scale's sea descriptions]), denser in a gust, carried with the wind
//!   waves; where a pixel cannot hold a cap, their mean cover whitens the water evenly instead (no
//!   history buffer: guide section 52's accumulation is left out, see below);
//! - rivers keep their current (the CPU-baked layers, water.rs `current_layers`) and take
//!   [`twin::RIVER_SHARE`] of the wind's gain, waves and paws; placed water [`twin::PLACED_SHARE`];
//!   neither gets whitecaps.
//!
//! **The rain on the water** ([`WaterWeather`]): the weather's rain (rain_streaks.rs
//! `rain_intensity`: rain only, across a weather's fade) times the rain's local share at the camera
//! (rain_haze.rs `LocalRain`, as rain_impacts.rs takes it), eased in over [`RISE_SECS`] and settling
//! over [`SETTLE_SECS`] with exact exponentials (`rain_wet::relax`), handed on in [`RAIN_STEPS`]
//! steps so a shower writes the materials a few dozen times. One value for all the water in view:
//! the rain field's own pattern across a lake is not drawn on it [design].
//!
//! **Kept, reset, off.** A travel that stays outdoors or another worldspace starts calm
//! (`rain_wet::PlaceTrack`); indoors the water takes no weather (`weather.y` 0). Advanced weather off:
//! the state is cleared once, nothing is computed, the uniform is zeros and the shader's first test
//! (`weather_on`, two uniforms) skips every weather line: the surface as before.
//!
//! **Cost** [counted, not measured]: CPU one exponential a frame; materials written only when the
//! stepped rain or the switch changes. GPU, weather on, per water pixel: 3 more noise taps (the wind
//! wave layer), 1 more (whitecaps, open cell water), the gust's 2 or 3 value-noise bands (about 12
//! hashes), the puddle rings (2 cells, about 8 hashes) and ripples (up to 8 families, cosines), 4 more
//! derivatives; no texture, target, pass or buffer of its own.
//!
//! **Not done.** FFT or adaptive geometry (the water stays a flat plane with normal detail: no
//! displacement, as before; guide sections 51-52), whitecap history (no render target is added),
//! the rain field's pattern across the water, tide, breaking-wave meshes, buoyancy.
//!
//! Test aids: `NVF_PLAY_TEST_WIND=<strength 0-1>[,<game degrees>]` or `sweep[,<seconds>]` sets the
//! wind (wind_field.rs); `NVF_WIND_FIELD=0` draws the water as without the weather; the log line
//! `water weather: rain on open water ...` tells each change of the handed-on value in tenths.

use crate::rain_wet::{relax, Place, PlaceTrack};
use crate::sky::SkyState;
use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::prelude::*;
use nvf_play::phys::cells::Space;
use nvf_play::phys::PhysState;

const SHADER: Handle<Shader> = uuid_handle!("c7a1d2e3-5f46-4b8a-9c0d-1e2f3a4b5c6d");

/// Seconds the rain on the water takes to be mostly in (time constant) after the rain starts or
/// grows, and to settle after it eases or stops [design: rings start with the first drops; the
/// surface calms over some seconds].
pub const RISE_SECS: f32 = 3.0;
pub const SETTLE_SECS: f32 = 12.0;
/// The steps the rain is handed to the materials in.
pub const RAIN_STEPS: f32 = 32.0;

pub struct WaterWeatherPlugin;

impl Plugin for WaterWeatherPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "water_weather.wesl", |s, _| Shader::from_wesl(s, "embedded://nvforever/water_weather.wesl"));
        app.init_resource::<WaterWeather>();
    }
}

/// The rain on open water, its one owner (module notes). Not saved.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct WaterWeather {
    /// 0..1, eased.
    rain: f32,
    /// Advanced weather on and the player outdoors.
    active: bool,
}

impl WaterWeather {
    /// x, y of `WaterParams::weather`: the rain in [`RAIN_STEPS`], and 1 while active; zeros while
    /// not.
    pub fn uniform(&self) -> Vec2 {
        if !self.active {
            return Vec2::ZERO;
        }
        Vec2::new((self.rain.clamp(0.0, 1.0) * RAIN_STEPS).round() / RAIN_STEPS, 1.0)
    }

    /// The rain on the water 0..1 while the weather draws on it; `None` without (the ripple grid then
    /// follows the weather's "Rainy" flag, as before).
    pub fn rain_on_water(&self) -> Option<f32> {
        self.active.then_some(self.rain)
    }

    /// Move the eased rain on by `dt` seconds towards `target` (0..1), held over the step: in over
    /// [`RISE_SECS`] while below it, out over [`SETTLE_SECS`] while above; the same for one long step
    /// as for many short ones.
    fn step(&mut self, target: f32, dt: f32) {
        let target = if target.is_finite() { target.clamp(0.0, 1.0) } else { 0.0 };
        let k = 1.0 / if target >= self.rain { RISE_SECS } else { SETTLE_SECS };
        // dW/dt = a (1 - W) - b W with a = target k, b = (1 - target) k: towards `target` at rate k.
        self.rain = relax(self.rain, target * k, (1.0 - target) * k, dt).0;
    }
}

/// `WaterParams::weather.z` for a material on a river's current or not.
pub fn river_flag(river: bool) -> f32 {
    if river {
        1.0
    } else {
        0.0
    }
}

/// What the system remembers between frames.
#[derive(Default)]
pub(crate) struct Track {
    place: PlaceTrack,
    /// The handed-on value last logged: active, rain in tenths.
    told: Option<(bool, i32)>,
}

/// One frame of [`follow_water_weather`]: `advanced` the setting, `place` the player's, `indoors`
/// whether the sky is an interior's, `target` the rain at the camera now (0..1), `dt` seconds.
fn advance(state: WaterWeather, track: &mut Track, advanced: bool, place: Option<Place>, indoors: bool, target: f32, dt: f32) -> WaterWeather {
    if !advanced {
        track.told = None;
        return WaterWeather::default();
    }
    let mut next = state;
    if place.is_some_and(|p| track.place.moved(p)) {
        info!("water weather: reset (another world or a travel)");
        next.rain = 0.0;
    }
    let indoors = indoors || place.is_some_and(|p| !p.outdoors);
    next.active = !indoors;
    next.step(if indoors { 0.0 } else { target }, dt);
    next
}

/// Each frame: the rain on open water, after the sky has this frame's weather and before the water
/// materials take it (water.rs `update_water_sky`).
#[allow(clippy::type_complexity)]
pub(crate) fn follow_water_weather(
    (sky, local, phys, time): (Option<Res<SkyState>>, Option<Res<crate::rain_haze::LocalRain>>, Option<Res<PhysState>>, Option<Res<Time>>),
    state: Option<ResMut<WaterWeather>>,
    mut track: Local<Track>,
) {
    let Some(mut state) = state else { return };
    let advanced = crate::wind_field::advanced();
    if !advanced && *state == WaterWeather::default() && track.told.is_none() {
        // Off and already cleared: nothing to do.
        return;
    }
    let place = phys.as_deref().map(|p| Place { outdoors: matches!(p.space, Space::Exterior), worldspace: p.worldspace, travel: p.travel_serial });
    let indoors = sky.as_deref().is_none_or(|s| s.interior.is_some());
    let target = match sky.as_deref() {
        Some(s) if advanced && !indoors => crate::rain_streaks::rain_intensity(s) * crate::rain_impacts::local_share(local.as_deref()),
        _ => 0.0,
    };
    let dt = time.as_deref().map_or(0.0, Time::delta_secs);
    let next = advance(*state, &mut track, advanced, place, indoors, target, dt);
    if advanced {
        let u = next.uniform();
        let now = (u.y > 0.5, (u.x * 10.0).round() as i32);
        if track.told != Some(now) {
            track.told = Some(now);
            info!("water weather: rain on open water {:.1}, {}", u.x, if now.0 { "outdoors" } else { "off indoors" });
        }
    } else {
        info!("water weather: off (Advanced weather off)");
    }
    state.set_if_neq(next);
}

/// water_weather.wesl's functions, line for line, and its constants (the tests compare them).
#[cfg(test)]
pub(crate) mod twin {
    use bevy::prelude::*;

    pub const GUST_SPEED: f32 = 1700.0;
    pub const UNITS_PER_METRE: f32 = 70.0;
    pub const BEAUFORT_K: f32 = 0.836;
    pub const BEAUFORT_MOST: f32 = 12.0;
    pub const CALM_GAIN: f32 = 0.45;
    pub const NEUTRAL: f32 = 3.0;
    pub const GAIN_PER: f32 = 0.25;
    pub const GAIN_MOST: f32 = 2.6;
    pub const CHOP_FINE: f32 = 0.6;
    pub const CHOP_FROM: f32 = 3.0;
    pub const CHOP_TO: f32 = 8.0;
    pub const WAVE_SCALE: f32 = 512.0;
    pub const WAVE_CARRY: f32 = 0.0625;
    pub const WAVE_AMP: f32 = 0.5;
    pub const WAVE_FROM: f32 = 1.5;
    pub const WAVE_TO: f32 = 9.0;
    pub const RIVER_SHARE: f32 = 0.35;
    pub const PLACED_SHARE: f32 = 0.4;
    pub const DETAIL: f32 = 48.0;
    pub const RESOLVE_FROM: f32 = 2.0;
    pub const RESOLVE_TO: f32 = 4.0;
    pub const PAW_FROM: f32 = 0.5;
    pub const PAW_TO: f32 = 2.0;
    pub const PAW_FADE_FROM: f32 = 5.0;
    pub const PAW_FADE_TO: f32 = 8.0;
    pub const PAW_STORM: f32 = 0.5;
    pub const PAW_ROUGH: f32 = 0.45;
    pub const PAW_GAIN: f32 = 0.3;
    pub const SEA_ROUGH: f32 = 0.5;
    pub const SEA_ROUGH_FROM: f32 = 2.0;
    pub const SEA_ROUGH_TO: f32 = 9.0;
    pub const RAIN_ROUGH: f32 = 0.45;
    pub const ROUGH_DIM: f32 = 0.4;
    pub const ROUGH_SPEC: f32 = 0.25;
    pub const SURF_FROM: f32 = 1.0;
    pub const SURF_TO: f32 = 6.0;
    pub const SURF_OFFSHORE: f32 = 0.35;
    pub const SURF_REACH: f32 = 14.0;
    pub const SURF_WIDTH: f32 = 3.0;
    pub const SURF_FOAM: f32 = 1.2;
    pub const CAPS_FROM: f32 = 3.0;
    pub const CAPS_TO: f32 = 6.0;
    pub const CAPS_SCALE: f32 = 128.0;
    pub const CAP_HIGH: f32 = 0.97;
    pub const CAP_LOW: f32 = 0.78;
    pub const CAP_SOFT: f32 = 0.08;
    pub const CAPS_MOST: f32 = 0.5;
    pub const CAPS_MEAN: f32 = 0.25;

    pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    fn mix(a: f32, b: f32, t: f32) -> f32 {
        a * (1.0 - t) + b * t
    }

    pub fn beaufort(strength: f32) -> f32 {
        let v = strength.max(0.0) * GUST_SPEED / UNITS_PER_METRE;
        (v / BEAUFORT_K).max(1.0e-6).powf(2.0 / 3.0).min(BEAUFORT_MOST)
    }

    pub fn sea_gain(b: f32) -> f32 {
        if b <= NEUTRAL {
            return mix(CALM_GAIN, 1.0, b.max(0.0) / NEUTRAL);
        }
        (1.0 + GAIN_PER * (b - NEUTRAL)).min(GAIN_MOST)
    }

    pub fn chop(b: f32) -> f32 {
        CHOP_FINE * smoothstep(CHOP_FROM, CHOP_TO, b)
    }

    pub fn wave_amp(b: f32) -> f32 {
        WAVE_AMP * smoothstep(WAVE_FROM, WAVE_TO, b)
    }

    pub fn share(river: f32, placed: f32) -> f32 {
        if river > 0.5 {
            return RIVER_SHARE;
        }
        if placed > 0.5 {
            return PLACED_SHARE;
        }
        1.0
    }

    pub fn carried(c: Vec2) -> Vec2 {
        Vec2::new(c.x, -c.y) * WAVE_CARRY
    }

    pub fn wave_layer(c: Vec2, amplitude: f32) -> Vec4 {
        let z = 1.0 / WAVE_SCALE;
        (-carried(c) * z).extend(z).extend(amplitude)
    }

    pub fn caps_uv(g: Vec2, c: Vec2) -> Vec2 {
        (g - carried(c)) / CAPS_SCALE
    }

    pub fn resolve(feature: f32, footprint: f32) -> f32 {
        if footprint <= 0.0 {
            return 1.0;
        }
        smoothstep(RESOLVE_FROM, RESOLVE_TO, feature / footprint)
    }

    pub fn paw(gust: f32, b: f32) -> f32 {
        let shows = smoothstep(PAW_FROM, PAW_TO, b) * mix(1.0, PAW_STORM, smoothstep(PAW_FADE_FROM, PAW_FADE_TO, b));
        (2.0 * gust.clamp(0.0, 1.0) - 1.0) * shows
    }

    pub fn paw_gain(paw: f32, share: f32) -> f32 {
        1.0 + PAW_GAIN * paw.clamp(-1.0, 1.0) * share
    }

    pub fn rough(b: f32, paw: f32, rain: f32, share: f32) -> f32 {
        let sea = SEA_ROUGH * smoothstep(SEA_ROUGH_FROM, SEA_ROUGH_TO, b);
        let wind = (sea + PAW_ROUGH * paw.clamp(-1.0, 1.0)) * share;
        (wind + RAIN_ROUGH * rain.clamp(0.0, 1.0)).clamp(0.0, 1.0)
    }

    pub fn dim(fr: f32, rough: f32) -> f32 {
        fr * (1.0 - ROUGH_DIM * rough.clamp(0.0, 1.0))
    }

    pub fn highlight(shininess: f32, rough: f32) -> Vec2 {
        let n = shininess.max(1.0);
        let wide = (n * mix(1.0, ROUGH_SPEC, rough.clamp(0.0, 1.0))).max(1.0);
        Vec2::new(wide, (wide + 2.0) / (n + 2.0))
    }

    pub fn surf(b: f32, onshore: f32) -> f32 {
        let toward = mix(SURF_OFFSHORE, 1.0, onshore.clamp(0.0, 1.0));
        (smoothstep(SURF_FROM, SURF_TO, b) * toward).clamp(0.0, 1.0)
    }

    pub fn whitecap(h: f32, b: f32, gust: f32, resolve: f32) -> f32 {
        let amount = (smoothstep(CAPS_FROM, CAPS_TO, b) * (0.6 + 0.8 * gust.clamp(0.0, 1.0))).min(1.0);
        if amount <= 0.0 {
            return 0.0;
        }
        let start = mix(CAP_HIGH, CAP_LOW, amount);
        let sharp = smoothstep(start, start + CAP_SOFT, h.clamp(0.0, 1.0));
        CAPS_MOST * amount * mix(CAPS_MEAN * amount, sharp, resolve.clamp(0.0, 1.0))
    }

    /// water_weather.wesl `nvf_water_gust`: the plants' own gust field.
    pub fn gust(xz: Vec2, carried: Vec2, strength: f32, distance: f32) -> f32 {
        crate::wind_field::gust(xz, carried, strength, distance)
    }

    /// water.wesl `shoreline_foam`, for its bounds.
    pub fn shoreline_foam(g: Vec2, depth: f32, t: f32, surf: f32) -> f32 {
        let phase = g.dot(Vec2::new(0.023, -0.018));
        let wash = 0.5 + 0.5 * (2.1 * t + 1.4 * phase.sin()).sin();
        let crest_depth = mix(2.5, 12.0 + SURF_REACH * surf, wash);
        let crest = 1.0 - smoothstep(0.7, 5.6 + SURF_WIDTH * surf, (depth - crest_depth).abs());
        let flow = g + t * Vec2::new(2.2, -1.1);
        let breakup = flow.dot(Vec2::new(0.072, 0.049)).sin() + 0.55 * (flow.dot(Vec2::new(-0.051, 0.083)) + 0.7 * phase.sin()).sin();
        let patches = smoothstep(0.16, 1.22, breakup);
        0.24 * (1.0 + SURF_FOAM * surf) * crest * smoothstep(0.8, 3.2, depth) * patches * mix(0.35, 1.0, wash)
    }
}

#[cfg(test)]
mod tests {
    use super::twin::*;
    use super::*;
    use bevy::math::DVec2;

    /// The gusts' period (wind_field.wesl `NVF_WIND_PERIOD`).
    const PERIOD: f32 = 262_144.0;

    fn source() -> String {
        include_str!("water_weather.wesl").replace("\r\n", "\n")
    }

    fn water_source() -> String {
        include_str!("water.wesl").replace("\r\n", "\n")
    }

    fn outdoors(worldspace: u32, travel: u64) -> Option<Place> {
        Some(Place { outdoors: true, worldspace, travel })
    }

    // Off is off ------------------------------------------------------------------------------------

    #[test]
    fn off_is_off_uniform_and_state() {
        assert_eq!(WaterWeather::default().uniform(), Vec2::ZERO);
        assert_eq!(WaterWeather::default().rain_on_water(), None);
        let wet = WaterWeather { rain: 0.8, active: true };
        assert_eq!(wet.uniform(), Vec2::new(0.8125, 1.0), "stepped to 1/32");
        assert_eq!(WaterWeather { active: false, ..wet }.uniform(), Vec2::ZERO, "indoors: nothing");
        let mut track = Track::default();
        let off = advance(wet, &mut track, false, outdoors(1, 0), false, 1.0, 0.5);
        assert_eq!(off, WaterWeather::default(), "Advanced weather off clears it");
        assert_eq!(off.uniform(), Vec2::ZERO);
        assert_eq!(river_flag(false), 0.0);
        assert_eq!(river_flag(true), 1.0);
    }

    /// Every weather line of the water shader sits behind the two-uniform test, and its neutral
    /// values leave the old expressions.
    #[test]
    fn the_shader_takes_the_neutral_path_when_off() {
        let w = water_source();
        assert!(w.contains("let weather_on = water.weather.y > 0.5 && globals.nvf_weather.x > 0.5;"));
        for line in ["var sea = 0.0;", "var gust = 0.5;", "var rough = 0.0;", "var weather_slope = vec2(0.0);", "var caps = 0.0;", "var surf = 0.0;", "var cap_share = 0.0;"] {
            assert!(w.contains(line), "{line}");
        }
        assert!(w.contains("if weather_on {\n        let wind = globals.nvf_wind;"));
        assert!(w.contains("if weather_on {\n            surf = nvf_water_surf("));
        assert!(w.contains("if weather_on {\n            fr = nvf_water_dim(fr, rough);"));
        assert!(w.contains("var shine = vec2(max(water.surface.z, 1.0), 1.0);\n            if weather_on {\n                shine = nvf_water_highlight(water.surface.z, rough);"));
        assert!(w.contains("if above && caps > 0.0 {"));
        // The calm wash with surf 0: the same numbers as before the weather.
        assert!(w.contains("let crest_depth = mix(2.5, 12.0 + NVF_WATER_SURF_REACH * surf, wash);"));
        assert!(w.contains("return 0.24 * (1.0 + NVF_WATER_SURF_FOAM * surf) * crest"));
        // The uniform's place: after the sun, before the mirror's matrix (water.rs WaterParams).
        let a = w.find("    water_sun: vec4<f32>,").unwrap();
        let b = w.find("    weather: vec4<f32>,").unwrap();
        let c = w.find("    reflection_clip_from_world: mat4x4<f32>,").unwrap();
        assert!(a < b && b < c);
        let rs = include_str!("water.rs").replace("\r\n", "\n");
        let (a, b, c) = (rs.find("    pub water_sun: Vec4,").unwrap(), rs.find("    pub weather: Vec4,").unwrap(), rs.find("    pub reflection_clip_from_world: Mat4,").unwrap());
        assert!(a < b && b < c, "the Rust struct in the shader's order");
        assert!(rs.contains("        weather: Vec4::ZERO,"), "new materials start off");
    }

    #[test]
    fn the_calm_wash_is_unchanged_and_the_surf_is_bounded() {
        let calm = |g: Vec2, depth: f32, t: f32| {
            // water.wesl's wash as it was before the weather.
            let phase = g.dot(Vec2::new(0.023, -0.018));
            let wash = 0.5 + 0.5 * (2.1 * t + 1.4 * phase.sin()).sin();
            let crest_depth = 2.5 * (1.0 - wash) + 12.0 * wash;
            let crest = 1.0 - smoothstep(0.7, 5.6, (depth - crest_depth).abs());
            let flow = g + t * Vec2::new(2.2, -1.1);
            let breakup = flow.dot(Vec2::new(0.072, 0.049)).sin() + 0.55 * (flow.dot(Vec2::new(-0.051, 0.083)) + 0.7 * phase.sin()).sin();
            0.24 * crest * smoothstep(0.8, 3.2, depth) * smoothstep(0.16, 1.22, breakup) * (0.35 * (1.0 - wash) + wash)
        };
        let most = 0.24 * (1.0 + SURF_FOAM);
        for i in 0..400 {
            let g = Vec2::new(i as f32 * 37.0, -(i as f32) * 11.0);
            let (depth, t) = ((i % 45) as f32, i as f32 * 0.37);
            assert!((shoreline_foam(g, depth, t, 0.0) - calm(g, depth, t)).abs() < 1e-6);
            for surf in [0.0, 0.5, 1.0] {
                let f = shoreline_foam(g, depth, t, surf);
                assert!((0.0..=most + 1e-6).contains(&f), "{f}");
            }
            // Beyond the wash's furthest reach (its crest depth plus its width): none.
            assert_eq!(shoreline_foam(g, 12.0 + SURF_REACH + 5.6 + SURF_WIDTH + 0.1, t, 1.0), 0.0);
        }
        // The outer test in water.wesl keeps the whole wash.
        const { assert!(12.0 + SURF_REACH + 5.6 + SURF_WIDTH < 40.0) };
    }

    // The sea state -----------------------------------------------------------------------------------

    #[test]
    fn the_wind_to_the_waves_is_monotone_and_bounded() {
        assert!(beaufort(0.0) < 1e-3);
        assert_eq!(beaufort(f32::INFINITY), BEAUFORT_MOST);
        // The usual weather's breeze (wind_field.rs USUAL_STRENGTH, 50/255) is a gentle breeze,
        // where the authored waves stand as they are.
        let usual = beaufort(50.0 / 255.0);
        assert!((3.0..3.5).contains(&usual), "{usual}");
        assert!((sea_gain(usual) - 1.0).abs() < 0.1);
        assert_eq!(sea_gain(0.0), CALM_GAIN);
        assert_eq!(sea_gain(NEUTRAL), 1.0);
        let mut last = (-1.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for i in 0..=200 {
            let s = i as f32 / 200.0;
            let b = beaufort(s);
            let now = (b, sea_gain(b), chop(b), wave_amp(b), surf(b, 1.0), rough(b, 0.0, 0.0, 1.0));
            assert!(now.0 >= last.0 && now.1 >= last.1 && now.2 >= last.2 && now.3 >= last.3 && now.4 >= last.4 && now.5 >= last.5, "at {s}");
            assert!((0.0..=BEAUFORT_MOST).contains(&b));
            assert!((CALM_GAIN..=GAIN_MOST).contains(&now.1));
            assert!((0.0..=CHOP_FINE).contains(&now.2));
            assert!((0.0..=WAVE_AMP).contains(&now.3));
            last = now;
        }
        // A gale reaches the most.
        assert_eq!(sea_gain(beaufort(1.0)), GAIN_MOST);
        // The share a river and a pool take.
        assert_eq!((share(0.0, 0.0), share(1.0, 0.0), share(0.0, 1.0), share(1.0, 1.0)), (1.0, RIVER_SHARE, PLACED_SHARE, RIVER_SHARE));
    }

    /// The wind wave layer and the caps travel with the gusts' carried displacement, and its wrap
    /// at the gusts' period moves them by whole repeats: no jump.
    #[test]
    fn the_wind_waves_ride_the_gusts_without_a_seam() {
        for scale in [WAVE_SCALE, CAPS_SCALE] {
            let repeats = PERIOD * WAVE_CARRY / scale;
            assert_eq!(repeats, repeats.round(), "{scale}");
        }
        let c = Vec2::new(1000.0, -2000.0);
        let layer = wave_layer(c, 0.3);
        assert_eq!(layer.z, 1.0 / WAVE_SCALE);
        assert_eq!(layer.w, 0.3);
        // uv = g z + xy: the pattern at game g with displacement c is the still pattern at g - carried.
        let g = Vec2::new(500.0, 700.0);
        let uv = g * layer.z + layer.xy();
        let still = (g - Vec2::new(c.x, -c.y) * WAVE_CARRY) / WAVE_SCALE;
        assert!((uv - still).abs().max_element() < 1e-5);
        assert!((caps_uv(g, c) - (g - Vec2::new(c.x, -c.y) * WAVE_CARRY) / CAPS_SCALE).abs().max_element() < 1e-6);
        // Downwind: the wind blowing to +x (Bevy) for a while moves the layer's offset towards -x
        // in texture space, so a crest goes to +x in the world.
        assert!(wave_layer(Vec2::new(64.0, 0.0), 0.3).x < wave_layer(Vec2::ZERO, 0.3).x);
    }

    // The gusts -----------------------------------------------------------------------------------------

    /// The water reads the very gust the plants do: the same function at the same displacement, and
    /// the band moves with the wind field's carried displacement.
    #[test]
    fn the_gust_band_moves_with_the_wind_field() {
        use crate::wind_field::{Asked, WindState};
        let mut w = WindState::default();
        let asked = Asked { wind: Vec4::new(0.6, 0.0, 0.8, 0.5), interior: false, clouds_follow: false, clouds_held: false, field: true };
        let mut t = 0.0f64;
        for _ in 0..600 {
            t += 1.0 / 60.0;
            w.advance(1.0 / 60.0, t, t as f32, asked);
        }
        let carried = w.drift().rem_euclid(DVec2::splat(f64::from(PERIOD))).as_vec2();
        let places: Vec<Vec2> = (0..64).map(|i| Vec2::new(i as f32 * 517.0 - 9000.0, (i * i) as f32 * 31.0 - 4000.0)).collect();
        for &p in &places {
            assert_eq!(gust(p, carried, w.strength(), 0.0), w.gust(p), "the plants' gust at {p}");
        }
        // Ten more seconds: the band found at p is now at p + the distance carried.
        let before = w.drift();
        for _ in 0..600 {
            t += 1.0 / 60.0;
            w.advance(1.0 / 60.0, t, t as f32, asked);
        }
        let moved = (w.drift() - before).as_vec2();
        assert!(moved.length() > 1000.0, "the gusts travel: {moved}");
        assert!(moved.normalize().dot(Vec2::new(0.6, 0.8)) > 0.99, "downwind");
        let later = w.drift().rem_euclid(DVec2::splat(f64::from(PERIOD))).as_vec2();
        for &p in &places {
            let a = gust(p, carried, w.strength(), 0.0);
            let b = gust(p + moved, later, w.strength(), 0.0);
            assert!((a - b).abs() < 1e-3, "{p}: {a} then {b}");
        }
        // The paw: a lull smooths, a crest roughens, bounded; nothing in a calm.
        let b = beaufort(0.3);
        assert!(paw(0.0, b) < 0.0 && paw(1.0, b) > 0.0 && paw(0.5, b).abs() < 1e-6);
        for g in [0.0, 0.3, 0.7, 1.0, 2.0, -1.0] {
            for s in [0.0, 0.1, 0.3, 0.7, 1.0] {
                let p = paw(g, beaufort(s));
                assert!((-1.0..=1.0).contains(&p));
                assert!((1.0 - PAW_GAIN..=1.0 + PAW_GAIN).contains(&paw_gain(p, 1.0)));
            }
        }
        assert_eq!(paw(1.0, beaufort(0.0)), 0.0, "a calm has no cat's-paws");
        // The shader calls the plants' function with the plants' displacement.
        let s = source();
        assert!(s.contains("import nvforever::wind_field::nvf_wind_gust;"));
        assert!(s.contains("return nvf_wind_gust(xz, carried, strength, distance);"));
        assert!(water_source().contains("gust = nvf_water_gust(pos.xz, globals.nvf_drift.xy, wind.w, dist);"));
        assert!(include_str!("tree.wesl").contains("globals.nvf_drift.xy"), "the trees read the same displacement");
    }

    // Rain and roughness ---------------------------------------------------------------------------------

    #[test]
    fn rain_roughens_in_proportion_and_is_capped() {
        // Calm water: the rain alone, in proportion.
        for i in 0..=10 {
            let r = i as f32 / 10.0;
            assert!((rough(0.0, 0.0, r, 1.0) - RAIN_ROUGH * r).abs() < 1e-6);
        }
        assert_eq!(rough(0.0, 0.0, 7.0, 1.0), RAIN_ROUGH, "the rain is capped at full");
        // Everything at once stays within 0..1, and more rain never smooths.
        for b in [0.0, 2.0, 5.0, 12.0] {
            for p in [-1.0, 0.0, 1.0] {
                for s in [RIVER_SHARE, PLACED_SHARE, 1.0] {
                    let mut last = -1.0;
                    for i in 0..=10 {
                        let v = rough(b, p, i as f32 / 10.0, s);
                        assert!((0.0..=1.0).contains(&v));
                        assert!(v >= last);
                        last = v;
                    }
                }
            }
        }
        // What roughness does: less reflected, a wider and lower highlight; none at 0.
        assert_eq!(dim(0.7, 0.0), 0.7);
        assert!((dim(0.7, 1.0) - 0.7 * (1.0 - ROUGH_DIM)).abs() < 1e-6);
        assert_eq!(highlight(200.0, 0.0), Vec2::new(200.0, 1.0));
        let h = highlight(200.0, 1.0);
        assert!((h.x - 200.0 * ROUGH_SPEC).abs() < 1e-3 && h.y < 1.0 && h.y > 0.0);
        assert_eq!(highlight(0.0, 1.0), Vec2::new(1.0, 1.0), "a dull type stays as it is");
    }

    #[test]
    fn whitecaps_need_a_sea_and_stay_bounded() {
        for h in [0.0, 0.5, 0.9, 1.0] {
            assert_eq!(whitecap(h, CAPS_FROM, 1.0, 1.0), 0.0, "none below force {CAPS_FROM}");
        }
        for b in [3.5, 4.5, 6.0, 12.0] {
            for g in [0.0, 0.5, 1.0] {
                for r in [0.0, 0.5, 1.0] {
                    for h in [0.0, 0.5, 0.8, 0.95, 1.0, 3.0] {
                        let c = whitecap(h, b, g, r);
                        assert!((0.0..=CAPS_MOST).contains(&c), "{c}");
                    }
                }
                // Unresolved: the mean, the same wherever the noise is.
                assert_eq!(whitecap(0.1, b, g, 0.0), whitecap(0.99, b, g, 0.0));
            }
        }
        // More in a gust, and a still trough has none up close.
        assert!(whitecap(1.0, 4.5, 1.0, 1.0) > whitecap(1.0, 4.5, 0.0, 1.0));
        assert_eq!(whitecap(0.2, 12.0, 1.0, 1.0), 0.0);
        // Resolve: whole from 4 pixels across, none below 2.
        assert_eq!(resolve(48.0, 0.0), 1.0);
        assert_eq!(resolve(48.0, 12.0), 1.0);
        assert_eq!(resolve(48.0, 24.0), 0.0);
    }

    #[test]
    fn the_surf_is_bounded_and_grows_onshore() {
        for b in [0.0, 1.0, 3.0, 6.0, 12.0] {
            let mut last = -1.0;
            for i in -10..=10 {
                let s = surf(b, i as f32 / 10.0);
                assert!((0.0..=1.0).contains(&s));
                assert!(s >= last);
                last = s;
            }
            assert!((surf(b, -1.0) - SURF_OFFSHORE * surf(b, 1.0)).abs() < 1e-6, "off the shore keeps some");
        }
        assert_eq!(surf(0.5, 1.0), 0.0, "no surf in a calm");
        assert_eq!(surf(BEAUFORT_MOST, 1.0), 1.0);
    }

    // The state ---------------------------------------------------------------------------------------

    /// The same rain over the same seconds at any frame rate; in faster than out; reaching the rain.
    #[test]
    fn the_rain_on_the_water_is_frame_rate_independent() {
        let run = |fps: f32, secs: f32, target: f32, from: f32| {
            let mut w = WaterWeather { rain: from, active: true };
            let frames = (secs * fps).round() as usize;
            for _ in 0..frames {
                w.step(target, 1.0 / fps);
            }
            w.rain
        };
        for (target, from) in [(1.0, 0.0), (0.4, 0.0), (0.0, 1.0), (0.3, 0.9)] {
            let a = run(20.0, 4.0, target, from);
            let b = run(144.0, 4.0, target, from);
            let c = run(1.0, 4.0, target, from);
            assert!((a - b).abs() < 1e-4 && (a - c).abs() < 1e-4, "{target} from {from}: {a} {b} {c}");
        }
        // One time constant in: 1 - 1/e of the way; out after one: 1/e left.
        let up = run(60.0, RISE_SECS, 1.0, 0.0);
        assert!((up - (1.0 - (-1.0f32).exp())).abs() < 1e-3, "{up}");
        let down = run(60.0, SETTLE_SECS, 0.0, 1.0);
        assert!((down - (-1.0f32).exp()).abs() < 1e-3, "{down}");
        let settled = run(60.0, 120.0, 0.6, 0.0);
        assert!((settled - 0.6).abs() < 1e-4, "{settled}");
        // The first short frame of a shower already counts (no threshold on an increment).
        let first = run(240.0, 1.0 / 240.0, 1.0, 0.0);
        assert!(first > 0.0);
        // Not a number, or no time, leaves it.
        let mut w = WaterWeather { rain: 0.5, active: true };
        w.step(f32::NAN, 0.0);
        assert_eq!(w.rain, 0.5);
        w.step(f32::NAN, 1.0);
        assert!(w.rain < 0.5, "a target not a number is no rain");
    }

    /// Reset on a travel outdoors or another worldspace; kept through an interior; inactive indoors.
    #[test]
    fn the_rain_resets_on_travel_and_is_off_indoors() {
        let mut track = Track::default();
        let mut w = WaterWeather::default();
        for _ in 0..120 {
            w = advance(w, &mut track, true, outdoors(7, 0), false, 1.0, 0.1);
        }
        assert!(w.rain > 0.9 && w.uniform().y == 1.0);
        // Indoors: inactive, the uniform zeros, the rain settling.
        let inside = Some(Place { outdoors: false, worldspace: 7, travel: 1 });
        w = advance(w, &mut track, true, inside, true, 1.0, 0.1);
        assert_eq!(w.uniform(), Vec2::ZERO);
        assert!(w.rain > 0.8, "a trip indoors keeps it");
        w = advance(w, &mut track, true, outdoors(7, 2), false, 1.0, 0.0);
        assert!(w.rain > 0.8 && w.uniform().y == 1.0, "back out through the door");
        // A fast travel outdoors: calm water.
        w = advance(w, &mut track, true, outdoors(7, 3), false, 0.0, 0.0);
        assert_eq!(w.rain, 0.0);
        assert_eq!(w.uniform(), Vec2::new(0.0, 1.0));
    }

    // CPU and shader agree ----------------------------------------------------------------------------

    #[test]
    fn the_shader_holds_the_constants_the_twins_use() {
        let s = source();
        for (name, value) in [
            ("NVF_WATER_GUST_SPEED", GUST_SPEED),
            ("NVF_WATER_UNITS_PER_METRE", UNITS_PER_METRE),
            ("NVF_WATER_BEAUFORT_K", BEAUFORT_K),
            ("NVF_WATER_BEAUFORT_MOST", BEAUFORT_MOST),
            ("NVF_WATER_CALM_GAIN", CALM_GAIN),
            ("NVF_WATER_NEUTRAL", NEUTRAL),
            ("NVF_WATER_GAIN_PER", GAIN_PER),
            ("NVF_WATER_GAIN_MOST", GAIN_MOST),
            ("NVF_WATER_CHOP_FINE", CHOP_FINE),
            ("NVF_WATER_CHOP_FROM", CHOP_FROM),
            ("NVF_WATER_CHOP_TO", CHOP_TO),
            ("NVF_WATER_WAVE_SCALE", WAVE_SCALE),
            ("NVF_WATER_WAVE_CARRY", WAVE_CARRY),
            ("NVF_WATER_WAVE_AMP", WAVE_AMP),
            ("NVF_WATER_WAVE_FROM", WAVE_FROM),
            ("NVF_WATER_WAVE_TO", WAVE_TO),
            ("NVF_WATER_RIVER_SHARE", RIVER_SHARE),
            ("NVF_WATER_PLACED_SHARE", PLACED_SHARE),
            ("NVF_WATER_DETAIL", DETAIL),
            ("NVF_WATER_RESOLVE_FROM", RESOLVE_FROM),
            ("NVF_WATER_RESOLVE_TO", RESOLVE_TO),
            ("NVF_WATER_PAW_FROM", PAW_FROM),
            ("NVF_WATER_PAW_TO", PAW_TO),
            ("NVF_WATER_PAW_FADE_FROM", PAW_FADE_FROM),
            ("NVF_WATER_PAW_FADE_TO", PAW_FADE_TO),
            ("NVF_WATER_PAW_STORM", PAW_STORM),
            ("NVF_WATER_PAW_ROUGH", PAW_ROUGH),
            ("NVF_WATER_PAW_GAIN", PAW_GAIN),
            ("NVF_WATER_SEA_ROUGH", SEA_ROUGH),
            ("NVF_WATER_SEA_ROUGH_FROM", SEA_ROUGH_FROM),
            ("NVF_WATER_SEA_ROUGH_TO", SEA_ROUGH_TO),
            ("NVF_WATER_RAIN_ROUGH", RAIN_ROUGH),
            ("NVF_WATER_ROUGH_DIM", ROUGH_DIM),
            ("NVF_WATER_ROUGH_SPEC", ROUGH_SPEC),
            ("NVF_WATER_SURF_FROM", SURF_FROM),
            ("NVF_WATER_SURF_TO", SURF_TO),
            ("NVF_WATER_SURF_OFFSHORE", SURF_OFFSHORE),
            ("NVF_WATER_SURF_REACH", SURF_REACH),
            ("NVF_WATER_SURF_WIDTH", SURF_WIDTH),
            ("NVF_WATER_SURF_FOAM", SURF_FOAM),
            ("NVF_WATER_CAPS_FROM", CAPS_FROM),
            ("NVF_WATER_CAPS_TO", CAPS_TO),
            ("NVF_WATER_CAPS_SCALE", CAPS_SCALE),
            ("NVF_WATER_CAP_HIGH", CAP_HIGH),
            ("NVF_WATER_CAP_LOW", CAP_LOW),
            ("NVF_WATER_CAP_SOFT", CAP_SOFT),
            ("NVF_WATER_CAPS_MOST", CAPS_MOST),
            ("NVF_WATER_CAPS_MEAN", CAPS_MEAN),
        ] {
            assert!(s.contains(&format!("const {name}: f32 = {value:?};")), "{name} = {value:?}");
        }
        // The gusts' speed and period are the wind field's.
        assert_eq!(GUST_SPEED, crate::wind_field::GUST_SPEED);
        assert!(include_str!("wind_field.wesl").contains(&format!("const NVF_WIND_PERIOD: f32 = {PERIOD:?};")));
        // The resolve rule is the puddles' (rain_optics.wesl).
        let optics = include_str!("rain_optics.wesl");
        assert!(optics.contains(&format!("const NVF_OPTICS_RESOLVE_FROM: f32 = {RESOLVE_FROM:?};")));
        assert!(optics.contains(&format!("const NVF_OPTICS_RESOLVE_TO: f32 = {RESOLVE_TO:?};")));
        // The interface water.wesl calls in rain_optics.wesl, read only.
        assert!(optics.contains("fn nvf_puddle_slope(xz: vec2<f32>, footprint: f32, rain: f32, seconds: f32, wind: vec4<f32>) -> vec2<f32>"));
        assert!(water_source().contains("import nvforever::rain_optics::nvf_puddle_slope;"));
        // No bindings of its own; derivatives only in the one footprint helper.
        assert!(!s.contains("@group") && !s.contains("@binding") && !s.contains("var<storage") && !s.contains("textureSample"));
        assert_eq!(s.matches("dpdx(").count(), 1);
    }

    /// The module composed into a fragment shader that calls every function validates with naga, and
    /// the water fragment composes with it.
    #[test]
    fn the_module_composes_and_validates() {
        use crate::mesh_blend_shader_tests::{compose, sources, vendored_modules};
        use bevy::shader::ShaderDefVal;
        let check = r"
import nvforever::water_weather::{nvf_water_beaufort, nvf_water_share, nvf_water_gust, nvf_water_paw, nvf_water_paw_gain, nvf_water_footprint, nvf_water_resolve, nvf_water_sea_gain, nvf_water_chop, nvf_water_wave_layer, nvf_water_wave_amp, nvf_water_rough, nvf_water_whitecap, nvf_water_caps_uv, nvf_water_dim, nvf_water_highlight, nvf_water_surf, NVF_WATER_DETAIL, NVF_WATER_CAPS_SCALE};

@group(0) @binding(0) var<uniform> u: array<vec4<f32>, 4>;

@fragment
fn check(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let g = position.xy * 3.0;
    let fp = nvf_water_footprint(g);
    let b = nvf_water_beaufort(u[0].x);
    let share = nvf_water_share(u[0].y, u[0].z);
    let gust = nvf_water_gust(vec2<f32>(g.x, -g.y), u[1].xy, u[0].x, u[0].w);
    let paw = nvf_water_paw(gust, b);
    let r = nvf_water_resolve(NVF_WATER_DETAIL, fp);
    let layer = nvf_water_wave_layer(u[1].xy, nvf_water_wave_amp(b) * share);
    let cuv = nvf_water_caps_uv(g, u[1].xy);
    let rough = nvf_water_rough(b, paw, u[2].x, share);
    let cap = nvf_water_whitecap(fract(cuv.x), b, gust, nvf_water_resolve(0.25 * NVF_WATER_CAPS_SCALE, fp));
    let hl = nvf_water_highlight(u[2].y, rough);
    let surf = nvf_water_surf(b, u[2].z);
    let gain = nvf_water_sea_gain(b) * nvf_water_paw_gain(paw, share) + nvf_water_chop(b) + r;
    return vec4<f32>(layer.xy + vec2<f32>(gain, cap), nvf_water_dim(u[2].w, rough) + hl.x * hl.y, surf + layer.z + layer.w);
}
";
        let mut modules = vendored_modules();
        for (name, text) in [
            ("nvforever/water_weather_check", check.to_string()),
            ("nvforever/water_weather", include_str!("water_weather.wesl").to_string()),
            ("nvforever/wind_field", include_str!("wind_field.wesl").to_string()),
        ] {
            modules.push((format!("embedded://{name}.wesl"), text));
        }
        let composed = compose(&modules, "embedded://nvforever/water_weather_check.wesl", &[]);
        let module = wgpu::naga::front::wgsl::parse_str(&composed).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&composed)));
        assert!(module.entry_points.iter().any(|e| e.name == "check"));
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{e:?}"));

        // The water fragment with every source of the crate (as water.rs's own test composes it).
        let mut all = vendored_modules();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for (package, root) in [("nvf_assets", src.join("../nvf-assets/src")), ("nvforever", src.join("src"))] {
            sources(&root, package, &root, &mut all);
        }
        let mut defs: Vec<ShaderDefVal> = ["VERTEX_POSITIONS", "VERTEX_NORMALS", "VERTEX_UVS", "VERTEX_OUTPUT_INSTANCE_INDEX", "AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3", "VIEW_TRANSMISSION_TEXTURE", "DEPTH_PREPASS"].map(ShaderDefVal::from).to_vec();
        defs.extend([("MATERIAL_BIND_GROUP", 3), ("MAX_DIRECTIONAL_LIGHTS", 10), ("MAX_CASCADES_PER_LIGHT", 4), ("MAX_RECT_LIGHTS", 1)].map(|(d, n)| ShaderDefVal::UInt(d.into(), n)));
        for multi in [false, true] {
            let mut d = defs.clone();
            d.push(ShaderDefVal::Bool("MULTISAMPLED".into(), multi));
            d.push(crate::water::WATER_SEEN_BUFFER_DEF.into());
            let water = compose(&all, "embedded://nvforever/water.wesl", &d);
            // The root module's own names (imported ones may be mangled by the composer).
            for name in ["weather_on", "weather_slope", "shore_onshore", "caps_height"] {
                assert!(water.contains(name), "multi={multi}: {name}");
            }
        }
    }
}
