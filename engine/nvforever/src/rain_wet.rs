//! Wet ground in the rain (`graphics.rs` switch `advanced-weather`; docs/design/weather-wind.md
//! §4 "Wet ground"). An engineering choice of NVForever's own, not a fact about the original
//! game, and never used to explain a difference from it [design].
//!
//! - **How wet** ([`RainWetness`]): two stores, kept apart from the rain falling now. The
//!   surface film wets in tens of seconds ([`FILM_WET_SECS`]) and dries over a few minutes
//!   ([`FILM_DRY_SECS`]); standing water fills only as the film is soaked, more slowly
//!   ([`WATER_FILL_SECS`]), and drains more slowly still ([`WATER_DRAIN_SECS`]), so puddles
//!   outlast the dark film. A thunderstorm (`WindState::storm`) wets and fills faster
//!   ([`STORM_GAIN`]). Each store follows `dW/dt = a (1 − W) − b W` (the wetting rate a, the
//!   drying rate b; Codex's rain brief §D proposes this form), stepped exactly for the frame's
//!   rates ([`relax`]), so the result does not depend on the frame rate.
//! - **Kept, reset, off**: indoors (an interior, or the sky's interior lighting) the stores
//!   hold, neither wetting nor drying, and nothing is drawn; back out through a door they go on.
//!   A travel that stays outdoors (fast travel, a load), or another worldspace, starts dry
//!   ([`PlaceTrack`]; the physics world's travel count and worldspace, as rain_cover.rs keys its
//!   squares, but a trip through an interior is not a new world). Advanced weather off: both are
//!   0 and no draw is queued.
//! - **Where in the frame** [design]: one full-screen draw in the main camera's transmissive
//!   phase, the first of the items that read Bevy's copy of the opaque picture (the view
//!   transmission texture, made after the opaque world and its bed decals, nif_material.rs
//!   `TransmissionAnchor`): so after the world and its decals, before the water (which replaces
//!   what lies under it, and refracts the dry copy), the sky's parts, the distant rain, the
//!   streaks and every blended draw. It reads the depth prepass and the copy, and writes the
//!   pixel again where it changes it (no blend; elsewhere it discards). The copy lets it see
//!   each pixel's brightness, which a blend alone cannot: glows and bright pixels are left
//!   alone, already dark ones darken less.
//! - **The look** (rain_wet.wesl) [design; concepts from Lagarde, "Water drop 2b" (puddles that
//!   fill, ripples) and "3a/3b" (wet surfaces: porous albedo darkens, a water film's Fresnel
//!   sheen, roughness), and Weick and Zhou, Far Cry 6 (exposure, puddle masks filled from their
//!   middle); no code or numbers taken]: the surface's slope from the depth of its neighbours
//!   (silhouettes left alone); darker by the film times its exposure to the rain (the cover
//!   grid, `nvforever::rain_cover`) times how much a face of that slope holds; a capped Fresnel
//!   sheen of the sky's colour, rougher on steep faces; puddles on nearly flat ground that is the
//!   topmost surface, from world-anchored noise filled from its peaks as the water stands, with
//!   rain rings while it rains. The fog the world shaders drew is taken off and put back.
//! - **Beyond the cover grid** (some 1,500 units out, or a square not sampled yet): the
//!   exposure is not known. A face there is taken as [`UNKNOWN_OPEN`] open, so the wet land does
//!   not end at a ring about the camera; a distant porch roof's underside is upright or facing
//!   down and holds little film anyway. Puddles form only where the grid knows the ground is the
//!   topmost surface, and fade out by [`PUDDLE_FAR`], inside the grid.
//! - **Both looks**: the target holds linear light in both (in the original look, display
//!   values the tonemapper shows as they are); the darkening is a factor on linear light in both,
//!   the sheen and the fog are mixed in the fog's blend space (display values where the game's
//!   fog blends in them), as rain_haze.rs mixes.
//!
//! Test aids `NVF_RAIN_WET`: `0` off (no draw, both stores 0), `full` starts fully wet (and
//! again after each reset). Log lines: `rain wet: film F, water W` when either changes by a tenth,
//! `rain wet: reset (...)`, `rain wet: off (...)`, `rain wet: first draw (...)` once.
//!
//! Cost [design, not measured]: on the pixels drawn, five depth reads, the copy's, six or eight of
//! the cover grid's and some arithmetic; the puddles' noise within [`PUDDLE_FAR`]; the ripples
//! within 600 units. The sky, the fog's far land and the dry stay at one depth read.

use crate::fly::FlyCam;
use crate::sky::SkyState;
use bevy::camera::MainPassResolutionOverride;
use bevy::render::camera::TemporalJitter;
use bevy::core_pipeline::core_3d::{TransparentSortingInfo3d, CORE_3D_DEPTH_FORMAT};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::FullscreenShader;
use bevy::ecs::query::ROQueryItem;
use bevy::ecs::system::SystemParamItem;
use bevy::pbr::{DistanceFog, ScreenSpaceTransmission, Transmissive3d, ViewTransmissionTexture};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::extract_component::{ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin};
use bevy::render::render_phase::{AddRenderCommand, DrawFunctions, PhaseItemExtraIndex, RenderCommand, RenderCommandResult, SetItemPipeline, TrackedRenderPass, ViewSortedRenderPhases};
use bevy::render::render_resource::binding_types::{texture_2d, texture_depth_2d, texture_depth_2d_multisampled, uniform_buffer};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, CachedRenderPipelineId, ColorTargetState, ColorWrites, CompareFunction, DepthBiasState,
    DepthStencilState, FragmentState, PipelineCache, RenderPipelineDescriptor, ShaderStages, ShaderType, StencilState, TextureFormat, TextureSampleType,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::sync_world::MainEntity;
use bevy::render::view::ExtractedView;
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use nvf_play::phys::cells::Space;
use nvf_play::phys::PhysState;

/// Seconds for the film to come within 1/e of soaked at full rain, and of dry once the rain has
/// stopped [design: wet in tens of seconds, dry over a few minutes].
pub const FILM_WET_SECS: f32 = 20.0;
pub const FILM_DRY_SECS: f32 = 90.0;
/// The same for standing water: filling at full rain on a soaked film, and draining [design:
/// slower both ways than the film].
pub const WATER_FILL_SECS: f32 = 180.0;
pub const WATER_DRAIN_SECS: f32 = 420.0;
/// A full thunderstorm wets and fills this much faster (1 + gain) [design].
pub const STORM_GAIN: f32 = 1.0;
/// Below this in both stores nothing is drawn [design].
pub const SHOWN: f32 = 0.005;
/// Beyond the cover grid (rain_wet.wesl `UNKNOWN_OPEN`) [design].
#[cfg(test)]
pub const UNKNOWN_OPEN: f32 = 0.8;
/// No puddle beyond this many units from the camera (rain_wet.wesl `PUDDLE_FAR`) [design: within
/// the cover grid's reach].
#[cfg(test)]
pub const PUDDLE_FAR: f32 = 1300.0;
/// The puddles' noise level filled to when dry and at full water (rain_wet.wesl) [design].
#[cfg(test)]
pub const PUDDLE_EMPTY: f32 = 1.02;
#[cfg(test)]
pub const PUDDLE_FULL: f32 = 0.56;
/// The sheen's and a puddle's reflection's caps, the albedo factor's loss (rain_wet.wesl)
/// [design: nothing becomes a mirror].
#[cfg(test)]
pub const SHEEN_MOST: f32 = 0.3;
#[cfg(test)]
pub const PUDDLE_REFLECT_MOST: f32 = 0.5;
#[cfg(test)]
pub const DARKEN: f32 = 0.4;
/// Ripples: one period (seconds, rain_wet.wesl `RIPPLE_PERIOD`); the clock the shader gets wraps
/// after a whole number of them.
#[cfg(test)]
pub const RIPPLE_PERIOD: f64 = 0.8;
pub const CLOCK_WRAP: f64 = 1024.0;
/// The draw's place among the transmissive phase's readers: first, before the water (sorted
/// ascending by view distance plus bias; as if this far behind the camera) [design].
pub(crate) const SORT_BIAS: f32 = -1.0e9;

/// How wet the world about the player is (module notes).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct RainWetness {
    /// The surface film 0..1: darkening and sheen.
    pub film: f32,
    /// Standing water 0..1: puddles.
    pub water: f32,
}

impl RainWetness {
    pub const DRY: RainWetness = RainWetness { film: 0.0, water: 0.0 };
    pub const FULL: RainWetness = RainWetness { film: 1.0, water: 1.0 };

    /// `dt` seconds on with `rain` (0..1, falling now) and `storm` (0..1) held.
    pub fn step(self, rain: f32, storm: f32, dt: f32) -> RainWetness {
        let unit = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        let (rain, storm) = (unit(rain), unit(storm));
        let gain = 1.0 + STORM_GAIN * storm;
        let (film, mean) = relax(unit(self.film), rain * gain / FILM_WET_SECS, (1.0 - rain) / FILM_DRY_SECS, dt);
        // Water fills by how soaked the film was over the step (its mean, exact for the step).
        let (water, _) = relax(unit(self.water), rain * gain * mean / WATER_FILL_SECS, (1.0 - rain) / WATER_DRAIN_SECS, dt);
        RainWetness { film, water }
    }

    /// Whether there is anything to draw.
    pub fn shows(&self) -> bool {
        self.film > SHOWN || self.water > SHOWN
    }
}

/// One exact step of `dW/dt = a (1 − W) − b W` over `dt` with `a`, `b` held: the new `W` and its
/// mean over the step, both within 0..1. Rates or a time not finite, or not positive, leave `W`.
pub fn relax(w: f32, a: f32, b: f32, dt: f32) -> (f32, f32) {
    let w = if w.is_finite() { w.clamp(0.0, 1.0) } else { 0.0 };
    let (a, b) = (if a.is_finite() { a.max(0.0) } else { 0.0 }, if b.is_finite() { b.max(0.0) } else { 0.0 });
    let k = a + b;
    if !dt.is_finite() || dt <= 0.0 || k <= 0.0 {
        return (w, w);
    }
    let goal = a / k;
    let kt = f64::from(k) * f64::from(dt);
    let decay = (-kt).exp();
    // (1 − e^−kt) / kt, which goes to 1 as kt does.
    let share = if kt < 1.0e-6 { 1.0 - kt * 0.5 } else { (1.0 - decay) / kt };
    let (goal, w64) = (f64::from(goal), f64::from(w));
    let next = goal + (w64 - goal) * decay;
    let mean = goal + (w64 - goal) * share;
    (next.clamp(0.0, 1.0) as f32, mean.clamp(0.0, 1.0) as f32)
}

/// Where the player is, as the stores care: outdoors or not, the worldspace, the physics
/// world's travel count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub outdoors: bool,
    pub worldspace: u32,
    pub travel: u64,
}

/// Tells a new world (start dry) from a trip indoors and back (go on) [design].
#[derive(Clone, Copy, Debug, Default)]
pub struct PlaceTrack {
    /// The last place outdoors: its worldspace and travel count.
    last: Option<(u32, u64)>,
    /// Indoors since then.
    inside: bool,
}

impl PlaceTrack {
    /// Whether `place` begins another world: outdoors in another worldspace, or after a travel
    /// that never went indoors. Indoors is never one.
    pub fn moved(&mut self, place: Place) -> bool {
        if !place.outdoors {
            self.inside = true;
            return false;
        }
        let moved = self.last.is_some_and(|(worldspace, travel)| worldspace != place.worldspace || (travel != place.travel && !self.inside));
        self.last = Some((place.worldspace, place.travel));
        self.inside = false;
        moved
    }
}

/// The test aid `NVF_RAIN_WET`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aid {
    None,
    Off,
    Full,
}

pub fn parse_aid(value: Option<&str>) -> Aid {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off") => Aid::Off,
        Some("full") => Aid::Full,
        _ => Aid::None,
    }
}

static AID: std::sync::LazyLock<Aid> = std::sync::LazyLock::new(|| parse_aid(std::env::var("NVF_RAIN_WET").ok().as_deref()));

/// What the stores do this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    /// Advanced weather off or the aid's off: both 0.
    Off,
    /// Another world: dry (full under the aid's `full`).
    Reset,
    /// Indoors: as they are.
    Hold,
    /// Outdoors: rain, storm, seconds.
    Step(f32, f32, f32),
}

/// The stores after `turn`.
pub fn apply(w: RainWetness, turn: Turn, aid: Aid) -> RainWetness {
    match turn {
        Turn::Off => RainWetness::DRY,
        Turn::Reset if aid == Aid::Full => RainWetness::FULL,
        Turn::Reset => RainWetness::DRY,
        Turn::Hold => w,
        Turn::Step(rain, storm, dt) => w.step(rain, storm, dt),
    }
}

/// The wetness on a camera, kept up to date by [`follow_camera`] (rain_wet.wesl `Wet`, the same
/// fields in the same order).
#[derive(Component, ExtractComponent, Clone, Copy, Default, ShaderType)]
#[extract_app(bevy::render::RenderApp)]
pub struct RainWet {
    /// xyz: the camera's right in the world; w: the projection's x scale.
    pub view_x: Vec4,
    /// xyz: the camera's up; w: the projection's y scale.
    pub view_y: Vec4,
    /// xyz: the camera's back (+z); w: the near plane.
    pub view_z: Vec4,
    /// xyz: the camera's place; w: the distance beyond which the depth is the sky dome's.
    pub origin: Vec4,
    /// xy: the main pass's origin in the target (pixels); zw: its size (render world, [`fit_view`]).
    pub viewport: Vec4,
    /// x: the film; y: the standing water; z: the rain falling now; w: the storm.
    pub wet: Vec4,
    /// xy: the rain's slant; z: seconds within [`CLOCK_WRAP`]; w: 1 to draw.
    pub air: Vec4,
    /// The game's fog: near, far, power, strength.
    pub fog: Vec4,
    /// rgb: the fog colour (linear); w: 1 to blend in display values.
    pub fog_colour: Vec4,
    /// rgb: the lightning flash (linear); w unused.
    pub flash: Vec4,
    /// xy: the projection's shift off the view's middle, the temporal jitter in it (render world,
    /// [`fit_view`]).
    pub shift: Vec4,
}

impl RainWet {
    /// Whether there is anything to draw.
    pub fn draws(&self) -> bool {
        self.air.w > 0.5
    }
}

pub struct RainWetPlugin;

impl Plugin for RainWetPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "rain_wet.wesl");
        app.init_resource::<RainWetness>()
            .add_plugins((ExtractComponentPlugin::<RainWet>::default(), UniformComponentPlugin::<RainWet>::default()))
            .add_systems(Update, integrate)
            .add_systems(PostUpdate, follow_camera.after(bevy::camera::CameraUpdateSystems).after(bevy::transform::TransformSystems::Propagate));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app.add_render_command::<Transmissive3d, DrawWet>().add_systems(RenderStartup, init_pipelines).add_systems(
            Render,
            (
                fit_view.in_set(RenderSystems::PrepareViews).after(crate::upscaler::prep::prepare),
                queue_wet.in_set(RenderSystems::Queue),
                prepare_bind_groups.in_set(RenderSystems::PrepareBindGroups),
            ),
        );
    }
}

/// What [`integrate`] keeps between frames.
#[derive(Default)]
struct Track {
    place: PlaceTrack,
    /// The stores last logged, in tenths.
    told: Option<(i32, i32)>,
    off_told: Option<&'static str>,
    started: bool,
}

/// Each frame: the stores on by the rain, the storm and the virtual time (a pause holds them);
/// reset on another world; held indoors; 0 with Advanced weather off.
#[allow(clippy::type_complexity)]
fn integrate(
    (sky, wind, phys): (Option<Res<SkyState>>, Option<Res<crate::wind_field::WindState>>, Option<Res<PhysState>>),
    time: Res<Time<Virtual>>,
    mut wetness: ResMut<RainWetness>,
    mut track: Local<Track>,
) {
    let aid = *AID;
    if !track.started {
        track.started = true;
        if aid != Aid::None {
            info!("test aid NVF_RAIN_WET: wet ground {aid:?}");
        }
        if aid == Aid::Full {
            *wetness = RainWetness::FULL;
        }
    }
    let off = if aid == Aid::Off {
        Some("NVF_RAIN_WET=0")
    } else if !crate::wind_field::advanced() {
        Some("Advanced weather off")
    } else {
        None
    };
    if let Some(why) = off {
        if track.off_told != Some(why) {
            info!("rain wet: off ({why})");
            track.off_told = Some(why);
            track.told = None;
        }
        let next = apply(*wetness, Turn::Off, aid);
        if *wetness != next {
            *wetness = next;
        }
        return;
    }
    track.off_told = None;
    let Some(sky) = sky else { return };
    let place = phys.as_deref().map(|p| Place { outdoors: matches!(p.space, Space::Exterior), worldspace: p.worldspace, travel: p.travel_serial });
    let indoors = sky.interior.is_some() || place.is_some_and(|p| !p.outdoors);
    let turn = if place.is_some_and(|p| track.place.moved(p)) {
        info!("rain wet: reset (another world or a travel)");
        Turn::Reset
    } else if indoors {
        Turn::Hold
    } else {
        let rain = crate::rain_streaks::rain_intensity(&sky);
        let storm = wind.as_deref().map_or(0.0, crate::wind_field::WindState::storm);
        Turn::Step(rain, storm, time.delta_secs())
    };
    let next = apply(*wetness, turn, aid);
    if *wetness != next {
        *wetness = next;
    }
    let tenths = ((next.film * 10.0).round() as i32, (next.water * 10.0).round() as i32);
    if track.told != Some(tenths) {
        info!("rain wet: film {:.2}, water {:.2}", next.film, next.water);
        track.told = Some(tenths);
    }
}

/// Each frame: the stores, the rain now, the wind's slant and the camera into the camera's
/// [`RainWet`] (added to the main camera here); drawn only outdoors, above water, with Advanced
/// weather on and something wet.
#[allow(clippy::type_complexity)]
fn follow_camera(
    mut commands: Commands,
    (sky, wind, submerged, wetness): (Option<Res<SkyState>>, Option<Res<crate::wind_field::WindState>>, Option<Res<crate::underwater::CameraSubmerged>>, Res<RainWetness>),
    time: Res<Time<Virtual>>,
    mut cams: Query<(Entity, &GlobalTransform, &Projection, Option<&DistanceFog>, Option<&mut RainWet>), With<FlyCam>>,
) {
    let Ok((entity, gt, proj, fog, wet)) = cams.single_mut() else { return };
    let Some(mut wet) = wet else {
        commands.entity(entity).insert(RainWet::default());
        return;
    };
    let Projection::Perspective(p) = proj else {
        wet.air.w = 0.0;
        return;
    };
    let Some(sky) = sky else {
        wet.air.w = 0.0;
        return;
    };
    let under = submerged.is_some_and(|s| s.0);
    let draws = crate::wind_field::advanced() && *AID != Aid::Off && sky.interior.is_none() && !under && wetness.shows();
    if !draws {
        if wet.air.w != 0.0 {
            wet.air.w = 0.0;
        }
        return;
    }
    let rain = crate::rain_streaks::rain_intensity(&sky);
    let storm = wind.as_deref().map_or(0.0, crate::wind_field::WindState::storm);
    let velocity = wind.as_deref().map_or(Vec2::ZERO, crate::wind_field::WindState::velocity);
    let slant = crate::rain_haze::slant(velocity * crate::weather_fx::DROP_AIR_SHARE, crate::rain_haze::RAIN_FALL_SPEED);
    let rotation = gt.compute_transform().rotation;
    let cam = gt.translation();
    let py = 1.0 / (p.fov * 0.5).tan().max(1e-4);
    let px = py / p.aspect_ratio.max(1e-3);
    let (air_fog, colour, display) = crate::medium_air_grid::camera_air_fog(fog);
    let clock = time.elapsed_secs_f64().rem_euclid(CLOCK_WRAP) as f32;
    *wet = RainWet {
        view_x: (rotation * Vec3::X).extend(px),
        view_y: (rotation * Vec3::Y).extend(py),
        view_z: (rotation * Vec3::Z).extend(p.near),
        origin: cam.extend(crate::sky::SKY_DEPTH_FROM),
        // The render world's ([`fit_view`]).
        viewport: Vec4::new(0.0, 0.0, 1.0, 1.0),
        wet: Vec4::new(wetness.film, wetness.water, rain, storm),
        air: Vec4::new(slant.x, slant.y, clock, 1.0),
        fog: Vec4::new(air_fog.near, air_fog.far, air_fog.power, air_fog.strength),
        fog_colour: colour.extend(if display { 1.0 } else { 0.0 }),
        flash: Vec3::from_array(sky.flash).extend(0.0),
        shift: Vec4::ZERO,
    };
}

/// The main pass's rectangle (the render size under an upscaler) and the projection's shift with
/// its temporal jitter into the uniform before it is written: only the render world knows them.
fn fit_view(mut views: Query<(&mut RainWet, &ExtractedView, Option<&TemporalJitter>, Option<&MainPassResolutionOverride>)>) {
    for (mut wet, view, jitter, resolution) in &mut views {
        wet.viewport = view.main_pass_viewport(resolution).as_vec4().max(Vec4::new(0.0, 0.0, 1.0, 1.0));
        let mut clip_from_view = view.clip_from_view;
        if let Some(jitter) = jitter {
            jitter.jitter_projection(&mut clip_from_view, wet.viewport.zw());
        }
        wet.shift = Vec4::new(clip_from_view.z_axis.x, clip_from_view.z_axis.y, 0.0, 0.0);
    }
}

#[derive(Resource)]
pub(crate) struct WetPipelines {
    /// The layouts with a single-sampled and a multisampled depth.
    layouts: [BindGroupLayoutDescriptor; 2],
    base: RenderPipelineDescriptor,
    /// By the target's format and its samples.
    ids: HashMap<(TextureFormat, u32), CachedRenderPipelineId>,
}

/// The draw's bindings for a view this frame; absent while it draws nothing.
#[derive(Component)]
pub(crate) struct WetBind {
    group: BindGroup,
}

fn init_pipelines(mut commands: Commands, assets: Res<AssetServer>, fullscreen: Res<FullscreenShader>) {
    // rain_wet.wesl's bindings 0-3, in order: uniform, depth, the picture's copy, the cover grid
    // (both read with textureLoad: no sampler).
    let layout = |multi: bool| {
        let depth = if multi { texture_depth_2d_multisampled() } else { texture_depth_2d() };
        BindGroupLayoutDescriptor::new(
            "rain_wet_layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    uniform_buffer::<RainWet>(true),
                    depth,
                    texture_2d(TextureSampleType::Float { filterable: false }),
                    texture_2d(TextureSampleType::Float { filterable: false }),
                ),
            ),
        )
    };
    let layouts = [layout(false), layout(true)];
    let base = RenderPipelineDescriptor {
        label: Some("rain_wet_pipeline".into()),
        layout: vec![layouts[0].clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState { shader: assets.load("embedded://nvforever/rain_wet.wesl"), entry_point: Some("rain_wet".into()), ..default() }),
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
    commands.insert_resource(WetPipelines { layouts, base, ids: HashMap::default() });
}

/// One draw for each view with something wet to draw, first among the readers of the picture's
/// copy; none otherwise, and none where the view makes no copy (transmission steps 0).
#[allow(clippy::type_complexity)]
fn queue_wet(
    draws: Res<DrawFunctions<Transmissive3d>>,
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<WetPipelines>,
    mut phases: ResMut<ViewSortedRenderPhases<Transmissive3d>>,
    views: Query<(Entity, &MainEntity, &ExtractedView, &Msaa, &RainWet, Option<&ScreenSpaceTransmission>), With<ViewPrepassTextures>>,
) {
    for (entity, main, view, msaa, wet, transmission) in &views {
        if !wet.draws() || transmission.is_none_or(|t| t.steps == 0) {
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
                    // The pixel written again whole (its alpha kept); unchanged ones discarded.
                    f.targets = vec![Some(ColorTargetState { format, blend: None, write_mask: ColorWrites::COLOR })];
                    if samples > 1 {
                        f.shader_defs.push("MULTISAMPLED".into());
                    }
                }
                let id = cache.queue_render_pipeline(d);
                pipelines.ids.insert((format, samples), id);
                id
            }
        };
        phase.add_transient(Transmissive3d {
            // A reader of the copy (made before the first reader), sorted before every other.
            before_copy: false,
            // At the camera, so its sort key is the bias alone.
            sorting_info: TransparentSortingInfo3d::Sorted { mesh_center: view.world_from_view.translation(), depth_bias: SORT_BIAS },
            distance: SORT_BIAS,
            pipeline,
            entity: (entity, *main),
            draw_function: draws.read().id::<DrawWet>(),
            batch_range: 0..1,
            extra_index: PhaseItemExtraIndex::None,
            indexed: false,
        });
    }
}

#[allow(clippy::type_complexity)]
fn prepare_bind_groups(
    mut commands: Commands,
    (pipelines, cover): (Res<WetPipelines>, Option<Res<crate::rain_cover_gpu::CoverGpu>>),
    (cache, device, uniforms): (Res<PipelineCache>, Res<RenderDevice>, Res<ComponentUniforms<RainWet>>),
    views: Query<(Entity, &RainWet, &Msaa, &ViewPrepassTextures, Option<&ViewTransmissionTexture>, Has<WetBind>)>,
) {
    for (entity, wet, msaa, prepass, copy, bound) in &views {
        let multi = msaa.samples() > 1;
        // In the frame the multisampling switches, the depth and the view can disagree.
        let depth = prepass.depth_only_view().filter(|_| wet.draws() && crate::ssao::depth_multisampled(prepass) == Some(multi));
        // Without the cover grid's texture there is no telling a roof's shade: nothing drawn.
        let (Some(depth), Some(copy), Some(cover), Some(uniform)) = (depth, copy, cover.as_deref(), uniforms.uniforms().binding()) else {
            if bound {
                commands.entity(entity).remove::<WetBind>();
            }
            continue;
        };
        let layout = cache.get_bind_group_layout(&pipelines.layouts[usize::from(multi)]);
        let group = device.create_bind_group("rain_wet_bind_group", &layout, &BindGroupEntries::sequential((uniform, depth, &copy.view, &cover.view)));
        commands.entity(entity).insert(WetBind { group });
    }
}

type DrawWet = (SetItemPipeline, DrawWetTriangle);

/// The wet pass over the main pass's rectangle.
struct DrawWetTriangle;

impl RenderCommand<Transmissive3d> for DrawWetTriangle {
    type Param = ();
    type ViewQuery = (Option<&'static WetBind>, Option<&'static DynamicUniformIndex<RainWet>>, Option<&'static RainWet>);
    type ItemQuery = ();

    fn render<'w>(
        _: &Transmissive3d,
        (bind, index, wet): ROQueryItem<'w, '_, Self::ViewQuery>,
        _: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        _: SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let (Some(bind), Some(index), Some(wet)) = (bind, index, wet) else { return RenderCommandResult::Skip };
        if !wet.draws() {
            return RenderCommandResult::Skip;
        }
        pass.set_bind_group(0, &bind.group, &[index.index()]);
        pass.draw(0..3, 0..1);
        if !DRAWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
            info!("rain wet: first draw ({}x{}, film {:.2}, water {:.2})", wet.viewport.z, wet.viewport.w, wet.wet.x, wet.wet.y);
        }
        RenderCommandResult::Success
    }
}

/// It has drawn once in this run (its one-time log line).
static DRAWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The level the puddles' noise is filled down to for standing water `w` (rain_wet.wesl
/// `wet_puddle_level`): above every peak (the noise is within 0..1) when dry.
#[cfg(test)]
pub fn puddle_level(w: f32) -> f32 {
    let w = if w.is_finite() { w.clamp(0.0, 1.0) } else { 0.0 };
    PUDDLE_EMPTY + (PUDDLE_FULL - PUDDLE_EMPTY) * w
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `secs` seconds at `fps` with `rain` and `storm` held.
    fn run(mut w: RainWetness, fps: f32, secs: f32, rain: f32, storm: f32) -> RainWetness {
        let frames = (secs * fps).round() as usize;
        for _ in 0..frames {
            w = w.step(rain, storm, 1.0 / fps);
        }
        w
    }

    /// A storm, a lull, a shower and the drying after, at one frame rate.
    fn weather(fps: f32) -> Vec<RainWetness> {
        let mut w = RainWetness::DRY;
        let mut seen = Vec::new();
        for (secs, rain, storm) in [(40.0, 1.0, 0.6), (30.0, 0.0, 0.0), (60.0, 0.4, 0.0), (240.0, 0.0, 0.0)] {
            w = run(w, fps, secs, rain, storm);
            seen.push(w);
        }
        seen
    }

    #[test]
    fn the_stores_agree_at_30_60_and_144_frames() {
        let (a, b, c) = (weather(30.0), weather(60.0), weather(144.0));
        for ((x, y), z) in a.iter().zip(&b).zip(&c) {
            for (p, q) in [(x, y), (y, z), (x, z)] {
                assert!((p.film - q.film).abs() < 1e-3, "{p:?} {q:?}");
                assert!((p.water - q.water).abs() < 2e-3, "{p:?} {q:?}");
            }
        }
        // One long frame (a hitch) lands where many short ones do, for the film exactly.
        let long = RainWetness::DRY.step(1.0, 0.0, 30.0);
        let short = run(RainWetness::DRY, 60.0, 30.0, 1.0, 0.0);
        assert!((long.film - short.film).abs() < 1e-4, "{long:?} {short:?}");
    }

    #[test]
    fn the_film_wets_in_tens_of_seconds_and_dries_over_minutes() {
        let ten = run(RainWetness::DRY, 60.0, 10.0, 1.0, 0.0);
        let minute = run(RainWetness::DRY, 60.0, 60.0, 1.0, 0.0);
        assert!(ten.film > 0.2 && ten.film < 0.6, "{ten:?}");
        assert!(minute.film > 0.9, "{minute:?}");
        let wet = RainWetness { film: 1.0, water: 0.0 };
        let half_minute = run(wet, 60.0, 30.0, 0.0, 0.0);
        let five = run(wet, 60.0, 300.0, 0.0, 0.0);
        assert!(half_minute.film > 0.6, "still wet half a minute after: {half_minute:?}");
        assert!(five.film < 0.05, "dry after five minutes: {five:?}");
        // A storm wets faster than a shower of the same rain.
        assert!(run(RainWetness::DRY, 60.0, 10.0, 1.0, 1.0).film > ten.film);
        // A light shower wets less in the end.
        let light = run(RainWetness::DRY, 60.0, 600.0, 0.3, 0.0);
        assert!(light.film > 0.3 && light.film < 0.9, "{light:?}");
    }

    /// The stores are not the rain now: the film lags it both ways, and the water lags the film.
    #[test]
    fn film_and_water_are_kept_apart_from_the_rain_now() {
        let start = run(RainWetness::DRY, 60.0, 30.0, 1.0, 0.0);
        assert!(start.film > 0.6 && start.water < start.film / 3.0, "{start:?}");
        let long = run(start, 60.0, 600.0, 1.0, 0.0);
        assert!(long.water > 0.8, "{long:?}");
        // The rain stops at once; the stores do not.
        let next = long.step(0.0, 0.0, 1.0 / 60.0);
        assert!(next.film > 0.99 * long.film && next.water > 0.99 * long.water, "{next:?}");
        let after = run(long, 60.0, 180.0, 0.0, 0.0);
        assert!(after.water > after.film, "puddles outlast the film: {after:?}");
        assert!(after.water < long.water && after.film < long.film);
        // No water without a film first: a dry film fills nothing in its first instant.
        let first = RainWetness::DRY.step(1.0, 0.0, 1.0 / 60.0);
        assert!(first.water < first.film * 0.01, "{first:?}");
    }

    #[test]
    fn the_stores_stay_within_0_and_1_for_any_input() {
        for w in [RainWetness::DRY, RainWetness::FULL, RainWetness { film: f32::NAN, water: 7.0 }, RainWetness { film: -3.0, water: f32::INFINITY }] {
            for (rain, storm, dt) in [(1.0, 1.0, 1.0e6), (f32::NAN, 0.0, 0.016), (5.0, -2.0, 0.016), (0.5, f32::INFINITY, f32::INFINITY), (0.5, 0.5, -1.0), (0.5, 0.5, 0.0)] {
                let n = w.step(rain, storm, dt);
                assert!((0.0..=1.0).contains(&n.film) && (0.0..=1.0).contains(&n.water), "{w:?} {rain} {storm} {dt}: {n:?}");
            }
        }
        // Full rain for ever soaks both; none for ever dries both.
        let soaked = RainWetness::DRY.step(1.0, 1.0, 1.0e6);
        assert!(soaked.film > 0.999 && soaked.water > 0.99, "{soaked:?}");
        assert_eq!(RainWetness::FULL.step(0.0, 0.0, 1.0e6), RainWetness::DRY);
        // No time: nothing moves.
        let w = RainWetness { film: 0.4, water: 0.2 };
        assert_eq!(w.step(1.0, 0.0, 0.0), w);
        assert_eq!(relax(0.3, 0.0, 0.0, 1.0), (0.3, 0.3));
        let (next, mean) = relax(0.0, 1.0, 0.0, 1.0e-9);
        assert!(next >= 0.0 && mean >= 0.0 && mean <= next);
    }

    fn outdoors(worldspace: u32, travel: u64) -> Place {
        Place { outdoors: true, worldspace, travel }
    }

    fn inside(travel: u64) -> Place {
        Place { outdoors: false, worldspace: 0xDA726, travel }
    }

    #[test]
    fn a_trip_indoors_keeps_the_world_and_a_travel_outdoors_resets_it() {
        let mut t = PlaceTrack::default();
        assert!(!t.moved(outdoors(0xDA726, 0)), "the start");
        assert!(!t.moved(outdoors(0xDA726, 0)));
        // Through a door and back: two travels, the same world.
        assert!(!t.moved(inside(1)));
        assert!(!t.moved(inside(1)));
        assert!(!t.moved(outdoors(0xDA726, 2)));
        // A fast travel outdoors.
        assert!(t.moved(outdoors(0xDA726, 3)));
        assert!(!t.moved(outdoors(0xDA726, 3)));
        // Another worldspace, by a door or a travel.
        assert!(t.moved(outdoors(0x1234, 3)));
        assert!(!t.moved(inside(4)));
        assert!(t.moved(outdoors(0xDA726, 5)), "out into another worldspace than the one left");
    }

    #[test]
    fn indoors_holds_off_empties_and_a_reset_starts_dry_or_full() {
        let w = RainWetness { film: 0.7, water: 0.3 };
        assert_eq!(apply(w, Turn::Hold, Aid::None), w, "held indoors");
        assert_eq!(apply(w, Turn::Off, Aid::None), RainWetness::DRY);
        assert_eq!(apply(w, Turn::Off, Aid::Full), RainWetness::DRY, "the aid never draws with Advanced weather off");
        assert_eq!(apply(w, Turn::Reset, Aid::None), RainWetness::DRY);
        assert_eq!(apply(w, Turn::Reset, Aid::Full), RainWetness::FULL);
        assert!(apply(w, Turn::Step(1.0, 0.0, 1.0), Aid::None).film > w.film);
        assert!(!RainWetness::DRY.shows() && w.shows());
        assert!(RainWetness { film: 0.0, water: 0.01 }.shows(), "puddles alone are drawn");
    }

    #[test]
    fn the_test_aid_reads() {
        assert_eq!(parse_aid(None), Aid::None);
        assert_eq!(parse_aid(Some("0")), Aid::Off);
        assert_eq!(parse_aid(Some(" Full ")), Aid::Full);
        assert_eq!(parse_aid(Some("x")), Aid::None);
    }

    #[test]
    fn puddles_fill_from_the_noises_peaks_as_the_water_stands() {
        assert!(puddle_level(0.0) > 1.0, "dry: above every peak of a 0..1 noise");
        let mut last = puddle_level(0.0);
        for k in 1..=10 {
            let l = puddle_level(k as f32 / 10.0);
            assert!(l < last, "a lower level, so wider puddles, as the water rises");
            last = l;
        }
        assert!(puddle_level(1.0) > 0.5, "never most of the ground");
        assert_eq!(puddle_level(f32::NAN), puddle_level(0.0));
    }

    #[test]
    fn the_ripple_clock_wraps_on_a_whole_period() {
        let periods = CLOCK_WRAP / RIPPLE_PERIOD;
        assert!((periods - periods.round()).abs() < 1e-9, "{periods}");
        assert!(include_str!("rain_wet.wesl").contains(&format!("const RIPPLE_WRAP: i32 = {};", periods.round())));
    }

    /// The draw is a reader of the copy, sorted before any mesh at any distance in the world.
    #[test]
    fn the_pass_sorts_first_among_the_readers() {
        const { assert!(SORT_BIAS < -crate::rain_haze::FAR_LIMIT * 100.0) };
    }

    /// The uniform's fields, in order, as rain_wet.wesl declares `Wet`, its bindings, the
    /// shelter it reads and the constants the CPU side shares with it.
    #[test]
    fn the_shader_declares_the_uniform_the_bindings_and_the_constants() {
        let source = include_str!("rain_wet.wesl").replace("\r\n", "\n");
        let start = source.find("struct Wet {").expect("struct Wet");
        let end = start + source[start..].find("\n}").expect("the struct's end");
        let fields: Vec<&str> = source[start..end].lines().skip(1).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect();
        let names = ["view_x", "view_y", "view_z", "origin", "viewport", "wet", "air", "fog", "fog_colour", "flash", "shift"];
        let expected: Vec<String> = names.iter().map(|n| format!("{n}: vec4<f32>,")).collect();
        assert_eq!(fields, expected);
        assert_eq!(RainWet::min_size().get(), names.len() as u64 * 16);
        assert!(source.contains("@group(0) @binding(0) var<uniform> wet: Wet;"));
        assert!(source.contains("@if(MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_multisampled_2d;"));
        assert!(source.contains("@if(!MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_2d;"));
        assert!(source.contains("@group(0) @binding(2) var scene: texture_2d<f32>;"));
        assert!(source.contains("@group(0) @binding(3) var cover: texture_2d<f32>;"));
        assert!(source.contains("fn rain_wet(in: FullscreenVertexOutput)"), "the entry point the pipeline names");
        // Shelter: the film's exposure and the puddles' ground both ask the cover grid, and an
        // unknown square never holds a puddle.
        assert!(source.contains("import nvforever::rain_cover::{nvf_rain_known, nvf_rain_open, nvf_rain_open_coarse};"));
        assert!(source.contains("let exposure = wet_exposure(world, n);"));
        assert!(source.contains("let w_film = clamp(film * exposure * wet_face(n), 0.0, 1.0);"));
        assert!(source.contains("puddle = wet_puddle(world.xz, water) * ground * wet_receiver(world);"));
        assert!(source.contains("return known * open * (1.0 - below);"));
        // The caps: no mirror, no store past 1, the first person and the sky left alone.
        assert!(source.contains("min(wet_fresnel(dot(n, to_eye), rough), SHEEN_MOST)"));
        assert!(source.contains("min(wet_fresnel(dot(np, to_eye), 0.0), PUDDLE_REFLECT_MOST)"));
        assert!(source.contains("let film = clamp(wet.wet.x, 0.0, 1.0);"));
        assert!(source.contains("let water = clamp(wet.wet.y, 0.0, 1.0);"));
        assert!(source.contains("import nvf_assets::first_person_depth::FIRST_PERSON_DEPTH_SHARE;"));
        assert!(source.contains("if c.w <= 0.0 || c.w > FIRST_PERSON_FROM {"));
        for (name, value) in [
            ("UNKNOWN_OPEN", UNKNOWN_OPEN),
            ("PUDDLE_FAR", PUDDLE_FAR),
            ("PUDDLE_EMPTY", PUDDLE_EMPTY),
            ("PUDDLE_FULL", PUDDLE_FULL),
            ("SHEEN_MOST", SHEEN_MOST),
            ("PUDDLE_REFLECT_MOST", PUDDLE_REFLECT_MOST),
            ("DARKEN", DARKEN),
            ("RIPPLE_PERIOD", RIPPLE_PERIOD as f32),
        ] {
            assert!(source.contains(&format!("const {name}: f32 = {value:?};")), "{name}");
        }
        const { assert!(SHEEN_MOST < 0.5 && PUDDLE_REFLECT_MOST <= 0.5 && DARKEN < 0.6, "never a mirror, never black") };
        const { assert!(PUDDLE_FAR < crate::rain_cover::SQUARE * crate::rain_cover::SIDE as f32 / 2.0, "puddles inside the cover grid") };
    }

    /// rain_wet.wesl composed as Bevy composes it (the cover grid's and the first-person depth's
    /// modules resolved, either depth) validates with naga and binds what the layout has. The
    /// cover module is read from disk, so a checkout without it fails here, not at build time.
    #[test]
    fn the_shader_composes_and_validates_with_either_depth() {
        use crate::mesh_blend_shader_tests::{compose, vendored_modules};
        use bevy::shader::ShaderDefVal;
        let cover = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/rain_cover.wesl")).expect("rain_cover.wesl");
        let mut modules = vendored_modules();
        for (name, source) in [
            ("nvforever/rain_wet", include_str!("rain_wet.wesl").to_string()),
            ("nvforever/rain_cover", cover),
            ("nvf_assets/first_person_depth", include_str!("../../nvf-assets/src/first_person_depth.wesl").to_string()),
        ] {
            modules.push((format!("embedded://{name}.wesl"), source));
        }
        for multi in [false, true] {
            let defs = vec![ShaderDefVal::Bool("MULTISAMPLED".into(), multi)];
            let source = compose(&modules, "embedded://nvforever/rain_wet.wesl", &defs);
            let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("multi={multi}: {}", e.emit_to_string(&source)));
            assert!(module.entry_points.iter().any(|e| e.name == "rain_wet"), "multi={multi}");
            let bound: std::collections::BTreeSet<_> = module.global_variables.iter().filter_map(|(_, v)| v.binding.as_ref().map(|b| (b.group, b.binding))).collect();
            assert_eq!(bound, [(0, 0), (0, 1), (0, 2), (0, 3)].into(), "multi={multi}");
        }
    }
}
