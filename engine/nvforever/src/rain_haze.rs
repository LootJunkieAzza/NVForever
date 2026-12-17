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
//!   Two sources: the Cloud shadows image when it exists (`sun_visibility.rs`
//!   `CloudVisibility`: transmittance, 1 − T taken as cover through a soft threshold), and
//!   storm cells: two bands of the gust field's noise (wind_field.wesl `nvf_wind_band`) at
//!   [`CELL_LARGE`] and [`CELL_SMALL`], carried by the clouds' drift (the wind's
//!   `cloud_phase` times the weather's fastest cloud layer, as `cloud_shadows.rs` moves its
//!   image, [`advance_cells`]). The image is relative (a uniform overcast is all clear in it), so
//!   the cells stay beside it at [`CELL_SHARE_WITH_IMAGE`], and a [`FLOOR`] keeps some haze in
//!   any raining weather.
//! - **The density** ([`density`]): the intensity (the weather's, [`sky_fall`]) times the
//!   cover, none nearer than [`NEAR_START`] and full from [`NEAR_FULL`], fading out over
//!   [`BASE_FADE`] below the cloud base. Its extinction is scaled to the weather's fog range
//!   ([`extinction`]), and the haze never hides more than [`MOST`] of what the game's fog hides
//!   at the ray's end ([`capped`]): far rain stays inside the weather's own visibility.
//! - **The colour**: the camera's fog colour (`DistanceFog`, as `sky.rs` sets it for either
//!   lighting mode), darker under dense cover ([`DARKEN`]), going back to the fog colour with
//!   distance by the game's fog share (the fog the world shaders drew is not drawn twice), mixed
//!   along the ray in display values where the game's fog blends in them. A lightning flash (`SkyState::flash`)
//!   lights it by the local density ([`FLASH_GAIN`]).
//! - **A thunderstorm** (`WindState::storm`, 0-1; a shower or a dry weather is 0 and draws
//!   exactly as before) [design]: dark moving curtains. The cover's contrast is raised
//!   ([`STORM_EDGE`]), it rains harder everywhere ([`STORM_FLOOR`]) and the dense cells thicken
//!   ([`STORM_DENSE`]) and darken ([`STORM_DARKEN`]); the small cells are carried by the wind's
//!   gusts as well as the clouds ([`STORM_SWEEP`], a cross-fade of the two, so a rising storm
//!   never makes them jump); near the horizon ([`HORIZON_BAND`]) the haze thickens
//!   ([`STORM_HORIZON`]) and may hide a little more of the fog's share ([`STORM_MOST`], never
//!   more than [`MOST_EVER`]); beyond some hundreds of metres the rain closes the view of itself
//!   ([`STORM_REACH`], [`STORM_VEIL`]).
//! - **The cloud base**: the Cloud shadows image's plane when it exists; otherwise
//!   [`PLANE_ABOVE_GROUND`] above the camera's height eased over [`GROUND_EASE_SECS`] (cheap: no
//!   terrain read; a camera on a hill lifts the base with it, slowly).
//! - **Off**: indoors, under water, with the row off (the component is taken off the camera),
//!   while nothing falls; no draw is queued then.
//!
//! Test aid `NVF_RAIN_HAZE`: `0` off, `cover` the cover in false colour (red the image's,
//! green the cells', blue the haze's opacity), `only` the haze alone on black.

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
use fnv_world::sky::Weather;
use nvf_play::codemod_p2a::fnv_codemod::phase2a::PrecipitationKind;

/// Fall speeds (game units a second) [design: rain about 9 m/s, snow about 1.2 m/s, at the
/// engine's ~70 units a metre, rounded].
pub const RAIN_FALL_SPEED: f32 = 900.0;
pub const SNOW_FALL_SPEED: f32 = 120.0;
/// The most the shafts lean: units across per unit of fall [design: about 50°; a gale with
/// snow would lay it flat].
pub const MAX_SLANT: f32 = 1.2;
/// Distance along the ray (game units) where the haze starts, and where it is full: the
/// local drops cover the nearer part [design].
pub const NEAR_START: f32 = 1_200.0;
pub const NEAR_FULL: f32 = 4_000.0;
/// The haze thins out over this many units below the cloud base [design].
pub const BASE_FADE: f32 = 3_000.0;
/// How far the walk goes for the sky (game units) [design].
pub const FAR_LIMIT: f32 = 90_000.0;
/// Optical depth at full density across the weather's fog range ([`extinction`]) [design].
pub const DENSE_TAU: f32 = 3.0;
/// The fog range [`extinction`] is held to (game units) [design].
pub const FOG_REACH: (f32, f32) = (8_000.0, 90_000.0);
/// The most of the game's fog share at the ray's end the haze may hide [design].
pub const MOST: f32 = 0.85;
/// The cover's floor: raining weather always has some haze [design].
pub const FLOOR: f32 = 0.25;
/// How much dense cover darkens the fog colour [design].
pub const DARKEN: f32 = 0.45;
/// A lightning flash's light on the haze, times its density [design].
pub const FLASH_GAIN: f32 = 0.5;
/// With a Cloud shadows image, the storm cells' share beside it [design].
pub const CELL_SHARE_WITH_IMAGE: f32 = 0.6;
/// 1 − T of the Cloud shadows image where its cover starts and where it is full [design].
pub const COVER_FROM: f32 = 0.15;
pub const COVER_TO: f32 = 0.6;
/// Steps along the ray (rain_haze.wesl `STEPS`; twice as many with little dither where no
/// temporal resolve averages it) [design].
#[cfg(test)]
pub const STEPS: u32 = 8;
/// The storm cells' lattice spacings (rain_haze.wesl), both dividing the gust field's period.
#[cfg(test)]
pub const CELL_LARGE: f32 = 16_384.0;
#[cfg(test)]
pub const CELL_SMALL: f32 = 8_192.0;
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
#[cfg(test)]
pub const STORM_FLOOR: f32 = 0.45;
#[cfg(test)]
pub const STORM_DENSE: f32 = 1.4;
#[cfg(test)]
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
#[cfg(test)]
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
    let mut parts: Vec<(f32, f32)> = Vec::with_capacity(2);
    match &sky.prev {
        Some(prev) => {
            parts.push((fall_share(&sky.weather, Role::Incoming(progress)), fall_kind(&sky.weather).map_or(RAIN_FALL_SPEED, Kind::fall_speed)));
            parts.push((fall_share(prev, Role::Outgoing(progress)), fall_kind(prev).map_or(RAIN_FALL_SPEED, Kind::fall_speed)));
        }
        None => parts.push((fall_share(&sky.weather, Role::Steady), fall_kind(&sky.weather).map_or(RAIN_FALL_SPEED, Kind::fall_speed))),
    }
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
#[cfg(test)]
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
/// cover above 0..1 (rain_haze.wesl `rain_density`, the same arithmetic).
#[cfg(test)]
pub fn density(s: f32, y: f32, base: f32, intensity: f32, cover: f32) -> f32 {
    use fnv_world::sky::smoothstep;
    let near = smoothstep(NEAR_START, NEAR_FULL, s);
    let below = 1.0 - smoothstep(base - BASE_FADE, base, y);
    intensity * near * below * (FLOOR + (1.0 - FLOOR) * cover.clamp(0.0, 1.0))
}

/// The extinction in a storm of `storm`: as of a fog reaching no farther than [`STORM_REACH`];
/// [`extinction`] itself at 0.
pub fn storm_extinction(fog_far: f32, storm: f32) -> f32 {
    let own = extinction(fog_far);
    own + (extinction(STORM_REACH).max(own) - own) * if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 }
}

/// The cover in a storm of `storm` (rain_haze.wesl `rain_storm_cover`): its contrast raised.
#[cfg(test)]
pub fn storm_cover(cover: f32, storm: f32) -> f32 {
    use fnv_world::sky::smoothstep;
    if storm <= 0.0 {
        return cover;
    }
    cover + (smoothstep(STORM_EDGE.0, STORM_EDGE.1, cover) - cover) * storm
}

/// [`density`] in a storm of `storm` (rain_haze.wesl `rain_density`): thinner gaps, denser cells.
#[cfg(test)]
pub fn storm_density(s: f32, y: f32, base: f32, intensity: f32, cover: f32, storm: f32) -> f32 {
    use fnv_world::sky::smoothstep;
    let near = smoothstep(NEAR_START, NEAR_FULL, s);
    let below = 1.0 - smoothstep(base - BASE_FADE, base, y);
    let low = FLOOR + (STORM_FLOOR - FLOOR) * storm;
    let c = cover.clamp(0.0, 1.0);
    intensity * near * below * (low + (1.0 - low) * c) * (1.0 + STORM_DENSE * storm * c)
}

/// The game's fog share at distance `d` (fog.rs `share`, times the strength) as the shader has it.
#[cfg(test)]
pub fn fog_share(near: f32, far: f32, power: f32, strength: f32, d: f32) -> f32 {
    let t = ((d - near) / (far - near).max(1.0)).clamp(0.0, 1.0);
    let p = if power > 0.0 { power } else { 1.0 };
    let s = if t > 0.0 { t.powf(p) } else { 0.0 };
    s * strength.clamp(0.0, 1.0)
}

/// The haze's opacity held to [`MOST`] of the fog share at the ray's end.
#[cfg(test)]
pub fn capped(alpha: f32, fog_at_end: f32) -> f32 {
    alpha.min(MOST * fog_at_end)
}

/// The test aid `NVF_RAIN_HAZE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aid {
    None,
    Off,
    Cover,
    Only,
}

pub fn parse_aid(value: Option<&str>) -> Aid {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off") => Aid::Off,
        Some("cover") => Aid::Cover,
        Some("only") => Aid::Only,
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
    /// xy: the storm cells' drift; z: the test aid's view (0, 1 cover, 2 only); w unused.
    pub cells: Vec4,
    /// x: how much of a thunderstorm it is (`WindState::storm`; 0 draws as a shower); yz: the
    /// wind's carried displacement (`WindState::drift`, within the noise's period); w unused.
    pub storm: Vec4,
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
        app.add_plugins((ExtractComponentPlugin::<RainHaze>::default(), UniformComponentPlugin::<RainHaze>::default()))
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
struct Follow {
    /// The storm cells' drift (world x, z), within the noise's period.
    drift: DVec2,
    /// The clouds' phase last frame.
    phase: Option<DVec2>,
    /// The camera's height the base stands on without an image, eased.
    ground: Option<f32>,
    /// What was last logged: the intensity in tenths, the reason it is off.
    told: Option<(i32, &'static str)>,
    aid_told: bool,
}

/// Each frame: the fall from the sky, the wind's slant, the cover's sources and the camera
/// into the camera's [`RainHaze`]; a log line when it turns on or off and when the intensity
/// changes by a tenth.
#[allow(clippy::type_complexity)]
fn follow_weather(
    (sky, wind, visibility, submerged): (Option<Res<SkyState>>, Option<Res<crate::wind_field::WindState>>, Option<Res<crate::sun_visibility::SunVisibility>>, Option<Res<crate::underwater::CameraSubmerged>>),
    frame: Option<Res<bevy::diagnostic::FrameCount>>,
    time: Res<Time<Virtual>>,
    mut cams: Query<(&GlobalTransform, &Projection, Option<&DistanceFog>, &mut RainHaze), With<FlyCam>>,
    mut state: Local<Follow>,
) {
    let (Some(sky), Ok((gt, proj, fog, mut rain))) = (sky, cams.single_mut()) else {
        state.told = None;
        return;
    };
    let Projection::Perspective(p) = proj else { return };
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
    // The clouds' drift moves the cells whether or not it rains, so a shower comes in moving.
    if let Some(wind) = wind.as_deref() {
        let now = wind.cloud_phase();
        if let Some(now) = now {
            state.drift = advance_cells(state.drift, state.phase, now, cloud_speed(&sky));
        }
        state.phase = now;
    }
    let rotation = gt.compute_transform().rotation;
    let cam = gt.translation();
    let cloud = visibility.as_deref().and_then(|v| v.cloud.as_ref());
    let base = match cloud {
        Some(c) => c.plane_height,
        None => {
            let dt = time.delta_secs();
            let k = if dt.is_finite() && dt > 0.0 { 1.0 - (-dt / GROUND_EASE_SECS).exp() } else { 0.0 };
            let ground = match state.ground {
                Some(g) if g.is_finite() => g + (cam.y - g) * k,
                _ => cam.y,
            };
            state.ground = Some(ground);
            ground + PLANE_ABOVE_GROUND
        }
    };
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
        cells: Vec4::new(state.drift.x as f32, state.drift.y as f32, view, 0.0),
        storm: Vec4::new(storm, carried.x, carried.y, 0.0),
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
        assert!(density(2_500.0, 0.0, base, 1.0, 1.0) < 1.0);
        assert_eq!(density(10_000.0, base, base, 1.0, 1.0), 0.0, "at the base");
        assert!(density(10_000.0, base - BASE_FADE * 0.5, base, 1.0, 1.0) < 1.0);
        assert_eq!(density(10_000.0, 0.0, base, 1.0, 0.0), FLOOR, "the floor under clear cover");
        assert_eq!(density(10_000.0, 0.0, base, 0.0, 1.0), 0.0, "nothing falls");
        // The cap: never more than MOST of the fog share at the ray's end.
        let end = fog_share(0.0, 30_000.0, 1.0, 1.0, 15_000.0);
        assert!((end - 0.5).abs() < 1e-6);
        assert_eq!(capped(0.9, end), MOST * end);
        assert_eq!(capped(0.1, end), 0.1);
        assert_eq!(capped(0.5, 0.0), 0.0, "no fog, no haze");
        assert!(extinction(1.0e9) < extinction(30_000.0) && extinction(0.0) == DENSE_TAU / FOG_REACH.0);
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
        let names = ["view_x", "view_y", "view_z", "origin", "viewport", "fall", "shape", "air", "fog", "fog_colour", "flash", "cloud_uv", "cloud", "cells", "storm"];
        let expected: Vec<String> = names.iter().map(|n| format!("{n}: vec4<f32>,")).collect();
        assert_eq!(fields, expected);
        assert!(names.iter().all(|n| !n.contains("sun")), "the cover is never read along the sun");
        assert_eq!(RainHaze::min_size().get(), names.len() as u64 * 16);
        assert!(source.contains(&format!("const STEPS: u32 = {STEPS}u;")));
        assert!(source.contains(&format!("const CELL_LARGE: f32 = {CELL_LARGE:.1};")));
        assert!(source.contains(&format!("const CELL_SMALL: f32 = {CELL_SMALL:.1};")));
        assert!(include_str!("wind_field.wesl").contains(&format!("const NVF_WIND_PERIOD: f32 = {NOISE_PERIOD:.1};")));
        assert_eq!(NOISE_PERIOD % f64::from(CELL_LARGE), 0.0);
        assert_eq!(NOISE_PERIOD % f64::from(CELL_SMALL), 0.0);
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
        for (name, source) in [("nvforever/rain_haze", include_str!("rain_haze.wesl")), ("nvforever/wind_field", include_str!("wind_field.wesl"))] {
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
