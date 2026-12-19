//! Local lights on the rain (docs/design/weather-wind.md §4 "Close by"): street lamps, signs, fires,
//! the flashlight and muzzle flashes light the falling drops (rain_streaks.wesl) and the splashes
//! (rain_impacts.wesl) near them, and nothing else: the distant rain haze (rain_haze.wesl) does
//! not read this table; it takes the fog colour and the lightning, and local lights reach the air
//! through the existing local-medium path. An engineering choice of NVForever's own, not a fact
//! about the original game [design].
//!
//! - **Which lights** ([`choose_lights`], PostUpdate): every shown point and spot light on the
//!   camera's layers whose range reaches the streaks' box about the camera
//!   (`rain_streaks::BOX`), the engine's own `PointLight` and `SpotLight` as lights.rs,
//!   flashlight.rs and the effects make them: colour, intensity (flicker and the visual preset
//!   included), range and cone. Ranked by [`score`] (brightness at full, not flickering; how far
//!   into the box it reaches; nearness to the camera); at most [`MAX_LIGHTS`]. The best
//!   [`KEEP`] are kept as the lights are visited ([`Choice`], storage bounded and reused), and a
//!   light's shelter is asked only when it could still be among them. No pop when the order
//!   changes at the last place: a light fades out as its score comes down to the first one left
//!   out ([`Choice::chosen`], [`CUT_FADE`]), so the two trade places at no weight. Only where
//!   more than about half the table crowds the cut (within [`TIE_BAND`] of it) is the crowded
//!   lights' weight given back, smoothly as their gap closes and whole at an exact tie
//!   ([`tie_share`]): a many-way tie keeps its light, the total weight stays continuous through
//!   it, and a light crossing the last place in such a crowd moves by at most the weight given
//!   back. Ties go by entity, the same every frame.
//! - **Units** ([`scene_colour`]): the light a white surface would show at full, in the scene's
//!   own units: display values (colour × brightness, lights.rs `lumens` undone) in Classic
//!   lighting, linear HDR (`medium_air_local::decode_local_light_radiance`, the clustered lights'
//!   own decode) in Physical. Falloff: the engine's for that lighting (lights/display_shader.rs
//!   `GAME_ATTENUATION`, `PHYSICAL_ATTENUATION`), 0 at the range.
//! - **No glow across the scene**: nothing past a light's range; lights of a very large range
//!   (area fill lights [hypothesis: placed lights of a range far past a lamp's light a whole
//!   place, not a bulb]) weigh less ([`fill_share`]); in daylight a lamp adds next to nothing
//!   ([`day_share`], by the fog colour's brightness).
//! - **Walls** ([`shelter`]): drops cannot read the lights' shadows. A light under a known roof
//!   whose surroundings are under it too (a lamp inside a building) is left out; one under an
//!   eave with open air beside it (a porch lamp) is kept, both from the cover grid
//!   (`RainCover::exposure`). A light outside a wall still lights the drops just behind that wall
//!   within its range: accepted, as the ranges are some metres and the rain is outdoors.
//! - **The table** ([`RainLightGpu`], rain_light.wesl): Rgba32Float, [`TABLE_WIDTH`] × 1, read
//!   with `textureLoad` only. Texel 0: x the lights, y 1 under Physical lighting; then three a
//!   light: place and range; colour (weighed) and the cosine of a spot's inner angle (-1 for a
//!   point light); the way a spot points and the cosine of its outer angle (-2 for a point light).
//!   Written only in a frame it changed.
//! - **The shader** (rain_light.wesl `nvf_rain_light`, imported as `nvforever::rain_light`): sums
//!   the lights in range with the falloff, the cone and a forward-scattering phase (a drop
//!   between the eye and a lamp is bright: light passes through a drop mostly forwards
//!   [documented: spheres much larger than the wavelength scatter mostly forwards, van de Hulst
//!   1957, "Light Scattering by Small Particles"]; the shape and its numbers are [design]),
//!   bounded per channel, and the mean way to the lights. Called in the vertex stage, once a
//!   drop's corner; no loop in a fragment. Spray on a surface (rain_impacts.wesl, static and
//!   moving receivers alike) calls `nvf_rain_light_facing` with the surface's normal instead: a
//!   light below the surface's plane (a lamp under an awning, seen from the awning's top) does
//!   not light it (`SIDE_SOFT`; [design: an NVForever adaptation of the per-particle local
//!   lighting of Weick and Zhou, "Simulating Tropical Weather in Far Cry 6", GDC 2022, slide
//!   120 / guide section 44; no code or numbers taken: one shared evaluation a splash, not
//!   spherical harmonics]). The drops' call is unchanged (no side, the same arithmetic).
//! - **Off** (count 0, the shader's loop skipped): dry, indoors, under water (no streaks and no
//!   splashes drawn), Advanced weather off, `NVF_RAIN_LIGHT=0`. Then no light is looked at.
//!
//! Log line (opt-in, `NVF_RAIN_LIGHT_LOG=1`): `rain light: N lights chosen of M in reach` when N
//! changes.
//!
//! Cost [design, not measured]: on the CPU a pass over the lights (a few hundred in a town), an
//! insertion into a list of at most [`KEEP`] for a light that could make it, and nine cover
//! exposure queries ([`shelter`]) only for those (their own cost: rain_cover.rs); 784 bytes uploaded in a frame the
//! table changed (every frame while a flickering light is chosen). On the GPU one texel a vertex
//! with no light near, else one a light and two more for each in range.

use crate::fly::FlyCam;
use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::camera::visibility::{RenderLayers, VisibilitySystems};
use bevy::pbr::DistanceFog;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TexelCopyBufferLayout, Texture, TextureDataOrder, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView, TextureViewDescriptor};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};

const SHADER: Handle<Shader> = uuid_handle!("3d7e9b12-5a4c-4f81-9e26-b07c41d8a5f3");

/// The most lights in the table [design: a street of lamps, a sign and the flashlight].
pub const MAX_LIGHTS: usize = 16;
/// The table's texels: a header, three a light.
pub const TABLE_WIDTH: u32 = 1 + 3 * MAX_LIGHTS as u32;
/// A light's weight goes from 0 at the first score left out to 1 this share above it [design].
pub const CUT_FADE: f32 = 0.5;
/// The fog brightness (display value) at which a lamp's light on the rain is halved [design:
/// full at night, next to nothing under a day's sky, some at dusk].
pub const DAY_LEVEL: f32 = 0.2;
/// Ranges past this weigh less, halved this much further on [design].
pub const FILL_FROM: f32 = 1024.0;
pub const FILL_SPAN: f32 = 512.0;
/// The ring about a sheltered light that [`shelter`] looks at: this share of its range, within
/// these bounds (units) [design: past a lamp's own housing, within a porch's depth].
pub const RING_SHARE: f32 = 0.4;
pub const RING_REACH: (f32, f32) = (96.0, 384.0);
/// Whether a light lights the rain: one placed in a cell, or a flashlight (the player's or
/// another player's). A passing light does not (a shot's muzzle flash, a projectile's or an
/// impact's glow, an explosion's) [design: play test, a laser fired in a storm: the drops
/// near the gun and the hit took the bolts' red for the fraction of a second each light
/// lasts, and the wind-slanted streaks read as red sparks blown sideways off the beam].
pub fn lights_the_rain(placed: bool, flashlight: bool) -> bool {
    placed || flashlight
}

/// A weighed light this faint is left out (luma, scene units).
const FAINT: f32 = 1.0e-4;
/// Rec. 709 luma.
const LUMA: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);

/// The phase (rain_light.wesl, the same): `BACK + (FORWARD - BACK) × b⁴`, b = 1 with the light
/// straight behind the drop as seen, 0 with it straight behind the eye [design: forward
/// several times the back, mean over the sphere about 0.9].
#[cfg(test)]
pub const PHASE_BACK: f32 = 0.4;
#[cfg(test)]
pub const PHASE_FORWARD: f32 = 3.0;
/// The most light the sum gives a channel (scene units) [design].
#[cfg(test)]
pub const MOST: f32 = 6.0;
/// Spray on a surface takes a light fully on the surface's side and none from this cosine below
/// its plane (rain_light.wesl `nvf_rain_light_side`) [design: an NVForever adaptation, soft
/// because the spray stands a few units off its surface].
#[cfg(test)]
pub const SIDE_SOFT: f32 = 0.25;

/// The test aid `NVF_RAIN_LIGHT=0`.
static AID_OFF: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("NVF_RAIN_LIGHT").is_ok_and(|v| matches!(v.trim(), "0" | "off")));
/// The opt-in log line `NVF_RAIN_LIGHT_LOG=1`.
static LOG: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("NVF_RAIN_LIGHT_LOG").is_ok_and(|v| matches!(v.trim(), "1" | "on")));

/// A spot light's cone: the way it points (unit) and the cosines of its inner and outer angles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    pub way: Vec3,
    pub cos_inner: f32,
    pub cos_outer: f32,
}

/// A light that reaches the box about the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    /// Its entity's bits: ties are broken the same way every frame.
    pub key: u64,
    pub position: Vec3,
    pub range: f32,
    /// Its light now (flicker included), as [`scene_colour`] has it.
    pub colour: Vec3,
    /// The luma of its light at full (a flicker's top), for the ranking.
    pub held: f32,
    pub cone: Option<Cone>,
}

/// Whether the table is filled: Advanced weather on, streaks or splashes drawn, no test aid.
pub fn wanted(advanced: bool, drawn: u32, aid_off: bool) -> bool {
    advanced && drawn > 0 && !aid_off
}

/// A light's light on a white surface at full, in the scene's units: display values in Classic
/// lighting (its colour times its brightness, lights.rs `lumens` undone), linear HDR in Physical.
pub fn scene_colour(color: Color, intensity: f32, physical: bool, unit: f32) -> Vec3 {
    if !intensity.is_finite() || intensity <= 0.0 || !unit.is_finite() || unit <= 0.0 {
        return Vec3::ZERO;
    }
    if physical {
        return crate::medium_air_local::decode_local_light_radiance(color, intensity, unit);
    }
    let c = color.to_linear();
    Vec3::new(c.red, c.green, c.blue).max(Vec3::ZERO) * (intensity / crate::lights::lumens(1.0, unit))
}

/// How far `at` lies outside the streaks' box about `cam` (0 inside).
pub fn box_distance(at: Vec3, cam: Vec3) -> f32 {
    ((at - cam).abs() - crate::rain_streaks::BOX * 0.5).max(Vec3::ZERO).length()
}

/// The share a light of `range` keeps: 1 up to [`FILL_FROM`], less past it.
pub fn fill_share(range: f32) -> f32 {
    1.0 / (1.0 + (range - FILL_FROM).max(0.0) / FILL_SPAN)
}

/// The share of a lamp's light the rain shows under a sky whose fog is `luma` bright (display
/// value): about 1 at night, next to nothing by day.
pub fn day_share(luma: f32) -> f32 {
    if !luma.is_finite() {
        return 1.0;
    }
    let x = luma.max(0.0) / DAY_LEVEL;
    1.0 / (1.0 + x * x * x)
}

/// The fog colour's brightness as a display value (`display`: it holds display values already).
pub fn fog_luma(colour: Vec3, display: bool) -> f32 {
    let l = colour.max(Vec3::ZERO).dot(LUMA);
    if display { l } else { crate::lights::linear_to_display(l) }
}

/// How much of a light at `at` of `range` reaches the open air (0-1): 1 where its place is open
/// or not known; under a known roof the open share of a ring about it, so a lamp inside a
/// building gives nothing and one under an eave beside the open air keeps its light. A place
/// partly known counts its known part as measured and the rest as open, once
/// (`Exposure::share`).
pub fn shelter(cover: &crate::rain_cover::RainCover, at: Vec3, range: f32) -> f32 {
    let open = |p: Vec3| cover.exposure(p, Vec2::ZERO).share(1.0);
    if open(at) > 0.5 {
        return 1.0;
    }
    let r = (range * RING_SHARE).clamp(RING_REACH.0, RING_REACH.1);
    let ring: f32 = (0..8)
        .map(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            open(at + Vec3::new(a.cos(), 0.0, a.sin()) * r)
        })
        .sum::<f32>()
        / 8.0;
    let t = (ring / 0.5).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A light's claim to a place in the table from a camera at `cam` (0: none): its brightness at
/// full, how far into the box it reaches, how near the camera it is, and the share
/// [`shelter`] left it.
pub fn score(lamp: &Lamp, cam: Vec3, shelter: f32) -> f32 {
    let r = lamp.range;
    if !r.is_finite() || r <= 1.0 || !lamp.position.is_finite() || !lamp.held.is_finite() {
        return 0.0;
    }
    let d = box_distance(lamp.position, cam);
    if d >= r {
        return 0.0;
    }
    let reach = 1.0 - (d / r) * (d / r);
    let near = r / (r + lamp.position.distance(cam));
    (lamp.held.max(0.0) * fill_share(r) * shelter.clamp(0.0, 1.0) * reach * near).max(0.0)
}

/// The lights a [`Choice`] holds: the table's and the first one left out.
pub const KEEP: usize = MAX_LIGHTS + 1;

/// Whether a light of score `a.0` and key `a.1` ranks before one of `b`: the higher score, then
/// the lower key (the same every frame).
fn ranks_before(a: (f32, u64), b: (f32, u64)) -> bool {
    a.0 > b.0 || (a.0 == b.0 && a.1 < b.1)
}

/// The best lights offered so far by [`score`], at most [`KEEP`], best first: bounded whatever
/// the number of lights in the world, and reused from frame to frame ([`choose_lights`]).
#[derive(Debug, Default)]
pub struct Choice {
    /// (score, the light, its shelter).
    best: Vec<(f32, Lamp, f32)>,
}

impl Choice {
    /// Empty, keeping its storage.
    pub fn clear(&mut self) {
        self.best.clear();
    }

    /// Offers a light seen from `cam`. Its shelter (`shelter`, 0-1; the cover queries) is asked
    /// only when the light could still make the [`KEEP`] with full shelter: the score with
    /// shelter 1 bounds the score from above, so the result is the same as scoring every light.
    pub fn offer(&mut self, lamp: Lamp, cam: Vec3, shelter: impl FnOnce() -> f32) {
        let bound = score(&lamp, cam, 1.0);
        if !bound.is_finite() || bound <= 0.0 || !self.could_keep((bound, lamp.key)) {
            return;
        }
        let kept = shelter();
        let kept = if kept.is_finite() { kept.clamp(0.0, 1.0) } else { 0.0 };
        let s = score(&lamp, cam, kept);
        if !s.is_finite() || s <= 0.0 || !self.could_keep((s, lamp.key)) {
            return;
        }
        if self.best.capacity() < KEEP {
            self.best.reserve_exact(KEEP - self.best.len());
        }
        if self.best.len() == KEEP {
            self.best.pop();
        }
        let at = self.best.partition_point(|e| ranks_before((e.0, e.1.key), (s, lamp.key)));
        self.best.insert(at, (s, lamp, kept));
    }

    /// Whether a light ranked `by` would be among the [`KEEP`] now.
    fn could_keep(&self, by: (f32, u64)) -> bool {
        self.best.len() < KEEP || self.best.last().is_some_and(|last| ranks_before(by, (last.0, last.1.key)))
    }

    /// The lights in the table and their weights (0-1, the shelter's share in it) into `out`: the
    /// best [`MAX_LIGHTS`], each faded by how far its score stands above the first one left out
    /// (the cut, [`cut_rank`]), so a light crossing the last place alone moves nothing. Where
    /// most of the table crowds the cut (a group of nearly equal scores across the last place,
    /// [`tie_share`]) the crowded lights' weight is given back smoothly as their gap to the cut
    /// closes, whole at an exact tie: a tie keeps its light, and the table's total weight is a
    /// continuous function of the scores through the cut, the exact tie included (no flash).
    pub fn chosen(&self, out: &mut Vec<(Lamp, f32)>) {
        out.clear();
        let kept = &self.best[..self.best.len().min(MAX_LIGHTS)];
        let cut = self.best.get(MAX_LIGHTS).map_or(0.0, |left_out| left_out.0);
        let crowd = if cut > 0.0 { kept.iter().map(|e| tie_nearness(e.0, cut)).sum::<f32>() } else { 0.0 };
        let tie = tie_share(crowd);
        for &(s, l, shelter) in kept {
            let rank = if cut > 0.0 {
                let r = cut_rank(s, cut);
                r + (1.0 - r) * tie * tie_nearness(s, cut)
            } else {
                1.0
            };
            let w = rank * shelter;
            if w > 0.0 {
                out.push((l, w));
            }
        }
    }
}

/// The relative gap below which a kept light counts as crowding the cut: its nearness falls
/// from 1 at the cut to 0 this share of the cut above it [design: a tenth, well inside
/// [`CUT_FADE`], so lights clear of the cut fade exactly as before].
pub const TIE_BAND: f32 = 0.1;
/// The share of the table (past the first light) that must crowd the cut before any weight is
/// given back, all of it at a whole table [design: half, so one or a few lights trading the last
/// place still fade to nothing as they cross].
pub const TIE_FROM: f32 = 0.5;

fn smooth01(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A kept light's weight by how far its score `s` stands above the cut: 0 at the cut, 1 from
/// [`CUT_FADE`] of it above.
pub fn cut_rank(s: f32, cut: f32) -> f32 {
    ((s - cut) / (CUT_FADE * cut)).clamp(0.0, 1.0)
}

/// How near a kept light of score `s` stands to the cut: 1 at it, 0 from [`TIE_BAND`] of it above.
pub fn tie_nearness(s: f32, cut: f32) -> f32 {
    1.0 - smooth01((s - cut) / (TIE_BAND * cut))
}

/// The share of the crowded lights' faded weight given back, from the sum of the kept lights'
/// nearness `crowd`: 0 while no more than [`TIE_FROM`] of the table (past one light) crowds the
/// cut, rising smoothly to 1 with the whole table at it (an exact tie of all of them).
pub fn tie_share(crowd: f32) -> f32 {
    let q = (crowd - 1.0) / (MAX_LIGHTS - 1) as f32;
    smooth01((q - TIE_FROM) / (1.0 - TIE_FROM))
}

#[cfg(test)]
impl Choice {
    /// The table's total weight ([`Choice::chosen`]'s weights summed).
    fn total_weight(&self) -> f32 {
        let mut out = Vec::new();
        self.chosen(&mut out);
        out.iter().map(|(_, w)| w).sum()
    }
}

/// [`Choice`] over `near` (each light with its shelter): the lights in the table and their
/// weights (the tests' one-call form).
#[cfg(test)]
pub fn choose(near: &[(Lamp, f32)], cam: Vec3) -> Vec<(Lamp, f32)> {
    let mut choice = Choice::default();
    for &(l, s) in near {
        choice.offer(l, cam, || s);
    }
    let mut out = Vec::new();
    choice.chosen(&mut out);
    out
}

/// The table's texels: a fixed array, built on the stack (no allocation a frame).
pub type Table = [[f32; 4]; TABLE_WIDTH as usize];

/// The table's texels (module notes) for `chosen`, each light's colour times its weight, its
/// [`fill_share`] and `day`; [`TABLE_WIDTH`] of them, the unused ones 0.
pub fn table_texels(chosen: &[(Lamp, f32)], physical: bool, day: f32) -> Table {
    let mut t: Table = [[0.0; 4]; TABLE_WIDTH as usize];
    let day = if day.is_finite() { day.clamp(0.0, 1.0) } else { 0.0 };
    let mut n = 0;
    for (l, w) in chosen.iter().take(MAX_LIGHTS) {
        let colour = l.colour.max(Vec3::ZERO) * (w * fill_share(l.range) * day);
        if !colour.is_finite() || colour.dot(LUMA) < FAINT {
            continue;
        }
        let (way, cos_inner, cos_outer) = match l.cone {
            Some(c) => {
                let outer = if c.cos_outer.is_finite() { c.cos_outer.clamp(-1.0, 1.0) } else { -1.0 };
                let inner = if c.cos_inner.is_finite() { c.cos_inner.clamp(outer, 1.0) } else { outer };
                (c.way.normalize_or(Vec3::NEG_Z), inner, outer)
            }
            None => (Vec3::ZERO, -1.0, -2.0),
        };
        let at = 1 + 3 * n;
        t[at] = l.position.extend(l.range).to_array();
        t[at + 1] = colour.extend(cos_inner).to_array();
        t[at + 2] = way.extend(cos_outer).to_array();
        n += 1;
    }
    t[0] = [n as f32, if physical { 1.0 } else { 0.0 }, 0.0, 0.0];
    t
}

/// The table with no light: the shader's loop is skipped.
pub fn empty_table() -> Table {
    table_texels(&[], false, 0.0)
}

/// The table the rain reads (main world), kept by [`choose_lights`].
#[derive(Resource, Debug, Clone)]
pub struct RainLightTable {
    texels: Table,
    /// Counts the changes: the render world writes the texture when it moves.
    generation: u64,
}

impl Default for RainLightTable {
    fn default() -> Self {
        Self { texels: empty_table(), generation: 0 }
    }
}

impl RainLightTable {
    /// The lights in it.
    pub fn count(&self) -> usize {
        self.texels.first().map_or(0, |h| h[0] as usize)
    }

    fn set(&mut self, texels: Table) {
        if self.texels != texels {
            self.texels = texels;
            self.generation += 1;
        }
    }

    fn clear(&mut self) {
        if self.count() != 0 {
            self.set(empty_table());
        }
    }
}

/// The light table in the render world (module notes): bind `view` with
/// `texture_2d(TextureSampleType::Float { filterable: false })`.
#[derive(Resource)]
pub struct RainLightGpu {
    pub texture: Texture,
    pub view: TextureView,
}

/// The texels to write, in the render world, and the table's generation they are of.
#[derive(Resource, Default)]
struct LightUpload {
    generation: Option<u64>,
    pending: Option<Table>,
}

pub struct RainLightPlugin;

impl Plugin for RainLightPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "rain_light.wesl", |s, _| Shader::from_wesl(s, "embedded://nvforever/rain_light.wesl"));
        app.init_resource::<RainLightTable>().add_systems(
            PostUpdate,
            choose_lights
                .after(crate::rain_streaks::follow_weather)
                .after(crate::rain_impacts::follow_weather)
                .after(crate::rain_runoff::follow_camera)
                .after(bevy::transform::TransformSystems::Propagate)
                .after(VisibilitySystems::VisibilityPropagate)
                // The wet camera's uniform takes this frame's count of lamps (its glints), never
                // last frame's; it orders after nothing that follows this choice.
                .before(crate::rain_wet::follow_camera),
        );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<LightUpload>()
            .add_systems(RenderStartup, init_table)
            .add_systems(ExtractSchedule, extract_table)
            .add_systems(Render, write_table.in_set(RenderSystems::PrepareResources));
    }
}

type LampParts = (
    Entity,
    &'static GlobalTransform,
    &'static InheritedVisibility,
    Option<&'static PointLight>,
    Option<&'static SpotLight>,
    Option<&'static crate::lights::MovingLight>,
    Option<&'static RenderLayers>,
    (Has<crate::lights::SessionLight>, Has<crate::flashlight::PlayerFlashlight>, Has<crate::flashlight::PeerFlashlight>),
);
type AnyLight = Or<(With<PointLight>, With<SpotLight>)>;
type CamParts = (
    &'static GlobalTransform,
    Option<&'static DistanceFog>,
    Option<&'static RenderLayers>,
    Option<&'static crate::rain_streaks::RainStreaks>,
    Option<&'static crate::rain_impacts::RainImpacts>,
    Option<&'static crate::rain_runoff::RainRunoff>,
);

/// The wet ground's state the lamp demand is derived from (not the camera's uniform, which the
/// wet camera writes after this choice): the weather-wide stores, the ground's map, the sky
/// (indoors) and whether the camera is under water.
type WetParts<'w> = (
    Option<Res<'w, crate::rain_wet::RainWetness>>,
    Option<Res<'w, crate::rain_ground::RainGround>>,
    Option<Res<'w, crate::sky::SkyState>>,
    Option<Res<'w, crate::underwater::CameraSubmerged>>,
);

/// Whether the wet ground asks for the lamps' glints: outdoors, above water, and something wet
/// shown (the weather-wide stores or the ground's map), as rain_wet.rs `follow_camera` decides
/// that it draws; Advanced weather is asked by [`wanted`].
pub fn wet_wants_lamps(outdoors: bool, under: bool, shows: bool) -> bool {
    outdoors && !under && shows
}

/// What [`choose_lights`] keeps between frames: the choice's bounded storage and the lights
/// chosen, reused.
#[derive(Default)]
pub(crate) struct Choosing {
    choice: Choice,
    chosen: Vec<(Lamp, f32)>,
}

/// Each frame it rains near the camera: the lights that reach the box into the table; with no
/// rain drawn, an empty table once and nothing more. Before the wet camera (rain_wet.rs
/// `follow_camera`), which reads the table's count; the wet ground's demand comes from its
/// state ([`wet_wants_lamps`]), so the first frame of wet-ground-only drawing has its lamps.
fn choose_lights(
    cover: Option<Res<crate::rain_cover::RainCover>>,
    cams: Query<CamParts, With<FlyCam>>,
    lamps: Query<LampParts, AnyLight>,
    mut table: ResMut<RainLightTable>,
    (wetness, ground, sky, submerged): WetParts<'_>,
    (mut told, mut work): (Local<Option<(usize, usize)>>, Local<Choosing>),
) {
    let Ok((cam_at, fog, cam_layers, streaks, impacts, runoff)) = cams.single() else {
        table.clear();
        return;
    };
    // Advanced weather first: with it off nothing else is asked (`wanted` says no).
    let wet = crate::wind_field::advanced()
        && wet_wants_lamps(
            sky.as_deref().is_some_and(|s| s.interior.is_none()),
            submerged.as_deref().is_some_and(|s| s.0),
            wetness.as_deref().is_some_and(crate::rain_wet::RainWetness::shows) || ground.as_deref().is_some_and(crate::rain_ground::RainGround::shows),
        );
    let drawn = streaks.map_or(0, crate::rain_streaks::RainStreaks::count).saturating_add(impacts.map_or(0, crate::rain_impacts::RainImpacts::count)).saturating_add(runoff.map_or(0, crate::rain_runoff::RainRunoff::count)).saturating_add(u32::from(wet));
    if !wanted(crate::wind_field::advanced(), drawn, *AID_OFF) {
        table.clear();
        tell(&mut told, 0, 0);
        return;
    }
    let cam = cam_at.translation();
    let (_, fog_colour, display) = crate::medium_air_grid::camera_air_fog(fog);
    let day = day_share(fog_luma(fog_colour, display));
    let physical = nvf_assets::authored::physical_pbr();
    let unit = crate::sky::light_unit();
    let world = RenderLayers::layer(0);
    let cam_layers = cam_layers.cloned().unwrap_or_default();
    let Choosing { choice, chosen } = &mut *work;
    choice.clear();
    let mut reach = 0;
    for (entity, at, shown, point, spot, moving, layers, (placed, own, peer)) in &lamps {
        if !shown.get() || !lights_the_rain(placed, own || peer) || !layers.unwrap_or(&world).intersects(&cam_layers) {
            continue;
        }
        let (color, intensity, range, cone) = match (point, spot) {
            (Some(p), _) => (p.color, p.intensity, p.range, None),
            (None, Some(s)) => (s.color, s.intensity, s.range, Some(Cone { way: at.forward().as_vec3(), cos_inner: s.inner_angle.cos(), cos_outer: s.outer_angle.cos() })),
            (None, None) => continue,
        };
        let position = at.translation();
        if !range.is_finite() || range <= 1.0 || !position.is_finite() || box_distance(position, cam) >= range {
            continue;
        }
        let colour = scene_colour(color, intensity, physical, unit);
        let held = moving.map_or(colour, |m| scene_colour(color, m.full, physical, unit)).dot(LUMA);
        reach += 1;
        // The shelter (cover queries) only for a light that could still make the table.
        choice.offer(Lamp { key: entity.to_bits(), position, range, colour, held, cone }, cam, || cover.as_deref().map_or(1.0, |c| shelter(c, position, range)));
    }
    choice.chosen(chosen);
    table.set(table_texels(chosen, physical, day));
    tell(&mut told, table.count(), reach);
}

/// The opt-in log line when the number of lights chosen, or in reach, changes.
fn tell(told: &mut Option<(usize, usize)>, chosen: usize, reach: usize) {
    if !*LOG || *told == Some((chosen, reach)) {
        return;
    }
    *told = Some((chosen, reach));
    info!("rain light: {chosen} lights chosen of {reach} in reach");
}

fn init_table(mut commands: Commands, device: Res<RenderDevice>, queue: Res<RenderQueue>) {
    let texture = device.create_texture_with_data(
        &queue,
        &TextureDescriptor {
            label: Some("rain_light"),
            size: Extent3d { width: TABLE_WIDTH, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba32Float,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        TextureDataOrder::LayerMajor,
        // No light: the loop is skipped.
        &vec![0u8; (TABLE_WIDTH * 16) as usize],
    );
    let view = texture.create_view(&TextureViewDescriptor::default());
    commands.insert_resource(RainLightGpu { texture, view });
}

/// The table's texels when it changed since the last write.
fn extract_table(mut upload: ResMut<LightUpload>, table: Extract<Option<Res<RainLightTable>>>) {
    let Some(table) = table.as_deref() else { return };
    if upload.generation != Some(table.generation) {
        upload.generation = Some(table.generation);
        upload.pending = Some(table.texels);
    }
}

/// The texels into the texture, before the frame is drawn.
fn write_table(mut upload: ResMut<LightUpload>, gpu: Option<Res<RainLightGpu>>, queue: Res<RenderQueue>) {
    let Some(gpu) = gpu else { return };
    let Some(texels) = upload.pending.take() else { return };
    // On the stack: no allocation for a frame the table changed (every frame a flickering lamp
    // is chosen).
    let mut bytes = [0u8; TABLE_WIDTH as usize * 16];
    for (out, v) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(texels.iter().flatten()) {
        *out = v.to_le_bytes();
    }
    queue.write_texture(
        gpu.texture.as_image_copy(),
        &bytes,
        TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(TABLE_WIDTH * 16), rows_per_image: Some(1) },
        Extent3d { width: TABLE_WIDTH, height: 1, depth_or_array_layers: 1 },
    );
}

// rain_light.wesl's functions, line for line, on the table's texels (for the tests). -------------

/// The falloff (rain_light.wesl `nvf_rain_light_falloff`): the engine's for the lighting.
#[cfg(test)]
pub fn falloff(distance: f32, range: f32, physical: bool) -> f32 {
    let u = (distance * distance) / (range * range).max(1.0e-6);
    if physical {
        let w = (1.0 - u * u).clamp(0.0, 1.0);
        return w * w * (0.22 / (u + 0.09));
    }
    (1.0 - u).clamp(0.0, 1.0)
}

/// The phase (rain_light.wesl `nvf_rain_light_phase`).
#[cfg(test)]
pub fn phase(to_light: Vec3, to_eye: Vec3) -> f32 {
    let behind = (0.5 - 0.5 * to_light.dot(to_eye)).clamp(0.0, 1.0);
    let b2 = behind * behind;
    PHASE_BACK + (PHASE_FORWARD - PHASE_BACK) * (b2 * b2)
}

/// rain_light.wesl `nvf_rain_light` on the CPU: (colour, toward). A drop has no side.
#[cfg(test)]
pub fn rain_light(table: &[[f32; 4]], world: Vec3, to_eye: Vec3) -> (Vec3, Vec3) {
    rain_light_facing(table, world, to_eye, Vec3::ZERO)
}

/// rain_light.wesl `nvf_rain_light_side`: 1 on the side `n` faces, 0 from [`SIDE_SOFT`] below
/// its plane; 1 for every light with `n` zero.
#[cfg(test)]
pub fn side(n: Vec3, to_light: Vec3) -> f32 {
    (1.0 + n.dot(to_light) / SIDE_SOFT).clamp(0.0, 1.0)
}

/// rain_light.wesl `nvf_rain_light_facing` on the CPU: spray on a surface of normal `n`.
#[cfg(test)]
pub fn rain_light_facing(table: &[[f32; 4]], world: Vec3, to_eye: Vec3, n: Vec3) -> (Vec3, Vec3) {
    let load = |i: usize| Vec4::from_array(table[i]);
    let head = load(0);
    let count = (head.x as i32).clamp(0, MAX_LIGHTS as i32) as usize;
    if count == 0 {
        return (Vec3::ZERO, Vec3::ZERO);
    }
    let physical = head.y > 0.5;
    let (mut colour, mut toward, mut total) = (Vec3::ZERO, Vec3::ZERO, 0.0);
    for i in 0..count {
        let at = load(1 + 3 * i);
        let offset = at.truncate() - world;
        let d2 = offset.dot(offset);
        let r2 = at.w * at.w;
        if d2 >= r2 {
            continue;
        }
        let light = load(2 + 3 * i);
        let cone = load(3 + 3 * i);
        let to_light = offset / d2.max(1.0e-4).sqrt();
        let s = ((cone.truncate().dot(-to_light) - cone.w) / (light.w - cone.w).max(1.0e-4)).clamp(0.0, 1.0);
        let e = light.truncate().max(Vec3::ZERO) * (falloff(d2.sqrt(), at.w, physical) * s * s * side(n, to_light));
        let weight = e.dot(LUMA);
        colour += e * phase(to_light, to_eye);
        toward += to_light * weight;
        total += weight;
    }
    (colour.min(Vec3::splat(MOST)), toward / total.max(1.0e-4))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RANGE: f32 = 512.0;

    fn lamp(key: u64, position: Vec3, range: f32, colour: Vec3) -> Lamp {
        Lamp { key, position, range, colour, held: colour.dot(LUMA), cone: None }
    }

    /// One light's table, at full weight, by night.
    fn one(l: Lamp, physical: bool) -> Table {
        table_texels(&[(l, 1.0)], physical, 1.0)
    }

    /// A value in [0, 1) for `n` (the PCG hash rain_streaks.wesl uses).
    fn unit(n: u32) -> f32 {
        let state = n.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
        (((word >> 22) ^ word) as f64 / 4_294_967_296.0) as f32
    }

    /// Placed lamps and flashlights light the rain; a shot's flash or a bolt's glow does not.
    #[test]
    fn only_placed_lamps_and_flashlights_light_the_rain() {
        assert!(lights_the_rain(true, false) && lights_the_rain(false, true) && lights_the_rain(true, true));
        assert!(!lights_the_rain(false, false));
    }

    #[test]
    fn the_falloff_is_the_engines_and_reaches_zero_at_the_range() {
        for physical in [false, true] {
            assert_eq!(falloff(RANGE, RANGE, physical), 0.0);
            assert_eq!(falloff(2.0 * RANGE, RANGE, physical), 0.0);
            let mut last = f32::INFINITY;
            for k in 0..=64 {
                let d = RANGE * k as f32 / 64.0;
                let f = falloff(d, RANGE, physical);
                assert!(f <= last + 1e-6 && f >= 0.0, "{physical} {d}: {f}");
                last = f;
            }
        }
        // Classic: lights/display_shader.rs's game falloff.
        for d in [0.0, 100.0, 300.0, 500.0] {
            assert!((falloff(d, RANGE, false) - crate::lights::display_shader::game_attenuation(d, RANGE)).abs() < 1e-6);
        }
        // The shader's falloffs are the engine's: the same expressions.
        assert_eq!(crate::lights::GAME_ATTENUATION, "return saturate(1.0 - distanceSquare * inverseRangeSquared);");
        assert!(crate::lights::PHYSICAL_ATTENUATION.contains("let w = saturate(1.0 - u * u);") && crate::lights::PHYSICAL_ATTENUATION.contains("(w * w) * (0.22 / (u + 0.09))"));
        // Through the table: nothing at the range, something inside it.
        let t = one(lamp(1, Vec3::ZERO, RANGE, Vec3::ONE), false);
        assert_eq!(rain_light(&t, Vec3::new(RANGE, 0.0, 0.0), Vec3::Y).0, Vec3::ZERO);
        assert_eq!(rain_light(&t, Vec3::new(0.0, RANGE + 1.0, 0.0), Vec3::Y).0, Vec3::ZERO);
        assert!(rain_light(&t, Vec3::new(RANGE - 50.0, 0.0, 0.0), Vec3::Y).0.x > 0.0);
    }

    #[test]
    fn a_spot_lights_its_cone_alone() {
        let mut l = lamp(1, Vec3::new(0.0, 300.0, 0.0), 800.0, Vec3::ONE);
        l.cone = Some(Cone { way: Vec3::NEG_Y, cos_inner: 0.4f32.cos(), cos_outer: 0.5f32.cos() });
        let t = one(l, false);
        let eye = Vec3::X;
        // Straight below: full; well outside the cone: none; between inner and outer: some.
        let below = rain_light(&t, Vec3::new(0.0, 0.0, 0.0), eye).0.x;
        assert!(below > 0.0);
        assert_eq!(rain_light(&t, Vec3::new(300.0, 0.0, 0.0), eye).0, Vec3::ZERO, "45 degrees off");
        assert_eq!(rain_light(&t, Vec3::new(0.0, 500.0, 0.0), eye).0, Vec3::ZERO, "behind it");
        let edge = 300.0 * 0.45f32.tan();
        let rim = rain_light(&t, Vec3::new(edge, 0.0, 0.0), eye).0.x;
        let inside = rain_light(&t, Vec3::new(300.0 * 0.3f32.tan(), 0.0, 0.0), eye).0.x;
        assert!(rim > 0.0 && rim < inside, "{rim} {inside}");
        // A point light lights every way.
        let p = one(lamp(2, Vec3::new(0.0, 300.0, 0.0), 800.0, Vec3::ONE), false);
        assert!(rain_light(&p, Vec3::new(300.0, 0.0, 0.0), eye).0.x > 0.0 && rain_light(&p, Vec3::new(0.0, 500.0, 0.0), eye).0.x > 0.0);
    }

    #[test]
    fn a_drop_before_a_lamp_is_brighter_than_one_behind_it() {
        let t = one(lamp(1, Vec3::ZERO, RANGE, Vec3::ONE), false);
        // The eye along +x; a drop between it and the lamp sees the lamp behind it.
        let between = rain_light(&t, Vec3::new(100.0, 0.0, 0.0), Vec3::X).0.x;
        let past = rain_light(&t, Vec3::new(-100.0, 0.0, 0.0), Vec3::X).0.x;
        let beside = rain_light(&t, Vec3::new(0.0, 0.0, 100.0), Vec3::X).0.x;
        assert!(between > beside && beside > past && past > 0.0, "{between} {beside} {past}");
        assert!(between > 4.0 * past);
        assert!((phase(-Vec3::X, Vec3::X) - PHASE_FORWARD).abs() < 1e-5);
        assert!((phase(Vec3::X, Vec3::X) - PHASE_BACK).abs() < 1e-5);
        // The phase's mean over the sphere (b is even on it, b⁴'s mean a fifth): about 1, not a
        // brightening of its own.
        let mean = PHASE_BACK + (PHASE_FORWARD - PHASE_BACK) / 5.0;
        assert!((0.7..1.1).contains(&mean), "{mean}");
    }

    #[test]
    fn the_sum_is_bounded() {
        let crowd: Vec<(Lamp, f32)> = (0..MAX_LIGHTS as u64).map(|k| (lamp(k, Vec3::new(k as f32, 0.0, 0.0), 900.0, Vec3::splat(50.0)), 1.0)).collect();
        for physical in [false, true] {
            let t = table_texels(&crowd, physical, 1.0);
            assert_eq!(t[0][0], MAX_LIGHTS as f32);
            for at in [Vec3::new(5.0, 2.0, 0.0), Vec3::new(-20.0, 10.0, 3.0), Vec3::new(400.0, 0.0, 0.0)] {
                let (c, toward) = rain_light(&t, at, Vec3::X);
                assert!(c.max_element() <= MOST && c.min_element() >= 0.0, "{c}");
                assert!(toward.length() <= 1.0 + 1e-4, "{toward}");
            }
        }
        // More than the table holds: the rest left out.
        let more: Vec<(Lamp, f32)> = (0..40).map(|k| (lamp(k, Vec3::ZERO, 900.0, Vec3::ONE), 1.0)).collect();
        assert_eq!(table_texels(&more, false, 1.0)[0][0], MAX_LIGHTS as f32);
        assert!(choose(&more, Vec3::ZERO).len() <= MAX_LIGHTS);
    }

    /// Walking through a lit street in steps of a unit: every light's weight moves a little at a
    /// time, though the lights chosen change dozens of times on the way.
    #[test]
    fn the_choice_is_stable_under_small_camera_moves() {
        let ranges = [256.0, 384.0, 512.0, 768.0, 1500.0];
        let mut lamps = Vec::new();
        let mut k = 0u32;
        for i in -8..=8 {
            for j in -8..=8 {
                k += 1;
                let at = Vec3::new(i as f32 * 300.0 + (unit(k * 5) - 0.5) * 120.0, 100.0 + unit(k * 5 + 1) * 300.0, j as f32 * 300.0 + (unit(k * 5 + 2) - 0.5) * 120.0);
                let range = ranges[((unit(k * 5 + 3) * 5.0) as usize).min(4)];
                let mut l = lamp(u64::from(k), at, range, Vec3::ONE);
                l.held = 0.3 + unit(k * 5 + 4) * 1.7;
                lamps.push((l, 1.0));
            }
        }
        let weights = |cam: Vec3| -> std::collections::HashMap<u64, f32> { choose(&lamps, cam).into_iter().map(|(l, w)| (l.key, w)).collect() };
        let mut last = weights(Vec3::new(-1500.0, 150.0, 37.0));
        let (mut worst, mut changes) = (0.0f32, 0);
        for step in 1..3000 {
            let now = weights(Vec3::new(-1500.0 + step as f32, 150.0, 37.0 + step as f32 * 0.3));
            for key in last.keys().chain(now.keys()) {
                worst = worst.max((now.get(key).copied().unwrap_or(0.0) - last.get(key).copied().unwrap_or(0.0)).abs());
            }
            let set = |m: &std::collections::HashMap<u64, f32>| m.keys().copied().collect::<std::collections::BTreeSet<_>>();
            changes += usize::from(set(&now) != set(&last));
            last = now;
        }
        assert!(worst < 0.05, "a weight jumped by {worst}");
        assert!(changes > 10, "the walk must change the lights chosen: {changes}");
        // The same place twice: the same choice.
        assert_eq!(choose(&lamps, Vec3::new(10.0, 150.0, 20.0)), choose(&lamps, Vec3::new(10.0, 150.0, 20.0)));
    }

    /// Seventeen identical lights at one distance about the camera (exactly equal scores): the
    /// table's sixteen keep their whole light, none is put out by the tie at the last place; one
    /// weaker light below them gives the cut again, and they fade by how far they stand above it.
    #[test]
    fn a_tie_at_the_last_place_keeps_its_light() {
        // Mirror images about the camera at the origin: every |x|, |y|, |z| the same set, so the
        // distances and so the scores are equal to the bit. The 17th stands where the first does.
        let (a, b, h) = (150.0, 90.0, 40.0);
        let mut places = Vec::new();
        for y in [h, -h] {
            for (x, z) in [(a, b), (-a, b), (a, -b), (-a, -b), (b, a), (-b, a), (b, -a), (-b, -a)] {
                places.push(Vec3::new(x, y, z));
            }
        }
        places.push(places[0]);
        assert_eq!(places.len(), MAX_LIGHTS + 1);
        let ring: Vec<(Lamp, f32)> = places.iter().enumerate().map(|(k, &p)| (lamp(k as u64 + 1, p, RANGE, Vec3::ONE), 1.0)).collect();
        let s = score(&ring[0].0, Vec3::ZERO, 1.0);
        assert!(s > 0.0 && ring.iter().all(|(l, _)| score(l, Vec3::ZERO, 1.0) == s), "the scores tie exactly");
        let chosen = choose(&ring, Vec3::ZERO);
        assert_eq!(chosen.len(), MAX_LIGHTS);
        assert!(chosen.iter().all(|(_, w)| *w == 1.0), "{chosen:?}");
        // The tie goes by key: the last key is the one left out, every frame.
        assert!(chosen.iter().all(|(l, _)| l.key <= MAX_LIGHTS as u64));
        // With only sixteen, the same.
        assert_eq!(choose(&ring[..MAX_LIGHTS], Vec3::ZERO), chosen);
        // A weaker light below a tie that fits whole: the first left out is it, and the sixteen
        // stand well above it.
        let mut weak = lamp(99, Vec3::new(0.0, 0.0, 300.0), RANGE, Vec3::ONE);
        weak.held *= 0.1;
        let mut more = ring[..MAX_LIGHTS].to_vec();
        more.push((weak, 1.0));
        let with_weak = choose(&more, Vec3::ZERO);
        assert_eq!(with_weak.len(), MAX_LIGHTS);
        assert!(with_weak.iter().all(|(l, w)| l.key != 99 && *w == 1.0), "{with_weak:?}");
        // A seventeenth light coming up to the sixteen from below: they fade towards it as it
        // nears (the cut), and once it ties or passes them the tie keeps the table lit: at no
        // step is everything put out.
        let mut last = Vec::new();
        for k in 0..=20 {
            let mut rising = lamp(50, Vec3::new(0.0, 0.0, 120.0), RANGE, Vec3::ONE);
            let full = score(&rising, Vec3::ZERO, 1.0);
            rising.held *= (s / full) * k as f32 / 20.0;
            let mut set = ring[..MAX_LIGHTS].to_vec();
            set.push((rising, 1.0));
            let now = choose(&set, Vec3::ZERO);
            assert!(!now.is_empty() && now.iter().map(|(_, w)| w).sum::<f32>() > 0.0, "{k}: never dark");
            last = now;
        }
        assert_eq!(last.len(), MAX_LIGHTS);
    }

    /// Sixteen lights at one score and a seventeenth rising through it in small steps, the exact
    /// tie among them, then past it: the table's total weight never jumps between adjacent steps
    /// (the old cut-to-zero at the tie flashed it from 0.03 to 16); clear of the cut the lights
    /// fade by their gap alone, as before; at the exact tie the table keeps its whole light.
    #[test]
    fn a_score_stepping_through_the_cut_moves_the_total_weight_smoothly() {
        let at = |k: u64| lamp(k, Vec3::new(k as f32, 0.0, 0.0), RANGE, Vec3::ONE);
        let with = |x: f32| {
            let mut best: Vec<(f32, Lamp, f32)> = (1..=MAX_LIGHTS as u64).map(|k| (1.0, at(k), 1.0)).collect();
            best.push((x, at(MAX_LIGHTS as u64 + 1), 1.0));
            best.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.key.cmp(&b.1.key)));
            Choice { best }
        };
        let mut last: Option<f32> = None;
        let mut worst = 0.0f32;
        for i in 0..=1200u16 {
            let x = 0.5 + f32::from(i) / 2000.0;
            let total = with(x).total_weight();
            assert!(total.is_finite() && total > 0.0, "{x}: {total}");
            if i == 1000 {
                assert_eq!(x, 1.0);
                assert_eq!(total, MAX_LIGHTS as f32, "the exact tie keeps the whole light");
            }
            // Clear of the cut (past the tie band): the gap's fade alone, as before.
            if (1.0 - x) / x >= TIE_BAND {
                assert!((total - MAX_LIGHTS as f32 * cut_rank(1.0, x)).abs() < 1e-4, "{x}: {total}");
            }
            if let Some(l) = last {
                worst = worst.max((total - l).abs());
            }
            last = Some(total);
        }
        assert!(worst < 1.0, "the total weight jumped by {worst} between adjacent steps");
        // The tie goes by key: the same lights kept every frame, the last key left out.
        let mut out = Vec::new();
        with(1.0).chosen(&mut out);
        assert_eq!(out.len(), MAX_LIGHTS);
        assert!(out.iter().all(|(l, w)| l.key <= MAX_LIGHTS as u64 && *w == 1.0), "{out:?}");
        // A few lights trading the last place still fade to nothing as they cross: one light at
        // the cut among fifteen well above it gets no weight back.
        let mut best: Vec<(f32, Lamp, f32)> = (1..MAX_LIGHTS as u64).map(|k| (2.0, at(k), 1.0)).collect();
        best.push((1.0, at(MAX_LIGHTS as u64), 1.0));
        best.push((1.0, at(MAX_LIGHTS as u64 + 1), 1.0));
        let pair = Choice { best };
        pair.chosen(&mut out);
        assert_eq!(out.len(), MAX_LIGHTS - 1, "the light tied at the cut fades out: {out:?}");
        assert!(out.iter().all(|(_, w)| *w == 1.0));
        assert_eq!(tie_share(1.0), 0.0);
        assert_eq!(tie_share(MAX_LIGHTS as f32), 1.0);
    }

    /// The choice keeps at most KEEP lights whatever is offered, asks the shelter only of lights
    /// that could make it, and gives what scoring every light and sorting gives.
    #[test]
    fn the_choice_is_bounded_and_asks_the_shelter_lazily() {
        let mut k = 0u32;
        let mut lights = Vec::new();
        for i in -10..=10 {
            for j in -10..=10 {
                k += 1;
                let mut l = lamp(u64::from(k), Vec3::new(i as f32 * 90.0, 120.0, j as f32 * 90.0), 400.0 + unit(k) * 600.0, Vec3::ONE);
                l.held = 0.2 + unit(k * 3 + 1) * 2.0;
                lights.push((l, if unit(k * 7 + 2) < 0.3 { unit(k * 11 + 3) } else { 1.0 }));
            }
        }
        let cam = Vec3::new(37.0, 150.0, -12.0);
        // Every light scored with its shelter and sorted: the reference.
        let mut all: Vec<(f32, Lamp, f32)> = lights.iter().map(|&(l, s)| (score(&l, cam, s), l, s)).filter(|(s, ..)| *s > 0.0).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.key.cmp(&b.1.key)));
        assert!(all.len() > 2 * KEEP);
        let mut choice = Choice::default();
        let mut asked = 0;
        for &(l, s) in &lights {
            choice.offer(l, cam, || {
                asked += 1;
                s
            });
            assert!(choice.best.len() <= KEEP && choice.best.capacity() <= 2 * KEEP);
        }
        assert!(asked < lights.len(), "the shelter asked of every light: {asked}");
        let kept: Vec<u64> = choice.best.iter().map(|e| e.1.key).collect();
        let reference: Vec<u64> = all.iter().take(KEEP).map(|e| e.1.key).collect();
        assert_eq!(kept, reference);
        // Reused: cleared, the same storage, the same answer.
        let cap = choice.best.capacity();
        choice.clear();
        for &(l, s) in &lights {
            choice.offer(l, cam, || s);
        }
        assert_eq!(choice.best.capacity(), cap);
        let mut out = Vec::new();
        choice.chosen(&mut out);
        assert_eq!(out, choose(&lights, cam));
        // In whatever order the lights come.
        let mut backwards = Choice::default();
        for &(l, s) in lights.iter().rev() {
            backwards.offer(l, cam, || s);
        }
        let mut out_back = Vec::new();
        backwards.chosen(&mut out_back);
        assert_eq!(out_back, out);
    }

    #[test]
    fn the_table_is_laid_out_as_the_shader_reads_it() {
        assert_eq!(TABLE_WIDTH, 49);
        let mut spot = lamp(7, Vec3::new(1.0, 2.0, 3.0), 300.0, Vec3::new(0.5, 0.25, 0.125));
        spot.cone = Some(Cone { way: Vec3::new(0.0, -2.0, 0.0), cos_inner: 0.9, cos_outer: 0.8 });
        let point = lamp(8, Vec3::new(4.0, 5.0, 6.0), 200.0, Vec3::ONE);
        let t = table_texels(&[(spot, 1.0), (point, 0.5)], true, 1.0);
        assert_eq!(t.len(), TABLE_WIDTH as usize);
        assert_eq!(t[0], [2.0, 1.0, 0.0, 0.0]);
        assert_eq!(t[1], [1.0, 2.0, 3.0, 300.0]);
        assert_eq!(t[2], [0.5, 0.25, 0.125, 0.9]);
        assert_eq!(t[3], [0.0, -1.0, 0.0, 0.8]);
        assert_eq!(t[4], [4.0, 5.0, 6.0, 200.0]);
        assert_eq!(t[5], [0.5, 0.5, 0.5, -1.0]);
        assert_eq!(t[6], [0.0, 0.0, 0.0, -2.0]);
        assert!(t[7..].iter().all(|v| *v == [0.0; 4]));
        // Classic lighting: y 0. By day the lamps come to next to nothing.
        assert_eq!(table_texels(&[(point, 1.0)], false, 1.0)[0], [1.0, 0.0, 0.0, 0.0]);
        let noon = table_texels(&[(point, 1.0)], false, day_share(0.7));
        assert!(noon[2][0] < 0.05, "{:?}", noon[2]);
    }

    #[test]
    fn a_lamp_matters_at_night_not_by_day() {
        assert!(day_share(0.05) > 0.95);
        assert!(day_share(0.1) > 0.85);
        assert!(day_share(0.6) < 0.05 && day_share(0.6) > 0.0);
        assert_eq!(day_share(f32::NAN), 1.0);
        let mut last = 1.0;
        for k in 0..=20 {
            let d = day_share(k as f32 / 20.0);
            assert!(d <= last);
            last = d;
        }
        assert_eq!(fog_luma(Vec3::splat(0.5), true), 0.5);
        assert!(fog_luma(Vec3::splat(0.214), false) > 0.49 && fog_luma(Vec3::splat(0.214), false) < 0.51);
        assert_eq!(fill_share(500.0), 1.0);
        assert!(fill_share(FILL_FROM + FILL_SPAN) == 0.5 && fill_share(4000.0) < 0.2);
    }

    #[test]
    fn dry_does_no_work() {
        assert!(!wanted(true, 0, false), "nothing drawn");
        assert!(!wanted(false, 5000, false), "Advanced weather off");
        assert!(!wanted(true, 5000, true), "NVF_RAIN_LIGHT=0");
        assert!(wanted(true, 1, false));
        // The wet ground's demand from its state: outdoors, above water, something wet shown.
        assert!(wet_wants_lamps(true, false, true));
        assert!(!wet_wants_lamps(false, false, true), "indoors");
        assert!(!wet_wants_lamps(true, true, true), "under water");
        assert!(!wet_wants_lamps(true, false, false), "dry");
        let empty = empty_table();
        assert_eq!(empty.len(), TABLE_WIDTH as usize);
        assert!(empty.iter().all(|v| *v == [0.0; 4]), "the texture starts zeroed, the same table");
        assert_eq!(rain_light(&empty, Vec3::ZERO, Vec3::X), (Vec3::ZERO, Vec3::ZERO));
        let mut table = RainLightTable::default();
        table.clear();
        assert_eq!(table.generation, 0, "an empty table cleared is not written again");
        table.set(one(lamp(1, Vec3::ZERO, RANGE, Vec3::ONE), false));
        assert_eq!((table.count(), table.generation), (1, 1));
        table.set(one(lamp(1, Vec3::ZERO, RANGE, Vec3::ONE), false));
        assert_eq!(table.generation, 1, "the same table: no write");
        table.clear();
        assert_eq!((table.count(), table.generation), (0, 2));
        // No light in reach: nothing chosen.
        assert!(choose(&[(lamp(1, Vec3::splat(5000.0), RANGE, Vec3::ONE), 1.0)], Vec3::ZERO).is_empty());
        assert!(choose(&[(lamp(1, Vec3::ZERO, RANGE, Vec3::ZERO), 1.0)], Vec3::ZERO).is_empty(), "a dark light");
    }

    #[test]
    fn the_colour_is_in_the_scenes_units() {
        let unit = crate::sky::light_unit();
        let c = Color::LinearRgba(LinearRgba::rgb(1.0, 0.5, 0.25));
        let classic = scene_colour(c, crate::lights::lumens(2.0, unit), false, unit);
        assert!((classic - Vec3::new(2.0, 1.0, 0.5)).length() < 1e-4, "{classic}");
        let physical = scene_colour(c, crate::lights::lumens(2.0, unit), true, unit);
        assert!((physical - crate::medium_air_local::decode_local_light_radiance(c, crate::lights::lumens(2.0, unit), unit)).length() < 1e-6);
        assert_eq!(scene_colour(c, 0.0, false, unit), Vec3::ZERO);
        assert_eq!(scene_colour(c, f32::NAN, true, unit), Vec3::ZERO);
    }

    /// A lamp in the open keeps its light; one deep under a broad roof gives none; one under the
    /// rim of a roof, beside the open air, keeps most of it.
    #[test]
    fn a_light_under_a_roof_is_left_out_and_a_porch_lamp_kept() {
        use crate::rain_cover::{RainCover, RAYS_PER_FRAME, SQUARES};
        let eye = Vec2::new(16.0, 16.0);
        // A roof at 300 over game x in [-1024, 256), y in [-1024, 1024); ground at 0.
        let roof = |p: Vec2| if (-1024.0..256.0).contains(&p.x) && (-1024.0..1024.0).contains(&p.y) { 300.0 } else { 0.0 };
        let mut cover = RainCover::default();
        for _ in 0..SQUARES * 3 {
            if cover.grid.sample(eye, RAYS_PER_FRAME, |at| Some(roof(at))) == 0 {
                break;
            }
        }
        // Bevy (x, y up, z) from game (x, y, height).
        let at = |x: f32, y: f32, h: f32| Vec3::new(x, h, -y);
        assert_eq!(shelter(&cover, at(600.0, 0.0, 200.0), 300.0), 1.0, "in the open");
        assert_eq!(shelter(&cover, at(-500.0, 0.0, 200.0), 300.0), 0.0, "inside");
        let porch = shelter(&cover, at(220.0, 0.0, 200.0), 300.0);
        assert!(porch > 0.5, "under the rim: {porch}");
        // Nothing known: kept.
        assert_eq!(shelter(&RainCover::default(), at(-500.0, 0.0, 200.0), 300.0), 1.0);
        // Left out of the choice: its weight is the shelter's.
        let inside = lamp(1, at(-500.0, 0.0, 200.0), 300.0, Vec3::ONE);
        assert!(choose(&[(inside, 0.0)], at(-500.0, 0.0, 150.0)).is_empty());
    }

    /// The choice runs before the wet camera reads its count, and the wet ground's demand is
    /// its state's, not the camera uniform's (no frame on last frame's count).
    #[test]
    fn the_choice_comes_before_the_wet_camera() {
        let source = include_str!("rain_light.rs").replace("\r\n", "\n");
        let start = source.find("            choose_lights\n").expect("the choice's systems");
        let end = start + source[start..].find("let Some(render_app)").expect("the plugin's render part");
        assert!(source[start..end].contains(".before(crate::rain_wet::follow_camera)"));
        assert!(!source.contains(concat!("RainWet", "::draws")), "the demand is the wet state's");
        // rain_wet.rs never orders its camera before the choice (no cycle).
        assert!(!include_str!("rain_wet.rs").contains(concat!("before(crate::rain_light", "::")));
    }

    /// The shader holds the constants and the layout the CPU side has, and no bindings.
    #[test]
    fn the_shader_holds_what_the_cpu_side_has() {
        let source = include_str!("rain_light.wesl").replace("\r\n", "\n");
        assert!(source.contains(&format!("const NVF_RAIN_LIGHT_MAX: i32 = {MAX_LIGHTS};")));
        for (name, value) in [("NVF_RAIN_LIGHT_BACK", PHASE_BACK), ("NVF_RAIN_LIGHT_FORWARD", PHASE_FORWARD), ("NVF_RAIN_LIGHT_MOST", MOST)] {
            assert!(source.contains(&format!("const {name}: f32 = {value:?};")), "{name} = {value:?}");
        }
        assert!(source.contains("struct RainLit {\n    // "));
        assert!(source.contains("    colour: vec3<f32>,") && source.contains("    toward: vec3<f32>,"));
        assert!(source.contains("fn nvf_rain_light(table: texture_2d<f32>, world: vec3<f32>, to_eye: vec3<f32>) -> RainLit"));
        // Three texels a light after the header; the loop skipped with none.
        assert!(source.contains("vec2<i32>(1 + 3 * i, 0)") && source.contains("vec2<i32>(2 + 3 * i, 0)") && source.contains("vec2<i32>(3 + 3 * i, 0)"));
        assert!(source.contains("if count == 0 {\n        return RainLit(vec3<f32>(0.0), vec3<f32>(0.0));"));
        assert!(source.contains("let b2 = behind * behind;") && source.contains("(b2 * b2)"));
        assert!(source.contains("return w * w * (0.22 / (u + 0.09));") && source.contains("return clamp(1.0 - u, 0.0, 1.0);"));
        assert!(!source.contains("@group") && !source.contains("@binding") && !source.contains("var<storage"), "no bindings of its own");
        assert!(!source.contains("textureSample"), "textureLoad only: the texture is not filterable");
        // The side test the splashes take, and the drops' call through it with no side.
        assert!(source.contains(&format!("const NVF_RAIN_LIGHT_SIDE_SOFT: f32 = {SIDE_SOFT:?};")));
        assert!(source.contains("return nvf_rain_light_facing(table, world, to_eye, vec3<f32>(0.0));"));
        assert!(source.contains("fn nvf_rain_light_facing(table: texture_2d<f32>, world: vec3<f32>, to_eye: vec3<f32>, n: vec3<f32>) -> RainLit"));
        assert!(source.contains("return clamp(1.0 + dot(n, to_light) / NVF_RAIN_LIGHT_SIDE_SOFT, 0.0, 1.0);"));
        assert!(source.contains("* (nvf_rain_light_falloff(d2, r2, physical) * s * s * nvf_rain_light_side(n, to_light));"));
    }

    /// Spray on a surface takes the lamps on its side and none from below its plane; a drop (no
    /// side) takes every lamp exactly as before the side test, so the streaks do not change.
    #[test]
    fn spray_takes_the_lamps_on_its_side() {
        let l = lamp(1, Vec3::new(0.0, 100.0, 0.0), RANGE, Vec3::splat(0.8));
        let table = one(l, false);
        let eye = Vec3::new(0.0, 0.0, 1.0);
        // No side: the drops' light, whatever the lamp's place, and the side factor exactly 1.
        for to_light in [Vec3::Y, -Vec3::Y, Vec3::X] {
            assert_eq!(side(Vec3::ZERO, to_light), 1.0);
        }
        let below_lamp = Vec3::new(0.0, 40.0, 0.0);
        let drop = rain_light(&table, below_lamp, eye);
        assert_eq!(rain_light_facing(&table, below_lamp, eye, Vec3::ZERO), drop);
        // On a surface facing up under the lamp: the drop's light, the lamp being on its side.
        assert_eq!(rain_light_facing(&table, below_lamp, eye, Vec3::Y), drop);
        assert!(drop.0.length() > 0.0);
        // On the top of an awning above the lamp: nothing from below.
        let above_lamp = Vec3::new(0.0, 160.0, 0.0);
        assert!(rain_light(&table, above_lamp, eye).0.length() > 0.0, "a drop there is lit");
        assert_eq!(rain_light_facing(&table, above_lamp, eye, Vec3::Y).0, Vec3::ZERO, "the awning's top is not");
        // Soft across the plane: a lamp level with the surface keeps its light, one just below
        // keeps some of it.
        assert_eq!(side(Vec3::Y, Vec3::X), 1.0);
        let just_below = Vec3::new(1.0, -0.1, 0.0).normalize();
        assert!((0.0..1.0).contains(&side(Vec3::Y, just_below)) && side(Vec3::Y, just_below) > 0.5);
    }
}
