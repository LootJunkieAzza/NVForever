//! Driving rain close by (`graphics.rs` switch `advanced-weather`; docs/design/weather-wind.md
//! §4 "Close by"). An engineering choice of NVForever's own, not a fact about the original game,
//! and never used to explain a difference from it [design].
//!
//! The game's thunderstorms have no precipitation model: their rain is a script's
//! [observed: NVDLC02ZVRainWeather has none], so without this a storm shows no drop near the
//! camera. This draws falling drops in a box about the camera wherever rain falls.
//!
//! - **Where** [design]: one non-indexed draw of `6 × N` vertices in the main pass of the main
//!   camera (only the camera that carries [`RainStreaks`]: not the water mirror, the scope or the
//!   map), among the blended draws, sorted as if [`SORT_DISTANCE`] away: after the distant rain
//!   (rain_haze.rs, at the front of the band), before what is nearer. Depth tested against the
//!   scene (reverse z, `GreaterEqual`), never written, so walls, the ground and the first-person
//!   weapon (its depth squeezed nearest, `first_person_depth.wesl`) hide the streaks behind them.
//!   No prepass and no motion vectors: a temporal resolve takes them as it takes the authored
//!   drops. The projection is jittered as the view's is (`TemporalJitter`), and the main pass's
//!   rectangle is the render size under an upscaler.
//! - **The drops** (rain_streaks.wesl): drop `i` has a hashed place in one of four nested boxes
//!   about the camera, [`REACH_BOX`] / 8, / 4 (= [`BOX`]), / 2 and / 1 (sides 800 to 6400 units,
//!   some 11 to 91 m across; the near box most densely filled), fixed in the world and wrapped
//!   into its box, so walking does not drag them; it is carried by a displacement summed on the
//!   CPU in f64 and kept within the largest box ([`advance_drops`]), whose side each box's divides
//!   whole, never velocity × elapsed, so a change of wind or speed never makes a drop jump. Three
//!   layers fall at [`LAYER_SPEEDS`] times the speed, each with its own displacement. The two
//!   far boxes' drops each stand for several (one would be under a fifth of a pixel wide): drawn
//!   wider, and faded in across the faces of the box inside theirs, which they leave to its own.
//! - **The fall**: [`crate::rain_haze::RAIN_FALL_SPEED`] (the sky's fall speed) times
//!   1 + [`STORM_FALL_GAIN`] × storm, and the wind's velocity times
//!   [`crate::weather_fx::DROP_AIR_SHARE`] across, at most [`crate::rain_haze::MAX_SLANT`] units
//!   across per unit of fall. A drop's streak lies along that velocity (relative to the world), as
//!   long as it falls in [`EXPOSURE`] seconds: short, so it reads as a drop and not as a line. A
//!   drop that falls through the box comes back as another one ([`fall_turns`]).
//! - **A drop's look** (rain_streaks.wesl): its own size, length, opacity and one of three kinds of
//!   brightness along the streak (an even smear, a wobbling drop's beats, a bright end thinning
//!   out); round ends, so one seen along its fall is a spot and not nothing; across it a dark side,
//!   a light side and a highlight, as a drop shows the scene around it small and upside down,
//!   where it is wide enough on the screen to show that, and their mean where it is not.
//! - **How many** ([`streak_count`], [`streak_opacity`]): by the intensity (rain_haze.rs
//!   `sky_fall`, rain only) and the storm (`WindState::storm`), from [`SHOWER_STREAKS`] to
//!   [`STORM_STREAKS`]; from [`AUTHORED_SHARE`] of that (a shower) to all of it (a full
//!   storm) where the weather's own precipitation model falls (weather_fx.rs), beside its drops. Curtains: each drop is kept by the
//!   gust field at its column (wind_field.wesl, carried by the wind), deeper in a storm
//!   ([`curtain_depth`], `curtain_keep`), so sheets of rain sweep by with the gusts.
//! - **Roofs** (rain_cover.rs, rain_cover_gpu.rs, rain_cover.wesl `nvf_rain_open`): a drop whose
//!   way down a known roof blocks is not drawn; a place not known draws, and so does one past the
//!   cover grid's ring (its texel slot holds another square, `nvf_rain_texel` reads 0: open).
//! - **The colour**: the camera's fog colour (`DistanceFog`) times [`scene_light`] (less under
//!   Physical lighting, where it is the bright horizon's), a little darker and lighter over the
//!   drop with a small highlight, at most some 1.4 times it in display values: a faint grey
//!   streak a little lighter than a dark scene behind it, going to the fog colour by the fog's
//!   share at the drop's distance; a lightning flash (`SkyState::flash`) lights them
//!   ([`FLASH_GAIN`]). Thin (the nearest some 2 main-pass pixels wide past 1.5 m, at least
//!   [`min_pixels`]), translucent, fading at their box's faces ([`EDGE_SHARE`]) and near the
//!   camera ([`NEAR`]).
//! - **Lamps** (rain_light.rs, rain_light.wesl `nvf_rain_light`): the lights near the camera add
//!   to a drop's colour, the most with the lamp behind the drop as seen, and turn its highlight
//!   to their side as far as their light outweighs the fog's; nothing with none near.
//! - **Off** (no draw queued): indoors, under water, snow, dry, dust or ash weathers, Advanced
//!   weather off (the component is taken off the camera), `NVF_RAIN_STREAKS=0`.
//!
//! Log lines: `rain streaks: N drawn, storm S` when they turn on and when the count changes by a
//! fifth; `rain streaks: off (reason)`; `rain streaks: first draw (...)` once.
//!
//! Cost [design, counted, not measured]: at most [`MAX_STREAKS`] × 6 = 204,000 vertices, each a
//! few dozen hashes, the gust field's two bands and a cover walk (the two far boxes' the coarse
//! one, `nvf_rain_open_coarse`, a quarter of the reads); drops not kept, faded out or inside
//! a far box's inner box collapse to one point before the cover is read. The streaks are under
//! a pixel to two wide and some dozens long: overdraw is a few percent of the screen even in a
//! full storm.

use crate::fly::FlyCam;
use crate::sky::SkyState;
use bevy::camera::MainPassResolutionOverride;
use bevy::core_pipeline::core_3d::{Transparent3d, TransparentSortingInfo3d, CORE_3D_DEPTH_FORMAT};
use bevy::ecs::query::ROQueryItem;
use bevy::ecs::system::SystemParamItem;
use bevy::math::{DVec2, DVec3};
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
use nvf_play::codemod_p2a::fnv_codemod::phase2a::PrecipitationKind;

/// The middle box about the camera the drops are wrapped in (Bevy x, y up, z; units) [design:
/// about 23 m across and 19 m high]. The drops' boxes nest about it ([`REACH`]): one half its
/// size (the near box), this one, twice and four times it. rain_haze.rs and rain_light.rs take
/// this box as "the streaks' box"; the drops reach [`REACH_BOX`].
pub const BOX_SIDE: f32 = 1600.0;
pub const BOX_HEIGHT: f32 = 1300.0;
pub const BOX: Vec3 = Vec3::new(BOX_SIDE, BOX_HEIGHT, BOX_SIDE);
/// The largest box against [`BOX`]: the boxes are [`BOX`] / 2, [`BOX`], 2 × and [`REACH`] ×
/// [`BOX`] (sides 800, 1600, 3200, 6400 units: some 11, 23, 46 and 91 m across) [design: the
/// drops reach out to some 45 m each way, where the fog takes them].
pub const REACH: f32 = 4.0;
/// The largest box (units). The CPU keeps the layers' shifts and falls within it, and the shader
/// divides it by 8, 4, 2 or 1 for a drop's own box: each divides it whole, so one shift serves
/// all four.
pub const REACH_BOX: Vec3 = Vec3::new(BOX_SIDE * REACH, BOX_HEIGHT * REACH, BOX_SIDE * REACH);
/// The share of each side over which drops fade out at the box's faces (each box its own)
/// [design].
pub const EDGE_SHARE: f32 = 0.12;
/// Distance from the camera (units) where streaks start to show and where they are full
/// [design: none in the player's face; the near plane is 5].
pub const NEAR: (f32, f32) = (30.0, 130.0);
/// Streaks drawn with a light shower in full and in a full thunderstorm, and the most ever,
/// where a heavy stretch of the storm is overhead [design: shared out over the four boxes as
/// rain_streaks.wesl `UP_TO_*` says, some 28 %, 26 %, 26 % and 20 % from the near box out; the
/// near two boxes keep about the drops they had when the rain reached only [`BOX`]].
pub const SHOWER_STREAKS: f32 = 2_600.0;
pub const STORM_STREAKS: f32 = 26_000.0;
pub const MAX_STREAKS: u32 = 34_000;
/// The share of a shower's drawn where the weather's own precipitation model falls too; a storm
/// takes more, a full one all of them [design: with this share alone a storm with its own drops
/// looked thinner than one without].
pub const AUTHORED_SHARE: f32 = 0.4;
/// Opacity of a streak's core in a shower and in a full storm, before the fades [design: a faint
/// translucent streak; 0.65 and 0.88 at first, whose drops read as solid white lines in a dark
/// storm under Physical lighting].
pub const OPACITY_SHOWER: f32 = 0.6;
pub const OPACITY_STORM: f32 = 0.85;
/// A middling drop's width (units; the shader's drops run from 0.6 to 1.3 times it, the fast
/// layer's a little more) [design: about 3.5 mm, so the largest near drop is some 2 render
/// pixels wide 1.5 m away at a 960-line main pass; 0.8 at first, several pixels wide near by].
pub const WIDTH: f32 = 0.42;
/// The fewest pixels of the output a drop is drawn wide, and the fewest of the main pass's under
/// an upscaler; a narrower one is widened and made fainter alike ([`min_pixels`]) [design: 1.1
/// main-pass pixels at first, 1.65 output pixels once a 960-line pass was upscaled to 1440].
pub const MIN_PIXELS: f32 = 1.0;
pub const MIN_RENDER_PIXELS: f32 = 0.75;
/// The light a drop gathers against the fog's colour under Physical lighting (linear), where the
/// fog colour is the bright horizon's and the lit ground is far darker [design; a constant, not a
/// measure of the scene: see [`scene_light`]].
pub const PHYSICAL_SCENE: f32 = 0.9;
/// How long a streak is: the way its drop falls in this many seconds [design: some
/// two fifths of a frame at 60 a second, some 7 units at a storm's speed, so a drop is seen as a drop on its way
/// and not as a line; 0.06 at first, whose streaks read as white lines, and 0.013 still did near
/// by].
pub const EXPOSURE: f32 = 0.0065;
/// The fall speed's rise in a full storm [design: heavier drops and downdrafts].
pub const STORM_FALL_GAIN: f32 = 0.3;
/// The three layers' speeds (times the fall) [design: no single sheet of drops].
pub const LAYER_SPEEDS: [f32; 3] = [0.85, 1.0, 1.15];
/// How deep the curtains cut: in a shower and in a full storm [design].
pub const CURTAIN_SHOWER: f32 = 0.25;
pub const CURTAIN_STORM: f32 = 0.85;
/// The gust (0-1) where the curtains start and are full, and what is kept in a lull
/// (rain_streaks.wesl, the same) [design].
#[cfg(test)]
pub const CURTAIN_FROM: f32 = 0.3;
#[cfg(test)]
pub const CURTAIN_TO: f32 = 0.7;
#[cfg(test)]
pub const CURTAIN_FLOOR: f32 = 0.35;
/// A lightning flash's light on the streaks, times their opacity [design: lit with the scene, not
/// white against it].
pub const FLASH_GAIN: f32 = 0.4;
/// The sort distance: as if the streaks were this far away [design].
pub const SORT_DISTANCE: f32 = 600.0;
/// A change of the count worth a log line: a fifth, and at least this many [design].
const TELL_STEP: u32 = 100;

/// The test aid `NVF_RAIN_STREAKS=0`.
static AID_OFF: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("NVF_RAIN_STREAKS").is_ok_and(|v| matches!(v.trim(), "0" | "off")));

/// Streaks drawn: by the intensity (0-1) and the storm (0-1); a share of it where the weather's
/// own drops fall; at most [`MAX_STREAKS`].
pub fn streak_count(intensity: f32, storm: f32, authored: bool) -> u32 {
    let i = if intensity.is_finite() { intensity.clamp(0.0, 1.0) } else { 0.0 };
    let s = if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 };
    let n = i * (SHOWER_STREAKS + (STORM_STREAKS - SHOWER_STREAKS) * s) * if authored { AUTHORED_SHARE + (1.0 - AUTHORED_SHARE) * s } else { 1.0 };
    (n.round() as u32).min(MAX_STREAKS)
}

/// A streak's core opacity: a shower's, half of it at a trace of rain, rising with the storm.
pub fn streak_opacity(intensity: f32, storm: f32) -> f32 {
    let i = if intensity.is_finite() { intensity.clamp(0.0, 1.0) } else { 0.0 };
    let s = if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 };
    OPACITY_SHOWER * (0.5 + 0.5 * i) + (OPACITY_STORM - OPACITY_SHOWER) * s
}

/// The fewest main-pass pixels a drop is drawn wide when the main pass is `render_height` lines
/// and the output `output_height`: [`MIN_PIXELS`] of the output, never under
/// [`MIN_RENDER_PIXELS`] of the main pass (1 with no upscaler; 0.75 at 960 lines to 1440).
pub fn min_pixels(render_height: f32, output_height: f32) -> f32 {
    let scale = if render_height.is_finite() && output_height.is_finite() && render_height >= 1.0 && output_height >= 1.0 { render_height / output_height } else { 1.0 };
    (MIN_PIXELS * scale).max(MIN_RENDER_PIXELS)
}

/// What the fog colour is multiplied by for the light a drop stands in (linear): under Physical
/// lighting [`PHYSICAL_SCENE`] (the fog colour is the horizon's there, sky.rs), else 1 [design].
/// [hypothesis: the lit scene's own brightness (the eye adaptation's exposure, or the sky's
/// ambient light at the camera) would be the better measure; neither reaches this uniform].
pub fn scene_light(physical: bool) -> f32 {
    if physical { PHYSICAL_SCENE } else { 1.0 }
}

/// How deep the curtains cut (0-1) in a storm of `storm`.
pub fn curtain_depth(storm: f32) -> f32 {
    let s = if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 };
    CURTAIN_SHOWER + (CURTAIN_STORM - CURTAIN_SHOWER) * s
}

/// The share of drops kept where the gust is `gust` (rain_streaks.wesl, the same arithmetic).
#[cfg(test)]
pub fn curtain_keep(gust: f32, depth: f32) -> f32 {
    let t = ((gust - CURTAIN_FROM) / (CURTAIN_TO - CURTAIN_FROM)).clamp(0.0, 1.0);
    let crest = t * t * (3.0 - 2.0 * t);
    1.0 - (1.0 - CURTAIN_FLOOR) * (1.0 - crest) * depth.clamp(0.0, 1.0)
}

/// The fall speed in a storm.
pub fn storm_fall_speed(speed: f32, storm: f32) -> f32 {
    let s = if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 };
    speed * (1.0 + STORM_FALL_GAIN * s)
}

/// The streaks' velocity at layer speed 1 (Bevy world x, y up, z; units a second): down at the
/// fall speed, across with the wind's share, leaning at most `MAX_SLANT`.
pub fn streak_velocity(wind: Vec2, fall: f32) -> Vec3 {
    if !fall.is_finite() || fall <= 0.0 {
        return Vec3::ZERO;
    }
    let across = crate::rain_haze::slant(wind * crate::weather_fx::DROP_AIR_SHARE, fall) * fall;
    Vec3::new(across.x, -fall, across.y)
}

/// A layer's displacement moved on by `velocity` for `dt` seconds, kept within [`REACH_BOX`]:
/// summed, so a change of wind changes the way it goes from now on, never where it is.
pub fn advance_drops(disp: DVec3, velocity: DVec3, dt: f64) -> DVec3 {
    let step = velocity * dt;
    if !step.is_finite() || !dt.is_finite() || dt <= 0.0 {
        return disp;
    }
    within_reach(disp + step)
}

/// What the shader adds to a drop's hashed place (0..1 of its box) to wrap it into its box about
/// `cam`: the displacement less the largest box's low corner, within [`REACH_BOX`]. Every box's
/// side divides the largest's whole, so the same shift wraps each of them about the camera.
pub fn box_shift(disp: DVec3, cam: DVec3) -> DVec3 {
    within_reach(disp - cam + REACH_BOX.as_dvec3() * 0.5)
}

/// The largest box's falls are counted within this (a box of an eighth of its height counts
/// within 8 ×: 524,288, under 2^24, so the shader's f32 `turns × 8 + floor(down)` stays a whole
/// number exactly).
const TURNS: i64 = 65_536;

/// A layer's vertical shift within [`REACH_BOX`] and how many of its heights it has gone (within
/// [`TURNS`]), from all it has fallen: a drop that wraps is another drop, its column drawn anew.
pub fn fall_turns(fallen: f64, cam_y: f64) -> (f32, f32) {
    let height = f64::from(REACH_BOX.y);
    let at = fallen - cam_y + 0.5 * height;
    if !at.is_finite() {
        return (0.0, 0.0);
    }
    let (turn, rest) = (at.div_euclid(height), at.rem_euclid(height) as f32);
    // A remainder that rounds up to the height is the next turn's start.
    let (turn, rest) = if rest >= REACH_BOX.y { (turn + 1.0, 0.0) } else { (turn, rest) };
    (rest, (turn as i64).rem_euclid(TURNS) as f32)
}

/// How much of the sun comes through (0-1) for the drops' highlights: none below the horizon,
/// little in a storm [design].
pub fn sun_through(elevation_y: f32, storm: f32) -> f32 {
    let s = if storm.is_finite() { storm.clamp(0.0, 1.0) } else { 0.0 };
    if elevation_y.is_finite() { (elevation_y * 5.0).clamp(0.0, 1.0) * (1.0 - 0.8 * s) } else { 0.0 }
}

/// `v` within [0, REACH_BOX) each way (a remainder that rounds up to the side is 0).
fn within_reach(v: DVec3) -> DVec3 {
    let size = REACH_BOX.as_dvec3();
    let r = v.rem_euclid(size);
    DVec3::select(r.cmpge(size), DVec3::ZERO, r)
}

/// The shader's divisors of [`REACH_BOX`], from the near box out (rain_streaks.wesl `div`).
#[cfg(test)]
pub const DIVS: [f32; 4] = [8.0, 4.0, 2.0, 1.0];

/// A drop's place relative to the camera from its hashed place `r` (0..1 each way) and the
/// layer's shift, in the box [`REACH_BOX`] / `div` (rain_streaks.wesl, the same arithmetic).
#[cfg(test)]
pub fn drop_offset(r: Vec3, shift: Vec3, div: f32) -> Vec3 {
    let size = REACH_BOX / div;
    let q = r + shift / size;
    (q - q.floor()) * size - size * 0.5
}

/// How much rain (not snow) falls (0-1): a code mod's layer in place of the weather's, else
/// the two weathers of a change, their rain shares joined as rain_haze.rs `sky_fall` joins them.
pub fn rain_intensity(sky: &SkyState) -> f32 {
    use crate::rain_haze::{fall_kind, fall_share, Kind};
    use crate::weather_fx::Role;
    if sky.interior.is_some() {
        return 0.0;
    }
    if let Some(spec) = sky.codemod_override.as_deref().and_then(|o| o.precipitation) {
        return if matches!(spec.kind, PrecipitationKind::Rain) && spec.density > 0.0 { 1.0 } else { 0.0 };
    }
    let progress = if sky.fade.is_finite() { sky.fade.clamp(0.0, 1.0) } else { 1.0 };
    let rain = |w: &fnv_world::sky::Weather, role: Role| if fall_kind(w) == Some(Kind::Rain) { fall_share(w, role) } else { 0.0 };
    let clear = match &sky.prev {
        Some(prev) => (1.0 - rain(&sky.weather, Role::Incoming(progress))) * (1.0 - rain(prev, Role::Outgoing(progress))),
        None => 1.0 - rain(&sky.weather, Role::Steady),
    };
    (1.0 - clear).clamp(0.0, 1.0)
}

/// Why no streaks are drawn ("" when they are).
pub fn off_reason(aid_off: bool, sky: &SkyState, under_water: bool) -> &'static str {
    if aid_off {
        return "NVF_RAIN_STREAKS=0";
    }
    if sky.interior.is_some() {
        return "indoors";
    }
    if under_water {
        return "under water";
    }
    if rain_intensity(sky) > 0.0 {
        ""
    } else if crate::rain_haze::sky_fall(sky).intensity > 0.0 {
        "snow"
    } else {
        "nothing falls"
    }
}

/// Whether a change from `last` to `now` (count, reason) is worth a log line.
fn worth_telling(last: Option<(u32, &'static str)>, now: (u32, &'static str)) -> bool {
    let Some(last) = last else { return true };
    if last.1 != now.1 {
        return true;
    }
    now.1.is_empty() && last.0.abs_diff(now.0) > (last.0 / 5).max(TELL_STEP)
}

/// Close-by rain on a camera, kept up to date by [`follow_weather`] (rain_streaks.wesl
/// `Streaks`, the same fields in the same order).
#[derive(Component, ExtractComponent, Clone, Copy, Default, ShaderType)]
#[extract_app(bevy::render::RenderApp)]
pub struct RainStreaks {
    /// Clip space from world offsets about the camera: the view's (jittered) projection and its
    /// rotation, no translation (the render world's, [`fit_view`]).
    pub clip_from_local: Mat4,
    /// xyz: the camera's place; w: the streaks drawn.
    pub origin: Vec4,
    /// xyz: [`REACH_BOX`] (the largest box); w: [`EDGE_SHARE`].
    pub size: Vec4,
    /// The layers: xyz the shift ([`box_shift`]), w the layer's speed.
    pub layer0: Vec4,
    pub layer1: Vec4,
    pub layer2: Vec4,
    /// xyz: the velocity at layer speed 1 (units a second); w: [`EXPOSURE`].
    pub velocity: Vec4,
    /// x: the opacity; y: [`WIDTH`]; z: the fewest main-pass pixels wide ([`min_pixels`], the
    /// render world's, [`fit_view`]); w: the fog colour's share in a drop's light
    /// ([`scene_light`]).
    pub look: Vec4,
    /// xy: [`NEAR`]; z: the projection's y scale (render world); w: 1 to read the cover.
    pub near: Vec4,
    /// xy: the main pass's origin in the target (pixels); zw: its size (render world).
    pub viewport: Vec4,
    /// rgb: the fog colour (linear); w: 1 to blend in display values.
    pub colour: Vec4,
    /// rgb: the flash times [`FLASH_GAIN`] (linear); w: unused.
    pub flash: Vec4,
    /// The game's fog: near, far, power, strength.
    pub fog: Vec4,
    /// xy: the gusts' carried displacement (within their period); z: the wind's strength; w:
    /// [`curtain_depth`].
    pub gust: Vec4,
    /// Each layer's falls through the box ([`fall_turns`]); w: unused.
    pub turns: Vec4,
    /// xyz: the way to the sun; w: how much of it comes through ([`sun_through`]).
    pub sun: Vec4,
}

impl RainStreaks {
    /// The streaks drawn.
    pub fn count(&self) -> u32 {
        if self.origin.w.is_finite() && self.origin.w >= 1.0 {
            (self.origin.w as u32).min(MAX_STREAKS)
        } else {
            0
        }
    }
}

pub struct RainStreaksPlugin;

impl Plugin for RainStreaksPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "rain_streaks.wesl");
        app.add_plugins((ExtractComponentPlugin::<RainStreaks>::default(), UniformComponentPlugin::<RainStreaks>::default()))
            .add_systems(PostUpdate, follow_weather.after(crate::rain_haze::follow_weather).after(bevy::camera::CameraUpdateSystems).after(bevy::transform::TransformSystems::Propagate));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .add_render_command::<Transparent3d, DrawStreaks>()
            .add_systems(RenderStartup, init_pipelines)
            .add_systems(
                Render,
                (
                    fit_view.in_set(RenderSystems::PrepareViews).after(crate::upscaler::prep::prepare),
                    queue_streaks.in_set(RenderSystems::Queue),
                    prepare_bind_groups.in_set(RenderSystems::PrepareBindGroups),
                ),
            );
    }
}

/// What [`follow_weather`] keeps between frames.
#[derive(Default)]
pub(crate) struct Follow {
    /// The layers' displacements, within [`REACH_BOX`].
    disp: [DVec3; 3],
    /// How far each layer has fallen in all (units, downwards negative; an f64 keeps it to well
    /// under a thousandth for years).
    fallen: [f64; 3],
    /// What was last logged: the count, the reason it is off.
    told: Option<(u32, &'static str)>,
}

/// Each frame: the rain, the storm, the wind and the camera into the camera's [`RainStreaks`];
/// the cover grid's texels when they changed; a log line when the streaks turn on or off and when
/// their count changes by a fifth.
#[allow(clippy::type_complexity)]
pub(crate) fn follow_weather(
    (sky, wind, submerged, fx, cover, local): (
        Option<Res<SkyState>>,
        Option<Res<crate::wind_field::WindState>>,
        Option<Res<crate::underwater::CameraSubmerged>>,
        Option<Res<crate::weather_fx::WeatherFx>>,
        Option<Res<crate::rain_cover::RainCover>>,
        Option<Res<crate::rain_haze::LocalRain>>,
    ),
    time: Res<Time<Virtual>>,
    mut cams: Query<(&GlobalTransform, Option<&DistanceFog>, &mut RainStreaks), With<FlyCam>>,
    mut state: Local<Follow>,
) {
    let (Some(sky), Ok((gt, fog, mut streaks))) = (sky, cams.single_mut()) else {
        state.told = None;
        return;
    };
    let under = submerged.is_some_and(|s| s.0);
    let off = off_reason(*AID_OFF, &sky, under);
    let intensity = if off.is_empty() { rain_intensity(&sky) } else { 0.0 };
    let storm = wind.as_deref().map_or(0.0, crate::wind_field::WindState::storm);
    let authored = fx.as_deref().is_some_and(crate::weather_fx::WeatherFx::precipitation_falls);
    // Heavier while a heavy stretch of the storm is over the camera (rain_haze.rs `LocalRain`).
    let share = local.as_deref().map_or(1.0, |l| if l.known && l.share.is_finite() { l.share.clamp(0.0, crate::storm_front::SHARE_MOST) } else { 1.0 });
    let count = ((streak_count(intensity, storm, authored) as f32 * share).round() as u32).min(MAX_STREAKS);
    let off = if off.is_empty() && count == 0 { "nothing falls" } else { off };
    let now = (if off.is_empty() { count } else { 0 }, off);
    if worth_telling(state.told, now) {
        if off.is_empty() {
            info!("rain streaks: {count} drawn, storm {storm:.2}");
        } else {
            info!("rain streaks: off ({off})");
        }
        state.told = Some(now);
    }

    // The drops fall on whether or not they are drawn, so a shower comes in falling.
    let fall = storm_fall_speed(crate::rain_haze::sky_fall(&sky).speed.max(crate::rain_haze::RAIN_FALL_SPEED), storm);
    let air = wind.as_deref().map_or(Vec2::ZERO, crate::wind_field::WindState::velocity);
    let velocity = streak_velocity(air, fall);
    let dt = time.delta_secs_f64();
    let state = &mut *state;
    for ((d, fallen), speed) in state.disp.iter_mut().zip(&mut state.fallen).zip(LAYER_SPEEDS) {
        *d = advance_drops(*d, (velocity * speed).as_dvec3(), dt);
        let step = f64::from(velocity.y * speed) * dt;
        if step.is_finite() {
            *fallen += step;
        }
    }
    if !off.is_empty() {
        if streaks.origin.w != 0.0 {
            streaks.origin.w = 0.0;
        }
        return;
    }

    let cam = gt.translation();
    let falls = state.fallen.map(|f| fall_turns(f, f64::from(cam.y)));
    let shift = |k: usize| {
        let s = box_shift(state.disp[k], cam.as_dvec3()).as_vec3();
        Vec4::new(s.x, falls[k].0, s.z, LAYER_SPEEDS[k])
    };
    let sun = sky.sun_dir();
    let (air_fog, colour, display) = crate::medium_air_grid::camera_air_fog(fog);
    let flash = Vec3::from_array(sky.flash) * FLASH_GAIN;
    let (carried, strength) = wind.as_deref().map_or((Vec2::ZERO, 0.0), |w| (w.drift().rem_euclid(DVec2::splat(crate::rain_haze::NOISE_PERIOD)).as_vec2(), w.strength()));
    // The render world's ([`fit_view`]).
    let clip_from_local = streaks.clip_from_local;
    *streaks = RainStreaks {
        clip_from_local,
        origin: cam.extend(count as f32),
        size: REACH_BOX.extend(EDGE_SHARE),
        layer0: shift(0),
        layer1: shift(1),
        layer2: shift(2),
        velocity: velocity.extend(EXPOSURE),
        // z: the render world's ([`fit_view`]); this value only until it runs.
        look: Vec4::new(streak_opacity(intensity, storm), WIDTH, MIN_PIXELS, scene_light(nvf_assets::authored::physical_pbr())),
        near: Vec4::new(NEAR.0, NEAR.1, 1.0, if cover.is_some() { 1.0 } else { 0.0 }),
        viewport: Vec4::new(0.0, 0.0, 1.0, 1.0),
        colour: colour.extend(if display { 1.0 } else { 0.0 }),
        flash: flash.extend(0.0),
        fog: Vec4::new(air_fog.near, air_fog.far, air_fog.power, air_fog.strength),
        gust: Vec4::new(carried.x, carried.y, strength, curtain_depth(storm)),
        turns: Vec4::new(falls[0].1, falls[1].1, falls[2].1, 0.0),
        sun: sun.extend(sun_through(sun.y, storm)),
    };
}

/// The view's jittered projection and rotation, its main pass's rectangle (the render size
/// under an upscaler), its y scale and the fewest main-pass pixels a drop is drawn wide, before
/// the uniform is written (`PrepareResources`). The jitter is the one Bevy's view uniform takes
/// (`TemporalJitter` over the main pass's size, set by upscaler/prep.rs `prepare` before this),
/// so the drops are tested against a depth drawn with the same projection.
fn fit_view(mut views: Query<(&mut RainStreaks, &ExtractedView, Option<&TemporalJitter>, Option<&MainPassResolutionOverride>)>) {
    for (mut streaks, view, jitter, resolution) in &mut views {
        let viewport = view.main_pass_viewport(resolution).as_vec4().max(Vec4::new(0.0, 0.0, 1.0, 1.0));
        let mut clip_from_view = view.clip_from_view;
        if let Some(jitter) = jitter {
            jitter.jitter_projection(&mut clip_from_view, viewport.zw());
        }
        let mut view_from_world = Mat4::from(view.world_from_view.affine().inverse());
        // Offsets about the camera: the rotation alone.
        view_from_world.w_axis = Vec4::W;
        streaks.clip_from_local = clip_from_view * view_from_world;
        streaks.viewport = viewport;
        streaks.near.z = clip_from_view.y_axis.y.abs().max(1e-4);
        // The view's own rectangle is the output's; the main pass's the render size.
        streaks.look.z = min_pixels(viewport.w, view.viewport.w as f32);
    }
}

#[derive(Resource)]
pub(crate) struct StreakPipelines {
    layout: BindGroupLayoutDescriptor,
    base: RenderPipelineDescriptor,
    /// By the target's format and its samples.
    ids: HashMap<(TextureFormat, u32), CachedRenderPipelineId>,
}

/// The draw's bindings for a view this frame; absent while it draws nothing.
#[derive(Component)]
pub(crate) struct StreakBind {
    group: BindGroup,
}

fn init_pipelines(mut commands: Commands, assets: Res<AssetServer>) {
    // rain_streaks.wesl's bindings 0-2, in order: the uniform, the cover texture, the light table
    // (both read with textureLoad in the vertex stage: no sampler, no storage buffer).
    let layout = BindGroupLayoutDescriptor::new(
        "rain_streaks_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::VERTEX_FRAGMENT,
            (uniform_buffer::<RainStreaks>(true), texture_2d(TextureSampleType::Float { filterable: false }), texture_2d(TextureSampleType::Float { filterable: false })),
        ),
    );
    let shader = assets.load("embedded://nvforever/rain_streaks.wesl");
    let base = RenderPipelineDescriptor {
        label: Some("rain_streaks_pipeline".into()),
        layout: vec![layout.clone()],
        vertex: VertexState { shader: shader.clone(), entry_point: Some("rain_streaks_vertex".into()), ..default() },
        fragment: Some(FragmentState { shader, entry_point: Some("rain_streaks_fragment".into()), ..default() }),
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
    commands.insert_resource(StreakPipelines { layout, base, ids: HashMap::default() });
}

/// One draw for each view the streaks fall in; none otherwise.
fn queue_streaks(
    draws: Res<DrawFunctions<Transparent3d>>,
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<StreakPipelines>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    views: Query<(Entity, &ExtractedView, &Msaa, &RainStreaks)>,
) {
    for (entity, view, msaa, streaks) in &views {
        if streaks.count() == 0 {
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
            // A phase keeps one item to a key: the distant rain's (rain_haze.rs) is the camera's own.
            entity: (entity, MainEntity::from(Entity::PLACEHOLDER)),
            draw_function: draws.read().id::<DrawStreaks>(),
            batch_range: 0..1,
            extra_index: PhaseItemExtraIndex::None,
            indexed: false,
        });
    }
}

fn prepare_bind_groups(
    mut commands: Commands,
    pipelines: Res<StreakPipelines>,
    (cover, light): (Option<Res<crate::rain_cover_gpu::CoverGpu>>, Option<Res<crate::rain_light::RainLightGpu>>),
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    uniforms: Res<ComponentUniforms<RainStreaks>>,
    views: Query<(Entity, &RainStreaks, Has<StreakBind>)>,
) {
    for (entity, streaks, bound) in &views {
        let (Some(uniform), Some(cover), Some(light)) = (uniforms.uniforms().binding().filter(|_| streaks.count() > 0), cover.as_deref(), light.as_deref()) else {
            if bound {
                commands.entity(entity).remove::<StreakBind>();
            }
            continue;
        };
        let layout = cache.get_bind_group_layout(&pipelines.layout);
        let group = device.create_bind_group("rain_streaks_bind_group", &layout, &BindGroupEntries::sequential((uniform, &cover.view, &light.view)));
        commands.entity(entity).insert(StreakBind { group });
    }
}

type DrawStreaks = (SetItemPipeline, DrawStreakQuads);

/// Six vertices a streak, pulled by index.
struct DrawStreakQuads;

impl RenderCommand<Transparent3d> for DrawStreakQuads {
    type Param = ();
    type ViewQuery = (Option<&'static StreakBind>, Option<&'static DynamicUniformIndex<RainStreaks>>, Option<&'static RainStreaks>);
    type ItemQuery = ();

    fn render<'w>(
        _: &Transparent3d,
        (bind, index, streaks): ROQueryItem<'w, '_, Self::ViewQuery>,
        _: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        _: SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let (Some(bind), Some(index), Some(streaks)) = (bind, index, streaks) else { return RenderCommandResult::Skip };
        let n = streaks.count();
        if n == 0 {
            return RenderCommandResult::Skip;
        }
        pass.set_bind_group(0, &bind.group, &[index.index()]);
        pass.draw(0..n * 6, 0..1);
        if !DRAWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
            info!("rain streaks: first draw ({n} streaks, {}x{})", streaks.viewport.z, streaks.viewport.w);
        }
        RenderCommandResult::Success
    }
}

/// It has drawn once in this run (its one-time log line).
static DRAWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_world::sky::Weather;

    const RAINY: u8 = 4;
    const SNOW: u8 = 8;

    fn sky_with(w: Weather) -> SkyState {
        let mut sky = SkyState::default();
        sky.weather = w;
        sky.fade = 1.0;
        sky
    }

    /// A thunderstorm without a rain model of its own.
    fn storm_weather() -> Weather {
        Weather { rainy: true, lightning_frequency: 140, ..default() }
    }

    #[test]
    fn the_count_and_opacity_rise_with_the_rain_and_the_storm() {
        assert_eq!(streak_count(0.0, 1.0, false), 0);
        assert_eq!(streak_count(1.0, 0.0, false), SHOWER_STREAKS as u32);
        assert_eq!(streak_count(1.0, 1.0, false), STORM_STREAKS as u32);
        let light = streak_count(0.2, 0.0, false);
        assert!((200..=1500).contains(&light), "a light shower: some hundreds, {light}");
        let middling = streak_count(1.0, crate::wind_field::storminess(&storm_weather()), false);
        assert!(middling > 16_450 && middling < 22_550, "a middling storm {middling}");
        assert_eq!(streak_count(1.0, 0.0, true), (SHOWER_STREAKS * AUTHORED_SHARE).round() as u32, "a shower beside the authored drops");
        assert_eq!(streak_count(1.0, 1.0, true), STORM_STREAKS as u32, "a full storm beside them");
        assert_eq!(streak_count(f32::NAN, 1.0, false), 0);
        assert!(streak_count(5.0, 5.0, false) <= MAX_STREAKS);
        let mut last = (0, 0.0);
        for k in 0..=10 {
            let x = k as f32 / 10.0;
            let now = (streak_count(x, x, false), streak_opacity(x, x));
            assert!(now.0 >= last.0 && now.1 >= last.1, "{x}");
            last = now;
        }
        assert!(streak_opacity(1.0, 1.0) <= 0.9, "a faint streak, seen through: {}", streak_opacity(1.0, 1.0));
        assert!((streak_opacity(1.0, 1.0) - OPACITY_STORM).abs() < 1e-6);
        assert!(streak_opacity(0.0, 0.0) > 0.0 && streak_opacity(1.0, 0.0) == OPACITY_SHOWER);
        // The most drawn has room over a full storm for a heavy stretch overhead.
        const { assert!(MAX_STREAKS as f32 >= STORM_STREAKS * 1.3) };
    }

    /// A drop is never under a pixel of the output wide, nor under MIN_RENDER_PIXELS of the
    /// main pass: 1 with no upscaler, 0.75 for a 960-line pass shown at 1440.
    #[test]
    fn the_fewest_pixels_follow_the_upscaler() {
        assert_eq!(min_pixels(1440.0, 1440.0), MIN_PIXELS);
        assert_eq!(min_pixels(960.0, 1440.0), MIN_RENDER_PIXELS);
        assert!((min_pixels(1200.0, 1440.0) - 1200.0 / 1440.0).abs() < 1e-6);
        assert_eq!(min_pixels(0.0, 1440.0), MIN_PIXELS, "a size not known: the output's");
        assert_eq!(min_pixels(f32::NAN, 1440.0), MIN_PIXELS);
        // At the minimum, an output pixel and a half at most.
        assert!(min_pixels(960.0, 1440.0) * 1440.0 / 960.0 < 1.2);
    }

    /// The drops gather less of the fog's colour under Physical lighting, where it is the
    /// horizon's; never nothing, never more than it.
    #[test]
    fn the_drops_are_lit_by_the_scene() {
        assert_eq!(scene_light(false), 1.0);
        assert!(scene_light(true) > 0.0 && scene_light(true) < 1.0);
    }

    /// The nearest drops past 1.5 m are some 2 main-pass pixels wide at most at 960 lines
    /// (a 75° field of view): the largest drop of the fast layer (rain_streaks.wesl
    /// `DROP_LARGE`, the layer factor 0.4 + 0.6 × 1.15).
    #[test]
    fn a_near_drop_is_thin() {
        let source = include_str!("rain_streaks.wesl").replace("\r\n", "\n");
        assert!(source.contains("const DROP_LARGE: f32 = 1.3;"));
        let largest = WIDTH * 1.3 * (0.4 + 0.6 * LAYER_SPEEDS[2]);
        let y_scale = 1.0 / 37.5f32.to_radians().tan();
        let pixel = 2.0 * 105.0 / (y_scale * 960.0);
        assert!(largest / pixel < 3.8, "{} pixels", largest / pixel);
    }

    /// Each box's side divides the largest's whole, so one shift and one count of falls serve all
    /// four, and the middle box is the one other files call the streaks' box.
    #[test]
    fn the_boxes_nest_in_the_largest() {
        for div in DIVS {
            let size = REACH_BOX / div;
            assert_eq!(size * div, REACH_BOX);
            assert_eq!(size.fract(), Vec3::ZERO, "{div}");
        }
        assert_eq!(REACH_BOX / 4.0, BOX);
        // The turns times the most boxes stay exact in f32 (the shader's arithmetic).
        const { assert!((TURNS as f32) * DIVS[0] + 9.0 < 16_777_216.0) };
        let source = include_str!("rain_streaks.wesl").replace("\r\n", "\n");
        for line in ["const UP_TO_NEAR: f32 = 0.28;", "const UP_TO_MIDDLE: f32 = 0.54;", "const UP_TO_FAR: f32 = 0.8;", "const WIDEN_FAR: f32 = 2.2;", "const WIDEN_FARTHEST: f32 = 4.5;"] {
            assert!(source.contains(line), "{line}");
        }
        assert!(source.contains("div = 8.0;") && source.contains("div = 4.0;") && source.contains("div = 2.0;") && source.contains("var div = 1.0;"));
    }

    #[test]
    fn the_curtains_cut_deeper_in_a_storm() {
        assert!(curtain_depth(1.0) > curtain_depth(0.0));
        assert_eq!(curtain_keep(0.0, 0.0), 1.0, "no curtains, all kept");
        assert_eq!(curtain_keep(1.0, 1.0), 1.0, "a gust's crest keeps all");
        assert!((curtain_keep(0.0, 1.0) - CURTAIN_FLOOR).abs() < 1e-6, "a lull keeps the floor");
        let mut last = 0.0;
        for k in 0..=20 {
            let g = k as f32 / 20.0;
            let keep = curtain_keep(g, curtain_depth(0.72));
            assert!(keep >= last && (0.0..=1.0).contains(&keep), "{g}");
            last = keep;
        }
        // A storm's curtains: the lull keeps much less than the crest.
        let d = curtain_depth(0.72);
        assert!(curtain_keep(0.2, d) < 0.6 * curtain_keep(0.8, d));
    }

    /// A turn of the wind changes where the drops go from then on, never where they are; the
    /// steps are the velocity's, the short way round the box.
    #[test]
    fn a_turn_of_the_wind_does_not_move_the_drops() {
        let mut d = DVec3::ZERO;
        let fall = storm_fall_speed(crate::rain_haze::RAIN_FALL_SPEED, 1.0);
        for k in 0..2000 {
            let a = (k as f32 / 500.0).min(1.0) * std::f32::consts::PI;
            let v = streak_velocity(Vec2::new(a.cos(), a.sin()) * 1200.0, fall).as_dvec3();
            let next = advance_drops(d, v, 1.0 / 60.0);
            let mut step = next - d;
            step -= (step / REACH_BOX.as_dvec3()).round() * REACH_BOX.as_dvec3();
            assert!((step - v / 60.0).length() < 1e-6, "{k}: {step}");
            assert!(next.cmpge(DVec3::ZERO).all() && next.cmplt(REACH_BOX.as_dvec3()).all());
            d = next;
        }
        // The same frame, another wind: nothing moves until time passes.
        assert_eq!(advance_drops(d, DVec3::new(5000.0, -900.0, 0.0), 0.0), d);
        assert_eq!(advance_drops(d, DVec3::NAN, 1.0), d);
    }

    /// The drops are fixed in the world: a camera moving inside a box sees every drop that stays
    /// in it where it was, in each of the four boxes from the one shift.
    #[test]
    fn walking_does_not_drag_the_drops() {
        let disp = DVec3::new(123.0, 456.0, 789.0);
        let cam = DVec3::new(10_000.0, 250.0, -40_000.0);
        let moved = cam + DVec3::new(40.0, -10.0, 25.0);
        for div in DIVS {
            for r in [Vec3::new(0.5, 0.5, 0.5), Vec3::new(0.3, 0.7, 0.45), Vec3::new(0.6, 0.4, 0.55)] {
                let before = cam.as_vec3() + drop_offset(r, box_shift(disp, cam).as_vec3(), div);
                let after = moved.as_vec3() + drop_offset(r, box_shift(disp, moved).as_vec3(), div);
                assert!((before - after).length() < 0.05, "{div} {r}: {before} {after}");
                // Within its box about the camera.
                assert!(drop_offset(r, box_shift(disp, cam).as_vec3(), div).abs().cmple(REACH_BOX / div * 0.5).all());
            }
            // The fall moves every drop down by what it fell.
            let r = Vec3::splat(0.5);
            let fell = DVec3::new(0.0, -30.0, 0.0);
            let a = drop_offset(r, box_shift(disp, cam).as_vec3(), div);
            let b = drop_offset(r, box_shift(disp + fell, cam).as_vec3(), div);
            assert!((b - a - fell.as_vec3()).length() < 0.05, "{div}: {a} {b}");
        }
    }

    /// The vertical shift is the largest box's, and in each box a drop that wraps counts one
    /// more fall (the shader's `turns * div + floor(down)` within `TURNS * div`), and one that
    /// stays in its box keeps its count wherever the camera goes, the largest box's wrap
    /// included.
    #[test]
    fn a_drop_that_wraps_is_another_drop() {
        for div in DIVS {
            let height = REACH_BOX.y / div;
            let turn = |r: f32, (shift, turns): (f32, f32)| (turns * div + (r + shift / height).floor()).rem_euclid(TURNS as f32 * div);
            let mut fallen = 0.0f64;
            let mut last: Option<(f32, f32)> = None;
            let mut wraps = 0;
            for k in 0..4000 {
                fallen -= 17.3;
                let at = fall_turns(fallen, f64::from(k) * 0.5);
                let offset = drop_offset(Vec3::splat(0.37), Vec3::new(0.0, at.0, 0.0), div).y;
                let now = (offset, turn(0.37, at));
                if let Some(last) = last {
                    let wrapped = now.0 > last.0 + 100.0;
                    wraps += usize::from(wrapped);
                    assert_eq!(wrapped, now.1 != last.1, "{div} {k}: {last:?} {now:?}");
                }
                last = Some(now);
            }
            // Some 71,000 units gone by, camera and fall together: once a height each.
            assert!((wraps as f32 - 3999.0 * 17.8 / height).abs() <= 1.5, "{div}: {wraps}");
        }
        assert_eq!(fall_turns(f64::NAN, 0.0), (0.0, 0.0));
    }

    /// The streak is a drop's, not a line: in a full storm some 7 units long, under 40 times as
    /// long as a middling drop is wide.
    #[test]
    fn a_drop_is_short() {
        let length = EXPOSURE * storm_fall_speed(crate::rain_haze::RAIN_FALL_SPEED, 1.0);
        assert!((5.0..10.0).contains(&length), "{length} units");
        assert!(length / WIDTH < 40.0);
    }

    #[test]
    fn the_sun_comes_through_a_shower_not_a_storm() {
        assert_eq!(sun_through(-0.2, 0.0), 0.0);
        assert_eq!(sun_through(0.8, 0.0), 1.0);
        assert!(sun_through(0.8, 1.0) < 0.25);
        assert_eq!(sun_through(f32::NAN, 0.0), 0.0);
    }

    #[test]
    fn the_streaks_lean_with_the_wind_and_are_capped() {
        let v = streak_velocity(Vec2::new(500.0, 0.0), 1000.0);
        assert_eq!(v.y, -1000.0);
        assert!((v.x - 500.0 * crate::weather_fx::DROP_AIR_SHARE).abs() < 1e-3);
        let gale = streak_velocity(Vec2::new(0.0, 1.0e5), 1000.0);
        assert!((Vec2::new(gale.x, gale.z).length() - crate::rain_haze::MAX_SLANT * 1000.0).abs() < 1e-2);
        assert_eq!(streak_velocity(Vec2::X, 0.0), Vec3::ZERO);
        assert!(storm_fall_speed(900.0, 1.0) > storm_fall_speed(900.0, 0.0));
        assert_eq!(storm_fall_speed(900.0, 0.0), 900.0);
    }

    #[test]
    fn no_streaks_where_no_rain_falls() {
        let storm = sky_with(storm_weather());
        assert_eq!(off_reason(false, &storm, false), "");
        assert_eq!(rain_intensity(&storm), 1.0);
        assert_eq!(off_reason(true, &storm, false), "NVF_RAIN_STREAKS=0");
        assert_eq!(off_reason(false, &storm, true), "under water");
        let mut indoors = storm.clone();
        indoors.interior = Some(fnv_world::lighting::CellLighting::default());
        assert_eq!(off_reason(false, &indoors, false), "indoors");
        assert_eq!(rain_intensity(&indoors), 0.0);
        let dry = sky_with(Weather { classification: 2, ..default() });
        assert_eq!(off_reason(false, &dry, false), "nothing falls");
        let dust = sky_with(Weather { classification: 1, wind_speed: 255, ..default() });
        assert_eq!(off_reason(false, &dust, false), "nothing falls");
        let ash = sky_with(Weather { classification: 1, precipitation_model: Some("effects\\ash.nif".into()), ..default() });
        assert_eq!(off_reason(false, &ash, false), "nothing falls");
        let snow = sky_with(Weather { classification: SNOW, precipitation_model: Some("snow.nif".into()), ..default() });
        assert_eq!(off_reason(false, &snow, false), "snow");
        assert_eq!(rain_intensity(&snow), 0.0);
        let shower = sky_with(Weather { classification: RAINY, precipitation_model: Some("effects\\rain.nif".into()), ..default() });
        assert_eq!(off_reason(false, &shower, false), "");
        // A change from dry to rain: the rain's share of it.
        let mut change = sky_with(storm_weather());
        change.prev = Some(Weather { classification: 2, ..default() });
        change.fade = 0.3;
        assert!((rain_intensity(&change) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn the_log_tells_a_change_of_a_fifth() {
        assert!(worth_telling(None, (0, "nothing falls")));
        assert!(!worth_telling(Some((0, "nothing falls")), (0, "nothing falls")));
        assert!(worth_telling(Some((0, "nothing falls")), (900, "")));
        assert!(!worth_telling(Some((9000, "")), (9500, "")));
        assert!(worth_telling(Some((9000, "")), (7000, "")));
        assert!(!worth_telling(Some((200, "")), (280, "")), "at least TELL_STEP");
        assert!(worth_telling(Some((9000, "")), (0, "indoors")));
    }

    /// After the distant rain, outside the sky's and the first band, before a drop nearer.
    #[test]
    fn the_streaks_sort_after_the_haze() {
        use nvf_assets::nif_material::sorts_first;
        const { assert!(-SORT_DISTANCE > crate::rain_haze::SORT_BIAS) };
        assert!(!sorts_first(-SORT_DISTANCE) && !crate::sky::sorts_with_sky(-SORT_DISTANCE));
    }

    /// The uniform's fields, in order, as rain_streaks.wesl declares `Streaks`, and the constants
    /// the CPU side shares with the shader.
    #[test]
    fn the_shader_declares_the_uniform_and_the_constants_as_the_cpu_side_has_them() {
        let source = include_str!("rain_streaks.wesl").replace("\r\n", "\n");
        let start = source.find("struct Streaks {").expect("struct Streaks");
        let end = start + source[start..].find("\n}").expect("the struct's end");
        let fields: Vec<&str> = source[start..end].lines().skip(1).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect();
        let names = ["origin", "size", "layer0", "layer1", "layer2", "velocity", "look", "near", "viewport", "colour", "flash", "fog", "gust", "turns", "sun"];
        let mut expected = vec!["clip_from_local: mat4x4<f32>,".to_string()];
        expected.extend(names.iter().map(|n| format!("{n}: vec4<f32>,")));
        assert_eq!(fields, expected);
        assert_eq!(RainStreaks::min_size().get(), 64 + names.len() as u64 * 16);
        assert!(source.contains(&format!("const CURTAIN_FROM: f32 = {CURTAIN_FROM:?};")));
        assert!(source.contains(&format!("const TURNS: f32 = {TURNS}.0;")) && source.contains("((u32(turns * div + floor(down)) % u32(TURNS * div)) * 0x9e3779b9u)"));
        // The far boxes: the coarse cover path alone, and faded in past the box inside theirs.
        assert!(source.contains("if div < 2.5 {\n            alpha *= nvf_rain_open_coarse(cover_image, world, slant);"));
        assert!(source.contains("import nvforever::rain_cover::nvf_rain_open_coarse;"));
        assert!(source.contains("edge *= clamp((out_of - (1.0 - band)) / band, 0.0, 1.0);"));
        assert!(source.contains("* (0.4 + 0.6 * layer.w) * widen;"));
        // A faint grey streak: the most a drop shows, in display values, against its light.
        assert!(source.contains("const DROP_MOST: f32 = 2.0;") && source.contains("const DROP_BODY: f32 = 1.45;"));
        assert!(source.contains(&format!("const CURTAIN_TO: f32 = {CURTAIN_TO:?};")));
        assert!(source.contains(&format!("const CURTAIN_FLOOR: f32 = {CURTAIN_FLOOR:?};")));
        assert!(source.contains("@group(0) @binding(0) var<uniform> streaks: Streaks;"));
        assert!(source.contains("@group(0) @binding(1) var cover_image: texture_2d<f32>;"));
        assert!(source.contains("fn rain_streaks_vertex(@builtin(vertex_index) vertex: u32) -> StreakOut"));
        assert!(source.contains("fn rain_streaks_fragment(in: StreakOut) -> @location(0) vec4<f32>"));
        // Under MSAA the edge would extrapolate to negative light: black streaks at 8x.
        assert!(source.contains("@interpolate(perspective, centroid) at") && source.contains("let body = clamp(1.0 - x * x - past * past, 0.0, 1.0);") && source.contains("return max(light, vec3<f32>(0.0)) *"));
        assert!(source.contains("alpha *= nvf_rain_open(cover_image, world, slant);"), "no drop under a roof");
        // A drop a second level's height under the known top asks the level-aware path (the
        // rain blown in under a deck's rim shows from shelter); the rest the plain one.
        assert!(source.contains("if world.y < nvf_rain_top(cover_image, world) - UNDER_TOP {"));
        assert!(source.contains("alpha *= nvf_rain_open_level(cover_image, world, slant);"));
        assert!(source.contains(&format!("const UNDER_TOP: f32 = {:?};", crate::rain_cover::deep::GAP)));
        assert!(source.contains("import nvforever::rain_cover::nvf_rain_open_level;") && source.contains("import nvforever::rain_cover::nvf_rain_top;"));
        assert!(source.contains("@group(0) @binding(2) var light_table: texture_2d<f32>;"));
        assert!(source.contains("let lamp = nvf_rain_light(light_table, world, -view);"), "the lamps near by, seen from the eye");
        assert!(source.contains("let fog_light = max(streaks.colour.rgb, vec3<f32>(0.0)) * max(streaks.look.w, 0.0);"));
        assert!(source.contains("out.light = vec4<f32>(fog_light + lamp_light, glint);"));
        // The flash keeps its share: added in the fragment as before.
        assert!(source.contains("max(streaks.flash.rgb, vec3<f32>(0.0)) * (0.4 + 0.6 * along)"));
        assert!(!source.contains("var<storage"), "no storage buffers: weak devices lack them in the vertex stage");
    }

    /// rain_streaks.wesl composed as Bevy composes it (its wind_field.wesl import resolved)
    /// validates with naga and binds what the layout has.
    #[test]
    fn the_shader_composes_and_validates() {
        use crate::mesh_blend_shader_tests::{compose, vendored_modules};
        let mut modules = vendored_modules();
        for (name, source) in [
            ("nvforever/rain_streaks", include_str!("rain_streaks.wesl")),
            ("nvforever/wind_field", include_str!("wind_field.wesl")),
            ("nvforever/rain_cover", include_str!("rain_cover.wesl")),
            ("nvforever/rain_light", include_str!("rain_light.wesl")),
        ] {
            modules.push((format!("embedded://{name}.wesl"), source.into()));
        }
        let source = compose(&modules, "embedded://nvforever/rain_streaks.wesl", &[]);
        let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        for entry in ["rain_streaks_vertex", "rain_streaks_fragment"] {
            assert!(module.entry_points.iter().any(|e| e.name == entry), "{entry}");
        }
        let bound: std::collections::BTreeSet<_> = module.global_variables.iter().filter_map(|(_, v)| v.binding.as_ref().map(|b| (b.group, b.binding))).collect();
        assert_eq!(bound, [(0, 0), (0, 1), (0, 2)].into());
    }
}
