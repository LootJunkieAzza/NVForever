//! Rain in the distance (`graphics.rs` switch `advanced-weather`, on in both looks;
//! docs/design/weather-wind.md §4 "In the distance"). An engineering choice of NVForever's own,
//! not a fact about the original game, and never used to explain a difference from it [design].
//!
//! While rain or snow falls, the drops about the camera (weather_fx.rs, the weather's
//! precipitation model) stop a few thousand units out. Beyond them this draws the rest:
//! grey shafts of falling rain under the clouds, thick where the cover above is dense, thin in
//! the gaps, drifting with the clouds and leaning with the wind.
//!
//! - **Where in the frame** [design]: one full-screen draw in the main pass of the main camera
//!   (only the camera that carries [`RainHaze`]: not the water mirror, the scope or the map),
//!   among the blended draws: after the sky's parts and the terrain's texture layers, before
//!   every other ([`SORT_BIAS`]). So it lies over the clouds and the far land, and under the
//!   drops about the camera, smoke and glass, which keep their contrast. FSR draws that band
//!   into its opaque reference (fsr.rs `reference_sky_and_terrain_layers`), so the haze does not
//!   count as translucent there. It blends over the picture (premultiplied) and reads only the
//!   depth prepass; it does not need the volumetric medium, whose composite comes after.
//! - **The walk** (rain_haze.wesl): the view ray from the camera to what the pixel shows (or
//!   [`FAR_LIMIT`] for the sky), the part of it below the cloud base, from [`NEAR_START`] on,
//!   in [`STEPS`] steps spaced evenly in log distance and shifted per pixel by interleaved
//!   gradient noise (turned each frame when a temporal resolve averages it, still otherwise).
//! - **The cover** above each step is read straight up from where its drops left the cloud:
//!   `source = p.xz − slant × (base − p.y)`, slant = the wind's velocity over the fall speed
//!   ([`RAIN_FALL_SPEED`], [`SNOW_FALL_SPEED`]; at most [`MAX_SLANT`]). Never along the sun.
//!   Read at the source, any pattern hangs from the base and leans downwind to the ground: a
//!   shaft. Two sources: the Cloud shadows image when it exists (`sun_visibility.rs`
//!   `CloudVisibility`: transmittance, 1 − T taken as cover through a soft threshold), and the
//!   rain field ([`Cells`], rain_haze.wesl `rain_cell_field`, the same arithmetic): bands of the
//!   gust field's noise (wind_field.wesl `nvf_wind_band`). Broad storm cells ([`CELL_LARGE`],
//!   about a third of the land under one) whose leading edge is sharp and behind which a lighter
//!   rain trails ([`FRONT_LEAD`], [`TRAIL`]), curtains within them ([`CELL_SMALL`]) and fine
//!   streaks close by ([`CELL_FINE`]), all carried by the clouds that are drawn ([`Carrier`]):
//!   the archetype maps' own shift under the archetype march (waits and fast travel included,
//!   `cloud_archetypes.rs` `archetype_shift`), the cover's drift under the refined march (as
//!   volumetric_clouds.rs places its masses), else the wind's `cloud_phase` times the weather's
//!   fastest cloud layer ([`advance_cells`]). Each frame the cells move by the carrier's step
//!   since the last frame ([`cells_step`]), so a change of carrier never moves them and a wait
//!   moves them with the clouds. Most of the land between cells gets only the [`FLOOR`]: a ray
//!   crosses a few distinct shafts rather than averaging many into one grey. The image is
//!   relative (a uniform overcast is all clear in it), so the field stays beside it at
//!   [`CELL_SHARE_WITH_IMAGE`]; where the image is dense the curtains still shape it
//!   ([`IMAGE_CELLS`], [`coverage`]), so a flat dense image keeps its shafts.
//! - **The density** ([`density`]): the intensity (the weather's, [`sky_fall`]) times the
//!   rain rate ([`rain_rate`]), none nearer than [`NEAR_START`] and full from [`NEAR_FULL`]
//!   (a cross-fade with the streaks' box, rain_streaks.rs `BOX`, whose faces fade from about 600
//!   to 800 units out), fading out below the cloud base over [`BASE_FADE`], dense rain reaching
//!   the base and thin rain starting lower ([`RAGGED`]: a ragged base). Its extinction is scaled
//!   to the weather's fog range ([`extinction`]), and the haze never hides more than [`MOST`] of
//!   what the game's fog hides at the ray's end ([`capped`], eased below that cap rather than
//!   clipped flat, [`soft_cap`], so a shaft and its gap stay apart): far rain stays inside the
//!   weather's own visibility.
//! - **The rain anywhere** ([`RainField::rate_at`]) and **here** ([`LocalRain`]): the same cover
//!   the shader takes ([`coverage`]) at a place's own source, against its mean over the world.
//!   The Cloud shadows image's bytes are on the CPU too (its asset keeps them): a patch of its own
//!   texels about the camera's source ([`CoverPatch`]) is read as the shader reads it, and the
//!   world's mean is worked out again whenever the image changes ([`ImageNorms`]), so no read back
//!   from the GPU and no second march. `rate_at` answers at once; [`LocalRain`] eases it over
//!   [`LOCAL_EASE_SECS`] (a deliberate delay: a shaft takes some seconds to pass), and snaps after a
//!   jump of the cells or the camera ([`JUMP_UNITS`]: a wait, fast travel) and on another world or
//!   a travel outdoors ([`starts_again`]: rain_wet.rs `PlaceTrack`, the wet stores' identity), so
//!   no eased share survives a trip between worldspaces at like coordinates. The impacts read the
//!   published [`LocalRain`] (rain_impacts.rs, ordered after [`follow_weather`]), never an eased
//!   copy of their own.
//! - **A storm front** (storm_front.rs): while a rain weather fades in over a dry one or out to
//!   one, the rain arrives and leaves as a front crossing the land with the wind. Both answers
//!   above take its share ([`RainField::front`], `storm_front::FrontNow::share`, at the place
//!   itself, not its source, so a turn of the wind never moves it): 0 ahead of the front, the
//!   weather's full rain over its rain now behind it. [`LocalRain`] is the eased field's share
//!   times the front's at the camera (the front is soft already and is not eased again). The
//!   haze takes the same share at each step (rain_haze.wesl, storm_front.wesl `nvf_front_share`):
//!   the curtain is seen crossing the land. In steady weather the share is 1 exactly.
//! - **The colour**: the camera's fog colour (`DistanceFog`, as `sky.rs` sets it for either
//!   lighting mode), darker under dense cover ([`DARKEN`]), going back to the fog colour with
//!   distance by the game's fog share (the fog the world shaders drew is not drawn twice), mixed
//!   along the ray in display values where the game's fog blends in them. A lightning flash (`SkyState::flash`)
//!   lights it by the local density ([`FLASH_GAIN`]).
//! - **A thunderstorm** (`WindState::storm`, 0-1; a shower or a dry weather is 0 and draws
//!   exactly as before) [design]: dark moving curtains. The cover's contrast is raised
//!   ([`STORM_EDGE`]), it rains harder everywhere ([`STORM_FLOOR`]) and the dense cells thicken
//!   ([`STORM_DENSE`]) and darken ([`STORM_DARKEN`]); the curtains are carried by the wind's
//!   gusts as well as the clouds ([`STORM_SWEEP`], a cross-fade of the two, so a rising storm
//!   never makes them jump); near the horizon ([`HORIZON_BAND`]) the haze thickens
//!   ([`STORM_HORIZON`]) and may hide a little more of the fog's share ([`STORM_MOST`], never
//!   more than [`MOST_EVER`]); beyond some hundreds of metres the rain closes the view of itself
//!   ([`STORM_REACH`], [`STORM_VEIL`]).
//! - **The cloud base** ([`cloud_base`]): the base the clouds drawn stand on, so the rain's top
//!   follows it: the archetype slab's (its lift and the Cloud height row's raise included), the
//!   refined march's (the cover's plane); else the Cloud shadows image's plane; otherwise
//!   [`PLANE_ABOVE_GROUND`] above the camera's height eased over [`GROUND_EASE_SECS`] (cheap: no
//!   terrain read; a camera on a hill lifts the base with it, slowly).
//! - **Off**: indoors, under water, with the row off (the component is taken off the camera),
//!   while nothing falls; no draw is queued then.
//!
//! Test aid `NVF_RAIN_HAZE`: `0` off, `cover` the cover in false colour (red the image's,
//! green the cells', blue the haze's opacity), `only` the haze alone on black, `log` drawn as
//! usual with a line a second of the rain at each stage (the weather's, the field's at the
//! camera, the eased share, the carrier, the base).

use crate::cloud_shadows::{PLANE_ABOVE_GROUND, REPEAT_UNITS};
use crate::fly::FlyCam;
use crate::sky::SkyState;
use crate::weather_fx::Role;
use bevy::camera::MainPassResolutionOverride;
use bevy::core_pipeline::core_3d::{Transparent3d, TransparentSortingInfo3d, CORE_3D_DEPTH_FORMAT};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::FullscreenShader;
use bevy::ecs::query::ROQueryItem;
use bevy::ecs::system::SystemParamItem;
use bevy::math::DVec2;
use bevy::pbr::DistanceFog;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::camera::TemporalJitter;
use bevy::render::extract_component::{ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_phase::{AddRenderCommand, DrawFunctions, PhaseItemExtraIndex, RenderCommand, RenderCommandResult, SetItemPipeline, TrackedRenderPass, ViewSortedRenderPhases};
use bevy::render::render_resource::binding_types::{sampler, texture_2d, texture_depth_2d, texture_depth_2d_multisampled, uniform_buffer};
use bevy::render::render_resource::{
    AddressMode, BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendState, CachedRenderPipelineId, ColorTargetState,
    ColorWrites, CompareFunction, DepthBiasState, DepthStencilState, Extent3d, FilterMode, FragmentState, PipelineCache, RenderPipelineDescriptor, Sampler,
    SamplerBindingType, SamplerDescriptor, ShaderStages, ShaderType, StencilState, TextureDataOrder, TextureDescriptor, TextureDimension, TextureFormat,
    TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::sync_world::MainEntity;
use bevy::render::texture::GpuImage;
use bevy::render::view::ExtractedView;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};
use fnv_world::sky::{smoothstep, Weather};
use nvf_play::codemod_p2a::fnv_codemod::phase2a::PrecipitationKind;

/// Fall speeds (game units a second) [design: rain about 9 m/s, snow about 1.2 m/s, at the
/// engine's ~70 units a metre, rounded].
pub const RAIN_FALL_SPEED: f32 = 900.0;
pub const SNOW_FALL_SPEED: f32 = 120.0;
/// The most the shafts lean: units across per unit of fall [design: about 50°; a gale with
/// snow would lay it flat].
pub const MAX_SLANT: f32 = 1.2;
/// Distance along the ray (game units) where the haze starts, and where it is full: a
/// cross-fade with the streaks about the camera, whose box (rain_streaks.rs `BOX`, 800 units
/// to each side) fades over its outer 12 % [design]. Nearer than the box's faces, the haze
/// would only veil what the streaks already show; much farther, a ring of no rain at all opens.
pub const NEAR_START: f32 = 600.0;
pub const NEAR_FULL: f32 = 1_800.0;
/// The haze thins out over this many units below the cloud base [design].
pub const BASE_FADE: f32 = 3_000.0;
/// How far the walk goes for the sky (game units) [design].
pub const FAR_LIMIT: f32 = 90_000.0;
/// Optical depth at full density across the weather's fog range ([`extinction`]) [design:
/// raised with the lower [`FLOOR`], so a shaft is thick and the land between thin, rather than
/// all of it half thick].
pub const DENSE_TAU: f32 = 4.0;
/// The fog range [`extinction`] is held to (game units) [design].
pub const FOG_REACH: (f32, f32) = (8_000.0, 90_000.0);
/// The most of the game's fog share at the ray's end the haze may hide [design].
pub const MOST: f32 = 0.85;
/// Below this share of the cap the haze is drawn as it is; above, eased towards the cap
/// ([`soft_cap`]) [design].
#[cfg(test)]
pub const CAP_KNEE: f32 = 0.6;
/// The rain's floor: raining weather always has some haze, even between the cells [design].
pub const FLOOR: f32 = 0.125;
/// How much dense rain darkens the fog colour [design].
pub const DARKEN: f32 = 0.45;
/// A lightning flash's light on the haze, times its density [design].
pub const FLASH_GAIN: f32 = 0.5;
/// With a Cloud shadows image, the rain field's share beside it [design: the image is relative,
/// clear under a uniform overcast, where the field alone has to carry the rain].
pub const CELL_SHARE_WITH_IMAGE: f32 = 0.85;
/// Where the image is dense, how much the curtains still shape it ([`coverage`]) [design].
pub const IMAGE_CELLS: f32 = 0.75;
/// Side of the Cloud shadows image's patch the CPU keeps about the camera's source, texels
/// ([`CoverPatch`]) [design: some 1,900 units each way at the weather layers' repeat, 8,700 at the
/// archetype map's span; the impacts, the wet ground and the gear in hand are all nearer].
pub const PATCH: usize = 33;
/// A frame's step of the cells or of the camera longer than this (game units) is a jump (a wait,
/// fast travel, a teleport): the rain here is not eased across it [design: the fastest clouds
/// move some tens of units a frame].
pub const JUMP_UNITS: f32 = 4_096.0;
/// The test aid's `log`: a line every this many real seconds.
const LOG_SECS: f32 = 1.0;
/// 1 − T of the Cloud shadows image where its cover starts and where it is full [design].
pub const COVER_FROM: f32 = 0.15;
pub const COVER_TO: f32 = 0.6;
/// The share of [`BASE_FADE`] by which thin rain starts lower than dense rain, which reaches
/// the cloud: a ragged base [design].
#[cfg(test)]
pub const RAGGED: f32 = 0.6;
/// Steps along the ray (rain_haze.wesl `STEPS`; twice as many with little dither where no
/// temporal resolve averages it) [design].
#[cfg(test)]
pub const STEPS: u32 = 8;
/// The rain field's lattice spacings (game units; rain_haze.wesl), all dividing the gust
/// field's period [design]: broad cells about 470 m across at the engine's ~70 units a metre,
/// curtains a quarter of that, fine streaks a sixteenth.
pub const CELL_LARGE: f32 = 32_768.0;
pub const CELL_SMALL: f32 = 8_192.0;
pub const CELL_FINE: f32 = 2_048.0;
/// The broad noise (−1..1) where a cell's rain starts and where it is full [design: about a
/// third of the land lies under a cell, a third in its trailing rain or at its edge].
pub const CELL_FROM: f32 = 0.05;
pub const CELL_TO: f32 = 0.3;
/// How far behind a cell (upwind, along the clouds' heading) its trailing rain reaches (game
/// units), and how heavy it is against the cell's: the leading edge stays the cell's own,
/// sharp [design].
pub const FRONT_LEAD: f32 = 12_288.0;
pub const TRAIL: f32 = 0.4;
/// The curtains' noise where they start and are full, and how deep they cut into a cell
/// [design].
pub const CURTAIN_FROM: f32 = -0.3;
pub const CURTAIN_TO: f32 = 0.3;
pub const CURTAIN_DEPTH: f32 = 0.6;
/// How much the fine streaks vary the rain [design].
pub const STREAK_DEPTH: f32 = 0.35;
/// The fine streaks show to this distance along the ray and are gone by the second (game
/// units; rain_haze.wesl), before they are too small on the screen for the steps to hold them
/// still [design].
#[cfg(test)]
pub const FINE_NEAR: f32 = 6_000.0;
#[cfg(test)]
pub const FINE_FAR: f32 = 20_000.0;
/// The rain here ([`LocalRain`]): its range and the time constant it eases with (seconds)
/// [design: a shaft takes some seconds to pass over at the clouds' speed].
pub const LOCAL_RANGE: (f32, f32) = (0.7, 1.6);
pub const LOCAL_EASE_SECS: f32 = 4.0;
/// The gust field's period (wind_field.wesl `NVF_WIND_PERIOD`): the cells' drift is kept
/// within it.
pub const NOISE_PERIOD: f64 = 262_144.0;
/// Without a Cloud shadows image, the camera's height the base stands on is eased over this
/// many seconds [design].
pub const GROUND_EASE_SECS: f32 = 30.0;
/// The draw's place among the blended draws: in the `sort_first` band, after the terrain's
/// layers (at `SORT_FIRST_BIAS` and their distance below it) and before every other.
pub(crate) const SORT_BIAS: f32 = nvf_assets::nif_material::SORT_FIRST_BIAS * 0.6;
/// In a thunderstorm (`WindState::storm`, 0-1; 0 draws exactly as a shower) [design]: the cover's
/// floor cut by this share (thinner gaps), dense cover this much denser, its contrast raised
/// through a smoothstep between [`STORM_EDGE`], [`DARKEN`] raised by [`STORM_DARKEN`], the
/// near-horizontal rays ([`HORIZON_BAND`] of the ray's direction up or down) thickened by
/// [`STORM_HORIZON`], the cap [`MOST`] raised by [`STORM_MOST`] (never past [`MOST_EVER`]), and
/// the small cells carried by the wind as well as the clouds ([`STORM_SWEEP`]). The shader's
/// constants (rain_haze.wesl, checked by a test).
pub const STORM_FLOOR: f32 = 0.3;
pub const STORM_DENSE: f32 = 1.4;
pub const STORM_EDGE: (f32, f32) = (0.25, 0.75);
#[cfg(test)]
pub const STORM_DARKEN: f32 = 0.35;
#[cfg(test)]
pub const STORM_HORIZON: f32 = 0.8;
#[cfg(test)]
pub const HORIZON_BAND: f32 = 0.12;
#[cfg(test)]
pub const STORM_MOST: f32 = 0.07;
#[cfg(test)]
pub const MOST_EVER: f32 = 0.95;
pub const STORM_SWEEP: f32 = 0.7;
/// In a full storm the rain itself closes the view, whatever the weather's own fog leaves open:
/// by [`STORM_REACH`] units it may hide [`STORM_VEIL`] of what lies there, and is as dense as in a
/// fog of that range [design: some hundreds of metres stay in sight].
pub const STORM_REACH: f32 = 16_000.0;
#[cfg(test)]
pub const STORM_VEIL: f32 = 0.8;
/// WTHR DATA classification bits [documented: xEdit; fnv_world::sky::Weather].
const RAINY: u8 = 4;
const SNOW: u8 = 8;

/// What falls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rain,
    Snow,
}

impl Kind {
    pub fn fall_speed(self) -> f32 {
        match self {
            Kind::Rain => RAIN_FALL_SPEED,
            Kind::Snow => SNOW_FALL_SPEED,
        }
    }
}

/// What falls in a weather: rain with the Rainy flag, or classified Rainy with a precipitation
/// model; snow classified Snow with a model; else nothing (a dry overcast, an ash model on a
/// weather classified neither).
pub fn fall_kind(w: &Weather) -> Option<Kind> {
    let model = w.precipitation_model.is_some();
    if w.rainy || (w.classification & RAINY != 0 && model) {
        Some(Kind::Rain)
    } else if w.classification & SNOW != 0 && model {
        Some(Kind::Snow)
    } else {
        None
    }
}

/// How much of a weather's fall shows (0..1) in `role`: the ramp version of weather_fx.rs
/// `fade_share_on`. With a model, an incoming weather rises from its begin byte over the rest of
/// the change and an outgoing one falls to nothing at its end byte; a Rainy flag without a model
/// fades with the weather itself.
pub fn fall_share(w: &Weather, role: Role) -> f32 {
    if fall_kind(w).is_none() {
        return 0.0;
    }
    let held = |p: f32| if p.is_finite() { p.clamp(0.0, 1.0) } else { 1.0 };
    let model = w.precipitation_model.is_some();
    match role {
        Role::Steady => 1.0,
        Role::Incoming(p) if !model => held(p),
        Role::Outgoing(p) if !model => 1.0 - held(p),
        Role::Incoming(p) => {
            let (p, b) = (held(p), f32::from(w.precipitation_fade.0) / 255.0);
            if b >= 1.0 { if p >= 1.0 { 1.0 } else { 0.0 } } else { ((p - b) / (1.0 - b)).clamp(0.0, 1.0) }
        }
        Role::Outgoing(p) => {
            let (p, e) = (held(p), f32::from(w.precipitation_fade.1) / 255.0);
            if e <= 0.0 { 0.0 } else { (1.0 - p / e).clamp(0.0, 1.0) }
        }
    }
}

/// The fall now: its intensity 0..1 and its speed (units a second).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fall {
    pub intensity: f32,
    pub speed: f32,
    pub indoors: bool,
}

/// The fall from the live sky: none indoors; a Code Mods precipitation layer in place of the
/// weather's (as weather_fx.rs takes it: rain or snow with a density full, anything else
/// none); else the two weathers of a change, their shares joined (1 − (1 − a)(1 − b)) and
/// their fall speeds weighted by them.
pub fn sky_fall(sky: &SkyState) -> Fall {
    if sky.interior.is_some() {
        return Fall { indoors: true, ..default() };
    }
    if let Some(spec) = sky.codemod_override.as_deref().and_then(|o| o.precipitation) {
        let kind = match spec.kind {
            PrecipitationKind::Rain if spec.density > 0.0 => Some(Kind::Rain),
            PrecipitationKind::Snow if spec.density > 0.0 => Some(Kind::Snow),
            _ => None,
        };
        return kind.map_or_else(Fall::default, |k| Fall { intensity: 1.0, speed: k.fall_speed(), indoors: false });
    }
    let progress = if sky.fade.is_finite() { sky.fade.clamp(0.0, 1.0) } else { 1.0 };
    // At most two weathers (the incoming and the outgoing): a fixed pair, no allocation; a steady
    // weather's second part is (0, speed), which changes neither the product nor the sums.
    let speed_of = |w: &Weather| fall_kind(w).map_or(RAIN_FALL_SPEED, Kind::fall_speed);
    let parts: [(f32, f32); 2] = match &sky.prev {
        Some(prev) => [(fall_share(&sky.weather, Role::Incoming(progress)), speed_of(&sky.weather)), (fall_share(prev, Role::Outgoing(progress)), speed_of(prev))],
        None => [(fall_share(&sky.weather, Role::Steady), speed_of(&sky.weather)), (0.0, RAIN_FALL_SPEED)],
    };
    let clear: f32 = parts.iter().map(|(s, _)| 1.0 - s).product();
    let weight: f32 = parts.iter().map(|(s, _)| s).sum();
    let speed = if weight > 0.0 { parts.iter().map(|(s, v)| s * v).sum::<f32>() / weight } else { RAIN_FALL_SPEED };
    Fall { intensity: (1.0 - clear).clamp(0.0, 1.0), speed, indoors: false }
}

/// Units across per unit of fall (world x, z): the wind's velocity over the fall speed, at most
/// [`MAX_SLANT`] long.
pub fn slant(velocity: Vec2, fall_speed: f32) -> Vec2 {
    if !velocity.is_finite() || !fall_speed.is_finite() || fall_speed <= 0.0 {
        return Vec2::ZERO;
    }
    (velocity / fall_speed).clamp_length_max(MAX_SLANT)
}

/// Where the drops at `p` left the cloud base at height `base` (world x, z): upwind by the
/// slant times the height still to fall.
pub fn source(p: Vec3, base: f32, slant: Vec2) -> Vec2 {
    Vec2::new(p.x, p.z) - slant * (base - p.y).max(0.0)
}

/// The storm cells' drift moved on: the clouds' phase since last frame (seconds of their
/// clock along the way they went, `WindState::cloud_phase`) times their speed (units per such
/// second), kept within the noise's period. Integrated, so a turn of the wind or a change of
/// speed never makes it jump.
pub fn advance_cells(drift: DVec2, last: Option<DVec2>, now: DVec2, speed: f64) -> DVec2 {
    let Some(last) = last else { return drift };
    let step = (now - last) * speed;
    if !step.is_finite() {
        return drift;
    }
    (drift + step).rem_euclid(DVec2::splat(NOISE_PERIOD))
}

/// What carries the rain's cells this frame: the clouds that are drawn, and where their pattern
/// stands (world units, Bevy x, z, unwrapped) [design].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Carrier {
    /// The archetype march (Physical lighting): its maps' shift (cloud_archetypes.rs
    /// `archetype_shift`), which waits and fast travel move on too.
    Archetype(DVec2),
    /// The refined march: the cover's drift times its repeat, where volumetric_clouds.rs reads
    /// its placement (`xz + drift x repeat`), so its masses stand at minus that.
    Refined(DVec2),
    /// The weather's dome layers (or no clouds traced): the wind's cloud path and the fastest
    /// textured layer's speed ([`advance_cells`]).
    Layers { phase: DVec2, speed: f64 },
}

impl Carrier {
    /// The log line's word.
    fn name(self) -> &'static str {
        match self {
            Carrier::Archetype(_) => "archetype march",
            Carrier::Refined(_) => "refined march",
            Carrier::Layers { .. } => "cloud layers",
        }
    }
}

/// The cells' drift moved on from `last` frame's carrier to `now`'s, and the step's length
/// (world units). The step is the carrier's own move, so the cells keep their place under the
/// clouds drawn; a change of carrier (a march turning on or off, the display mode) moves them
/// not at all, so no shower jumps across the land then.
pub fn move_cells(drift: DVec2, last: Option<Carrier>, now: Carrier) -> (DVec2, f64) {
    match (last, now) {
        (Some(Carrier::Layers { phase: a, .. }), Carrier::Layers { phase: b, speed }) => {
            let step = ((b - a) * speed).length();
            (advance_cells(drift, Some(a), b, speed), if step.is_finite() { step } else { 0.0 })
        }
        (Some(Carrier::Archetype(a)), Carrier::Archetype(b)) | (Some(Carrier::Refined(a)), Carrier::Refined(b)) => {
            let step = b - a;
            if step.is_finite() {
                ((drift + step).rem_euclid(DVec2::splat(NOISE_PERIOD)), step.length())
            } else {
                (drift, 0.0)
            }
        }
        _ => (drift, 0.0),
    }
}

/// The rain's top: the base of the clouds drawn (`drawn`: the archetype slab's, lifted and
/// raised as the march stands it, or the refined march's), else the Cloud shadows image's plane,
/// else [`PLANE_ABOVE_GROUND`] over the eased `ground`.
pub fn cloud_base(drawn: Option<f32>, image: Option<f32>, ground: f32) -> f32 {
    drawn.filter(|b| b.is_finite()).or(image.filter(|b| b.is_finite())).unwrap_or(ground + PLANE_ABOVE_GROUND)
}

/// Whether a frame's step of the cells (`cells`, units) or of the camera (`cam`) is a jump
/// ([`JUMP_UNITS`]): the rain here then takes its new value at once.
pub fn jumped(cells: f64, cam: f32) -> bool {
    cells > f64::from(JUMP_UNITS) || cam > JUMP_UNITS
}

/// The player's place as the wet stores key it (rain_wet.rs `Place`: outdoors, the worldspace,
/// the physics world's travel count).
fn place_of(phys: &nvf_play::phys::PhysState) -> crate::rain_wet::Place {
    crate::rain_wet::Place { outdoors: matches!(phys.space, nvf_play::phys::cells::Space::Exterior), worldspace: phys.worldspace, travel: phys.travel_serial }
}

/// Whether this frame starts the rain here again: a jump of the cells or the camera
/// ([`jumped`]), or another world or a travel outdoors (`track`, rain_wet.rs `PlaceTrack`, the
/// identity the wet stores and the cover reset on), so a travel between worldspaces at like
/// coordinates never carries the old place's eased share over.
pub fn starts_again(cells: f64, cam: f32, track: &mut crate::rain_wet::PlaceTrack, place: Option<crate::rain_wet::Place>) -> bool {
    // The place is always fed to the track, so it sees every travel.
    let travelled = place.is_some_and(|p| track.moved(p));
    travelled || jumped(cells, cam)
}

/// The rain here ([`LocalRain::share`]) after this frame: eased from `prev` towards `target`
/// over `dt`, at once after a jump or a travel (`again`), eased from neutral when nothing was
/// known.
pub fn next_local(prev: Option<f32>, target: f32, dt: f32, again: bool) -> f32 {
    match prev {
        Some(prev) if !again => ease_local_rain(prev, target, dt),
        Some(_) => target.clamp(LOCAL_RANGE.0, LOCAL_RANGE.1),
        None => ease_local_rain(1.0, target, dt),
    }
}

/// The clouds' speed in world units per second of their clock: the fastest layer with a cloud
/// texture other than the transparent placeholder (any layer when all are), times
/// `cloud_shadows.rs`'s repeat.
fn cloud_speed(sky: &SkyState) -> f64 {
    let placeholder = |t: &Option<String>| t.as_deref().is_none_or(|t| t.to_ascii_lowercase().ends_with("alpha.dds"));
    let w = &sky.weather;
    let rate = |i: usize| f64::from(sky.cloud_scroll(w, i)).max(0.0);
    let textured = (0..4).filter(|&i| !placeholder(&w.cloud_textures[i])).map(rate).fold(0.0, f64::max);
    let any = (0..4).map(rate).fold(0.0, f64::max);
    let r = if textured > 0.0 { textured } else { any };
    if r.is_finite() { r * f64::from(REPEAT_UNITS) } else { 0.0 }
}

/// Extinction per unit at full density: [`DENSE_TAU`] across the weather's fog range (its far,
/// held to [`FOG_REACH`]).
pub fn extinction(fog_far: f32) -> f32 {
    let far = if fog_far.is_finite() { fog_far.clamp(FOG_REACH.0, FOG_REACH.1) } else { FOG_REACH.1 };
    DENSE_TAU / far
}

/// The density at distance `s` along the ray and height `y` under a base at `base`, with the
/// cover above 0..1, in a shower ([`storm_density`] at no storm).
#[cfg(test)]
pub fn density(s: f32, y: f32, base: f32, intensity: f32, cover: f32) -> f32 {
    storm_density(s, y, base, intensity, cover, 0.0)
}

/// The extinction in a storm of `storm`: as of a fog reaching no farther than [`STORM_REACH`];
/// [`extinction`] itself at 0.
pub fn storm_extinction(fog_far: f32, storm: f32) -> f32 {
    let own = extinction(fog_far);
    own + (extinction(STORM_REACH).max(own) - own) * if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 }
}

/// The cover in a storm of `storm` (rain_haze.wesl `rain_storm_cover`): its contrast raised.
pub fn storm_cover(cover: f32, storm: f32) -> f32 {
    if storm <= 0.0 {
        return cover;
    }
    cover + (smoothstep(STORM_EDGE.0, STORM_EDGE.1, cover) - cover) * storm.min(1.0)
}

/// How hard it rains under a cover of `cover` (already [`storm_cover`]'s) in a storm of
/// `storm`, against full rain in a shower: the floor between the cells, more everywhere and
/// denser cells in a storm (rain_haze.wesl `rain_density`'s last two factors).
pub fn rain_rate(cover: f32, storm: f32) -> f32 {
    let storm = if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 };
    let low = FLOOR + (STORM_FLOOR - FLOOR) * storm;
    let c = if cover.is_finite() { cover.clamp(0.0, 1.0) } else { 0.0 };
    (low + (1.0 - low) * c) * (1.0 + STORM_DENSE * storm * c)
}

/// The density in a storm of `storm` (rain_haze.wesl `rain_density`, the same arithmetic): the
/// near fade, the ragged base (dense rain reaching the cloud, thin rain starting lower) and
/// [`rain_rate`].
#[cfg(test)]
pub fn storm_density(s: f32, y: f32, base: f32, intensity: f32, cover: f32, storm: f32) -> f32 {
    let near = smoothstep(NEAR_START, NEAR_FULL, s);
    let c = cover.clamp(0.0, 1.0);
    let below = 1.0 - smoothstep(base - BASE_FADE, base - BASE_FADE * RAGGED * (1.0 - c), y);
    intensity * near * below * rain_rate(c, storm)
}

/// The cover the density takes (rain_haze.wesl `rain_coverage`): the rain field alone without
/// an image; with one, the larger of the image's, still shaped by the curtains, and the field's
/// share.
pub fn coverage(image: Option<f32>, cells: f32) -> f32 {
    match image {
        None => cells,
        Some(i) => (i * (1.0 - IMAGE_CELLS + IMAGE_CELLS * cells)).max(CELL_SHARE_WITH_IMAGE * cells),
    }
}

/// WGSL's `mix`, as the specification writes it.
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

/// The rain field's state this frame: what moves it (rain_haze.wesl `rain_cell_field`'s
/// arguments, as the uniform carries them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cells {
    /// The clouds' carried displacement (world x, z), within the noise's period ([`advance_cells`]).
    pub drift: Vec2,
    /// The wind's carried displacement (`WindState::drift`, within the period).
    pub carried: Vec2,
    /// The way the clouds go (unit, world x, z; `WindState::cloud_direction`).
    pub heading: Vec2,
    /// How much of a thunderstorm it is (0-1).
    pub storm: f32,
}

impl Default for Cells {
    fn default() -> Self {
        Cells { drift: Vec2::ZERO, carried: Vec2::ZERO, heading: Vec2::X, storm: 0.0 }
    }
}

impl Cells {
    /// How much it rains at a source (0..1), `fine` the fine streaks' share (rain_haze.wesl
    /// `rain_cell_field`, the same arithmetic in the same order).
    pub fn field(&self, src: Vec2, fine: f32) -> f32 {
        let q = src - self.drift;
        let core = smoothstep(CELL_FROM, CELL_TO, crate::wind_field::band(q, CELL_LARGE, 21));
        let mut broad = core;
        if core < TRAIL {
            let behind = smoothstep(CELL_FROM, CELL_TO, crate::wind_field::band(q + self.heading * FRONT_LEAD, CELL_LARGE, 21));
            broad = core.max(TRAIL * behind);
        }
        let mut curtain = crate::wind_field::band(q, CELL_SMALL, 22);
        let s = if self.storm.is_finite() { self.storm.clamp(0.0, 1.0) } else { 0.0 };
        if s > 0.0 {
            curtain = mix(curtain, crate::wind_field::band(q - self.carried, CELL_SMALL, 22), s * STORM_SWEEP);
        }
        let inner = mix(1.0, smoothstep(CURTAIN_FROM, CURTAIN_TO, curtain), CURTAIN_DEPTH);
        let mut streak = 1.0;
        if fine > 0.0 {
            streak = 1.0 + STREAK_DEPTH * fine * crate::wind_field::band(q, CELL_FINE, 23);
        }
        (broad * inner * streak).clamp(0.0, 1.0)
    }
}

/// The storm levels the rain field's mean is kept at ([`norms`]), 0 to 1 evenly.
const MEAN_LEVELS: usize = 6;

/// The rain field's values over the world (it repeats every noise period, so a grid over one
/// period is the world's): some 4,000 places, off the lattices so they are not all at the
/// noise's knots. Worked out once.
static CELL_SAMPLES: std::sync::LazyLock<Vec<f32>> = std::sync::LazyLock::new(|| {
    let cells = Cells::default();
    let side = 64;
    let step = NOISE_PERIOD as f32 / side as f32;
    (0..side * side).map(|k| cells.field(Vec2::new((k % side) as f32 * step + 123.4, (k / side) as f32 * (step - 3.1) + 567.8), 1.0)).collect()
});

/// At each of [`MEAN_LEVELS`] of the storm: the mean [`rain_rate`] over the world, and what
/// scales the softened share so it too averages 1. The cover is the field's at each of
/// [`CELL_SAMPLES`] joined with `image(k)` ([`coverage`]; `None` without an image).
fn norms(image: impl Fn(usize) -> Option<f32>) -> [(f32, f32); MEAN_LEVELS] {
    let values = &*CELL_SAMPLES;
    let n = values.len() as f32;
    std::array::from_fn(|i| {
        let storm = i as f32 / (MEAN_LEVELS - 1) as f32;
        let rate = |k: usize, v: f32| rain_rate(storm_cover(coverage(image(k), v), storm), storm);
        let mean = values.iter().enumerate().map(|(k, &v)| rate(k, v)).sum::<f32>() / n;
        let soft = values.iter().enumerate().map(|(k, &v)| soften(rate(k, v) / mean)).sum::<f32>() / n;
        (mean, if soft > 0.0 { 1.0 / soft } else { 1.0 })
    })
}

/// [`norms`] of the field alone.
static FIELD_MEAN: std::sync::LazyLock<[(f32, f32); MEAN_LEVELS]> = std::sync::LazyLock::new(|| norms(|_| None));

/// Side of the grid of the image's texels its norms take ([`ImageNorms`]).
const NORM_GRID: usize = 32;

/// The world's mean with a Cloud shadows image ([`norms`]): the image's cover at a grid of its
/// texels paired with the field's samples, worked out again only when those texels change (the
/// image is composed anew for a weather, the archetype map for new weights). The pairing treats
/// the image and the cells as unrelated, as they are [design].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageNorms {
    key: u64,
    table: [(f32, f32); MEAN_LEVELS],
}

impl ImageNorms {
    /// The norms of an R8 image `data` of `size` texels (one byte a texel, rows of `size.x`);
    /// `prev` kept when its grid's texels are the same. `None` without such data.
    pub fn of(data: &[u8], size: UVec2, prev: Option<ImageNorms>) -> Option<ImageNorms> {
        let (w, h) = (size.x as usize, size.y as usize);
        if w == 0 || h == 0 || data.len() < w * h {
            return None;
        }
        let grid: Vec<u8> = (0..NORM_GRID * NORM_GRID).map(|k| data[(k / NORM_GRID) * h / NORM_GRID * w + (k % NORM_GRID) * w / NORM_GRID]).collect();
        // FNV-1a over the grid's bytes and the size.
        let key = grid.iter().chain(&size.x.to_le_bytes()).chain(&size.y.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325_u64, |k, &b| (k ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        if let Some(p) = prev.filter(|p| p.key == key) {
            return Some(p);
        }
        let covers: Vec<f32> = grid.iter().map(|&b| smoothstep(COVER_FROM, COVER_TO, 1.0 - f32::from(b) / 255.0)).collect();
        // A scrambled pairing, so the image's rows do not follow the samples' rows.
        Some(ImageNorms { key, table: norms(|k| Some(covers[(k * 389) % covers.len()])) })
    }

    /// The norms at a storm of `storm`, between their levels.
    pub fn at(&self, storm: f32) -> (f32, f32) {
        level_lerp(&self.table, storm)
    }
}

/// [`FIELD_MEAN`] at a storm of `storm`, between its levels.
fn field_mean(storm: f32) -> (f32, f32) {
    level_lerp(&FIELD_MEAN, storm)
}

/// A table of [`MEAN_LEVELS`] at a storm of `storm`, between its levels.
fn level_lerp(table: &[(f32, f32); MEAN_LEVELS], storm: f32) -> (f32, f32) {
    let storm = if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 };
    let x = storm * (MEAN_LEVELS - 1) as f32;
    let i = (x.floor() as usize).min(MEAN_LEVELS - 2);
    let t = x - i as f32;
    let (a, b) = (table[i], table[i + 1]);
    (mix(a.0, b.0, t), mix(a.1, b.1, t))
}

/// A ratio to the mean eased into [`LOCAL_RANGE`]: itself near 1, flattening towards the ends.
fn soften(r: f32) -> f32 {
    let (lo, hi) = (1.0 - LOCAL_RANGE.0, LOCAL_RANGE.1 - 1.0);
    if r >= 1.0 {
        1.0 + hi * ((r - 1.0) / hi).tanh()
    } else {
        1.0 - lo * ((1.0 - r) / lo).tanh()
    }
}

/// How heavy the rain is at the camera `cam` against the weather's mean ([`LocalRain::share`],
/// before easing): the rain field at the camera's own source (the drops reaching it left the
/// cloud upwind, as the shader's steps do), its [`rain_rate`] over the world's mean, softened
/// into [`LOCAL_RANGE`] and scaled so it averages about 1. Exactly 1 while nothing falls.
/// The field alone ([`RainField::share_at`] takes the Cloud shadows image too, and is what runs).
#[cfg(test)]
pub fn local_rain(cam: Vec3, base: f32, slant: Vec2, cells: &Cells, intensity: f32) -> f32 {
    if !intensity.is_finite() || intensity <= 0.0 || !cam.is_finite() || !base.is_finite() || !slant.is_finite() {
        return 1.0;
    }
    share_of(cells.field(source(cam, base, slant), 1.0), cells.storm, field_mean(cells.storm))
}

/// The share of a cover `cover` (the field's, or [`coverage`]'s) in a storm of `storm` against
/// the world's `(mean, scale)`: its [`rain_rate`] over the mean, softened into [`LOCAL_RANGE`]
/// and scaled. 1 for a cover or a mean that is no number.
fn share_of(cover: f32, storm: f32, (mean, scale): (f32, f32)) -> f32 {
    if !mean.is_finite() || mean <= 0.0 || !cover.is_finite() || !scale.is_finite() {
        return 1.0;
    }
    let r = rain_rate(storm_cover(cover, storm), storm) / mean;
    (soften(r) * scale).clamp(LOCAL_RANGE.0, LOCAL_RANGE.1)
}

/// The Cloud shadows image about the camera's source, as the shader reads it
/// (rain_haze.wesl `rain_cover`: bilinear between its own texels, repeating): the image's own
/// bytes, which its asset keeps on the CPU, so no read back from the GPU. Beyond the patch its
/// nearest edge is taken ([`PATCH`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverPatch {
    texels: [u8; PATCH * PATCH],
    /// The image texel of `texels[0]`, unwrapped.
    origin: IVec2,
    /// The image's size in texels.
    size: UVec2,
    /// World x, z to uv: scale xy, offset zw (the uniform's `cloud_uv`).
    uv: Vec4,
}

impl CoverPatch {
    /// The patch of an R8 image `data` of `size` texels (rows of `size.x`) read at `uv` about the
    /// source `at`; `None` without such data.
    pub fn new(data: &[u8], size: UVec2, uv: Vec4, at: Vec2) -> Option<CoverPatch> {
        let (w, h) = (size.x as usize, size.y as usize);
        if w == 0 || h == 0 || data.len() < w * h || !uv.is_finite() || !at.is_finite() {
            return None;
        }
        let centre = texel_at(size, uv, at);
        if !centre.is_finite() || centre.abs().max_element() > 1.0e9 {
            return None;
        }
        let origin = centre.floor().as_ivec2() - IVec2::splat(PATCH as i32 / 2);
        let mut texels = [0_u8; PATCH * PATCH];
        for (k, t) in texels.iter_mut().enumerate() {
            let x = (origin.x + (k % PATCH) as i32).rem_euclid(size.x as i32) as usize;
            let y = (origin.y + (k / PATCH) as i32).rem_euclid(size.y as i32) as usize;
            *t = data[y * w + x];
        }
        Some(CoverPatch { texels, origin, size, uv })
    }

    /// The image's transmittance at a source, bilinear between its texels.
    pub fn transmittance(&self, src: Vec2) -> f32 {
        let size = self.size.as_vec2();
        let mut local = texel_at(self.size, self.uv, src) - self.origin.as_vec2();
        // The repeat of the image nearest the patch.
        local -= ((local - Vec2::splat(PATCH as f32 * 0.5)) / size).round() * size;
        if !local.is_finite() {
            return 1.0;
        }
        let local = local.clamp(Vec2::ZERO, Vec2::splat((PATCH - 1) as f32));
        let low = local.floor();
        let f = local - low;
        let (x0, y0) = (low.x as usize, low.y as usize);
        let (x1, y1) = ((x0 + 1).min(PATCH - 1), (y0 + 1).min(PATCH - 1));
        let at = |x: usize, y: usize| f32::from(self.texels[y * PATCH + x]) / 255.0;
        mix(mix(at(x0, y0), at(x1, y0), f.x), mix(at(x0, y1), at(x1, y1), f.x), f.y)
    }

    /// The image's cover at a source (rain_haze.wesl `rain_cover`'s x).
    pub fn cover(&self, src: Vec2) -> f32 {
        smoothstep(COVER_FROM, COVER_TO, 1.0 - self.transmittance(src))
    }
}

/// A source's place among an image's texels (centres at whole numbers): `uv x size - 0.5`, the
/// sampler's linear filter's.
fn texel_at(size: UVec2, uv: Vec4, src: Vec2) -> Vec2 {
    (src * Vec2::new(uv.x, uv.y) + Vec2::new(uv.z, uv.w)) * size.as_vec2() - Vec2::splat(0.5)
}

/// [`LocalRain::share`] moved from `prev` towards `target` over `dt` seconds with the time
/// constant [`LOCAL_EASE_SECS`]: the same for one long step as for many short ones.
pub fn ease_local_rain(prev: f32, target: f32, dt: f32) -> f32 {
    if !dt.is_finite() || dt <= 0.0 || !target.is_finite() {
        return prev;
    }
    let k = 1.0 - (-dt / LOCAL_EASE_SECS).exp();
    (prev + (target - prev) * k).clamp(LOCAL_RANGE.0, LOCAL_RANGE.1)
}

/// How heavy the rain is at the camera, for the rain about it (the streaks, the drops, the
/// sound) [design]: `share` against the weather's mean: the field's, in [`LOCAL_RANGE`], eased
/// over [`LOCAL_EASE_SECS`] ([`RainField::field_share_at`] at the camera; at once after a jump,
/// [`JUMP_UNITS`]), times a storm front's share there, not eased (0 ahead of the front, up to
/// `storm_front::SHARE_MOST` behind it while the weather's own rain is still fading in; 1 with
/// none). The product's range: 0 to `storm_front::SHARE_MOST` (64), held there (field 1.6 times
/// front 64 would be 102.4); a consumer wanting a rate takes `(intensity x share).min(1)`. 1
/// exactly with `known` false when there is no data,
/// Advanced weather is off, the camera is indoors or under water, or nothing falls. Kept by
/// [`follow_weather`] each frame; inserted as [`LocalRain::NEUTRAL`] (the derived default has a
/// share of 0: read `known` or take the resource as inserted).
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct LocalRain {
    pub share: f32,
    pub known: bool,
}

/// The rain over the land this frame, for whoever asks about a place other than the camera's (wet
/// ground, impacts, the gear in hand): the one field the distant shafts are drawn from. Kept by
/// [`follow_weather`]; the default has no rain anywhere [design].
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct RainField {
    /// The weather's own intensity, 0..1; 0 indoors, under water, with Advanced weather off.
    pub intensity: f32,
    /// Units a drop moves across (Bevy x, z) per unit it falls ([`slant`]).
    pub slant: Vec2,
    /// The cloud base's height (Bevy y).
    pub base: f32,
    pub cells: Cells,
    /// The Cloud shadows image about the camera's source, while the shader reads one and its
    /// bytes are on the CPU.
    pub image: Option<CoverPatch>,
    /// The world's mean and the softened share's scale at this storm ([`ImageNorms`] with the
    /// image); `None`: the field's alone.
    pub norm: Option<(f32, f32)>,
    /// A storm front crossing the land this frame (storm_front.rs); the default is none (its
    /// share 1 everywhere).
    pub front: crate::storm_front::FrontNow,
}

impl RainField {
    /// How hard it rains at `world` (Bevy): the intensity times [`Self::share_at`], not eased. 0
    /// where nothing falls.
    pub fn rate_at(&self, world: Vec3) -> f32 {
        if self.intensity > 0.0 {
            self.intensity * self.share_at(world)
        } else {
            0.0
        }
    }

    /// The rain at `world` against the weather's intensity now: [`Self::field_share_at`] times a
    /// storm front's share at the place itself (0 ahead of it, the full rain over the rain now
    /// behind it; 1 with none, so in steady weather it is the field's alone and averages about 1).
    /// 1 while nothing falls or at a place that is no number.
    pub fn share_at(&self, world: Vec3) -> f32 {
        let (cover, _) = self.cover_at(world);
        match cover {
            // The field's share (at most LOCAL_RANGE.1) times the front's (at most SHARE_MOST),
            // held to SHARE_MOST together.
            Some(c) => (share_of(c, self.cells.storm, self.norm.unwrap_or_else(|| field_mean(self.cells.storm))) * self.front.share(Vec2::new(world.x, world.z))).min(crate::storm_front::SHARE_MOST),
            None => 1.0,
        }
    }

    /// The rain field's own share at `world` against the weather's mean (in [`LOCAL_RANGE`], about
    /// 1 on average), without the front: the cover the shader takes at the place's own source
    /// ([`coverage`] of the image and the field), against the world's mean. 1 while nothing falls
    /// or at a place that is no number.
    pub fn field_share_at(&self, world: Vec3) -> f32 {
        let (cover, _) = self.cover_at(world);
        match cover {
            Some(c) => share_of(c, self.cells.storm, self.norm.unwrap_or_else(|| field_mean(self.cells.storm))),
            None => 1.0,
        }
    }

    /// The cover at `world`'s source ([`coverage`]) and the image's share of it alone; `None`
    /// while nothing falls or for a place that is no number.
    pub fn cover_at(&self, world: Vec3) -> (Option<f32>, Option<f32>) {
        if self.intensity.is_nan() || self.intensity <= 0.0 || !world.is_finite() || !self.base.is_finite() || !self.slant.is_finite() {
            return (None, None);
        }
        let src = source(world, self.base, self.slant);
        let image = self.image.map(|p| p.cover(src));
        (Some(coverage(image, self.cells.field(src, 1.0))), image)
    }
}

impl LocalRain {
    /// No data: the weather's own rain.
    pub const NEUTRAL: LocalRain = LocalRain { share: 1.0, known: false };
}

/// The game's fog share at distance `d` (fog.rs `share`, times the strength) as the shader has it.
#[cfg(test)]
pub fn fog_share(near: f32, far: f32, power: f32, strength: f32, d: f32) -> f32 {
    let t = ((d - near) / (far - near).max(1.0)).clamp(0.0, 1.0);
    let p = if power > 0.0 { power } else { 1.0 };
    let s = if t > 0.0 { t.powf(p) } else { 0.0 };
    s * strength.clamp(0.0, 1.0)
}

/// The opacity `alpha` held below `cap` (rain_haze.wesl `rain_soft_cap`): itself up to
/// [`CAP_KNEE`] of the cap, then eased towards it and never past it. A hard clip made every
/// ray past the cap the same grey, shaft or gap.
#[cfg(test)]
pub fn soft_cap(alpha: f32, cap: f32) -> f32 {
    if cap <= 0.0 {
        return 0.0;
    }
    let knee = CAP_KNEE * cap;
    if alpha <= knee {
        return alpha;
    }
    let room = cap - knee;
    knee + room * (1.0 - (-(alpha - knee) / room).exp())
}

/// The haze's opacity held below [`MOST`] of the fog share at the ray's end.
#[cfg(test)]
pub fn capped(alpha: f32, fog_at_end: f32) -> f32 {
    soft_cap(alpha, MOST * fog_at_end)
}

/// The test aid `NVF_RAIN_HAZE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aid {
    None,
    Off,
    Cover,
    Only,
    /// Drawn as usual, with a line a second of the rain at each stage.
    Log,
}

pub fn parse_aid(value: Option<&str>) -> Aid {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off") => Aid::Off,
        Some("cover") => Aid::Cover,
        Some("only") => Aid::Only,
        Some("log") => Aid::Log,
        _ => Aid::None,
    }
}

static AID: std::sync::LazyLock<Aid> = std::sync::LazyLock::new(|| parse_aid(std::env::var("NVF_RAIN_HAZE").ok().as_deref()));

/// Distant rain on a camera, kept up to date by [`follow_weather`] (rain_haze.wesl `Rain`, the
/// same fields in the same order). It has no sun field: the cover is never read along the sun.
#[derive(Component, ExtractComponent, Clone, Copy, Default, ShaderType)]
#[extract_app(bevy::render::RenderApp)]
pub struct RainHaze {
    /// xyz: the camera's right in the world; w: the projection's x scale.
    pub view_x: Vec4,
    /// xyz: the camera's up; w: the projection's y scale.
    pub view_y: Vec4,
    /// xyz: the camera's back (+z); w: the near plane.
    pub view_z: Vec4,
    /// xyz: the camera's place; w: the distance beyond which the depth is the sky dome's.
    pub origin: Vec4,
    /// xy: the main pass's origin in the target (pixels); zw: its size, the render size under an
    /// upscaler ([`fit_view`]).
    pub viewport: Vec4,
    /// x: intensity; yz: the slant; w: the cloud base's height.
    pub fall: Vec4,
    /// [`NEAR_START`], [`NEAR_FULL`], [`BASE_FADE`], [`FAR_LIMIT`].
    pub shape: Vec4,
    /// x: [`extinction`], y: [`MOST`], z: [`FLOOR`], w: [`DARKEN`].
    pub air: Vec4,
    /// The game's fog: near, far, power, strength.
    pub fog: Vec4,
    /// rgb: the fog colour (linear); w: 1 to blend in display values.
    pub fog_colour: Vec4,
    /// rgb: the flash times [`FLASH_GAIN`]; w: the dither's turn this frame, or −1 for a fixed one.
    pub flash: Vec4,
    /// The Cloud shadows image's uv scale (xy) and offset (zw).
    pub cloud_uv: Vec4,
    /// x: 1 with an image; y: [`CELL_SHARE_WITH_IMAGE`]; z, w: [`COVER_FROM`], [`COVER_TO`].
    pub cloud: Vec4,
    /// xy: the rain field's drift ([`Cells::drift`]); z: the test aid's view (0, 1 cover, 2
    /// only); w: the clouds' heading, x ([`Cells::heading`]).
    pub cells: Vec4,
    /// x: how much of a thunderstorm it is (`WindState::storm`; 0 draws as a shower); yz: the
    /// wind's carried displacement (`WindState::drift`, within the noise's period); w: the
    /// clouds' heading, z.
    pub storm: Vec4,
    /// A storm front ([`RainField::front`], storm_front.wesl `nvf_front_share`'s `at`): xy its
    /// anchor (world x, z), zw its heading.
    pub front_at: Vec4,
    /// Its edges (units downwind of the anchor), its scale (0: no front) and its core band's gain.
    pub front: Vec4,
    /// Its bend: wavenumber, phase, amplitude; w unused.
    pub front_bend: Vec4,
}

impl RainHaze {
    /// Whether there is anything to draw.
    pub fn draws(&self) -> bool {
        self.fall.x > 0.0 || self.cells.z > 0.5
    }
}

pub struct RainHazePlugin;

impl Plugin for RainHazePlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "rain_haze.wesl");
        // rain_haze.wesl imports the front's share from it.
        crate::storm_front::load_shader(app);
        app.add_plugins((ExtractComponentPlugin::<RainHaze>::default(), UniformComponentPlugin::<RainHaze>::default()))
            .insert_resource(LocalRain::NEUTRAL)
            .init_resource::<RainField>()
            .add_systems(PostUpdate, follow_weather.after(bevy::camera::CameraUpdateSystems).after(bevy::transform::TransformSystems::Propagate));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<RainCloud>()
            .add_render_command::<Transparent3d, DrawRain>()
            .add_systems(ExtractSchedule, extract_cloud)
            .add_systems(RenderStartup, init_pipelines)
            .add_systems(
                Render,
                (
                    fit_view.in_set(RenderSystems::PrepareViews).after(crate::upscaler::prep::prepare),
                    queue_rain.in_set(RenderSystems::Queue),
                    prepare_bind_groups.in_set(RenderSystems::PrepareBindGroups),
                ),
            );
    }
}

/// What [`follow_weather`] keeps between frames.
#[derive(Default)]
pub(crate) struct Follow {
    /// The storm cells' drift (world x, z), within the noise's period.
    drift: DVec2,
    /// What carried the cells last frame ([`move_cells`]).
    carrier: Option<Carrier>,
    /// The camera's place last frame (a jump: [`jumped`]).
    cam: Option<Vec3>,
    /// The camera's height the base stands on without an image, eased.
    ground: Option<f32>,
    /// The rain at the camera ([`LocalRain::share`]), eased; `None` while it is not known.
    local: Option<f32>,
    /// The Cloud shadows image's mean over the world ([`ImageNorms`]).
    norms: Option<ImageNorms>,
    /// Another world or a travel outdoors ([`starts_again`]).
    place: crate::rain_wet::PlaceTrack,
    /// A storm front's latch (storm_front.rs; its one owner).
    front: crate::storm_front::FrontTrack,
    /// What was last logged: the intensity in tenths, the reason it is off.
    told: Option<(i32, &'static str)>,
    aid_told: bool,
    /// Seconds since the test aid's last `log` line.
    log_secs: f32,
}

/// The clouds that are drawn, for the rain's cells and base: the march chosen, the cover, the
/// archetypes' eased state and the Cloud height row.
type DrawnClouds<'w> = (
    Option<Res<'w, crate::cloud_archetypes::CloudMarch>>,
    Option<Res<'w, crate::cloud_shadows::CloudCoverPublished>>,
    Option<Res<'w, crate::cloud_archetypes::CloudAtmosphereState>>,
    Option<Res<'w, crate::cloud_height::CloudHeight>>,
);

/// What carries the cells this frame ([`Carrier`]) and the base of the clouds drawn, if a march
/// draws them; `None` without the wind (the cells then stay).
fn drawn_carrier(sky: &SkyState, wind: Option<&crate::wind_field::WindState>, clouds: &DrawnClouds<'_>, time: &Time) -> (Option<Carrier>, Option<f32>) {
    let (march, cover, atmo, height) = clouds;
    let cover = cover.as_deref().and_then(|p| p.0.as_ref());
    let march = march.as_deref().copied().unwrap_or_default();
    match (march, cover) {
        // As cloud_archetypes.rs `update_cloud_archetype_uniform` places the maps and stands the slab.
        (crate::cloud_archetypes::CloudMarch::Archetype, Some(c)) if nvf_assets::authored::physical_pbr() && !crate::lights::display_clip() => {
            let atmo = atmo.as_deref().filter(|s| s.initialized);
            let phase = atmo.map_or_else(|| crate::cloud_archetypes::live_phase(time, wind), |s| s.cloud_phase);
            let lift = atmo.map_or(0.0, |s| s.total_lift);
            let day_t = crate::cloud_archetypes::sky_cloud_day(sky);
            let (day_uv, _) = crate::cloud_archetypes::day_layout(day_t, crate::cloud_archetypes::cloud_lab().edges.daylayout);
            let shift = crate::cloud_archetypes::archetype_shift(c.drift, phase, day_uv);
            let raise = height.as_deref().map_or(0.0, crate::cloud_height::CloudHeight::raise);
            let base = crate::cloud_archetypes::archetype_plane(c.plane_height, crate::cloud_shadows::plane_above_ground(), lift, raise).plane_height;
            (Some(Carrier::Archetype(shift)), Some(base))
        }
        (crate::cloud_archetypes::CloudMarch::Refined, Some(c)) => {
            let shift = -DVec2::from_array(c.drift) * f64::from(crate::cloud_shadows::REPEAT_UNITS);
            (Some(Carrier::Refined(shift)), Some(c.plane_height))
        }
        _ => (wind.and_then(crate::wind_field::WindState::cloud_phase).map(|phase| Carrier::Layers { phase, speed: cloud_speed(sky) }), None),
    }
}

/// The Cloud shadows image's bytes and size, while it is an R8 image kept on the CPU.
fn image_bytes<'a>(images: Option<&'a Assets<Image>>, cloud: Option<&crate::sun_visibility::CloudVisibility>) -> Option<(&'a [u8], UVec2)> {
    let image = images?.get(&cloud?.image)?;
    if image.texture_descriptor.format != TextureFormat::R8Unorm {
        return None;
    }
    Some((image.data.as_deref()?, image.size()))
}

/// `next` into the resource only when it differs, so its readers see a change only on one.
fn put_local(local: &mut ResMut<LocalRain>, next: LocalRain) {
    if local.share != next.share || local.known != next.known {
        **local = next;
    }
}

/// Each frame: the fall from the sky, the wind's slant, the cover's sources and the camera
/// into the camera's [`RainHaze`], and the rain at the camera into [`LocalRain`]; a log line
/// when it turns on or off and when the intensity changes by a tenth.
#[allow(clippy::type_complexity)]
pub(crate) fn follow_weather(
    (sky, wind, visibility, submerged): (Option<Res<SkyState>>, Option<Res<crate::wind_field::WindState>>, Option<Res<crate::sun_visibility::SunVisibility>>, Option<Res<crate::underwater::CameraSubmerged>>),
    (frame, phys): (Option<Res<bevy::diagnostic::FrameCount>>, Option<Res<nvf_play::phys::PhysState>>),
    (time, clock, images): (Res<Time<Virtual>>, Res<Time>, Option<Res<Assets<Image>>>),
    mut cams: Query<(&GlobalTransform, &Projection, Option<&DistanceFog>, &mut RainHaze), With<FlyCam>>,
    (mut local, mut field): (ResMut<LocalRain>, ResMut<RainField>),
    clouds: DrawnClouds,
    mut state: Local<Follow>,
) {
    // Advanced weather off takes the component off the camera: no camera here, no data.
    let (Some(sky), Ok((gt, proj, fog, mut rain))) = (sky, cams.single_mut()) else {
        state.told = None;
        state.local = None;
        // A change first seen again after this counts its front as passed.
        state.front = crate::storm_front::FrontTrack::default();
        put_local(&mut local, LocalRain::NEUTRAL);
        field.set_if_neq(RainField::default());
        return;
    };
    let Projection::Perspective(p) = proj else {
        state.local = None;
        state.front = crate::storm_front::FrontTrack::default();
        put_local(&mut local, LocalRain::NEUTRAL);
        field.set_if_neq(RainField::default());
        return;
    };
    if !state.aid_told {
        state.aid_told = true;
        if *AID != Aid::None {
            info!("test aid NVF_RAIN_HAZE: distant rain {:?}", *AID);
        }
    }
    let fall = sky_fall(&sky);
    let under = submerged.is_some_and(|s| s.0);
    let off = if *AID == Aid::Off {
        "NVF_RAIN_HAZE=0"
    } else if fall.indoors {
        "indoors"
    } else if under {
        "under water"
    } else if fall.intensity <= 0.0 {
        "nothing falls"
    } else {
        ""
    };
    let intensity = if off.is_empty() { fall.intensity } else { 0.0 };
    let told = ((intensity * 10.0).round() as i32, off);
    if state.told != Some(told) {
        if off.is_empty() {
            info!("distant rain: intensity {intensity:.2}, fall speed {:.0}", fall.speed);
        } else {
            info!("distant rain: off ({off})");
        }
        state.told = Some(told);
    }
    // The clouds drawn move the cells whether or not it rains, so a shower comes in moving.
    let (carrier, drawn_base) = drawn_carrier(&sky, wind.as_deref(), &clouds, &clock);
    let mut cells_moved = 0.0;
    if let Some(now) = carrier {
        (state.drift, cells_moved) = move_cells(state.drift, state.carrier, now);
    }
    state.carrier = carrier;
    let rotation = gt.compute_transform().rotation;
    let cam = gt.translation();
    let cam_moved = state.cam.map_or(0.0, |c| c.distance(cam));
    state.cam = Some(cam);
    // A wait, fast travel, a teleport or another world: the eased values start again from where
    // they are now.
    let jump = starts_again(cells_moved, cam_moved, &mut state.place, phys.as_deref().map(place_of));
    let cloud = visibility.as_deref().and_then(|v| v.cloud.as_ref());
    let dt = time.delta_secs();
    let k = if dt.is_finite() && dt > 0.0 { 1.0 - (-dt / GROUND_EASE_SECS).exp() } else { 0.0 };
    let ground = match state.ground {
        Some(g) if g.is_finite() && !jump => g + (cam.y - g) * k,
        _ => cam.y,
    };
    state.ground = Some(ground);
    let base = cloud_base(drawn_base, cloud.map(|c| c.plane_height), ground);
    let velocity = wind.as_deref().map_or(Vec2::ZERO, crate::wind_field::WindState::velocity);
    let s = slant(velocity, fall.speed);
    // The thunderstorm (0 off Advanced weather or with NVF_WIND_FIELD=0: `WindState::storm`).
    let storm = wind.as_deref().map_or(0.0, crate::wind_field::WindState::storm);
    let carried = wind.as_deref().map_or(Vec2::ZERO, |w| w.drift().rem_euclid(DVec2::splat(NOISE_PERIOD)).as_vec2());
    let py = 1.0 / (p.fov * 0.5).tan().max(1e-4);
    let px = py / p.aspect_ratio.max(1e-3);
    let (air_fog, colour, display) = crate::medium_air_grid::camera_air_fog(fog);
    let flash = Vec3::from_array(sky.flash) * FLASH_GAIN;
    let turn = frame.map_or(0, |f| f.0 % 64) as f32;
    // The aid's views outdoors only (where nothing falls they show the cover alone).
    let view = match *AID {
        Aid::Cover if matches!(off, "" | "nothing falls") => 1.0,
        Aid::Only if matches!(off, "" | "nothing falls") => 2.0,
        _ => 0.0,
    };
    let (uv, has_image) = cloud.map_or((Vec4::ZERO, 0.0), |c| (Vec4::new(c.uv_scale.x, c.uv_scale.y, c.uv_offset.x, c.uv_offset.y), 1.0));
    let heading = wind.as_deref().map_or(Vec2::X, |w| w.cloud_direction().try_normalize().unwrap_or(Vec2::X));
    let cells = Cells { drift: state.drift.as_vec2(), carried, heading, storm };
    // A storm front: latched at its change's start (the camera's place, the wind's heading), seen
    // every frame, rain or not yet, indoors too, so a change's start is never missed; passed after
    // a travel or a jump (storm_front.rs).
    let change = crate::storm_front::change_of(&sky);
    let (latch, made) = state.front.step(change.as_ref(), Vec2::new(cam.x, cam.z), velocity, heading, jump);
    if let (true, Some(l)) = (made, latch) {
        info!(
            "storm front: {} {}, heading ({:.2}, {:.2}), band {:.0} units each side of ({:.0}, {:.0}), {:.0} units a second over {:.0} s",
            if change.is_some_and(|c| c.edge == crate::storm_front::Edge::Lead) { "rain arriving" } else { "rain leaving" },
            if l.passed { "(already passed: seen under way)" } else { "latched" },
            l.heading.x,
            l.heading.y,
            l.half,
            l.anchor.x,
            l.anchor.y,
            l.speed(),
            l.ramp_secs,
        );
    }
    let front = match (latch, change) {
        (Some(l), Some(c)) if !crate::storm_front::switched_off() => crate::storm_front::FrontNow::new(&l, c.edge, c.share, storm),
        _ => crate::storm_front::FrontNow::default(),
    };
    // The rain here: the same cover the shader draws, at the camera's own source. Not with the
    // test aid's off either: it hides the haze, not the weather.
    let raining = !fall.indoors && !under && fall.intensity > 0.0;
    let fielded = raining && wind.is_some() && crate::wind_field::advanced();
    // The haze draws the front the field has, none otherwise.
    let drawn_front = if fielded { front } else { crate::storm_front::FrontNow::default() };
    if fielded {
        let bytes = image_bytes(images.as_deref(), cloud);
        let prev = state.norms;
        state.norms = bytes.and_then(|(data, size)| ImageNorms::of(data, size, prev));
        // `uv` is the image's (zero without one, and then no bytes either).
        let image = bytes.and_then(|(data, size)| CoverPatch::new(data, size, uv, source(cam, base, s)));
        let norm = image.and(state.norms).map(|n| n.at(storm));
        let next = RainField { intensity: fall.intensity, slant: s, base, cells, image, norm, front };
        let target = next.field_share_at(cam);
        // Eased over LOCAL_EASE_SECS (a shaft takes some seconds to pass); at once after a jump.
        // The front's share is soft already and a pure function of the change's progress: taken
        // as it is, not eased again.
        let share = next_local(state.local, target, dt, jump);
        state.local = Some(share);
        let front_here = front.share(Vec2::new(cam.x, cam.z));
        put_local(&mut local, LocalRain { share: (share * front_here).min(crate::storm_front::SHARE_MOST), known: true });
        if *AID == Aid::Log {
            state.log_secs += dt.max(0.0);
            if state.log_secs >= LOG_SECS {
                state.log_secs = 0.0;
                let (cover, image_cover) = next.cover_at(cam);
                info!(
                    "rain at each stage: weather {:.2}, field at the camera {:.2} (share {target:.2}, cover {:.2}, image {}), eased share {share:.2}, storm front {front_here:.2} -> {:.2}; cells carried by the {}, base {base:.0}{}",
                    fall.intensity,
                    next.rate_at(cam),
                    cover.unwrap_or(0.0),
                    image_cover.map_or_else(|| "none".to_string(), |c| format!("{c:.2}")),
                    fall.intensity * share * front_here,
                    carrier.map_or("nothing (no wind)", Carrier::name),
                    if jump { ", a jump" } else { "" },
                );
            }
        }
        field.set_if_neq(next);
    } else {
        state.local = None;
        state.log_secs = 0.0;
        put_local(&mut local, LocalRain::NEUTRAL);
        field.set_if_neq(RainField::default());
    }
    *rain = RainHaze {
        view_x: (rotation * Vec3::X).extend(px),
        view_y: (rotation * Vec3::Y).extend(py),
        view_z: (rotation * Vec3::Z).extend(p.near),
        origin: cam.extend(crate::sky::SKY_DEPTH_FROM),
        // The render world's ([`fit_view`]).
        viewport: Vec4::new(0.0, 0.0, 1.0, 1.0),
        fall: Vec4::new(intensity, s.x, s.y, base),
        shape: Vec4::new(NEAR_START, NEAR_FULL, BASE_FADE, FAR_LIMIT),
        air: Vec4::new(storm_extinction(air_fog.far, storm), MOST, FLOOR, DARKEN),
        fog: Vec4::new(air_fog.near, air_fog.far, air_fog.power, air_fog.strength),
        fog_colour: colour.extend(if display { 1.0 } else { 0.0 }),
        flash: flash.extend(turn),
        cloud_uv: uv,
        cloud: Vec4::new(has_image, CELL_SHARE_WITH_IMAGE, COVER_FROM, COVER_TO),
        cells: Vec4::new(cells.drift.x, cells.drift.y, view, heading.x),
        storm: Vec4::new(storm, carried.x, carried.y, heading.y),
        front_at: drawn_front.at,
        front: drawn_front.edge,
        front_bend: drawn_front.bend,
    };
}

/// The Cloud shadows image the surfaces read, in the render world.
#[derive(Resource, Default)]
struct RainCloud(Option<AssetId<Image>>);

fn extract_cloud(mut cloud: ResMut<RainCloud>, visibility: Extract<Option<Res<crate::sun_visibility::SunVisibility>>>) {
    let id = visibility.as_ref().and_then(|v| v.cloud.as_ref()).map(|c| c.image.id());
    if cloud.0 != id {
        cloud.0 = id;
    }
}

/// The main pass's rectangle into the uniform before it is written (`PrepareResources`): the
/// render size under an upscaler, which only the render world knows. And the dither turns only
/// while a temporal resolve averages it, so while the camera is really jittered: a plain
/// render scale keeps a [`TemporalJitter`] of zero.
fn fit_view(mut views: Query<(&mut RainHaze, &ExtractedView, Option<&TemporalJitter>, Option<&MainPassResolutionOverride>)>) {
    for (mut rain, view, jitter, resolution) in &mut views {
        rain.viewport = view.main_pass_viewport(resolution).as_vec4().max(Vec4::new(0.0, 0.0, 1.0, 1.0));
        if jitter.is_none_or(|j| j.offset == Vec2::ZERO) {
            rain.flash.w = -1.0;
        }
    }
}

#[derive(Resource)]
pub(crate) struct RainPipelines {
    /// The layouts with a single-sampled and a multisampled depth.
    layouts: [BindGroupLayoutDescriptor; 2],
    cloud_sampler: Sampler,
    /// A clear 1 x 1 cloud image, bound while the real one is not on the GPU.
    clear: TextureView,
    base: RenderPipelineDescriptor,
    /// By the target's format and its samples.
    ids: HashMap<(TextureFormat, u32), CachedRenderPipelineId>,
}

/// The draw's bindings for a view this frame; absent while it draws nothing.
#[derive(Component)]
pub(crate) struct RainBind {
    group: BindGroup,
    image: bool,
}

fn init_pipelines(mut commands: Commands, device: Res<RenderDevice>, queue: Res<RenderQueue>, assets: Res<AssetServer>, fullscreen: Res<FullscreenShader>) {
    // rain_haze.wesl's bindings 0-3, in order: uniform, depth, cloud image, its sampler.
    let layout = |multi: bool| {
        let depth = if multi { texture_depth_2d_multisampled() } else { texture_depth_2d() };
        BindGroupLayoutDescriptor::new(
            "rain_haze_layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (uniform_buffer::<RainHaze>(true), depth, texture_2d(TextureSampleType::Float { filterable: true }), sampler(SamplerBindingType::Filtering)),
            ),
        )
    };
    let cloud_sampler = device.create_sampler(&SamplerDescriptor {
        label: Some("rain_haze_cloud_sampler"),
        address_mode_u: AddressMode::Repeat,
        address_mode_v: AddressMode::Repeat,
        address_mode_w: AddressMode::Repeat,
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    let texture = device.create_texture_with_data(
        &queue,
        &TextureDescriptor {
            label: Some("rain_haze_clear_cloud"),
            size: Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        TextureDataOrder::LayerMajor,
        &[255],
    );
    let clear = texture.create_view(&TextureViewDescriptor::default());
    let layouts = [layout(false), layout(true)];
    let base = RenderPipelineDescriptor {
        label: Some("rain_haze_pipeline".into()),
        layout: vec![layouts[0].clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState { shader: assets.load("embedded://nvforever/rain_haze.wesl"), entry_point: Some("rain_haze".into()), ..default() }),
        // The main pass's depth is attached; the draw neither tests nor writes it.
        depth_stencil: Some(DepthStencilState {
            format: CORE_3D_DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(CompareFunction::Always),
            stencil: StencilState::default(),
            bias: DepthBiasState::default(),
        }),
        ..default()
    };
    commands.insert_resource(RainPipelines { layouts, cloud_sampler, clear, base, ids: HashMap::default() });
}

/// One draw for each view it rains in; none otherwise (nothing falls, indoors, under water, the
/// aid off).
fn queue_rain(
    draws: Res<DrawFunctions<Transparent3d>>,
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<RainPipelines>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    views: Query<(Entity, &MainEntity, &ExtractedView, &Msaa, &RainHaze), With<ViewPrepassTextures>>,
) {
    for (entity, main, view, msaa, rain) in &views {
        if !rain.draws() {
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
            // At the camera, so its sort key is the bias alone.
            sorting_info: TransparentSortingInfo3d::Sorted { mesh_center: view.world_from_view.translation(), depth_bias: SORT_BIAS },
            distance: SORT_BIAS,
            pipeline,
            entity: (entity, *main),
            draw_function: draws.read().id::<DrawRain>(),
            batch_range: 0..1,
            extra_index: PhaseItemExtraIndex::None,
            indexed: false,
        });
    }
}

/// Whether a texture format can be bound as the cloud image (filterable float).
fn cloud_format_ok(format: TextureFormat) -> bool {
    matches!(format.sample_type(None, None), Some(TextureSampleType::Float { filterable: true }))
}

fn prepare_bind_groups(
    mut commands: Commands,
    (pipelines, cloud, images): (Res<RainPipelines>, Res<RainCloud>, Res<RenderAssets<GpuImage>>),
    (cache, device, uniforms): (Res<PipelineCache>, Res<RenderDevice>, Res<ComponentUniforms<RainHaze>>),
    views: Query<(Entity, &RainHaze, &Msaa, &ViewPrepassTextures, Has<RainBind>)>,
) {
    for (entity, rain, msaa, prepass, bound) in &views {
        let multi = msaa.samples() > 1;
        // In the frame the multisampling switches, the depth and the view can disagree.
        let depth = prepass.depth_only_view().filter(|_| rain.draws() && crate::ssao::depth_multisampled(prepass) == Some(multi));
        let (Some(depth), Some(uniform)) = (depth, uniforms.uniforms().binding()) else {
            if bound {
                commands.entity(entity).remove::<RainBind>();
            }
            continue;
        };
        let image = cloud.0.and_then(|id| images.get(id)).filter(|g| cloud_format_ok(g.texture_descriptor.format));
        let cloud_view = image.map_or(&pipelines.clear, |g| &g.texture_view);
        let layout = cache.get_bind_group_layout(&pipelines.layouts[usize::from(multi)]);
        let group = device.create_bind_group("rain_haze_bind_group", &layout, &BindGroupEntries::sequential((uniform, depth, cloud_view, &pipelines.cloud_sampler)));
        commands.entity(entity).insert(RainBind { group, image: image.is_some() });
    }
}

type DrawRain = (SetItemPipeline, DrawRainTriangle);

/// The haze over the main pass's rectangle.
struct DrawRainTriangle;

impl RenderCommand<Transparent3d> for DrawRainTriangle {
    type Param = ();
    type ViewQuery = (Option<&'static RainBind>, Option<&'static DynamicUniformIndex<RainHaze>>, Option<&'static RainHaze>);
    type ItemQuery = ();

    fn render<'w>(
        _: &Transparent3d,
        (bind, index, rain): ROQueryItem<'w, '_, Self::ViewQuery>,
        _: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        _: SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let (Some(bind), Some(index), Some(rain)) = (bind, index, rain) else { return RenderCommandResult::Skip };
        pass.set_bind_group(0, &bind.group, &[index.index()]);
        pass.draw(0..3, 0..1);
        if !DRAWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
            info!("distant rain: drawn ({}x{}, cloud image {})", rain.viewport.z, rain.viewport.w, if bind.image { "yes" } else { "no" });
        }
        RenderCommandResult::Success
    }
}

/// It has drawn once in this run (its one-time log line).
static DRAWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
mod tests {
    use super::*;

    fn rain() -> Weather {
        Weather { classification: RAINY, precipitation_model: Some("effects\\rain.nif".into()), precipitation_fade: (52, 128), ..default() }
    }

    #[test]
    fn what_falls_follows_the_flag_the_class_and_the_model() {
        assert_eq!(fall_kind(&rain()), Some(Kind::Rain));
        assert_eq!(fall_kind(&Weather { classification: 2, ..default() }), None, "dry overcast");
        assert_eq!(fall_kind(&Weather { classification: RAINY, ..default() }), None, "classified rainy without a model");
        assert_eq!(fall_kind(&Weather { classification: 1, precipitation_model: Some("effects\\ash.nif".into()), ..default() }), None, "an ash model");
        assert_eq!(fall_kind(&Weather { rainy: true, ..default() }), Some(Kind::Rain), "the Rainy flag without a model");
        assert_eq!(fall_kind(&Weather { classification: SNOW, precipitation_model: Some("snow.nif".into()), ..default() }), Some(Kind::Snow));
        assert!(Kind::Snow.fall_speed() < Kind::Rain.fall_speed());
    }

    #[test]
    fn the_share_ramps_from_the_begin_byte_and_to_the_end_byte() {
        let w = rain();
        let b = 52.0 / 255.0;
        let e = 128.0 / 255.0;
        assert_eq!(fall_share(&w, Role::Steady), 1.0);
        assert_eq!(fall_share(&w, Role::Incoming(b * 0.9)), 0.0, "before the begin byte");
        assert!((fall_share(&w, Role::Incoming(1.0)) - 1.0).abs() < 1e-6);
        let mid = fall_share(&w, Role::Incoming((b + 1.0) / 2.0));
        assert!((mid - 0.5).abs() < 1e-5, "{mid}");
        assert_eq!(fall_share(&w, Role::Outgoing(0.0)), 1.0);
        assert!(fall_share(&w, Role::Outgoing(e * 0.5)) > 0.0);
        assert_eq!(fall_share(&w, Role::Outgoing(e)), 0.0, "gone at the end byte");
        // On wherever fade_share_on says on, off wherever it says off.
        for k in 0..=100 {
            let p = k as f32 / 100.0;
            assert_eq!(fall_share(&w, Role::Outgoing(p)) > 0.0, crate::weather_fx::fade_share_on(w.precipitation_fade, Role::Outgoing(p)), "{p}");
            if fall_share(&w, Role::Incoming(p)) > 0.0 {
                assert!(crate::weather_fx::fade_share_on(w.precipitation_fade, Role::Incoming(p)), "{p}");
            }
        }
        // A Rainy flag without a model fades with the weather.
        let flag = Weather { rainy: true, ..default() };
        assert!((fall_share(&flag, Role::Incoming(0.3)) - 0.3).abs() < 1e-6);
        assert!((fall_share(&flag, Role::Outgoing(0.3)) - 0.7).abs() < 1e-6);
        assert_eq!(fall_share(&Weather::default(), Role::Steady), 0.0);
    }

    #[test]
    fn the_sky_gives_none_indoors_and_blends_a_change() {
        let mut sky = SkyState::default();
        sky.weather = rain();
        sky.fade = 1.0;
        let f = sky_fall(&sky);
        assert_eq!(f.intensity, 1.0);
        assert_eq!(f.speed, RAIN_FALL_SPEED);
        sky.prev = Some(Weather { classification: 1, ..default() });
        sky.fade = 0.1;
        assert_eq!(sky_fall(&sky).intensity, 0.0, "the rain has not reached its begin byte");
        sky.fade = 0.8;
        let mid = sky_fall(&sky).intensity;
        assert!(mid > 0.0 && mid < 1.0, "{mid}");
        sky.prev = None;
        sky.weather = Weather { classification: 2, ..default() };
        assert_eq!(sky_fall(&sky).intensity, 0.0, "dry overcast");
        sky.weather = rain();
        sky.interior = Some(fnv_world::lighting::CellLighting::default());
        let indoors = sky_fall(&sky);
        assert!(indoors.indoors && indoors.intensity == 0.0);
    }

    #[test]
    fn the_slant_follows_the_wind_and_is_capped() {
        assert_eq!(slant(Vec2::new(450.0, 0.0), RAIN_FALL_SPEED), Vec2::new(0.5, 0.0));
        let gale = slant(Vec2::new(0.0, 1700.0), SNOW_FALL_SPEED);
        assert!((gale.length() - MAX_SLANT).abs() < 1e-5 && gale.y > 0.0, "{gale}");
        assert_eq!(slant(Vec2::new(f32::NAN, 0.0), RAIN_FALL_SPEED), Vec2::ZERO);
        assert_eq!(slant(Vec2::X, 0.0), Vec2::ZERO);
    }

    /// The drops of a cloud at the origin land farther downwind the lower they are.
    #[test]
    fn lower_samples_lie_downwind_of_their_cloud() {
        let wind = Vec2::new(600.0, -300.0);
        let s = slant(wind, RAIN_FALL_SPEED);
        let base = 20_000.0;
        let mut last = -1.0;
        for y in [19_000.0, 12_000.0, 5_000.0, 0.0] {
            // The place below the cloud at the origin whose drops came from it.
            let here = s * (base - y);
            let p = Vec3::new(here.x, y, here.y);
            assert!(source(p, base, s).length() < 1e-2, "{y}");
            let downwind = here.dot(wind.normalize());
            assert!(downwind > last, "{y}: {downwind} after {last}");
            last = downwind;
        }
    }

    #[test]
    fn the_cells_move_without_a_jump_when_the_wind_turns() {
        let speed = 0.02 * f64::from(REPEAT_UNITS);
        let mut drift = DVec2::ZERO;
        let mut last = None;
        let mut phase = DVec2::ZERO;
        for k in 0..2000 {
            // The heading turns by 90 degrees over 1000 frames, then holds.
            let a = (k as f64 / 1000.0).min(1.0) * std::f64::consts::FRAC_PI_2;
            phase += DVec2::new(a.cos(), a.sin()) / 60.0;
            let next = advance_cells(drift, last, phase, speed);
            let mut step = next - drift;
            // Wrapped back within the period: count the step the short way round.
            step = step - (step / NOISE_PERIOD).round() * NOISE_PERIOD;
            assert!(step.length() <= speed / 60.0 + 1e-6, "{k}: {step}");
            assert!(next.x >= 0.0 && next.x < NOISE_PERIOD && next.y >= 0.0 && next.y < NOISE_PERIOD);
            drift = next;
            last = Some(phase);
        }
        assert_eq!(advance_cells(DVec2::ONE, None, DVec2::splat(5.0), speed), DVec2::ONE, "the first frame does not move");
    }

    #[test]
    fn the_density_fades_near_the_camera_and_below_the_base() {
        let base = 20_000.0;
        assert_eq!(density(NEAR_START * 0.5, 0.0, base, 1.0, 1.0), 0.0);
        assert_eq!(density(NEAR_FULL, 0.0, base, 1.0, 1.0), 1.0);
        assert!(density((NEAR_START + NEAR_FULL) * 0.5, 0.0, base, 1.0, 1.0) < 1.0);
        assert_eq!(density(10_000.0, base, base, 1.0, 1.0), 0.0, "at the base");
        assert!(density(10_000.0, base - BASE_FADE * 0.5, base, 1.0, 1.0) < 1.0);
        assert_eq!(density(10_000.0, 0.0, base, 1.0, 0.0), FLOOR, "the floor under clear cover");
        assert_eq!(density(10_000.0, 0.0, base, 0.0, 1.0), 0.0, "nothing falls");
        // The ragged base: dense rain reaches higher than thin.
        let high = base - BASE_FADE * 0.3;
        assert!(density(10_000.0, high, base, 1.0, 1.0) / rain_rate(1.0, 0.0) > density(10_000.0, high, base, 1.0, 0.1) / rain_rate(0.1, 0.0));
        // The cap: never more than MOST of the fog share at the ray's end, eased below it.
        let end = fog_share(0.0, 30_000.0, 1.0, 1.0, 15_000.0);
        assert!((end - 0.5).abs() < 1e-6);
        let held = capped(0.9, end);
        assert!(held < MOST * end && held > CAP_KNEE * MOST * end, "{held}");
        assert_eq!(capped(0.1, end), 0.1);
        assert_eq!(capped(0.5, 0.0), 0.0, "no fog, no haze");
        assert!(extinction(1.0e9) < extinction(30_000.0) && extinction(0.0) == DENSE_TAU / FOG_REACH.0);
    }

    /// The streaks' box fades at its faces, about 600 to 800 units out: the haze comes in across
    /// that fade, so neither a doubled band nor a ring without rain opens between them.
    #[test]
    fn the_haze_takes_over_where_the_streaks_fade() {
        let half = crate::rain_streaks::BOX_SIDE * 0.5;
        let fade_from = half * (1.0 - 2.0 * crate::rain_streaks::EDGE_SHARE);
        assert!(NEAR_START <= half && NEAR_START >= fade_from - 100.0, "{NEAR_START} {fade_from} {half}");
        assert!(NEAR_FULL > half && NEAR_FULL < 3.0 * half, "full soon past the box");
        let base = 20_000.0;
        assert!(density(half, 0.0, base, 1.0, 1.0) > 0.0, "some haze at the box's face");
        assert!(density(half, 0.0, base, 1.0, 1.0) < 0.5, "but not yet much");
    }

    /// The cap is never passed, rises with the opacity, leaves thin haze as it is and has no
    /// step at the knee.
    #[test]
    fn the_soft_cap_never_passes_the_cap_and_keeps_order() {
        for cap in [0.0, 0.05, 0.4, 0.85, MOST_EVER] {
            let mut last = 0.0;
            for k in 0..=400 {
                let a = k as f32 / 400.0;
                let h = soft_cap(a, cap);
                assert!(h <= cap + 1e-6, "{a} {cap}: {h}");
                assert!(h >= last - 1e-6, "{a} {cap}: not monotone");
                assert!(h <= a + 1e-6, "{a} {cap}: never more than drawn");
                if a <= CAP_KNEE * cap {
                    assert_eq!(h, a);
                }
                last = h;
            }
            let knee = CAP_KNEE * cap;
            assert!((soft_cap(knee + 1e-4, cap) - knee).abs() < 2e-4, "continuous at the knee");
        }
        // A shaft at twice its gap's opacity, both past the knee: still apart.
        let cap = 0.4;
        assert!(soft_cap(0.6, cap) - soft_cap(0.3, cap) > 0.03);
    }

    /// A transect and parallel rays across the field: shafts and the gaps between them differ
    /// clearly with no image, with a relative image that is flat (a uniform overcast is clear in
    /// it), and even with a flat dense image.
    #[test]
    fn shafts_and_gaps_survive_a_flat_cover() {
        let cells = Cells::default();
        let rate = |image: Option<f32>, p: Vec2| rain_rate(coverage(image, cells.field(p, 0.0)), 0.0);
        for (image, point, ray) in [(None, 3.0, 2.0), (Some(0.0), 3.0, 2.0), (Some(1.0), 2.0, 1.5)] {
            let along: Vec<f32> = (0..400).map(|k| rate(image, Vec2::new(k as f32 * 700.0 - 40_000.0, 1234.0))).collect();
            let (lo, hi) = along.iter().fold((f32::MAX, 0.0_f32), |(lo, hi), &v| (lo.min(v), hi.max(v)));
            assert!(hi / lo > point, "{image:?}: a shaft {hi}, a gap {lo}");
            let taus: Vec<f32> = (0..64)
                .map(|k| {
                    let z = k as f32 * 4096.0 + 77.0;
                    (0..40).map(|n| rate(image, Vec2::new(NEAR_FULL + n as f32 * 500.0 + k as f32 * 977.0, z))).sum::<f32>()
                })
                .collect();
            let (lo, hi) = taus.iter().fold((f32::MAX, 0.0_f32), |(lo, hi), &v| (lo.min(v), hi.max(v)));
            assert!(hi / lo > ray, "{image:?}: rays from {lo} to {hi}");
        }
    }

    /// The field moves only as its displacements do: a small step moves it little, and the
    /// wrap of either displacement at the noise's period changes nothing.
    #[test]
    fn the_rain_field_is_continuous_in_time_and_across_the_wrap() {
        let period = NOISE_PERIOD as f32;
        for storm in [0.0, 1.0] {
            let cells = Cells { drift: Vec2::new(1_000.0, 250_000.0), carried: Vec2::new(30_000.0, 7.0), heading: Vec2::new(0.6, -0.8), storm };
            for k in 0..1_500 {
                let p = Vec2::new(k as f32 * 131.7 - 90_000.0, 60_000.0 - k as f32 * 77.3);
                let here = cells.field(p, 1.0);
                assert!((0.0..=1.0).contains(&here));
                for step in [Vec2::new(4.0, 0.0), Vec2::new(0.0, -4.0), Vec2::new(2.8, 2.8)] {
                    let moved = Cells { drift: cells.drift + step, carried: cells.carried + step, ..cells };
                    assert!((moved.field(p, 1.0) - here).abs() < 0.05, "{p} {step}");
                }
            }
            // Across the wrap: a drift just under the period against the same drift less it.
            for k in 0..300 {
                let p = Vec2::new(k as f32 * 531.7 - 50_000.0, k as f32 * 377.3 + 1_000.0);
                let under = Cells { drift: Vec2::new(period - 1.5, 3.0), carried: Vec2::new(period - 0.5, period - 2.0), ..cells };
                let over = Cells { drift: Vec2::new(-1.5, 3.0), carried: Vec2::new(-0.5, -2.0), ..cells };
                assert!((under.field(p, 1.0) - over.field(p, 1.0)).abs() < 2e-3, "{p}");
            }
        }
        // The drift as advance_cells keeps it: across the wrap, a frame's step is small.
        let speed = 600.0;
        let before = DVec2::new(NOISE_PERIOD - 2.0, 10.0);
        let after = advance_cells(before, Some(DVec2::ZERO), DVec2::new(4.0 / speed, 0.0), speed);
        assert!(after.x < 10.0, "wrapped: {after}");
        let (a, b) = (Cells { drift: before.as_vec2(), ..Cells::default() }, Cells { drift: after.as_vec2(), ..Cells::default() });
        for k in 0..200 {
            let p = Vec2::new(k as f32 * 911.0, k as f32 * -613.0);
            assert!((a.field(p, 1.0) - b.field(p, 1.0)).abs() < 0.05, "{p}");
        }
    }

    /// The rain here stays within its range, averages about the weather's own, and is exactly
    /// the weather's when nothing falls; it eases without overshoot, the same for one long step
    /// as for many short ones.
    #[test]
    fn the_local_rain_keeps_its_bounds_and_is_neutral_without_rain() {
        assert_eq!(LocalRain::NEUTRAL.share, 1.0);
        const { assert!(!LocalRain::NEUTRAL.known) };
        let base = 20_000.0;
        let s = slant(Vec2::new(400.0, -200.0), RAIN_FALL_SPEED);
        for storm in [0.0, 0.3, 1.0] {
            let cells = Cells { drift: Vec2::new(5_000.0, 77_000.0), carried: Vec2::new(123.0, 456.0), heading: Vec2::new(0.0, 1.0), storm };
            let mut sum = 0.0;
            let n = 50 * 50;
            for k in 0..n {
                let cam = Vec3::new((k % 50) as f32 * 3_001.7 - 90_000.0, 1_000.0, (k / 50) as f32 * 2_977.3 + 4_000.0);
                let share = local_rain(cam, base, s, &cells, 1.0);
                assert!((LOCAL_RANGE.0..=LOCAL_RANGE.1).contains(&share), "{cam} {storm}: {share}");
                sum += share;
            }
            let mean = sum / n as f32;
            assert!((mean - 1.0).abs() < 0.1, "{storm}: the mean share {mean}");
            let cam = Vec3::new(10.0, 0.0, -20.0);
            assert_eq!(local_rain(cam, base, s, &cells, 0.0), 1.0, "nothing falls");
            assert_eq!(local_rain(cam, base, s, &cells, f32::NAN), 1.0);
            assert_eq!(local_rain(Vec3::NAN, base, s, &cells, 1.0), 1.0);
        }
        // Easing: towards the target, never past it, held while paused.
        let mut v = 1.0;
        for _ in 0..600 {
            let next = ease_local_rain(v, LOCAL_RANGE.1, 1.0 / 60.0);
            assert!(next >= v && next <= LOCAL_RANGE.1);
            v = next;
        }
        assert!(v > 1.5, "most of the way after ten seconds: {v}");
        assert_eq!(ease_local_rain(0.8, 1.2, 0.0), 0.8, "paused");
        assert_eq!(ease_local_rain(0.8, f32::NAN, 0.1), 0.8);
        let mut short = 0.7;
        for _ in 0..30 {
            short = ease_local_rain(short, 1.2, 0.1);
        }
        assert!((short - ease_local_rain(0.7, 1.2, 3.0)).abs() < 1e-4, "frame-rate independent");
    }

    /// The rain here starts again on another world or a travel outdoors (the wet stores'
    /// identity, rain_wet.rs `PlaceTrack`), not only on a jump of the camera or the cells: a
    /// travel between worldspaces at like coordinates takes the new place's share at once. A
    /// trip indoors and back is no new start of its own (indoors the share is dropped anyway),
    /// and nothing known about the place leaves the jump test alone.
    #[test]
    fn a_travel_starts_the_rain_here_again() {
        use crate::rain_wet::{Place, PlaceTrack};
        let outdoors = |worldspace: u32, travel: u64| Place { outdoors: true, worldspace, travel };
        let mut t = PlaceTrack::default();
        assert!(!starts_again(0.0, 0.0, &mut t, Some(outdoors(0xDA726, 1))), "the first place");
        assert!(!starts_again(0.0, 300.0, &mut t, Some(outdoors(0xDA726, 1))), "walking on");
        assert!(starts_again(0.0, 0.0, &mut t, Some(outdoors(0x0013_B308, 1))), "another worldspace, the camera where it was");
        assert!(starts_again(0.0, 12.0, &mut t, Some(outdoors(0x0013_B308, 2))), "a travel outdoors");
        assert!(!starts_again(0.0, 0.0, &mut t, Some(Place { outdoors: false, worldspace: 0, travel: 3 })), "indoors");
        assert!(!starts_again(0.0, 0.0, &mut t, Some(outdoors(0x0013_B308, 4))), "out again by a door");
        // The jump test stays, with or without the place.
        assert!(starts_again(0.0, JUMP_UNITS + 1.0, &mut t, None));
        assert!(starts_again(f64::from(JUMP_UNITS) + 1.0, 0.0, &mut t, Some(outdoors(0x0013_B308, 4))));
        assert!(!starts_again(0.0, 1.0, &mut t, None));
        // The share: eased from the old place without a new start, the new place's at once with
        // one, eased from neutral when nothing was known.
        let dt = 1.0 / 60.0;
        assert!(next_local(Some(1.55), 0.75, dt, false) > 1.5);
        assert_eq!(next_local(Some(1.55), 0.75, dt, true), 0.75);
        assert_eq!(next_local(Some(1.55), 5.0, dt, true), LOCAL_RANGE.1);
        assert_eq!(next_local(None, 0.75, dt, true), ease_local_rain(1.0, 0.75, dt));
    }

    /// The rain here is the field the shader draws, read where the camera's drops left the
    /// cloud: heavier where the field is denser, and a shaft seen upwind now is what the camera
    /// gets once the clouds have carried it over.
    #[test]
    fn the_local_rain_agrees_with_the_field_the_shader_draws() {
        let base = 18_000.0;
        let s = slant(Vec2::new(-500.0, 300.0), RAIN_FALL_SPEED);
        let cells = Cells { drift: Vec2::new(40_000.0, 9_000.0), carried: Vec2::ZERO, heading: Vec2::new(1.0, 0.0), storm: 0.0 };
        // The camera's own source, as the shader's steps take theirs.
        let cam = Vec3::new(1_234.0, 2_000.0, -5_678.0);
        let src = source(cam, base, s);
        assert_eq!(local_rain(cam, base, s, &cells, 1.0), local_rain(Vec3::new(src.x, base, src.y), base, Vec2::ZERO, &cells, 1.0));
        // Ordered as the field is.
        let mut places: Vec<(f32, f32)> = (0..400)
            .map(|k| {
                let cam = Vec3::new(k as f32 * 997.0 - 200_000.0, 500.0, k as f32 * 433.0);
                (cells.field(source(cam, base, s), 1.0), local_rain(cam, base, s, &cells, 1.0))
            })
            .collect();
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(places.windows(2).all(|w| w[1].1 >= w[0].1 - 1e-5), "heavier where the field is denser");
        assert!(places.last().expect("places").1 > places[0].1 + 0.4, "a shaft against a gap");
        // A shaft upwind now arrives: the clouds carry the field by `d` and the camera reads what
        // lay `d` upwind of it before.
        let d = Vec2::new(9_000.0, 0.0);
        let later = Cells { drift: cells.drift + d, ..cells };
        for k in 0..100 {
            let cam = Vec3::new(k as f32 * 2_311.0 - 100_000.0, 800.0, k as f32 * -1_009.0);
            let upwind = cam - Vec3::new(d.x, 0.0, d.y);
            assert!((local_rain(cam, base, s, &later, 1.0) - local_rain(upwind, base, s, &cells, 1.0)).abs() < 2e-3, "{cam}");
        }
    }

    /// The cells ride on the carrier's own step: by it while the carrier stays, not at all when it
    /// changes, the layers' way exactly as [`advance_cells`]; a step that is no number moves
    /// nothing. Long steps and long camera moves are jumps.
    #[test]
    fn the_cells_ride_on_the_clouds_drawn() {
        let d0 = DVec2::new(1_000.0, 2_000.0);
        let a = Carrier::Archetype(DVec2::new(5.0, -7.0));
        let b = Carrier::Archetype(DVec2::new(65.0, -27.0));
        assert_eq!(move_cells(d0, Some(a), b), (DVec2::new(1_060.0, 1_980.0), DVec2::new(60.0, -20.0).length()));
        let r = |x: f64| Carrier::Refined(DVec2::new(x, 0.0));
        assert_eq!(move_cells(d0, Some(r(10.0)), r(-30.0)).0, DVec2::new(960.0, 2_000.0));
        // Wrapped into the noise's period.
        let wrapped = move_cells(d0, Some(r(0.0)), r(-2_000.0)).0;
        assert!((wrapped.x - (NOISE_PERIOD - 1_000.0)).abs() < 1e-9);
        // A change of carrier, a first frame, a step of no number: no move.
        assert_eq!(move_cells(d0, Some(a), r(9_999.0)), (d0, 0.0));
        assert_eq!(move_cells(d0, None, b), (d0, 0.0));
        assert_eq!(move_cells(d0, Some(a), Carrier::Archetype(DVec2::NAN)), (d0, 0.0));
        let layers = |p: f64| Carrier::Layers { phase: DVec2::new(p, 0.5 * p), speed: 120.0 };
        assert_eq!(move_cells(d0, Some(layers(3.0)), layers(4.5)).0, advance_cells(d0, Some(DVec2::new(3.0, 1.5)), DVec2::new(4.5, 2.25), 120.0));
        assert_eq!(move_cells(d0, Some(layers(1.0)), r(0.0)), (d0, 0.0));
        // Jumps.
        assert!(!jumped(60.0, 30.0) && !jumped(0.0, f32::NAN));
        assert!(jumped(f64::from(JUMP_UNITS) + 1.0, 0.0) && jumped(0.0, JUMP_UNITS + 1.0));
    }

    /// Under the archetype march the cells keep their place under the maps' pattern through
    /// steady drift, a turn of the wind and a wait: what they moved adds up to the maps' shift
    /// (within the noise's period).
    #[test]
    fn the_cells_follow_the_archetype_maps_through_a_wait() {
        let drift = [0.25, -0.5];
        let frames: Vec<[f64; 2]> = (0..200)
            .map(|k| {
                let t = f64::from(k) / 60.0;
                // A turn halfway, then a wait (a jump of the path) at frame 150.
                let p = if k < 100 { [t, 0.2 * t] } else { [100.0 / 60.0, 20.0 / 60.0 + (t - 100.0 / 60.0)] };
                if k >= 150 { [p[0] + 900.0, p[1] - 300.0] } else { p }
            })
            .collect();
        let day = [0.1, 0.3];
        let shift = |p: [f64; 2]| crate::cloud_archetypes::archetype_shift(drift, p, day);
        let mut cells = DVec2::new(17.0, 23.0);
        let mut last = None;
        let mut moved = Vec::new();
        for &p in &frames {
            let now = Carrier::Archetype(shift(p));
            let (next, step) = move_cells(cells, last, now);
            cells = next;
            moved.push(step);
            last = Some(now);
        }
        let want = (DVec2::new(17.0, 23.0) + shift(frames[199]) - shift(frames[0])).rem_euclid(DVec2::splat(NOISE_PERIOD));
        let off = (cells - want).abs();
        let off = off.min(DVec2::splat(NOISE_PERIOD) - off);
        assert!(off.max_element() < 1e-3, "{cells} against {want}");
        assert!(jumped(moved[150], 0.0), "the wait is a jump: {}", moved[150]);
        assert!(moved.iter().enumerate().filter(|&(k, _)| k != 150).all(|(_, &m)| !jumped(m, 0.0)));
    }

    /// The rain's top is the base of the clouds drawn, else the image's plane, else the eased
    /// ground's.
    #[test]
    fn the_rain_top_follows_the_cloud_base() {
        assert_eq!(cloud_base(Some(31_000.0), Some(20_000.0), 500.0), 31_000.0);
        assert_eq!(cloud_base(None, Some(20_000.0), 500.0), 20_000.0);
        assert_eq!(cloud_base(None, None, 500.0), 500.0 + PLANE_ABOVE_GROUND);
        assert_eq!(cloud_base(Some(f32::NAN), None, 0.0), PLANE_ABOVE_GROUND);
        // The Cloud height row's raise lifts the archetype slab's base and with it the rain's top.
        let plane = |raise| crate::cloud_archetypes::archetype_plane(18_000.0, crate::cloud_shadows::plane_above_ground(), 1_500.0, raise).plane_height;
        assert_eq!(cloud_base(Some(plane(6_000.0)), Some(18_000.0), 0.0) - cloud_base(Some(plane(0.0)), Some(18_000.0), 0.0), 6_000.0);
    }

    /// An R8 test image of `w` x `h` texels: a smooth pattern with some hard edges.
    fn test_image(w: u32, h: u32) -> Vec<u8> {
        (0..w * h)
            .map(|k| {
                let (x, y) = ((k % w) as f32, (k / w) as f32);
                let v = 0.5 + 0.35 * (x * 0.21).sin() * (y * 0.13 + 1.0).cos() + if (x as u32 / 7 + y as u32 / 5).is_multiple_of(4) { 0.15 } else { -0.1 };
                (v.clamp(0.0, 1.0) * 255.0).round() as u8
            })
            .collect()
    }

    /// The image as a repeating, linear sampler reads it (texel centres at half texels).
    fn sample_image(data: &[u8], size: UVec2, uv: Vec4, src: Vec2) -> f32 {
        let p = (src * Vec2::new(uv.x, uv.y) + Vec2::new(uv.z, uv.w)) * size.as_vec2() - Vec2::splat(0.5);
        let low = p.floor();
        let f = p - low;
        let at = |x: f32, y: f32| {
            let xi = (x as i64).rem_euclid(i64::from(size.x)) as usize;
            let yi = (y as i64).rem_euclid(i64::from(size.y)) as usize;
            f32::from(data[yi * size.x as usize + xi]) / 255.0
        };
        mix(mix(at(low.x, low.y), at(low.x + 1.0, low.y), f.x), mix(at(low.x, low.y + 1.0), at(low.x + 1.0, low.y + 1.0), f.x), f.y)
    }

    /// The CPU's patch reads the image as the shader's sampler does, across its repeat's edge too;
    /// beyond the patch it holds its edge; no data, no patch.
    #[test]
    fn the_cover_patch_reads_the_image_as_the_shader_does() {
        let size = UVec2::new(64, 48);
        let data = test_image(size.x, size.y);
        let uv = Vec4::new(1.0 / 60_000.0, 1.0 / 60_000.0, 0.93, 0.02);
        for at in [Vec2::new(250.0, -400.0), Vec2::new(-4_000.0, 120_000.0), Vec2::new(3_900.0, -1_150.0)] {
            let patch = CoverPatch::new(&data, size, uv, at).expect("a patch");
            // Within some 15 texels of the centre (a texel is some 940 x 1,250 units here).
            for k in 0..300 {
                let o = Vec2::new((k % 20) as f32 * 1_400.0 - 13_000.0, (k / 20) as f32 * 2_400.0 - 17_000.0);
                let want = sample_image(&data, size, uv, at + o);
                let got = patch.transmittance(at + o);
                assert!((got - want).abs() < 1e-4, "{at} {o}: {got} against {want}");
                assert_eq!(patch.cover(at + o), smoothstep(COVER_FROM, COVER_TO, 1.0 - got));
            }
            // Far beyond: within the image's range and finite.
            let far = patch.transmittance(at + Vec2::splat(5.0e6));
            assert!((0.0..=1.0).contains(&far));
        }
        assert!(CoverPatch::new(&data[..10], size, uv, Vec2::ZERO).is_none());
        assert!(CoverPatch::new(&data, UVec2::ZERO, uv, Vec2::ZERO).is_none());
        assert!(CoverPatch::new(&data, size, Vec4::NAN, Vec2::ZERO).is_none());
    }

    /// With the image the rain anywhere is the shader's cover against the world's mean: within its
    /// range, about 1 on average over the land, heavier under the image's dense cloud; its norms are
    /// kept while the image stays and worked out again when it changes. Without an image it is the
    /// field's alone, as before; dry, it is nothing.
    #[test]
    fn the_rain_field_takes_the_image_and_keeps_its_mean() {
        let size = UVec2::new(64, 64);
        let data = test_image(size.x, size.y);
        let uv = Vec4::new(1.0 / 60_000.0, 1.0 / 60_000.0, 0.25, 0.5);
        let norms = ImageNorms::of(&data, size, None).expect("norms");
        assert_eq!(ImageNorms::of(&data, size, Some(norms)), Some(norms), "kept");
        let mut other = data.clone();
        other.iter_mut().for_each(|b| *b = b.saturating_sub(40));
        assert_ne!(ImageNorms::of(&other, size, Some(norms)).map(|n| n.key), Some(norms.key), "worked out again");
        assert!(ImageNorms::of(&data[..7], size, None).is_none());
        let base = 20_000.0;
        let s = slant(Vec2::new(300.0, 100.0), RAIN_FALL_SPEED);
        for storm in [0.0, 0.5, 1.0] {
            let cells = Cells { drift: Vec2::new(1_000.0, 50_000.0), carried: Vec2::ZERO, heading: Vec2::X, storm };
            let plain = RainField { intensity: 0.8, slant: s, base, cells, image: None, norm: None, front: crate::storm_front::FrontNow::default() };
            let cam = Vec3::new(2_500.0, 300.0, -7_000.0);
            assert_eq!(plain.share_at(cam), local_rain(cam, base, s, &cells, 0.8), "the field alone, as before");
            assert_eq!(plain.rate_at(cam), 0.8 * plain.share_at(cam));
            // Shares over a stretch of land, each place with its own patch as the camera there would.
            let mut sum = 0.0;
            let mut by_cover = Vec::new();
            let n = 40 * 40;
            for k in 0..n {
                // Over more than the noise's period each way, so the mean is the world's.
                let cam = Vec3::new((k % 40) as f32 * 7_919.0 - 150_000.0, 200.0, (k / 40) as f32 * 6_983.0 - 140_000.0);
                let image = CoverPatch::new(&data, size, uv, source(cam, base, s));
                let field = RainField { image, norm: Some(norms.at(storm)), ..plain };
                let share = field.share_at(cam);
                assert!((LOCAL_RANGE.0..=LOCAL_RANGE.1).contains(&share), "{cam} {storm}: {share}");
                sum += share;
                let (cover, img) = field.cover_at(cam);
                let (cover, img) = (cover.expect("raining"), img.expect("an image"));
                assert_eq!(cover, coverage(Some(img), cells.field(source(cam, base, s), 1.0)));
                by_cover.push((cover, share));
            }
            let mean = sum / n as f32;
            assert!((mean - 1.0).abs() < 0.2, "{storm}: the mean share {mean}");
            by_cover.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!(by_cover.windows(2).all(|w| w[1].1 >= w[0].1 - 1e-5), "heavier under denser cover");
        }
        let dry = RainField::default();
        assert_eq!(dry.rate_at(Vec3::ZERO), 0.0);
        assert_eq!(dry.share_at(Vec3::ZERO), 1.0);
        assert_eq!(dry.cover_at(Vec3::ZERO), (None, None));
    }

    /// A storm front multiplies the field's share at the place itself (not its source): none ahead,
    /// the full rain over the rain now behind; without one (steady weather, Advanced weather off:
    /// the default) the share is the field's alone, so its mean over the land is unchanged.
    #[test]
    fn a_storm_front_shapes_the_share_and_steady_weather_keeps_the_mean() {
        use crate::storm_front::{Change, Edge, FrontNow, FrontTrack};
        let base = 20_000.0;
        let s = slant(Vec2::new(300.0, 100.0), RAIN_FALL_SPEED);
        let cells = Cells { drift: Vec2::new(1_000.0, 50_000.0), carried: Vec2::ZERO, heading: Vec2::X, storm: 0.0 };
        let steady = RainField { intensity: 1.0, slant: s, base, cells, image: None, norm: None, front: FrontNow::default() };
        let mut sum = 0.0;
        let n = 50 * 50;
        for k in 0..n {
            let p = Vec3::new((k % 50) as f32 * 3_001.7 - 90_000.0, 500.0, (k / 50) as f32 * 2_977.3 + 4_000.0);
            assert_eq!(steady.share_at(p), steady.field_share_at(p), "no front: the field's alone");
            sum += steady.share_at(p);
        }
        assert!((sum / n as f32 - 1.0).abs() < 0.1, "the steady mean {}", sum / n as f32);
        // Rain arriving, a third of its ramp shown, the front moving along +x from the origin.
        let mut t = FrontTrack::default();
        t.step(None, Vec2::ZERO, Vec2::ZERO, Vec2::X, false);
        let c = Change { key: (1, 2), edge: Edge::Lead, share: 1.0 / 3.0, fade: 0.3, ramp_secs: 100.0 };
        let (l, _) = t.step(Some(&c), Vec2::ZERO, Vec2::new(400.0, 0.0), Vec2::X, false);
        let front = FrontNow::new(&l.expect("latched"), Edge::Lead, c.share, 0.0);
        let arriving = RainField { intensity: c.share, front, ..steady };
        for z in [-20_000.0, 0.0, 15_000.0] {
            for x in [-60_000.0_f32, -20_000.0, 0.0, 20_000.0, 60_000.0] {
                let p = Vec3::new(x, 500.0, z);
                let want = steady.field_share_at(p) * front.share(Vec2::new(x, z));
                assert!((arriving.share_at(p) - want).abs() < 1e-5, "{p}");
                assert_eq!(arriving.field_share_at(p), steady.field_share_at(p));
            }
        }
        // Far upwind it rains the full rain; far downwind not at all.
        let up = Vec3::new(-60_000.0, 500.0, 0.0);
        assert!((arriving.rate_at(up) - steady.field_share_at(up)).abs() < 1e-4, "the full rain behind the front");
        assert_eq!(arriving.rate_at(Vec3::new(60_000.0, 500.0, 0.0)), 0.0, "none ahead of it");
        // A ramp just begun: the front's scale is SHARE_MOST, and with the field's share above 1
        // the product is still held to SHARE_MOST.
        let early = RainField { intensity: 1.0e-6, front: FrontNow::new(&l.expect("latched"), Edge::Lead, 1.0e-6, 0.0), ..steady };
        for x in [-60_000.0_f32, -40_000.0, -20_000.0] {
            for z in [-20_000.0, 0.0, 15_000.0] {
                let s = early.share_at(Vec3::new(x, 500.0, z));
                assert!((0.0..=crate::storm_front::SHARE_MOST).contains(&s), "{x} {z}: {s}");
            }
        }
    }

    /// rain_haze.wesl's rain field (its `cells:` part, compiled alone beside wind_field.wesl) run
    /// on this machine's GPU against [`Cells::field`], at fixed places, storms and streak shares.
    /// Passes with a note where there is no adapter (CI).
    #[test]
    fn the_gpu_has_the_same_rain_field() {
        use bevy::tasks::block_on;
        use wgpu::util::DeviceExt;
        let wesl = include_str!("rain_haze.wesl").replace("\r\n", "\n");
        let from = wesl.find("// cells: begin").expect("the field's start");
        let to = wesl.find("// cells: end").expect("the field's end");
        let part = &wesl[from..to];
        let code = part.lines().filter(|l| !l.trim_start().starts_with("//"));
        assert!(code.clone().all(|l| !l.contains("rain.") && !l.contains("@group")), "the field reads no uniform and no binding");
        assert!(code.clone().any(|l| l.contains("fn rain_cell_field(")), "the field is in the part");
        let instance = wgpu::Instance::default();
        let Ok(adapter) = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
            eprintln!("no GPU adapter: the shader is not compared");
            return;
        };
        let Ok((device, queue)) = block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: adapter.limits(), ..Default::default() })) else {
            eprintln!("no GPU device: the shader is not compared");
            return;
        };
        let cells = Cells { drift: Vec2::new(250_000.0, 12.5), carried: Vec2::new(31_000.0, 200_000.0), heading: Vec2::new(0.6, -0.8), storm: 0.0 };
        // Places (x, z), storm, streak share; on both sides of the origin and the period.
        let places: Vec<[f32; 4]> = (0..256)
            .map(|k| {
                let k = k as f32;
                [k * 1511.0 - 190_000.0, 130_000.0 - k * 977.0, (k % 5.0) / 4.0, (k % 3.0) / 2.0]
            })
            .collect();
        let source = format!(
            "{}\n{}\n@group(0) @binding(0) var<storage, read> places: array<vec4<f32>>;\n@group(0) @binding(1) var<storage, read_write> fields: array<f32>;\n@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3<u32>) {{\n    let p = places[id.x];\n    fields[id.x] = rain_cell_field(p.xy, vec2<f32>({:?}, {:?}), vec2<f32>({:?}, {:?}), vec2<f32>({:?}, {:?}), p.z, p.w);\n}}\n",
            include_str!("wind_field.wesl"),
            part,
            cells.drift.x,
            cells.drift.y,
            cells.carried.x,
            cells.carried.y,
            cells.heading.x,
            cells.heading.y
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
            let cpu = Cells { storm: p[2], ..cells }.field(Vec2::new(p[0], p[1]), p[3]);
            assert!((gpu - cpu).abs() < 2e-3, "{p:?}: the GPU has {gpu}, the CPU {cpu}");
        }
    }

    /// Drawn after the sky and the terrain's layers, before every other blended draw, and in the
    /// bands FSR takes as opaque.
    #[test]
    fn the_haze_sorts_over_the_sky_and_under_the_drops() {
        use nvf_assets::nif_material::{sort_first, sorts_first};
        assert!(sorts_first(SORT_BIAS));
        assert!(!crate::sky::sorts_with_sky(SORT_BIAS) && SORT_BIAS > crate::sky::SKY_SORT_BIAS);
        assert!(SORT_BIAS > sort_first(100.0), "a layer at the camera's feet");
        const { assert!(SORT_BIAS < -FAR_LIMIT * 2.0, "a drop or smoke at any distance comes after") };
    }

    #[test]
    fn the_test_aid_reads() {
        assert_eq!(parse_aid(None), Aid::None);
        assert_eq!(parse_aid(Some("0")), Aid::Off);
        assert_eq!(parse_aid(Some(" Cover ")), Aid::Cover);
        assert_eq!(parse_aid(Some("only")), Aid::Only);
        assert_eq!(parse_aid(Some(" LOG")), Aid::Log);
        assert_eq!(parse_aid(Some("x")), Aid::None);
    }

    /// The uniform's fields, in order, as rain_haze.wesl declares `Rain` (all vec4<f32>, none of
    /// them the sun's), and the constants the CPU side shares with the shader.
    #[test]
    fn the_shader_declares_the_uniform_and_the_constants_as_the_cpu_side_has_them() {
        let source = include_str!("rain_haze.wesl").replace("\r\n", "\n");
        let start = source.find("struct Rain {").expect("struct Rain");
        let end = start + source[start..].find("\n}").expect("the struct's end");
        let fields: Vec<&str> = source[start..end].lines().skip(1).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect();
        let names = ["view_x", "view_y", "view_z", "origin", "viewport", "fall", "shape", "air", "fog", "fog_colour", "flash", "cloud_uv", "cloud", "cells", "storm", "front_at", "front", "front_bend"];
        let expected: Vec<String> = names.iter().map(|n| format!("{n}: vec4<f32>,")).collect();
        assert_eq!(fields, expected);
        assert!(names.iter().all(|n| !n.contains("sun")), "the cover is never read along the sun");
        assert_eq!(RainHaze::min_size().get(), names.len() as u64 * 16);
        assert!(source.contains(&format!("const STEPS: u32 = {STEPS}u;")));
        assert!(source.contains(&format!("const CELL_LARGE: f32 = {CELL_LARGE:.1};")));
        assert!(source.contains(&format!("const CELL_SMALL: f32 = {CELL_SMALL:.1};")));
        assert!(source.contains(&format!("const CELL_FINE: f32 = {CELL_FINE:.1};")));
        assert!(include_str!("wind_field.wesl").contains(&format!("const NVF_WIND_PERIOD: f32 = {NOISE_PERIOD:.1};")));
        for spacing in [CELL_LARGE, CELL_SMALL, CELL_FINE] {
            assert_eq!(NOISE_PERIOD % f64::from(spacing), 0.0, "{spacing}");
        }
        assert!(source.contains("@group(0) @binding(0) var<uniform> rain: Rain;"));
        assert!(source.contains("@if(MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_multisampled_2d;"));
        assert!(source.contains("@if(!MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_2d;"));
        assert!(source.contains("@group(0) @binding(2) var cloud_image: texture_2d<f32>;"));
        assert!(source.contains("@group(0) @binding(3) var cloud_sampler: sampler;"));
        assert!(source.contains("fn rain_haze(in: FullscreenVertexOutput)"), "the entry point the pipeline names");
        for (name, value) in [
            ("STORM_FLOOR", STORM_FLOOR),
            ("STORM_DENSE", STORM_DENSE),
            ("STORM_EDGE_FROM", STORM_EDGE.0),
            ("STORM_EDGE_TO", STORM_EDGE.1),
            ("STORM_DARKEN", STORM_DARKEN),
            ("STORM_HORIZON", STORM_HORIZON),
            ("HORIZON_BAND", HORIZON_BAND),
            ("STORM_MOST", STORM_MOST),
            ("MOST_EVER", MOST_EVER),
            ("STORM_SWEEP", STORM_SWEEP),
            ("STORM_REACH", STORM_REACH),
            ("STORM_VEIL", STORM_VEIL),
            ("CELL_FROM", CELL_FROM),
            ("CELL_TO", CELL_TO),
            ("FRONT_LEAD", FRONT_LEAD),
            ("TRAIL", TRAIL),
            ("CURTAIN_FROM", CURTAIN_FROM),
            ("CURTAIN_TO", CURTAIN_TO),
            ("CURTAIN_DEPTH", CURTAIN_DEPTH),
            ("STREAK_DEPTH", STREAK_DEPTH),
            ("FINE_NEAR", FINE_NEAR),
            ("FINE_FAR", FINE_FAR),
            ("RAGGED", RAGGED),
            ("IMAGE_CELLS", IMAGE_CELLS),
            ("CAP_KNEE", CAP_KNEE),
        ] {
            assert!(source.contains(&format!("const {name}: f32 = {value:?};")), "{name}");
        }
    }

    /// A shower (storm 0) draws exactly as before; a storm raises the contrast between dense and
    /// thin cover, and never lets the haze hide more than MOST_EVER of the fog's share.
    #[test]
    fn a_storm_darkens_and_sharpens_the_curtains_and_a_shower_is_unchanged() {
        let base = 20_000.0;
        for k in 0..=10 {
            let c = k as f32 / 10.0;
            assert_eq!(storm_cover(c, 0.0), c);
            for s in [NEAR_START, 2_500.0, 10_000.0] {
                assert_eq!(storm_density(s, 0.0, base, 0.8, c, 0.0), density(s, 0.0, base, 0.8, c), "{c} {s}");
            }
        }
        // Thin cover thinner, dense cover denser: more contrast.
        let (thin, dense) = (0.15, 0.85);
        let shower = density(10_000.0, 0.0, base, 1.0, dense) / density(10_000.0, 0.0, base, 1.0, thin);
        let storm = storm_density(10_000.0, 0.0, base, 1.0, storm_cover(dense, 1.0), 1.0) / storm_density(10_000.0, 0.0, base, 1.0, storm_cover(thin, 1.0), 1.0);
        assert!(storm > 2.0 * shower, "{storm} {shower}");
        assert!(storm_cover(thin, 1.0) < thin && storm_cover(dense, 1.0) > dense);
        assert!((0.0..=1.0).contains(&storm_cover(0.5, 0.72)));
        // The cap: some of the weather's own visibility is always left.
        const { assert!(MOST + STORM_MOST <= MOST_EVER && MOST_EVER < 1.0) };
        const { assert!(STORM_VEIL < MOST_EVER && STORM_REACH > 3.0 * NEAR_FULL, "the near land stays in sight") };
        for far in [9_000.0, 30_000.0, 80_000.0] {
            assert_eq!(storm_extinction(far, 0.0), extinction(far));
            assert!(storm_extinction(far, 1.0) >= extinction(far));
        }
        const { assert!(DARKEN + STORM_DARKEN < 1.0, "never black") };
    }

    /// rain_haze.wesl composed as Bevy composes it (its wind_field.wesl import resolved, either
    /// depth) validates with naga and binds what the layout has.
    #[test]
    fn the_shader_composes_and_validates_with_either_depth() {
        use crate::mesh_blend_shader_tests::{compose, vendored_modules};
        use bevy::shader::ShaderDefVal;
        let mut modules = vendored_modules();
        for (name, source) in [
            ("nvforever/rain_haze", include_str!("rain_haze.wesl")),
            ("nvforever/wind_field", include_str!("wind_field.wesl")),
            ("nvforever/storm_front", include_str!("storm_front.wesl")),
        ] {
            modules.push((format!("embedded://{name}.wesl"), source.into()));
        }
        for multi in [false, true] {
            let defs = vec![ShaderDefVal::Bool("MULTISAMPLED".into(), multi)];
            let source = compose(&modules, "embedded://nvforever/rain_haze.wesl", &defs);
            let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("multi={multi}: {}", e.emit_to_string(&source)));
            assert!(module.entry_points.iter().any(|e| e.name == "rain_haze"), "multi={multi}");
            let bound: std::collections::BTreeSet<_> = module.global_variables.iter().filter_map(|(_, v)| v.binding.as_ref().map(|b| (b.group, b.binding))).collect();
            assert_eq!(bound, [(0, 0), (0, 1), (0, 2), (0, 3)].into(), "multi={multi}");
        }
    }
}
