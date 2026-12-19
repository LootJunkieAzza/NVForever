//! The air's own moisture (weather phase 4, package 9): humidity, low ground mist and the clearer
//! air after a storm, on a clock of their own, apart from the ground (rain_wet.rs), the gear in
//! hand (gear_wet.rs), the actors (actor_wet.rs) and the leaves (veg_wet.rs), so that after a
//! shower the ground, clothing, leaves and air recover at different rates.
//!
//! [design; after Weick and Zhou, "Simulating Tropical Weather in Far Cry 6", GDC 2022: humidity as
//! a weather axis the atmosphere is blended along (slide 70 / guide section 27), fog density from
//! a global and a height-fog input with a height falloff (slide 98 / guide section 35), and low fog
//! held back where it would wash the picture out (slide 109 / guide section 38); no code or
//! numbers taken. The scattering tables, the froxel grid and the shared upsample themselves are not
//! built here: the weather's own distance fog and the existing local medium stay the paths. The
//! moisture state, its laws and every number below are NVForever adaptations.]
//!
//! **State** ([`AirMoisture`], one owner: [`step_air`]): `humidity` 0..1, `mist` 0..1 and `washed`
//! 0..1 (how much dust the rain has washed out of the air), each stepped exactly over real time by
//! rain_wet.rs [`relax`] in at most [`MAX_SUBSTEPS`] substeps of at most [`SUBSTEP_SECS`], and
//! `visibility`, the factor the weather's own fog distances are drawn at. It follows the ground's
//! turn ([`WetTurn`]: the same seconds, a wait's skipped time included; held indoors; reset dry on
//! another worldspace or a travel), so the air and the ground agree about where and when it rained.
//! It is not saved.
//!
//! - **Where**: the rain is the rain at the camera ([`local_rate`]: the turn's rain times
//!   rain_haze.rs `LocalRain`, a storm front's share included, so ahead of an arriving front none
//!   falls; at most 1), and the ground's moisture the ground under the camera ([`ground_here`]:
//!   the ground's map where it holds the place, else the weather-wide stores), so humidity, mist
//!   and the visibility's recovery follow the local picture, not the regional one [design: an
//!   NVForever adaptation]. `LocalRain` is last frame's (this runs in Update, it in PostUpdate).
//! - **Humidity** rises while it rains, by the rain falling now (rain_streaks.rs `rain_intensity`
//!   through [`WetTurn`]: rain only, never snow, ash or dust), within about [`HUMID_RISE_SECS`] at
//!   full rain, faster in a thunderstorm; it lingers and falls over minutes ([`HUMID_FALL_SECS`]),
//!   faster in wind and strong sun, slower at night ([`drying`]).
//! - **Mist** forms after rain while the ground is wet (rain_wet.rs `RainWetness`, the larger of
//!   film and standing water), the air humid and the wind low, most at night and dawn
//!   ([`mist_drive`]); it burns off in sun, blows off in wind and fades once the drive is gone
//!   ([`mist_clearing`]).
//! - **Washed** fills while it rains ([`WASH_SECS`]) and empties over [`CLEAR_SECS`] after.
//!
//! **Effects**, all relative to the weather's own fog and bounded ([`visibility`]):
//! - The weather's fog near and far are drawn at `visibility` times what the weather (its record,
//!   a weather mod, a code mod, a script override or a visual preset) gives: down to
//!   [`VISIBILITY_FLOOR`] of them in humid air (denser fog, shorter visibility), and up to
//!   [`CLEAR_MOST`] of them while washed air has dried out after a storm, never above 1 while it
//!   rains ([`RAIN_GATE`]). The clearing is temporary: `washed` empties. haze.rs writes it into the
//!   camera's fog relative to what the sky wrote ([`follow_range`]), never in place of it.
//! - **Ground mist**: a height-limited layer, densest on the ground under the camera (the desert
//!   haze's base height, haze.rs) and falling off as e^(−y / [`MIST_HEIGHT`]), denser into lower
//!   ground ([`MIST_BELOW`]: at most three times), patchy by a value noise fixed in the world and
//!   carried slowly by the wind field's displacement ([`MIST_DRIFT_SHARE`] of it), in the
//!   weather's fog colour, its share along a view ray at most [`MIST_SHARE_MOST`]. Drawn by the
//!   existing fog path: haze.rs `nvf_haze` (Bevy's `apply_fog`, every world shader) adds the term
//!   to the height haze it already integrates, carried by the fog uniform's display flag
//!   (`bi.x` = 1 + mist, [`mist_code`]); no pass, no target, no binding. Where the Physical local
//!   medium runs (medium_air_local.rs, Volumetric light) the mist goes into that medium's own mist
//!   density instead ([`froxel_mist_sigma`]), so lamps and the moon soften in it as far as that
//!   medium already lights density, and the fog path draws none (no double extinction).
//! - Indoors: none (the fog path's flag is 0 indoors, and haze.rs takes the neutral state there).
//!
//! **Off**: Advanced weather off (or the ground's own aid `NVF_RAIN_WET=0`, whose turn is off too):
//! the state is made [`AirMoisture::NEUTRAL`] once ([`switch_off`]) and then nothing is done a
//! frame (no step, no write, no read of the ground); the fog's numbers are exactly as the sky
//! wrote them and the mist flag stays 1.
//!
//! **Cost** [counted, not measured]: CPU, one system a frame: at most [`MAX_SUBSTEPS`] substeps of
//! three exact steps (a handful of `exp`) and a compare; no allocation. GPU: with no mist one more
//! uniform compare per fragment in `nvf_haze`; with mist, per fragment that reaches the fog, three
//! `exp`, one four-corner integer hash (a vec4 of u32) and a few mixes.
//!
//! Test aid: `NVF_AIR_MOISTURE=0|off` (neutral, to compare), `full` (start, and restart after a
//! travel, humid and washed), `mist` (humid, washed and full mist). Log: `air moisture: ...` when
//! a value moves by a tenth.

use crate::rain_wet::{relax, RainWetness, Turn, WetTurn};
use crate::sky::SkyState;
use bevy::prelude::*;
use fnv_world::sky::smoothstep;

// ---- The laws (every value an engineering choice [design]) ----

/// Seconds for the humidity to come within 1/e of saturated at full rain.
pub const HUMID_RISE_SECS: f32 = 45.0;
/// A full thunderstorm raises it this much faster (1 + gain).
pub const STORM_GAIN: f32 = 0.5;
/// Seconds for it to fall to 1/e after the rain, at the drying factor 1 (a calm day, sun midway).
pub const HUMID_FALL_SECS: f32 = 360.0;
/// The drying factor at night and in the strongest sun ([`drying`]), and the sun's elevation
/// (degrees) the ramp between them runs over.
pub const NIGHT_DRY: f32 = 0.5;
pub const SUN_DRY: f32 = 1.5;
pub const DRY_SUN_FROM_DEG: f32 = -4.0;
pub const DRY_SUN_FULL_DEG: f32 = 35.0;
/// Wind (0..1, the shared wind's strength) dries this much more at full strength (1 + gain).
pub const WIND_DRY: f32 = 2.0;
/// Seconds for the mist to form to 1/e of its goal at full drive, to fade without a drive, to
/// burn off in the strongest sun and to blow off in a strong wind.
pub const MIST_FORM_SECS: f32 = 150.0;
pub const MIST_HOLD_SECS: f32 = 300.0;
pub const MIST_BURN_SECS: f32 = 120.0;
pub const MIST_BLOW_SECS: f32 = 45.0;
/// The ground's moisture from which mist may form and at which it forms fully.
pub const MIST_GROUND_FROM: f32 = 0.1;
pub const MIST_GROUND_FULL: f32 = 0.6;
/// The humidity from which mist may form and at which it forms fully.
pub const MIST_HUMID_FROM: f32 = 0.35;
pub const MIST_HUMID_FULL: f32 = 0.8;
/// Wind strength up to which the air is calm and from which no mist forms.
pub const MIST_CALM_TO: f32 = 0.1;
pub const MIST_CALM_GONE: f32 = 0.4;
/// Rain from which mist no longer forms (it forms after the rain, not in it).
pub const MIST_RAIN_GONE: f32 = 0.3;
/// By day (sun at [`MIST_DAY_SUN_DEG`] and above) mist forms at this share of the night's rate;
/// full with the sun at or below [`MIST_LOW_SUN_DEG`] (night and dawn).
pub const MIST_DAY_SHARE: f32 = 0.25;
pub const MIST_LOW_SUN_DEG: f32 = 2.0;
pub const MIST_DAY_SUN_DEG: f32 = 25.0;
/// The sun's elevation (degrees) over which it starts and fully burns mist off.
pub const MIST_BURN_FROM_DEG: f32 = 8.0;
pub const MIST_BURN_FULL_DEG: f32 = 40.0;
/// Wind strength over which it starts and fully blows mist off.
pub const MIST_BLOW_FROM: f32 = 0.2;
pub const MIST_BLOW_FULL: f32 = 0.6;
/// Seconds for the rain to wash the air (to 1/e of full at full rain) and for the washed air to
/// return to the weather's baseline once the rain has stopped.
pub const WASH_SECS: f32 = 120.0;
pub const CLEAR_SECS: f32 = 1200.0;
/// The longest substep and the most substeps a frame (a wait's skipped hours take the most).
pub const SUBSTEP_SECS: f32 = 2.0;
pub const MAX_SUBSTEPS: u32 = 32;

// ---- The effects' bounds [design] ----

/// Humid air draws the weather's fog distances down to 1 − this of what it gives, at saturation.
pub const HUMID_FOG: f32 = 0.2;
/// The fewest the weather's fog distances are ever drawn at: visibility never falls below this
/// share of the weather's own.
pub const VISIBILITY_FLOOR: f32 = 1.0 - HUMID_FOG;
/// Washed and dried air draws them up to 1 + this; [`CLEAR_MOST`] the most.
pub const CLEAR_GAIN: f32 = 0.2;
pub const CLEAR_MOST: f32 = 1.0 + CLEAR_GAIN;
/// Rain from which the air is never drawn clearer than the weather's own (smooth from 0).
pub const RAIN_GATE: f32 = 0.02;
/// A mist under this is none (no shader work).
pub const MIST_SHOWN: f32 = 0.005;

// ---- The mist's shape (haze.rs `nvf_haze` takes these as written) [design] ----

/// The mist's e-folding height above its base (game units; about 4 m).
pub const MIST_HEIGHT: f32 = 300.0;
/// Below the base the density grows no further than three times (MIST_HEIGHT x ln 3 units down):
/// valleys under a ridge fill, they do not turn white.
pub const MIST_BELOW: f32 = 329.583_7;
/// The mist's extinction per unit at its base at full mist (a horizontal ray at eye height, 120
/// units up, loses about 12 % over 1,000 units and 41 % over 4,000).
pub const MIST_DENSITY: f32 = 2.0e-4;
/// The longest stretch of a view ray the mist counts (units).
pub const MIST_REACH: f32 = 6_000.0;
/// The most of the picture the mist ever hides along a ray (readability).
pub const MIST_SHARE_MOST: f32 = 0.55;
/// The patches: the thinnest share of the density, the noise's cell (units), its lattice period
/// in cells, and the share of the wind field's displacement it is carried by. The displacement
/// wraps at wind_field.rs `PERIOD` (262,144 units); 262,144 x 1/16 = 16,384 = 2,048 x 8, so the
/// wrap moves the noise by a whole period and shows nothing.
pub const MIST_PATCH_LEAST: f32 = 0.35;
pub const MIST_CELL: f32 = 2_048.0;
pub const MIST_LATTICE: i32 = 8;
pub const MIST_DRIFT_SHARE: f32 = 1.0 / 16.0;
/// The Physical local medium's mist density added at full mist and full Volumetric light strength
/// (per unit; five times that medium's own base mist, medium_air_local.rs).
pub const FROXEL_MIST_SIGMA: f32 = 1.2e-4;

/// The air about the player (module notes). Read by the fog (haze.rs), the local medium
/// (medium_air_local.rs) and, for the reflections and audio packages, anything that wants how
/// humid or misty the air is.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct AirMoisture {
    /// 0..1: dry to saturated.
    pub humidity: f32,
    /// 0..1: no ground mist to the full layer.
    pub mist: f32,
    /// 0..1: how much the rain has washed the air (the post-storm clearing's reserve).
    pub washed: f32,
    /// The factor the weather's fog near and far are drawn at, [`VISIBILITY_FLOOR`]..=[`CLEAR_MOST`];
    /// 1 neutral.
    pub visibility: f32,
}

impl Default for AirMoisture {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

/// What the air is stepped by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weathering {
    /// The rain falling now, 0..1 (rain only).
    pub rain: f32,
    /// How much of a thunderstorm it is, 0..1.
    pub storm: f32,
    /// The shared wind's strength, 0..1.
    pub wind: f32,
    /// The sun's elevation, degrees (below 0 at night).
    pub sun_elevation: f32,
    /// The ground's moisture, 0..1 (the larger of the weather-wide film and standing water).
    pub ground: f32,
}

fn unit(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

fn degrees(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// How fast humid air dries, relative to a calm day with the sun midway: [`NIGHT_DRY`] at night up
/// to [`SUN_DRY`] in strong sun, times 1 + [`WIND_DRY`] x the wind.
pub fn drying(wind: f32, sun_elevation: f32) -> f32 {
    let sun = smoothstep(DRY_SUN_FROM_DEG, DRY_SUN_FULL_DEG, degrees(sun_elevation));
    (NIGHT_DRY + (SUN_DRY - NIGHT_DRY) * sun) * (1.0 + WIND_DRY * unit(wind))
}

/// How strongly mist forms (0..1): wet ground x humid air x calm x after the rain x the hour.
/// Zero if any of the first three is.
pub fn mist_drive(rain: f32, wind: f32, sun_elevation: f32, ground: f32, humidity: f32) -> f32 {
    let wet = smoothstep(MIST_GROUND_FROM, MIST_GROUND_FULL, unit(ground));
    let humid = smoothstep(MIST_HUMID_FROM, MIST_HUMID_FULL, unit(humidity));
    let calm = 1.0 - smoothstep(MIST_CALM_TO, MIST_CALM_GONE, unit(wind));
    let after = 1.0 - smoothstep(0.0, MIST_RAIN_GONE, unit(rain));
    let hour = MIST_DAY_SHARE + (1.0 - MIST_DAY_SHARE) * (1.0 - smoothstep(MIST_LOW_SUN_DEG, MIST_DAY_SUN_DEG, degrees(sun_elevation)));
    wet * humid * calm * after * hour
}

/// How fast mist clears (per second): fading without a drive, burning in sun, blowing in wind.
pub fn mist_clearing(drive: f32, wind: f32, sun_elevation: f32) -> f32 {
    let burn = smoothstep(MIST_BURN_FROM_DEG, MIST_BURN_FULL_DEG, degrees(sun_elevation));
    let blow = smoothstep(MIST_BLOW_FROM, MIST_BLOW_FULL, unit(wind));
    (1.0 - unit(drive)) / MIST_HOLD_SECS + burn / MIST_BURN_SECS + blow / MIST_BLOW_SECS
}

/// The factor the weather's fog distances are drawn at: (1 − [`HUMID_FOG`] x humidity) x (1 +
/// [`CLEAR_GAIN`] x washed x (1 − humidity), only once the rain is under [`RAIN_GATE`]), held to
/// [`VISIBILITY_FLOOR`]..=[`CLEAR_MOST`]. Exactly 1 for dry, unwashed air.
pub fn visibility(humidity: f32, washed: f32, rain: f32) -> f32 {
    let (h, w) = (unit(humidity), unit(washed));
    let dry_spell = 1.0 - smoothstep(0.0, RAIN_GATE, unit(rain));
    let v = (1.0 - HUMID_FOG * h) * (1.0 + CLEAR_GAIN * w * (1.0 - h) * dry_spell);
    v.clamp(VISIBILITY_FLOOR, CLEAR_MOST)
}

impl AirMoisture {
    /// Dry, unwashed air, no mist: every effect neutral.
    pub const NEUTRAL: AirMoisture = AirMoisture { humidity: 0.0, mist: 0.0, washed: 0.0, visibility: 1.0 };

    /// `dt` seconds on with `air` held: exact steps in at most [`MAX_SUBSTEPS`] substeps of at most
    /// [`SUBSTEP_SECS`] (the mist reads the humidity's mean over each). A time not finite or not
    /// positive leaves the stores as they are.
    pub fn step(self, air: Weathering, dt: f32) -> AirMoisture {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let mut out = AirMoisture { humidity: unit(self.humidity), mist: unit(self.mist), washed: unit(self.washed), visibility: 1.0 };
        if dt > 0.0 {
            let n = (dt / SUBSTEP_SECS).ceil().clamp(1.0, MAX_SUBSTEPS as f32) as u32;
            let part = dt / n as f32;
            for _ in 0..n {
                out = out.substep(air, part);
            }
        }
        out.visibility = visibility(out.humidity, out.washed, air.rain);
        out
    }

    fn substep(self, air: Weathering, dt: f32) -> AirMoisture {
        let (rain, storm, wind) = (unit(air.rain), unit(air.storm), unit(air.wind));
        let (humidity, mean_humidity) = relax(self.humidity, rain * (1.0 + STORM_GAIN * storm) / HUMID_RISE_SECS, (1.0 - rain) * drying(wind, air.sun_elevation) / HUMID_FALL_SECS, dt);
        let drive = mist_drive(rain, wind, air.sun_elevation, air.ground, mean_humidity);
        let (mist, _) = relax(self.mist, drive / MIST_FORM_SECS, mist_clearing(drive, wind, air.sun_elevation), dt);
        let (washed, _) = relax(self.washed, rain / WASH_SECS, (1.0 - rain) / CLEAR_SECS, dt);
        AirMoisture { humidity, mist, washed, visibility: self.visibility }
    }
}

/// The mist's code in the fog uniform's display flag (`bi.x` = 1 + code; haze.rs): the mist,
/// 0 under [`MIST_SHOWN`] or not finite.
pub fn mist_code(mist: f32) -> f32 {
    if mist.is_finite() && mist > MIST_SHOWN { mist.min(1.0) } else { 0.0 }
}

/// The Physical local medium's mist density with the air's mist added (medium_air_local.rs):
/// `sigma` itself, exactly, with no mist or no strength.
pub fn froxel_mist_sigma(sigma: f32, mist: f32, strength: f32) -> f32 {
    let code = mist_code(mist);
    if code <= 0.0 || !strength.is_finite() || strength <= 0.0 {
        return sigma;
    }
    sigma + FROXEL_MIST_SIGMA * strength * code
}

/// The fog distances as last written here and what they were scaled from, so a frame scales the
/// weather's numbers and never its own (haze.rs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogScaled {
    written: (f32, f32),
    base: (f32, f32),
}

/// `near`, `far` at `visibility` (held to its bounds; far kept above near + 1): exactly as given at 1
/// or for a value not finite.
pub fn scaled_range(near: f32, far: f32, visibility: f32) -> (f32, f32) {
    if visibility == 1.0 || !visibility.is_finite() {
        return (near, far);
    }
    let v = visibility.clamp(VISIBILITY_FLOOR, CLEAR_MOST);
    let n = near * v;
    (n, (far * v).max(n + 1.0))
}

/// The fog's (near, far) to draw this frame from what the uniform holds now (`current`) and what was
/// last written here: when the uniform still holds that, its base is the weather's; otherwise the
/// sky (or anything else) wrote it since, and `current` is the weather's. The memo for the next
/// frame is `None` whenever nothing is scaled.
pub fn follow_range(current: (f32, f32), last: Option<FogScaled>, visibility: f32) -> ((f32, f32), Option<FogScaled>) {
    let base = match last {
        Some(s) if s.written == current => s.base,
        _ => current,
    };
    let out = scaled_range(base.0, base.1, visibility);
    (out, (out != base).then_some(FogScaled { written: out, base }))
}

// ---- Following the weather ----

/// The test aid `NVF_AIR_MOISTURE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aid {
    None,
    Off,
    Full,
    Mist,
}

pub fn parse_aid(value: Option<&str>) -> Aid {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off") => Aid::Off,
        Some("full") => Aid::Full,
        Some("mist") => Aid::Mist,
        _ => Aid::None,
    }
}

/// The state a start or a reset takes under the aid.
pub fn start(aid: Aid) -> AirMoisture {
    match aid {
        Aid::Full => AirMoisture { humidity: 1.0, mist: 0.0, washed: 1.0, visibility: visibility(1.0, 1.0, 0.0) },
        Aid::Mist => AirMoisture { humidity: 1.0, mist: 1.0, washed: 1.0, visibility: visibility(1.0, 1.0, 0.0) },
        Aid::None | Aid::Off => AirMoisture::NEUTRAL,
    }
}

/// The rain at the camera, 0..1: the weather's `rain` (the turn's, rain only) times the local
/// share there (`rain_haze::LocalRain`: the field's share times a storm front's, 0 ahead of an
/// arriving front; 1 where not known), held to 1. A share that is no number counts as 1.
pub fn local_rate(rain: f32, share: f32) -> f32 {
    let share = if share.is_finite() { share.max(0.0) } else { 1.0 };
    unit(unit(rain) * share)
}

/// The state after the ground's `turn` (rain_wet.rs [`Turn`]): neutral off, a start on another
/// world, held indoors, stepped outdoors with `air` (its storm and seconds the turn's own, its
/// rain the turn's at the camera's local `share`, [`local_rate`]).
pub fn apply(m: AirMoisture, turn: Turn, air: Weathering, aid: Aid, share: f32) -> AirMoisture {
    match turn {
        Turn::Off => AirMoisture::NEUTRAL,
        Turn::Reset => start(aid),
        Turn::Hold => m,
        Turn::Step(rain, storm, dt) => m.step(Weathering { rain: local_rate(rain, share), storm, ..air }, dt),
    }
}

/// With Advanced weather off (or the aid's off): the air made neutral once, `cleaned` noting it,
/// and nothing more on later frames (no step, no write: the fog keeps the sky's numbers). Whether
/// it wrote.
pub fn switch_off(air: &mut AirMoisture, cleaned: &mut bool) -> bool {
    if *cleaned {
        return false;
    }
    *cleaned = true;
    if *air != AirMoisture::NEUTRAL {
        *air = AirMoisture::NEUTRAL;
        return true;
    }
    false
}

/// The ground's moisture under the camera (0..1, the larger of film and standing water): the
/// ground's map where it holds the place (rain_ground.rs `RainGround::held_at` at the cover's
/// top there: the cells the rain or a front reached, ahead of an arriving front dry), blended
/// towards the weather-wide `global` stores by the share the map stands for; `global` alone off
/// the map or without it.
pub fn ground_here(global: RainWetness, ground: Option<&crate::rain_ground::RainGround>, cover: Option<&crate::rain_cover::RainCover>, cam: Option<Vec3>) -> f32 {
    let moist = |w: RainWetness| w.film.max(w.water);
    let (Some(g), Some(c), Some(cam)) = (ground, cover, cam.filter(|c| c.is_finite())) else { return unit(moist(global)) };
    let Some(top) = c.height(cam.x, -cam.z) else { return unit(moist(global)) };
    let (held, share) = g.held_at(Vec3::new(cam.x, top, cam.z), Some(top));
    let share = unit(share);
    unit(moist(global) + (moist(held) - moist(global)) * share)
}

static AID: std::sync::LazyLock<Aid> = std::sync::LazyLock::new(|| parse_aid(std::env::var("NVF_AIR_MOISTURE").ok().as_deref()));

pub struct AirMoisturePlugin;

impl Plugin for AirMoisturePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AirMoisture>().add_systems(Update, step_air.after(crate::rain_wet::integrate));
    }
}

/// What [`step_air`] keeps between frames.
#[derive(Default)]
pub(crate) struct AirTrack {
    started: bool,
    /// The values last logged, in tenths.
    told: Option<(i32, i32, i32)>,
    /// Made neutral since Advanced weather (or the aid) went off: nothing more to do.
    cleaned: bool,
}

/// What the air reads of the ground and the rain here: the weather-wide stores, the ground's
/// map, the cover (the map's top under the camera), the rain at the camera (`LocalRain`, as
/// rain_haze.rs `follow_weather` published it last frame: this runs in Update, before it).
type HereParts<'w> = (
    Option<Res<'w, RainWetness>>,
    Option<Res<'w, crate::rain_ground::RainGround>>,
    Option<Res<'w, crate::rain_cover::RainCover>>,
    Option<Res<'w, crate::rain_haze::LocalRain>>,
);

/// Each frame after the ground's stores: the air on the ground's turn (module notes).
pub(crate) fn step_air(
    turn: Option<Res<WetTurn>>,
    (stores, map, cover, local): HereParts<'_>,
    (sky, wind): (Option<Res<SkyState>>, Option<Res<crate::wind_field::WindState>>),
    camera: Query<&GlobalTransform, With<crate::fly::FlyCam>>,
    mut air: ResMut<AirMoisture>,
    mut track: Local<AirTrack>,
) {
    let aid = *AID;
    if !track.started {
        track.started = true;
        if aid != Aid::None {
            info!("test aid NVF_AIR_MOISTURE: {aid:?}");
            if crate::wind_field::advanced() {
                *air = start(aid);
            }
        }
    }
    // Off: made neutral once, then nothing each frame (no step, no write, no log).
    if !crate::wind_field::advanced() || aid == Aid::Off {
        let AirTrack { told, cleaned, .. } = &mut *track;
        *told = None;
        // Written through `ResMut` only when it changes, so the fog sees no change after.
        let mut now = *air;
        if switch_off(&mut now, cleaned) {
            *air = now;
        }
        return;
    }
    track.cleaned = false;
    let turn = turn.map_or(Turn::Hold, |t| t.0);
    // The ground and the rain where the camera is, not the weather-wide ones: ahead of an
    // arriving front no rain and dry ground, behind it the front's own.
    let cam = camera.single().ok().map(GlobalTransform::translation);
    let global = stores.as_deref().copied().unwrap_or(RainWetness::DRY);
    let weathering = Weathering {
        rain: 0.0,
        storm: 0.0,
        wind: wind.as_deref().map_or(0.0, crate::wind_field::WindState::strength),
        sun_elevation: sky.as_deref().map_or(0.0, SkyState::sun_elevation),
        ground: ground_here(global, map.as_deref(), cover.as_deref(), cam),
    };
    let share = crate::rain_impacts::local_share(local.as_deref());
    let next = apply(*air, turn, weathering, aid, share);
    if *air != next {
        *air = next;
    }
    if turn == Turn::Off {
        // The ground's own aid off (`NVF_RAIN_WET=0`): neutral, as with Advanced weather off.
        track.told = None;
        return;
    }
    let tenths = ((next.humidity * 10.0).round() as i32, (next.mist * 10.0).round() as i32, (next.visibility * 100.0).round() as i32 / 5);
    if track.told != Some(tenths) {
        info!("air moisture: humidity {:.2}, mist {:.2}, washed {:.2}, fog distances x{:.2}", next.humidity, next.mist, next.washed, next.visibility);
        track.told = Some(tenths);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: f32 = 60.0;
    const EVENING: f32 = 10.0;
    const NIGHT: f32 = -20.0;

    fn weather(rain: f32, wind: f32, sun: f32, ground: f32) -> Weathering {
        Weathering { rain, storm: 0.0, wind, sun_elevation: sun, ground }
    }

    /// `secs` at `fps` frames a second.
    fn run(mut m: AirMoisture, air: Weathering, secs: f32, fps: f32) -> AirMoisture {
        let frames = (secs * fps).round() as u32;
        for _ in 0..frames {
            m = m.step(air, 1.0 / fps);
        }
        m
    }

    #[test]
    fn neutral_is_neutral_and_off_is_off() {
        assert_eq!(AirMoisture::default(), AirMoisture::NEUTRAL);
        assert_eq!(visibility(0.0, 0.0, 0.0), 1.0);
        assert_eq!(mist_code(0.0), 0.0);
        // Off: neutral whatever the state and the weather; no step.
        let wet = AirMoisture { humidity: 0.9, mist: 0.7, washed: 0.8, visibility: 0.85 };
        assert_eq!(apply(wet, Turn::Off, weather(1.0, 0.0, NIGHT, 1.0), Aid::None, 1.0), AirMoisture::NEUTRAL);
        // The fog's numbers exactly as the sky wrote them, nothing remembered.
        for range in [(0.0, 200_000.0), (510.0, 55_000.0), (1_800.0, 30_000.0), (0.0, 0.0)] {
            assert_eq!(follow_range(range, None, AirMoisture::NEUTRAL.visibility), (range, None));
            assert_eq!(scaled_range(range.0, range.1, 1.0), range);
        }
        // A neutral froxel mist is the medium's own, bit for bit.
        for sigma in [0.0, 2.4e-5, 1.0] {
            assert_eq!(froxel_mist_sigma(sigma, 0.0, 1.0).to_bits(), sigma.to_bits());
            assert_eq!(froxel_mist_sigma(sigma, 1.0, 0.0).to_bits(), sigma.to_bits());
        }
        // Dry still air stays neutral when stepped.
        let still = AirMoisture::NEUTRAL.step(weather(0.0, 0.0, NOON, 0.0), 600.0);
        assert_eq!(still, AirMoisture::NEUTRAL);
    }

    #[test]
    fn humidity_rises_in_rain_lingers_and_falls() {
        let rain = weather(1.0, 0.1, NOON, 1.0);
        let soaked = run(AirMoisture::NEUTRAL, rain, 180.0, 60.0);
        assert!(soaked.humidity > 0.95, "{soaked:?}");
        // Half the rain, a lower goal.
        let drizzle = run(AirMoisture::NEUTRAL, weather(0.3, 0.1, NOON, 1.0), 600.0, 60.0);
        assert!(drizzle.humidity < soaked.humidity && drizzle.humidity > 0.3, "{drizzle:?}");
        // After: lingers for a minute, falls over minutes, monotonically.
        let dry = weather(0.0, 0.1, EVENING, 1.0);
        let mut m = soaked;
        let mut last = m.humidity;
        for minute in 1..=30 {
            m = run(m, dry, 60.0, 30.0);
            assert!(m.humidity < last, "minute {minute}");
            if minute == 1 {
                assert!(m.humidity > 0.75, "lingers: {}", m.humidity);
            }
            last = m.humidity;
        }
        assert!(m.humidity < 0.05, "gone in half an hour: {}", m.humidity);
        // A storm saturates faster.
        let storm = Weathering { storm: 1.0, ..rain };
        assert!(run(AirMoisture::NEUTRAL, storm, 30.0, 60.0).humidity > run(AirMoisture::NEUTRAL, rain, 30.0, 60.0).humidity);
    }

    #[test]
    fn wind_and_sun_dry_faster_night_slower() {
        let wet = AirMoisture { humidity: 1.0, mist: 0.0, washed: 0.0, visibility: 1.0 };
        let after = |wind: f32, sun: f32| wet.step(weather(0.0, wind, sun, 0.0), 300.0).humidity;
        assert!(after(0.8, EVENING) < after(0.0, EVENING), "wind");
        assert!(after(0.0, NOON) < after(0.0, EVENING), "sun");
        assert!(after(0.0, NIGHT) > after(0.0, EVENING), "night");
        assert!(drying(0.0, NIGHT) == NIGHT_DRY && drying(0.0, 90.0) == SUN_DRY);
        assert!((drying(1.0, 90.0) - SUN_DRY * (1.0 + WIND_DRY)).abs() < 1e-6);
    }

    #[test]
    fn mist_forms_only_on_wet_ground_in_humid_calm_air_and_clears() {
        let humid = AirMoisture { humidity: 1.0, mist: 0.0, washed: 0.0, visibility: 1.0 };
        let night = |wind: f32, ground: f32, m: AirMoisture| run(m, weather(0.0, wind, NIGHT, ground), 600.0, 30.0);
        // All three: it forms.
        let misty = night(0.0, 1.0, humid);
        assert!(misty.mist > 0.3, "{misty:?}");
        // Without any one of them: none from none.
        assert_eq!(night(0.0, 0.0, humid).mist, 0.0, "dry ground");
        assert_eq!(night(0.0, 1.0, AirMoisture::NEUTRAL).mist, 0.0, "dry air");
        assert_eq!(night(0.6, 1.0, humid).mist, 0.0, "wind");
        assert_eq!(run(humid, weather(1.0, 0.0, NIGHT, 1.0), 600.0, 30.0).mist, 0.0, "in heavy rain");
        // More at night than at noon.
        let noon = run(humid, weather(0.0, 0.0, NOON, 1.0), 600.0, 30.0);
        assert!(noon.mist < 0.5 * misty.mist, "{} vs {}", noon.mist, misty.mist);
        // It burns off in sun and blows off in wind, faster than it fades on its own.
        let full = AirMoisture { mist: 1.0, ..humid };
        let fade = run(full, weather(0.0, 0.0, NIGHT, 0.0), 120.0, 30.0).mist;
        let burn = run(full, weather(0.0, 0.0, NOON, 0.0), 120.0, 30.0).mist;
        let blow = run(full, weather(0.0, 0.8, NIGHT, 0.0), 120.0, 30.0).mist;
        assert!(burn < fade && blow < fade && fade < 1.0, "fade {fade}, burn {burn}, blow {blow}");
        assert!(run(full, weather(0.0, 0.8, NOON, 0.0), 900.0, 30.0).mist < 0.01, "clears");
        // Mist never goes above 1 nor below 0.
        for drive in [0.0, 0.5, 1.0] {
            assert!(mist_clearing(drive, 0.0, NIGHT) >= 0.0);
        }
    }

    #[test]
    fn the_steps_are_frame_rate_independent() {
        let start = AirMoisture { humidity: 0.2, mist: 0.0, washed: 0.1, visibility: 1.0 };
        for air in [weather(1.0, 0.3, NOON, 1.0), weather(0.0, 0.0, NIGHT, 0.8), weather(0.4, 0.05, EVENING, 0.6)] {
            let at = |fps: f32| run(start, air, 120.0, fps);
            let (a, b, c) = (at(30.0), at(60.0), at(144.0));
            let long = start.step(air, 120.0);
            for (m, tol) in [(a, 2e-3), (b, 2e-3), (long, 2e-2)] {
                // Humidity and washed are exact steps (only rounding differs); the mist reads the
                // humidity's mean over a substep.
                assert!((m.humidity - c.humidity).abs() < 1e-3, "{air:?}: {m:?} vs {c:?}");
                assert!((m.washed - c.washed).abs() < 1e-3, "{air:?}: {m:?} vs {c:?}");
                assert!((m.mist - c.mist).abs() < tol, "{air:?}: {m:?} vs {c:?}");
                assert!((m.visibility - c.visibility).abs() < 2e-3, "{air:?}: {m:?} vs {c:?}");
            }
        }
        // A wait's hours in one step: bounded substeps, settled, finite.
        let waited = start.step(weather(0.0, 0.2, NOON, 0.0), 30.0 * 24.0 * 3_600.0);
        assert!(waited.humidity < 1e-3 && waited.mist < 1e-3 && waited.washed < 1e-3, "{waited:?}");
        // Times and inputs that are not numbers leave finite stores.
        for dt in [f32::NAN, -1.0, 0.0, f32::INFINITY] {
            assert_eq!(start.step(weather(1.0, 0.0, NOON, 1.0), dt).humidity, start.humidity, "{dt}");
        }
        let odd = start.step(Weathering { rain: f32::NAN, storm: f32::INFINITY, wind: -3.0, sun_elevation: f32::NAN, ground: 7.0 }, 5.0);
        assert!([odd.humidity, odd.mist, odd.washed, odd.visibility].iter().all(|v| v.is_finite()), "{odd:?}");
    }

    #[test]
    fn every_effect_is_bounded() {
        for h in 0..=20 {
            for w in 0..=20 {
                for r in [0.0, 0.01, 0.02, 0.5, 1.0] {
                    let v = visibility(h as f32 / 20.0, w as f32 / 20.0, r);
                    assert!((VISIBILITY_FLOOR..=CLEAR_MOST).contains(&v), "{h} {w} {r}: {v}");
                    // In rain never clearer than the weather's own.
                    if r >= RAIN_GATE {
                        assert!(v <= 1.0, "rain {r}: {v}");
                    }
                }
            }
        }
        assert_eq!(visibility(1.0, 0.0, 1.0), VISIBILITY_FLOOR);
        // The drawn distances stay within the floor and the most of the weather's own.
        for (near, far) in [(0.0, 200_000.0), (510.0, 55_000.0), (1_800.0, 30_000.0), (100.0, 100.5)] {
            for v in [0.0, 0.5, VISIBILITY_FLOOR, 0.9, 1.1, CLEAR_MOST, 3.0, f32::NAN] {
                let (n, f) = scaled_range(near, far, v);
                assert!(n >= near * VISIBILITY_FLOOR && n <= near * CLEAR_MOST, "{near} {v}: {n}");
                assert!(f >= far * VISIBILITY_FLOOR && f <= (far * CLEAR_MOST).max(n + 1.0), "{far} {v}: {f}");
                assert!(f > n);
            }
        }
        // The froxel mist adds at most its bound.
        assert!(froxel_mist_sigma(2.4e-5, 9.0, 1.0) <= 2.4e-5 + FROXEL_MIST_SIGMA * 1.0001);
        assert_eq!(mist_code(f32::NAN), 0.0);
        assert_eq!(mist_code(3.0), 1.0);
        assert_eq!(mist_code(MIST_SHOWN * 0.5), 0.0);
    }

    /// A weather with dense fog of its own (a dust storm's 510..55,000, a hazy one's far 30,000)
    /// keeps at least the density it was authored with while it rains, at every humidity and
    /// however washed the air was by an earlier storm.
    #[test]
    fn authored_dense_fog_stays_at_least_as_dense_in_rain() {
        for (near, far, power) in [(510.0, 55_000.0, 1.0), (1_800.0, 30_000.0, 0.6), (0.0, 8_000.0, 0.5)] {
            for rain in [RAIN_GATE, 0.1, 1.0] {
                let mut m = AirMoisture { humidity: 0.0, mist: 0.0, washed: 1.0, visibility: 1.0 };
                for _ in 0..600 {
                    m = m.step(weather(rain, 0.2, NOON, 1.0), 0.5);
                    let (n, f) = scaled_range(near, far, m.visibility);
                    for d in [500.0, 2_000.0, 10_000.0, 40_000.0] {
                        assert!(crate::fog::share(n, f, power, d) >= crate::fog::share(near, far, power, d) - 1e-6, "{near}..{far} rain {rain} at {d}: {m:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_post_storm_clearing_is_temporary() {
        // A storm, then an afternoon of dry, light wind.
        let mut m = run(AirMoisture::NEUTRAL, weather(1.0, 0.3, NOON, 1.0), 600.0, 30.0);
        assert!(m.visibility < 0.85, "in the storm: {}", m.visibility);
        let dry = weather(0.0, 0.2, EVENING, 0.0);
        let mut best = m.visibility;
        let mut best_at = 0;
        for minute in 1..=180 {
            m = run(m, dry, 60.0, 10.0);
            if m.visibility > best {
                best = m.visibility;
                best_at = minute;
            }
        }
        assert!(best > 1.02 && best <= CLEAR_MOST, "clearer than the weather's own after: {best}");
        assert!(best_at > 3, "once the humidity has dropped: minute {best_at}");
        assert!((m.visibility - 1.0).abs() < 0.01, "back to the weather's own: {}", m.visibility);
    }

    #[test]
    fn a_travel_resets_and_indoors_holds() {
        let wet = AirMoisture { humidity: 0.8, mist: 0.6, washed: 0.7, visibility: visibility(0.8, 0.7, 0.0) };
        let air = weather(0.0, 0.0, NIGHT, 1.0);
        assert_eq!(apply(wet, Turn::Reset, air, Aid::None, 1.0), AirMoisture::NEUTRAL);
        assert_eq!(apply(wet, Turn::Hold, air, Aid::None, 1.0), wet);
        assert_eq!(apply(wet, Turn::Reset, air, Aid::Mist, 1.0).mist, 1.0);
        // The turn's own rain and seconds are taken, not the defaults handed in.
        let stepped = apply(AirMoisture::NEUTRAL, Turn::Step(1.0, 0.0, 60.0), air, Aid::None, 1.0);
        assert!(stepped.humidity > 0.5, "{stepped:?}");
        assert_eq!(parse_aid(Some(" OFF ")), Aid::Off);
        assert_eq!(parse_aid(Some("0")), Aid::Off);
        assert_eq!(parse_aid(Some("mist")), Aid::Mist);
        assert_eq!(parse_aid(None), Aid::None);
    }

    /// The fog follows the sky's writes: scaled from what the weather gives, never from its own
    /// last write, and given back exactly when the air is neutral again.
    #[test]
    fn the_fog_is_scaled_from_the_weathers_numbers_only() {
        let weather_fog = (300.0, 90_000.0);
        let (first, memo) = follow_range(weather_fog, None, 0.8);
        assert_eq!(first, (240.0, 72_000.0));
        // The next frame the uniform still holds the write: the same, not compounded.
        let (second, memo2) = follow_range(first, memo, 0.8);
        assert_eq!(second, first);
        assert_eq!(memo2, memo);
        // The sky writes a new weather: scaled from that.
        let (third, memo3) = follow_range((0.0, 50_000.0), memo2, 0.8);
        assert_eq!(third, (0.0, 40_000.0));
        // Neutral again: the weather's own, exactly, and nothing remembered.
        let (back, memo4) = follow_range(third, memo3, 1.0);
        assert_eq!((back, memo4), ((0.0, 50_000.0), None));
    }

    /// Advanced weather off: the air made neutral once, then left alone every frame after (no
    /// write, nothing stepped); on again, the next off cleans once more.
    #[test]
    fn off_cleans_up_once_and_then_does_nothing() {
        let mut air = AirMoisture { humidity: 0.9, mist: 0.7, washed: 0.8, visibility: 0.85 };
        let mut cleaned = false;
        assert!(switch_off(&mut air, &mut cleaned), "the one cleanup");
        assert_eq!(air, AirMoisture::NEUTRAL);
        assert!(cleaned);
        for _ in 0..100 {
            assert!(!switch_off(&mut air, &mut cleaned), "no write after");
        }
        // Already neutral when switched off: noted, nothing written.
        let mut still = AirMoisture::NEUTRAL;
        let mut done = false;
        assert!(!switch_off(&mut still, &mut done) && done);
        // The system takes this path first, before any turn, read or step.
        let source = include_str!("air_moisture.rs").replace("\r\n", "\n");
        let body = &source[source.find("pub(crate) fn step_air(").expect("the system")..];
        let off = body.find("if !crate::wind_field::advanced() || aid == Aid::Off {").expect("the off path");
        let first_read = body.find("turn.map_or(").expect("the turn read");
        assert!(off < first_read && off < body.find("camera.single()").expect("the camera read"));
    }

    /// The rain at the camera: the turn's rain times the local share (a front's 0 ahead of it),
    /// held to 1; an unknown share is 1. Ahead of an arriving front the humidity does not rise.
    #[test]
    fn the_air_takes_the_rain_at_the_camera() {
        assert_eq!(local_rate(0.8, 1.0), 0.8);
        assert_eq!(local_rate(0.8, 0.0), 0.0, "ahead of the front");
        assert_eq!(local_rate(0.5, 64.0), 1.0, "held to the full rain");
        assert_eq!(local_rate(0.5, f32::NAN), 0.5);
        assert_eq!(local_rate(f32::NAN, 2.0), 0.0);
        let air = weather(0.0, 0.0, NOON, 0.0);
        let ahead = apply(AirMoisture::NEUTRAL, Turn::Step(1.0, 0.0, 120.0), air, Aid::None, 0.0);
        assert_eq!(ahead.humidity, 0.0, "{ahead:?}");
        let behind = apply(AirMoisture::NEUTRAL, Turn::Step(0.5, 0.0, 120.0), air, Aid::None, 2.0);
        let full = apply(AirMoisture::NEUTRAL, Turn::Step(1.0, 0.0, 120.0), air, Aid::None, 1.0);
        assert!((behind.humidity - full.humidity).abs() < 1e-6, "behind it the front's full rain");
        // In the rain at the camera the air is never drawn clearer; ahead of the front it may be.
        let washed = AirMoisture { humidity: 0.0, mist: 0.0, washed: 1.0, visibility: 1.0 };
        assert!(apply(washed, Turn::Step(1.0, 0.0, 1.0), air, Aid::None, 1.0).visibility <= 1.0);
        assert!(apply(washed, Turn::Step(1.0, 0.0, 1.0), air, Aid::None, 0.0).visibility > 1.0);
    }

    /// The ground under the camera: the weather-wide stores without the map or the cover, the
    /// map's own where it holds the place (a cell ahead of a front dry while the region is wet).
    #[test]
    fn the_mist_reads_the_ground_under_the_camera() {
        use crate::rain_cover::{Exposure, RainCover, RAYS_PER_FRAME, SQUARES};
        use crate::rain_ground::{Arrival, Probe, RainGround, CELLS};
        let wet = RainWetness { film: 0.9, water: 0.5 };
        assert_eq!(ground_here(wet, None, None, Some(Vec3::ZERO)), 0.9);
        let mut cover = RainCover::default();
        for _ in 0..SQUARES * 2 {
            cover.grid.sample(Vec2::new(10.0, 10.0), RAYS_PER_FRAME, |_| Some(0.0));
        }
        let mut map = RainGround::default();
        // Every cell new and unreached by the front: dry, while the weather-wide stores are wet.
        let open = Probe { exposure: Exposure::new(1.0, 1.0), share: 1.0 };
        map.step_with(Vec2::ZERO, (0.0, 0.0, 0.0), (wet, Vec2::ZERO), CELLS, |_| (open, Arrival { reached: 0.0, ..Arrival::NONE }));
        let cam = Vec3::new(24.0, 120.0, 24.0);
        assert_eq!(ground_here(wet, Some(&map), Some(&cover), Some(cam)), 0.0, "ahead of the front: dry");
        assert_eq!(ground_here(wet, Some(&map), None, Some(cam)), 0.9, "no cover: the stores");
        assert_eq!(ground_here(wet, Some(&map), Some(&cover), None), 0.9, "no camera: the stores");
    }

    #[test]
    fn the_noise_wraps_with_the_wind_displacement() {
        // wind_field.rs PERIOD, which the displacement in the globals wraps at.
        assert!(include_str!("wind_field.rs").contains("const PERIOD: f32 = 262_144.0;"));
        assert_eq!(262_144.0 * MIST_DRIFT_SHARE, MIST_CELL * MIST_LATTICE as f32);
        assert!((MIST_BELOW / MIST_HEIGHT - 3f32.ln()).abs() < 1e-5, "three times below");
        assert_eq!(VISIBILITY_FLOOR, 0.8);
    }
}
