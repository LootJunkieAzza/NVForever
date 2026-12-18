//! Wet vegetation (weather phase 4, package 2): grass, leaf cards, bark,
//! and distant tree billboards take the local (placed plants drawn through the NIF material do not yet)
//! moisture at their own root, and wet foliage near the camera sheds a few drops when a gust
//! shakes it. [design; after Weick and Zhou, "Simulating Tropical Weather in Far Cry 6", GDC
//! 2022, slide 53 / guide section 20: vegetation moved off the static shadow-gated wetness path,
//! which mis-shadowed trunks and low foliage under canopies and turned flat leaf cards into uniform
//! mirrors, onto a dynamic path with matte and specular tailoring in the vegetation shaders; slide
//! 136 / guide section 54 for storm-driven tree motion staying within what distant levels of detail
//! show. No code or numbers taken. Everything below is an NVForever adaptation.]
//!
//! - **One owner for the moisture.** The ground's map (rain_ground.rs) and the weather-wide stores
//!   (rain_wet.rs) own the film; this module keeps no history of its own. [`VegWet`] is a derived
//!   view of the same answers for plants: for every cell of the ground map's lattice about the camera
//!   (the same [`CELL`], [`SIDE`] and ring), the film a plant rooted on the cell's topmost surface
//!   holds (`RainGround::wetness_at` at the cover grid's top: the map's own history where it holds
//!   the place, else the weather-wide film by the place's exposure) and that top's height. A frame
//!   visits [`rain_ground::budget`](crate::rain_ground::budget) cells in ring order (the whole map
//!   in about a quarter of a second at any frame rate), so the view lags the map by at most a sweep.
//! - **On the GPU** ([`VegWetImage`]): one Rg32Float image, [`SIDE`] wide and [`ROWS`] high (the
//!   last row the head: on, the weather-wide film off the map, the ring's middle), bound in each
//!   vegetation material (grass binding 104, trees 101) and written into its one texture in the
//!   render world when a texel changed (as ripples.rs writes its image: never by changing the
//!   asset, so no material is prepared again). Read with `textureLoad` (veg_wet.wesl).
//! - **Per instance, not per pixel**: every shader reads the map at the plant's root (a tree's or a
//!   shape's origin, a grass plant's foot), so a card swaying across a cell's edge keeps its value:
//!   no highlight flickers. Shelter: a plant counts as under something only when the cover grid's
//!   top stands [`ROOF_CLEAR`] above the plant's own top, so a tree's own trunk collision (which
//!   the cover rays may hit) never shelters it, while a shrub under an awning stays dry
//!   [design: guide section 20 accepted losing static rain shadowing for trees, rarely placed
//!   indoors; here the roof test keeps the common shelters and drops the self-shadowing].
//! - **The look** (veg_wet.wesl `veg_wet_look`): leaves and grass darken a little and take a
//!   restrained, wide sheen (roughness down to [`WET_ROUGHNESS`], reflectance up to about water's),
//!   faded out with distance so no far level of detail shimmers; bark darkens most and takes no
//!   gloss. Foliage dries faster than the ground (the film's square). Every level of detail of a
//!   plant runs the same function on the same root, so a dry-to-wet change is the same at every
//!   level and nothing pops at a switch.
//! - **One owner a pixel** (veg_wet.wesl notes on `VEG_WET_MARK`): with Advanced weather on
//!   (`globals.nvf_weather.x`) and the head on, a tree, leaf card, billboard or grass fragment owns
//!   its pixel, takes this look and writes `VEG_WET_MARK` (253/255) as its alpha in the main pass;
//!   the ground's full-screen composite (rain_wet.wesl `wet_owned`) leaves owned pixels alone. With
//!   alpha to coverage (`SOFT_EDGES`, `GRASS_COVERAGE`) only a fragment covering its pixel from
//!   `VEG_WET_SOLID` (0.96) owns it; a partial edge keeps its coverage, takes no look here and is
//!   the composite's, so nothing is wet twice or left dry. Known limit [design]: a pixel mixing
//!   an owned sample with a partial edge's resolves below the band and is wetted by the composite
//!   whole. The mark is the one code every owner writes (a tracked actor's too), read as a narrow
//!   band, so a pixel half plant and half actor stays owned. A non-owning coverage from
//!   `VEG_WET_SOLID` is written whole only while the head is on (the composite may draw); with the
//!   head off the edges are exactly as authored. With Advanced weather off the shaders test one
//!   uniform and read no texel and rebuild no transform; with the head off they write their old
//!   alpha and the composite wets them.
//! - **Shedding** ([`VegDrops`]): the nearest wet foliage ([`CANDIDATES`] plants within
//!   [`SHED_REACH`], found [`VISITS`] plants a frame) sheds a short burst of drops when the gust's
//!   push at it rises past [`SHED_PUSH`], then waits [`COOLDOWN_SECS`] and until the push falls
//!   under [`REARM_PUSH`] again, so a steady gale does not machine-gun. At most [`MAX_DROPS`] live;
//!   each falls with exact linear drag towards the wind and terminal speed and dies at its plant's
//!   foot or after [`LIFE_SECS`]. Visual only: shedding takes nothing from the map.
//! - **Turns** (rain_wet.rs `WetTurn`): Advanced weather off, or dry outdoors with nothing falling
//!   and nothing showing: the map's head says off (the shaders' first test; written once) and no
//!   cell is visited; indoors the head says off and the cells are kept; another world or a travel
//!   ([`VegWet::travel`]) empties every cell and every drop and sends the head cleared (off, no
//!   far film), so the new place never shows the old one's film.
//! - **Drops are deferred** (phase 4 review): the CPU pool ([`VegDrops`]) exists behind the test
//!   aid `NVF_VEG_DROPS=1` and nothing draws it yet; off by default it costs nothing.
//!
//! Cost [design, counted from the code, not measured]: in rain or while anything is wet, about
//! 270 cells a frame at 60 frames (each one `RainCover::height` and one `RainGround::wetness_at`:
//! a cover exposure query of at most about eleven lookups and one map sample), a walk of the
//! 4,096 slots when the camera crosses a cell's edge, 33 KB written to the GPU in a frame any
//! texel changed (films are kept to 1/512). On the GPU, with Advanced weather on, one `textureLoad`
//! of the head and, where it says on, the middle's and one of the cell per fragment of a tree and
//! per vertex of grass; with Advanced weather off one uniform compare and no read. Shedding:
//! [`VISITS`] plant transforms, [`CANDIDATES`] gust reads and map reads and up to [`MAX_DROPS`]
//! drop steps a frame, only with the test aid `NVF_VEG_DROPS=1` until the drops are drawn.
//!
//! Test aids: `NVF_VEG_WET=0` keeps the map off (vegetation as before), `NVF_VEG_WET=full` holds
//! every plant fully wet outdoors (for pictures of the look and the levels of detail);
//! `NVF_VEG_DROPS=1` runs the shedding. Log lines: `veg wet: on`, `veg wet: off (...)`,
//! `veg drops: N shed, M live` at most every ten seconds while shedding.

use crate::fly::FlyCam;
use crate::rain_cover::RainCover;
use crate::rain_ground::RainGround;
use crate::rain_wet::{RainWetness, Turn, WetTurn, UNKNOWN_OPEN};
use bevy::asset::{load_internal_asset, uuid_handle, RenderAssetUsages};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{Extent3d, TexelCopyBufferLayout, TextureDimension, TextureFormat};
use bevy::render::renderer::RenderQueue;
use bevy::render::texture::GpuImage;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};

/// veg_wet.wesl, imported as `nvforever::veg_wet`.
const SHADER: Handle<Shader> = uuid_handle!("8c3f1a6e-2d47-4b9a-9e05-7a1d6c4b2f90");

/// The ground map's lattice (rain_ground.rs): a cell's side (units), cells a side, the ring's
/// rim (cells from its middle) over which the map gives way to the weather-wide film.
pub const CELL: f32 = crate::rain_ground::CELL;
pub const SIDE: i32 = crate::rain_ground::SIDE;
pub const CELLS: usize = crate::rain_ground::CELLS;
const HALF: i32 = SIDE / 2;
pub const RIM_FROM: f32 = crate::rain_ground::RIM_FROM;
pub const RIM_TO: f32 = crate::rain_ground::RIM_TO;
/// The image's rows: one a cell row, then the head.
pub const ROWS: i32 = SIDE + 1;
pub const TEXELS: usize = (SIDE * ROWS) as usize;
/// How far (units) the cover grid's top must stand above a plant's own top for the plant to be
/// under it (veg_wet.wesl `VEG_ROOF_CLEAR`) [design: the ground map's `LAYER_FAR`].
pub const ROOF_CLEAR: f32 = 48.0;
/// The height (units) a grass plant counts as for that test (veg_wet.wesl `VEG_GRASS_HEIGHT`)
/// [design: about a metre, over the game's tallest grass].
#[cfg_attr(not(test), allow(dead_code))]
pub const GRASS_HEIGHT: f32 = 64.0;
/// A cell not filled for the ring yet (veg_wet.wesl `VEG_UNFILLED`), and a top not known.
const UNFILLED: f32 = -1.0;
const NO_TOP: f32 = -1.0e9;
/// Films are kept to steps of 1/this, so a soaked or dry map stops writing [design].
const QUANT: f32 = 512.0;
/// The sheen's roughness (veg_wet.wesl `VEG_WET_ROUGHNESS`).
#[cfg_attr(not(test), allow(dead_code))]
pub const WET_ROUGHNESS: f32 = 0.55;

/// The test aid `NVF_VEG_WET`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aid {
    None,
    Off,
    Full,
}

pub fn parse_aid(value: Option<&str>) -> Aid {
    match value.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if v == "0" || v == "off" => Aid::Off,
        Some(v) if v == "full" => Aid::Full,
        _ => Aid::None,
    }
}

static AID: std::sync::LazyLock<Aid> = std::sync::LazyLock::new(|| parse_aid(std::env::var("NVF_VEG_WET").ok().as_deref()));

/// Whether the drops are simulated (test aid `NVF_VEG_DROPS=1`; off until they are drawn).
fn drops_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("NVF_VEG_DROPS").is_ok_and(|v| v.trim() == "1"))
}

/// The cell holding Bevy (x, z); `None` for a value not finite or out of range.
fn cell_of(x: f32, z: f32) -> Option<(i32, i32)> {
    let (a, b) = ((x / CELL).floor(), (z / CELL).floor());
    let range = -1.0e9..1.0e9;
    (range.contains(&a) && range.contains(&b)).then_some((a as i32, b as i32))
}

fn slot(at: (i32, i32)) -> usize {
    (at.1.rem_euclid(SIDE) * SIDE + at.0.rem_euclid(SIDE)) as usize
}

fn in_ring(centre: (i32, i32), at: (i32, i32)) -> bool {
    (-HALF..HALF).contains(&(at.0 - centre.0)) && (-HALF..HALF).contains(&(at.1 - centre.1))
}

/// The cell of the ring about `centre` that slot `i` holds (rain_ground.rs `at_of`).
fn at_of(centre: (i32, i32), i: usize) -> (i32, i32) {
    let (sx, sz) = ((i % SIDE as usize) as i32, (i / SIDE as usize) as i32);
    let lo = (centre.0 - HALF, centre.1 - HALF);
    (lo.0 + (sx - lo.0).rem_euclid(SIDE), lo.1 + (sz - lo.1).rem_euclid(SIDE))
}

/// A cell's middle, Bevy (x, z).
fn middle(at: (i32, i32)) -> Vec2 {
    Vec2::new((at.0 as f32 + 0.5) * CELL, (at.1 as f32 + 0.5) * CELL)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Foliage's wetness from the film (veg_wet.wesl `veg_wet_foliage`).
pub fn foliage(film: f32) -> f32 {
    let f = unit(film);
    f * f
}

/// The vegetation view of the moisture about the camera (module notes).
#[derive(Resource, Clone, Debug)]
pub struct VegWet {
    /// The cell each slot holds, `None` until filled for the ring.
    ats: Vec<Option<(i32, i32)>>,
    /// The image's texels, row by row: [`CELLS`] cells, then the head.
    texels: Vec<[f32; 2]>,
    centre: Option<(i32, i32)>,
    cursor: usize,
    on: bool,
    /// The weather-wide film where nothing is known.
    far: f32,
    /// Bumped whenever a texel changes.
    sent: u64,
}

impl Default for VegWet {
    fn default() -> Self {
        let mut v = VegWet { ats: vec![None; CELLS], texels: vec![[UNFILLED, NO_TOP]; TEXELS], centre: None, cursor: 0, on: false, far: 0.0, sent: 0 };
        v.write_head();
        v
    }
}

impl VegWet {
    /// Whether the shaders draw anything wet.
    pub fn on(&self) -> bool {
        self.on
    }

    /// Bumped whenever the image's texels change.
    pub fn sent(&self) -> u64 {
        self.sent
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn texels(&self) -> &[[f32; 2]] {
        &self.texels
    }

    fn put(&mut self, i: usize, t: [f32; 2]) {
        if self.texels[i] != t {
            self.texels[i] = t;
            self.sent += 1;
        }
    }

    /// The head row: (on, the weather-wide film), (the ring's middle x, z).
    fn write_head(&mut self) {
        let mid = self.centre.map_or(Vec2::ZERO, |c| Vec2::new(c.0 as f32, c.1 as f32) * CELL);
        let on = if self.on { 1.0 } else { 0.0 };
        self.put(CELLS, [on, self.far]);
        self.put(CELLS + 1, [mid.x, mid.y]);
    }

    /// Every cell unfilled (another world, a travel); the head kept.
    pub fn reset(&mut self) {
        if self.ats.iter().any(Option::is_some) {
            self.ats.fill(None);
            self.texels[..CELLS].fill([UNFILLED, NO_TOP]);
            self.sent += 1;
        }
        self.cursor = 0;
    }

    /// Off: nothing drawn, nothing kept (Advanced weather off, the aid, dry outdoors). Once; then
    /// nothing is walked.
    pub fn off(&mut self) {
        if self.on || self.centre.is_some() {
            self.reset();
            self.on = false;
            self.far = 0.0;
            self.centre = None;
            self.write_head();
        }
    }

    /// Another world or a travel (`Turn::Reset`): every cell unfilled and the head cleared (off,
    /// no far film, no middle) and sent, so the new place shows nothing of the old one's film
    /// until its first step turns the head on again.
    pub fn travel(&mut self) {
        self.reset();
        self.on = false;
        self.far = 0.0;
        self.centre = None;
        self.write_head();
    }

    /// Indoors: nothing drawn, the cells kept for the way out.
    pub fn hold(&mut self) {
        if self.on {
            self.on = false;
            self.write_head();
        }
    }

    /// Keep the ring about `eye` (Bevy x, z): slots whose cell left it are unfilled.
    fn follow(&mut self, eye: Vec2) {
        let Some(c) = cell_of(eye.x, eye.y) else { return };
        if self.centre == Some(c) {
            return;
        }
        self.centre = Some(c);
        let mut changed = false;
        for (at, t) in self.ats.iter_mut().zip(self.texels.iter_mut()) {
            if at.is_some_and(|a| !in_ring(c, a)) {
                *at = None;
                *t = [UNFILLED, NO_TOP];
                changed = true;
            }
        }
        if changed {
            self.sent += 1;
        }
    }

    /// One frame outdoors while anything is wet: the ring kept about `eye` (Bevy x, z), `far` the
    /// film taken where nothing is known, `budget` cells visited from the cursor, each filled with
    /// what `probe` (the cell's middle, Bevy x, z) answers: the film of a plant on its topmost
    /// surface and that surface's height (Bevy y), if known.
    pub fn step(&mut self, eye: Vec2, far: f32, budget: usize, mut probe: impl FnMut(Vec2) -> (f32, Option<f32>)) {
        self.on = true;
        self.far = (unit(far) * QUANT).round() / QUANT;
        self.follow(eye);
        if let Some(centre) = self.centre {
            let n = budget.min(CELLS);
            for k in 0..n {
                let i = (self.cursor + k) % CELLS;
                let at = at_of(centre, i);
                let (film, top) = probe(middle(at));
                let top = top.filter(|t| t.is_finite()).unwrap_or(NO_TOP);
                self.ats[i] = Some(at);
                self.put(i, [(unit(film) * QUANT).round() / QUANT, top]);
            }
            self.cursor = (self.cursor + n) % CELLS;
        }
        self.write_head();
    }

    /// The film a plant rooted at `root` (Bevy) and `height` units tall holds, as veg_wet.wesl
    /// `veg_wet_film` reads it.
    pub fn film_at(&self, root: Vec3, height: f32) -> f32 {
        let head = self.texels[CELLS];
        if head[0] < 0.5 || !root.is_finite() {
            return 0.0;
        }
        let far = unit(head[1]);
        let mid = self.texels[CELLS + 1];
        let reach = (root.x - mid[0]).abs().max((root.z - mid[1]).abs()) / CELL;
        let rim = 1.0 - smoothstep(RIM_FROM, RIM_TO, reach);
        if rim <= 0.0 {
            return far;
        }
        let Some(at) = cell_of(root.x, root.z) else { return far };
        let t = self.texels[slot(at)];
        if t[0] < 0.0 {
            return far;
        }
        let under = t[1] > root.y + height.max(0.0) + ROOF_CLEAR;
        let near = if under { 0.0 } else { unit(t[0]) };
        far + (near - far) * rim
    }

    /// The texels as the image's bytes (little-endian f32, r then g).
    fn bytes_into(&self, out: &mut Vec<u8>) {
        out.clear();
        for t in &self.texels {
            out.extend_from_slice(&t[0].to_le_bytes());
            out.extend_from_slice(&t[1].to_le_bytes());
        }
    }
}

/// The map's image, bound by every vegetation material (module notes). All unfilled and off until
/// the first write.
#[derive(Resource, Clone, Debug)]
pub struct VegWetImage(pub Handle<Image>);

impl FromWorld for VegWetImage {
    fn from_world(world: &mut World) -> Self {
        let mut data = Vec::with_capacity(TEXELS * 8);
        VegWet::default().bytes_into(&mut data);
        let image = Image::new(
            Extent3d { width: SIDE as u32, height: ROWS as u32, depth_or_array_layers: 1 },
            TextureDimension::D2,
            data,
            TextureFormat::Rg32Float,
            RenderAssetUsages::default(),
        );
        VegWetImage(world.resource_mut::<Assets<Image>>().add(image))
    }
}

/// Each frame: the view follows the stores' turn (module notes). In PostUpdate, after the ground's
/// map has stepped (rain_ground.rs `update_ground`).
#[allow(clippy::type_complexity)]
pub(crate) fn update_veg_wet(
    mut veg: ResMut<VegWet>,
    (turn, wetness, ground, cover): (Res<WetTurn>, Res<RainWetness>, Option<Res<RainGround>>, Option<Res<RainCover>>),
    camera: Query<&GlobalTransform, With<FlyCam>>,
) {
    let aid = *AID;
    let was = veg.on();
    if aid == Aid::Off || !crate::wind_field::advanced() {
        veg.off();
    } else {
        match turn.0 {
            Turn::Off => veg.off(),
            Turn::Reset => veg.travel(),
            Turn::Hold => veg.hold(),
            Turn::Step(rain, _, dt) => {
                let falling = rain.is_finite() && rain > 0.0;
                let shows = wetness.shows() || ground.as_deref().is_some_and(RainGround::shows);
                if aid != Aid::Full && !falling && !shows {
                    veg.off();
                } else if let Ok(cam) = camera.single() {
                    let eye = cam.translation();
                    let budget = crate::rain_ground::budget(dt);
                    if aid == Aid::Full {
                        veg.step(Vec2::new(eye.x, eye.z), 1.0, budget, |_| (1.0, None));
                    } else {
                        let far = wetness.film * UNKNOWN_OPEN;
                        let (ground, cover) = (ground.as_deref(), cover.as_deref());
                        veg.step(Vec2::new(eye.x, eye.z), far, budget, |xz| match (ground, cover) {
                            (Some(g), Some(c)) => {
                                let top = c.height(xz.x, -xz.y);
                                (g.wetness_at(Vec3::new(xz.x, top.unwrap_or(eye.y), xz.y), c).film, top)
                            }
                            _ => (far, None),
                        });
                    }
                }
            }
        }
    }
    if veg.on() != was {
        if veg.on() {
            info!("veg wet: on");
        } else {
            info!("veg wet: off ({})", if aid == Aid::Off { "NVF_VEG_WET=0" } else if crate::wind_field::advanced() { "dry, indoors or another world" } else { "Advanced weather off" });
        }
    }
}

// Shedding ------------------------------------------------------------------------------------

/// Live drops at most [design].
pub const MAX_DROPS: usize = 96;
/// Plants watched for shedding at once, and plants looked at a frame to find them [design].
pub const CANDIDATES: usize = 12;
pub const VISITS: usize = 128;
/// Only foliage this near the camera (units, to the crown's middle) sheds [design: about 17 m].
pub const SHED_REACH: f32 = 1200.0;
/// A watched plant not seen again by the search for this long is dropped (seconds).
const STALE_SECS: f32 = 2.0;
/// The gust's push (wind_field.wesl `nvf_wind_push`) at which wet foliage sheds, and the push it
/// must fall under before it can shed again [design: a usual breeze's gust crest pushes about
/// 0.3, a storm's about 0.7].
pub const SHED_PUSH: f32 = 0.45;
pub const REARM_PUSH: f32 = 0.35;
/// The least foliage wetness ([`foliage`]) that sheds anything.
pub const SHED_WET: f32 = 0.2;
/// A burst: its length (seconds) and its drops a second at full wetness; then the plant waits
/// [design: seven drops a burst from a soaked crown].
pub const BURST_SECS: f32 = 0.6;
pub const SHED_RATE: f32 = 12.0;
pub const COOLDOWN_SECS: f32 = 4.0;
/// A drop's longest life (seconds), its fall: gravity (units/s², about 9.8 m/s² at 70 units a
/// metre) and the drag towards the air's motion (1/s; terminal speed GRAVITY / DRAG, about
/// 3.9 m/s) [design].
pub const LIFE_SECS: f32 = 3.0;
pub const GRAVITY: f32 = 686.0;
pub const DRAG: f32 = 2.5;

/// The push a gust gives (wind_field.wesl `nvf_wind_push`).
pub fn push(strength: f32, gust: f32) -> f32 {
    strength.max(0.0).powf(0.75) * (0.08 + 0.92 * gust)
}

/// One drop (Bevy world units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VegDrop {
    pub position: Vec3,
    pub velocity: Vec3,
    /// Seconds since it was shed.
    pub age: f32,
    /// It dies below this height (its plant's foot).
    pub floor: f32,
}

impl VegDrop {
    /// `dt` seconds on in an air moving at `air` (Bevy, horizontal): exact for linear drag, the
    /// same for one long step as for many short ones while the air holds.
    pub fn fall(&mut self, air: Vec3, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let target = Vec3::new(air.x, -GRAVITY / DRAG, air.z);
        let decay = (-DRAG * dt).exp();
        let gone = self.velocity - target;
        self.position += target * dt + gone * ((1.0 - decay) / DRAG);
        self.velocity = target + gone * decay;
        self.age += dt;
    }

    pub fn dead(&self) -> bool {
        self.age >= LIFE_SECS || self.position.y <= self.floor || !self.position.is_finite()
    }
}

/// A plant watched for shedding and its state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shedder {
    pub entity: Entity,
    /// Its foot, its crown's middle and radius (Bevy, units).
    pub root: Vec3,
    pub crown: Vec3,
    pub radius: f32,
    /// Seconds since the search last saw it.
    pub seen: f32,
    /// May shed again (the push fell under [`REARM_PUSH`] since the last burst).
    pub armed: bool,
    /// Seconds left of the burst under way, the drops owed in it, seconds left of the wait.
    pub burst: f32,
    pub owed: f32,
    pub cooldown: f32,
}

impl Shedder {
    pub fn new(entity: Entity, root: Vec3, crown: Vec3, radius: f32) -> Self {
        Shedder { entity, root, crown, radius, seen: 0.0, armed: true, burst: 0.0, owed: 0.0, cooldown: 0.0 }
    }

    /// The plant's height above its foot (units).
    pub fn height(&self) -> f32 {
        (self.crown.y + self.radius - self.root.y).max(0.0)
    }

    /// `dt` seconds on with the gust's push and the foliage's wetness `wet` held: the drops to shed
    /// now. Every rate is per real second and the burst's drops are owed over its own seconds, so
    /// a burst sheds the same number at any frame rate.
    pub fn tick(&mut self, push: f32, wet: f32, dt: f32) -> u32 {
        if !dt.is_finite() || dt <= 0.0 {
            return 0;
        }
        self.cooldown = (self.cooldown - dt).max(0.0);
        if self.burst > 0.0 {
            let span = self.burst.min(dt);
            self.burst -= span;
            self.owed += SHED_RATE * unit(wet) * span;
            let now = self.owed.floor();
            self.owed -= now;
            if self.burst <= 0.0 {
                self.burst = 0.0;
                self.owed = 0.0;
                self.cooldown = COOLDOWN_SECS;
            }
            return now as u32;
        }
        if push < REARM_PUSH {
            self.armed = true;
        }
        if self.armed && self.cooldown <= 0.0 && push >= SHED_PUSH && wet >= SHED_WET {
            self.armed = false;
            self.burst = BURST_SECS;
            self.owed = 0.0;
        }
        0
    }
}

/// The drops and the plants watched (module notes).
#[derive(Resource, Debug, Default)]
pub struct VegDrops {
    drops: Vec<VegDrop>,
    watched: Vec<Shedder>,
    /// Where the search goes on, among the plants.
    cursor: usize,
    /// Drops shed so far: the place of the next one, and the log's count.
    shed: u64,
    logged: f32,
}

/// A hash to [0, 1) (an integer hash: PCG, as rain_puddle.wesl `wet_hash`) [documented: Jarzynski
/// and Olano 2020, "Hash Functions for GPU Rendering", JCGT 9(3)].
fn hash_unit(n: u32) -> f32 {
    let state = n.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    ((word >> 22) ^ word) as f32 / 4_294_967_296.0
}

impl VegDrops {
    /// Live drops, for the draw.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn drops(&self) -> &[VegDrop] {
        &self.drops
    }

    /// Nothing live, nothing watched (another world, a travel, off).
    pub fn clear(&mut self) {
        self.drops.clear();
        self.watched.clear();
        self.cursor = 0;
    }

    /// A plant the search found `distance` from the camera: watched if near and there is room,
    /// or in place of the farthest watched one.
    pub fn found(&mut self, s: Shedder, eye: Vec3) {
        let distance = s.crown.distance(eye);
        if !distance.is_finite() || distance > SHED_REACH {
            self.watched.retain(|w| w.entity != s.entity);
            return;
        }
        if let Some(w) = self.watched.iter_mut().find(|w| w.entity == s.entity) {
            w.root = s.root;
            w.crown = s.crown;
            w.radius = s.radius;
            w.seen = 0.0;
            return;
        }
        if self.watched.len() < CANDIDATES {
            self.watched.push(s);
            return;
        }
        let far = self.watched.iter().enumerate().map(|(i, w)| (i, w.crown.distance(eye))).max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = far.filter(|f| f.1 > distance) {
            self.watched[i] = s;
        }
    }

    /// Shed one drop from `s`'s crown into air moving at `air`.
    fn spawn(&mut self, s: &Shedder, air: Vec3) {
        if self.drops.len() >= MAX_DROPS {
            return;
        }
        let n = (self.shed as u32).wrapping_mul(3) ^ (s.entity.to_bits() as u32).wrapping_mul(0x9e37_79b9);
        let (a, b, c) = (hash_unit(n), hash_unit(n ^ 0x68e3_1da4), hash_unit(n ^ 0xb529_7a4d));
        // Somewhere in the crown's lower half, nearer its rim than its middle.
        let angle = std::f32::consts::TAU * a;
        let out = s.radius * (0.4 + 0.6 * b.sqrt());
        let position = s.crown + Vec3::new(angle.cos() * out, -s.radius * 0.5 * c, angle.sin() * out);
        self.drops.push(VegDrop { position, velocity: air * 0.3, age: 0.0, floor: s.root.y });
        self.shed += 1;
    }

    /// `dt` seconds on: every watched plant's burst (push and wetness by `at`: its push and its
    /// foliage's wetness), the drops falling in the air `air` and the dead ones gone.
    pub fn step(&mut self, dt: f32, air: Vec3, mut at: impl FnMut(&Shedder) -> (f32, f32)) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        for d in &mut self.drops {
            d.fall(air, dt);
        }
        self.drops.retain(|d| !d.dead());
        let mut k = 0;
        while k < self.watched.len() {
            let mut s = self.watched[k];
            s.seen += dt;
            if s.seen > STALE_SECS {
                self.watched.swap_remove(k);
                continue;
            }
            let (p, wet) = at(&s);
            let n = s.tick(p, wet, dt);
            for _ in 0..n {
                self.spawn(&s, air);
            }
            self.watched[k] = s;
            k += 1;
        }
    }
}

/// What can shed: SpeedTree leaf cards and placed plants' shapes.
type Foliage<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static GlobalTransform, Option<&'static crate::tree::TreeMeshes>, Option<&'static crate::plant_lod::PlantLod>),
    Or<(With<MeshMaterial3d<crate::tree::LeafMaterial>>, With<crate::plant_lod::PlantLod>)>,
>;

/// Each frame with the test aid: the search goes on by [`VISITS`] plants, the watched plants shed
/// in the gusts, the drops fall. Off, dry or indoors: emptied once, then nothing.
#[allow(clippy::type_complexity)]
pub(crate) fn shed_drops(
    mut drops: ResMut<VegDrops>,
    (veg, turn, wind, time): (Res<VegWet>, Res<WetTurn>, Option<Res<crate::wind_field::WindState>>, Res<Time>),
    camera: Query<&GlobalTransform, With<FlyCam>>,
    plants: Foliage,
) {
    if matches!(turn.0, Turn::Reset) || !veg.on() {
        if !drops.drops.is_empty() || !drops.watched.is_empty() {
            drops.clear();
        }
        return;
    }
    let (Some(wind), Ok(cam)) = (wind, camera.single()) else { return };
    let eye = cam.translation();
    let start = drops.cursor;
    let mut visited = 0;
    for (entity, at, tree, plant) in plants.iter().skip(start).take(VISITS) {
        visited += 1;
        let crown = match (tree, plant) {
            (Some(t), _) => t.crown(at),
            (None, Some(p)) => p.crown(at),
            _ => continue,
        };
        drops.found(Shedder::new(entity, at.translation(), crown.0, crown.1), eye);
    }
    drops.cursor = if visited < VISITS { 0 } else { start + VISITS };
    let dir = wind.segment().wind;
    let strength = wind.strength();
    let air = Vec3::new(dir.x, 0.0, dir.z) * (crate::wind_field::GUST_SPEED * strength);
    let dt = time.delta_secs();
    drops.step(dt, air, |s| {
        let gust = wind.gust(Vec2::new(s.crown.x, s.crown.z));
        (push(strength, gust), foliage(veg.film_at(s.root, s.height())))
    });
    drops.logged += dt;
    if drops.logged >= 10.0 && !drops.drops.is_empty() {
        drops.logged = 0.0;
        info!("veg drops: {} shed, {} live", drops.shed, drops.drops.len());
    }
}

// The GPU side ---------------------------------------------------------------------------------

/// The render world's copy of the texels to write into the image's texture (ripples.rs
/// `RippleUpload` alike).
#[derive(Resource, Default)]
struct VegUpload {
    image: Option<AssetId<Image>>,
    seen: Option<u64>,
    bytes: Vec<u8>,
    pending: bool,
}

impl VegUpload {
    fn receive(&mut self, veg: &VegWet, image: &VegWetImage) {
        self.image = Some(image.0.id());
        if self.seen != Some(veg.sent()) {
            self.seen = Some(veg.sent());
            veg.bytes_into(&mut self.bytes);
            self.pending = true;
        }
    }

    /// The bytes to write now, once the image's texture exists; until then they stay pending.
    fn take_write(&mut self, texture_ready: bool) -> Option<&[u8]> {
        if !self.pending || !texture_ready {
            return None;
        }
        self.pending = false;
        (self.bytes.len() == TEXELS * 8).then_some(self.bytes.as_slice())
    }
}

fn extract_veg(veg: Extract<Option<Res<VegWet>>>, image: Extract<Option<Res<VegWetImage>>>, mut upload: ResMut<VegUpload>) {
    if let (Some(v), Some(i)) = (veg.as_deref(), image.as_deref()) {
        upload.receive(v, i);
    }
}

/// Into the image's one texture, after the render assets are prepared and before the frame is
/// drawn (ripples.rs `write_ripples`): the asset never changes, so every material's bind group
/// keeps pointing at it.
fn write_veg(mut upload: ResMut<VegUpload>, images: Res<RenderAssets<GpuImage>>, queue: Res<RenderQueue>) {
    let gpu = upload.image.and_then(|id| images.get(id));
    let Some(bytes) = upload.take_write(gpu.is_some()) else { return };
    let Some(gpu) = gpu else { return };
    queue.write_texture(
        gpu.texture.as_image_copy(),
        bytes,
        TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIDE as u32 * 8), rows_per_image: Some(ROWS as u32) },
        Extent3d { width: SIDE as u32, height: ROWS as u32, depth_or_array_layers: 1 },
    );
}

pub struct VegWetPlugin;

impl Plugin for VegWetPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "veg_wet.wesl", |s, _| Shader::from_wesl(s, "embedded://nvforever/veg_wet.wesl"));
        app.init_resource::<VegWet>()
            .init_resource::<VegWetImage>()
            .init_resource::<VegDrops>()
            .add_systems(PostUpdate, update_veg_wet.after(crate::rain_ground::update_ground));
        if drops_on() {
            app.add_systems(PostUpdate, shed_drops.after(update_veg_wet).after(bevy::transform::TransformSystems::Propagate));
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<VegUpload>()
            .add_systems(ExtractSchedule, extract_veg)
            .add_systems(Render, write_veg.in_set(RenderSystems::PrepareResources));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WESL: &str = include_str!("veg_wet.wesl");

    /// A map stepped once over every cell with `probe`, the camera at the origin.
    fn filled(probe: impl FnMut(Vec2) -> (f32, Option<f32>)) -> VegWet {
        let mut v = VegWet::default();
        v.step(Vec2::ZERO, 0.4, CELLS, probe);
        v
    }

    fn wesl_const(source: &str, name: &str) -> f32 {
        let line = source.lines().find(|l| l.starts_with(&format!("const {name}: f32 = "))).unwrap_or_else(|| panic!("no {name}"));
        line.rsplit(' ').next().unwrap().trim_end_matches(';').parse().unwrap()
    }

    #[test]
    fn off_is_off() {
        let v = VegWet::default();
        assert!(!v.on());
        assert_eq!(v.texels()[CELLS][0], 0.0, "the head says off");
        assert_eq!(v.film_at(Vec3::ZERO, 100.0), 0.0);
        let mut v = filled(|_| (1.0, Some(0.0)));
        assert!(v.film_at(Vec3::new(10.0, 0.0, 10.0), 100.0) > 0.9);
        let sent = v.sent();
        v.off();
        assert_eq!((v.on(), v.film_at(Vec3::new(10.0, 0.0, 10.0), 100.0)), (false, 0.0));
        assert!(v.texels()[..CELLS].iter().all(|t| t[0] == UNFILLED), "nothing kept");
        let after = v.sent();
        assert!(after > sent);
        v.off();
        assert_eq!(v.sent(), after, "off once, then nothing written");
        // The shader's first test is the head's.
        let lookup = &WESL[WESL.find("fn veg_wet_film").unwrap()..WESL.find("fn veg_wet_foliage").unwrap()];
        let first = lookup.find("if head.x < 0.5 {").expect("the head's test");
        assert!(lookup[first..].trim_start_matches("if head.x < 0.5 {").trim_start().starts_with("return 0.0;"), "first, and off returns nothing");
    }

    #[test]
    fn the_root_reads_one_cell_however_the_card_sways() {
        let v = filled(|xz| (if xz.x < 0.0 { 0.2 } else { 0.9 }, Some(0.0)));
        let root = Vec3::new(30.0, 0.0, 30.0);
        let w = v.film_at(root, 200.0);
        assert!((w - 0.9).abs() < 1e-3, "{w}");
        // The value is the root's: every shader passes the instance's origin or the plant's foot,
        // never the pixel's place.
        let tree = include_str!("tree.wesl");
        assert!(tree.contains("let veg_root = veg_from[3].xyz;"));
        assert!(tree.contains("veg_wet_film(veg_wet_map, veg_root, veg_height)"));
        let grass = include_str!("grass.wesl");
        assert!(grass.contains("veg_wet_film(veg_wet_map, foot, VEG_GRASS_HEIGHT)"));
        assert!(!grass.contains("veg_wet_film(veg_wet_map, in.world_position"));
    }

    #[test]
    fn a_sheltered_root_stays_dry_beside_a_wet_one() {
        // An awning 300 units up over x in 0..96; open ground elsewhere. The probe's film is the
        // awning's top's (wet) there: the plant under it is not on that surface.
        let v = filled(|xz| if (0.0..96.0).contains(&xz.x) { (1.0, Some(300.0)) } else { (1.0, Some(0.0)) });
        let shrub = 100.0;
        assert_eq!(v.film_at(Vec3::new(50.0, 0.0, 20.0), shrub), 0.0, "under the awning");
        assert!(v.film_at(Vec3::new(150.0, 0.0, 20.0), shrub) > 0.99, "beside it");
        // A tree whose own trunk the cover rays hit, 250 up: taller than its trunk, it stays wet.
        let trunk = filled(|_| (1.0, Some(250.0)));
        assert!(trunk.film_at(Vec3::new(10.0, 0.0, 10.0), 400.0) > 0.99);
        assert_eq!(ROOF_CLEAR, wesl_const(WESL, "VEG_ROOF_CLEAR"));
        assert_eq!(GRASS_HEIGHT, wesl_const(WESL, "VEG_GRASS_HEIGHT"));
    }

    #[test]
    fn the_rim_gives_way_to_the_weather_wide_film() {
        let v = filled(|_| (1.0, Some(0.0)));
        let far = v.texels()[CELLS][1];
        assert!((far - 0.4).abs() < 1e-2);
        assert!(v.film_at(Vec3::new(RIM_FROM * CELL - 30.0, 0.0, 0.0), 0.0) > 0.99);
        assert!((v.film_at(Vec3::new(RIM_TO * CELL + 10.0, 0.0, 0.0), 0.0) - far).abs() < 1e-6);
        let mid = v.film_at(Vec3::new((RIM_FROM + RIM_TO) * 0.5 * CELL, 0.0, 0.0), 0.0);
        assert!(mid > far && mid < 1.0, "{mid}");
        assert_eq!(RIM_FROM, wesl_const(WESL, "VEG_RIM_FROM"));
        assert_eq!(RIM_TO, wesl_const(WESL, "VEG_RIM_TO"));
        assert_eq!(CELL, wesl_const(WESL, "VEG_CELL"));
        assert!(WESL.contains(&format!("const VEG_SIDE: i32 = {SIDE};")));
        const { assert!(RIM_TO + 1.0 < HALF as f32, "the rim inside the ring") };
    }

    #[test]
    fn cells_left_behind_read_as_the_weather_wide_film_until_filled() {
        let mut v = filled(|_| (1.0, Some(0.0)));
        // The camera moves on ten cells; one frame visits nothing yet.
        v.step(Vec2::new(10.0 * CELL, 0.0), 0.4, 0, |_| (1.0, Some(0.0)));
        let fresh = Vec3::new((10.0 + 25.0) * CELL, 0.0, 0.0);
        assert!((v.film_at(fresh, 0.0) - v.texels()[CELLS][1]).abs() < 1e-6, "a new cell is not a neighbour's old one");
        v.step(Vec2::new(10.0 * CELL, 0.0), 0.4, CELLS, |_| (0.7, Some(0.0)));
        assert!((v.film_at(fresh, 0.0) - 0.7).abs() < 0.2);
        assert!((v.film_at(Vec3::new(10.0 * CELL, 0.0, 0.0), 0.0) - 0.7).abs() < 1e-2);
    }

    #[test]
    fn reset_empties_every_cell() {
        let mut v = filled(|_| (1.0, Some(0.0)));
        v.reset();
        assert!(v.texels()[..CELLS].iter().all(|t| t[0] == UNFILLED));
        assert!((v.film_at(Vec3::new(10.0, 0.0, 10.0), 0.0) - v.texels()[CELLS][1]).abs() < 1e-6);
    }

    /// Another world or a travel (`Turn::Reset`): the header the GPU gets says off with no film
    /// and no middle, every cell unfilled, and a change is sent, so no plant at the new place
    /// shows the old place's film before the first step there.
    #[test]
    fn a_travel_clears_and_sends_the_header() {
        let mut v = filled(|_| (1.0, Some(0.0)));
        assert!(v.on() && v.texels()[CELLS][1] > 0.0, "{:?}", v.texels()[CELLS]);
        let sent = v.sent();
        v.travel();
        assert!(v.sent() > sent, "a change sent");
        let mut bytes = Vec::new();
        v.bytes_into(&mut bytes);
        let f = |texel: usize, k: usize| {
            let at = texel * 8 + k * 4;
            f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
        };
        assert_eq!((f(CELLS, 0), f(CELLS, 1)), (0.0, 0.0), "head: off, no far film");
        assert_eq!((f(CELLS + 1, 0), f(CELLS + 1, 1)), (0.0, 0.0), "no middle");
        assert!((0..CELLS).all(|i| f(i, 0) == UNFILLED), "every cell unfilled");
        assert_eq!(v.film_at(Vec3::new(10.0, 0.0, 10.0), 100.0), 0.0);
        // Twice: nothing more sent.
        let sent = v.sent();
        v.travel();
        assert_eq!(v.sent(), sent);
        let src = include_str!("veg_wet.rs");
        assert!(src.contains(concat!("Turn::Reset => veg.", "travel(),")));
    }

    #[test]
    fn drying_follows_the_map_with_no_history_of_its_own() {
        // The view holds what the map answers now: as the ground dries, so does the plant.
        let mut v = filled(|_| (1.0, Some(0.0)));
        let root = Vec3::new(10.0, 0.0, 10.0);
        for film in [0.8, 0.5, 0.2, 0.0] {
            v.step(Vec2::ZERO, film * UNKNOWN_OPEN, CELLS, |_| (film, Some(0.0)));
            assert!((v.film_at(root, 100.0) - film).abs() < 2.0 / QUANT, "{film}");
        }
        // Leaves dry faster than the ground: the film's square.
        assert!(foliage(0.5) < 0.5 && foliage(1.0) == 1.0 && foliage(0.0) == 0.0);
        let leaves = &WESL[WESL.find("fn veg_wet_foliage").unwrap()..WESL.find("fn veg_wet_bark").unwrap()];
        assert!(leaves.contains("let f = clamp(film, 0.0, 1.0);") && leaves.contains("return f * f;"));
    }

    #[test]
    fn indoors_holds_the_cells_and_draws_nothing() {
        let mut v = filled(|_| (1.0, Some(0.0)));
        v.hold();
        assert_eq!(v.film_at(Vec3::new(10.0, 0.0, 10.0), 0.0), 0.0);
        v.step(Vec2::ZERO, 0.4, 0, |_| (0.0, None));
        assert!(v.film_at(Vec3::new(10.0, 0.0, 10.0), 0.0) > 0.99, "back out: the cells as they were");
    }

    #[test]
    fn a_soaked_map_stops_writing() {
        let mut v = filled(|_| (1.0, Some(0.0)));
        let sent = v.sent();
        v.step(Vec2::ZERO, 0.4, CELLS, |_| (1.0 - 1.0e-5, Some(0.0)));
        assert_eq!(v.sent(), sent, "a change under the step writes nothing");
    }

    #[test]
    fn the_image_holds_the_head_in_its_last_row() {
        let v = filled(|_| (0.5, Some(12.0)));
        let mut bytes = Vec::new();
        v.bytes_into(&mut bytes);
        assert_eq!(bytes.len(), TEXELS * 8);
        let f = |i: usize| f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        let head = (SIDE * SIDE) as usize * 2;
        assert_eq!(f(head), 1.0, "on");
        assert!((f(head + 1) - 0.4).abs() < 1e-2, "the weather-wide film");
        // Slot (x, z) is texel x of row z, as the shader's textureLoad(slot) reads it.
        let at = (3, -2);
        let i = slot(at);
        assert_eq!(i, (62 * SIDE + 3) as usize);
        assert_eq!((f(2 * i), f(2 * i + 1)), (0.5, 12.0));
        assert!(WESL.contains("let slot = ((cell % VEG_SIDE) + VEG_SIDE) % VEG_SIDE;"));
        assert!(WESL.contains("textureLoad(map, vec2<i32>(0, VEG_SIDE), 0)") && WESL.contains("textureLoad(map, vec2<i32>(1, VEG_SIDE), 0)"));
    }

    #[test]
    fn the_upload_waits_for_the_texture_and_sends_changes_only() {
        let (mut v, image) = (VegWet::default(), VegWetImage(Handle::default()));
        let mut up = VegUpload::default();
        up.receive(&v, &image);
        assert!(up.take_write(false).is_none(), "no texture yet");
        assert!(up.take_write(true).is_some());
        up.receive(&v, &image);
        assert!(up.take_write(true).is_none(), "nothing changed");
        v.step(Vec2::ZERO, 0.4, 8, |_| (1.0, None));
        up.receive(&v, &image);
        assert!(up.take_write(true).is_some());
    }

    /// Every vegetation shader takes the one lookup and the one response, with the same constants
    /// for every level of detail: leaf cards at every level and the billboards share tree.wesl's
    /// fragment; merged and instanced grass share grass.wesl's.
    #[test]
    fn every_level_of_detail_takes_the_same_wetness_and_look() {
        let tree = include_str!("tree.wesl");
        let grass = include_str!("grass.wesl");
        for s in [tree, grass] {
            assert!(s.contains("import nvforever::veg_wet::"));
            assert!(s.contains("veg_wet_roughness(pbr_input.material.perceptual_roughness, veg_look.y)"));
            assert!(s.contains("veg_wet_reflectance(pbr_input.material.reflectance, veg_look.y)"));
        }
        assert!(tree.contains("@if(TREE_BARK) let veg_look = veg_wet_look(veg_wet_bark(veg_film), VEG_BARK_DARKEN, 0.0, veg_far);"));
        assert!(tree.contains("@if(!TREE_BARK) let veg_look = veg_wet_look(veg_wet_foliage(veg_film), VEG_LEAF_DARKEN, VEG_LEAF_SHEEN, veg_far);"));
        assert!(grass.contains("let veg_look = veg_wet_look(veg_w, VEG_GRASS_DARKEN, VEG_GRASS_SHEEN, distance(view.world_position.xyz, in.world_position.xyz));"));
        // The constants: bark darkens most and takes no gloss; the sheen is a wide lobe.
        let darken = |n: &str| wesl_const(WESL, n);
        assert!(darken("VEG_BARK_DARKEN") > darken("VEG_GRASS_DARKEN") && darken("VEG_GRASS_DARKEN") > darken("VEG_LEAF_DARKEN"));
        assert_eq!(WET_ROUGHNESS, wesl_const(WESL, "VEG_WET_ROUGHNESS"));
        const { assert!(WET_ROUGHNESS >= 0.5, "no sparkle on cut-out cards") };
        assert!(wesl_const(WESL, "VEG_WET_REFLECTANCE") <= 0.4);
        assert!(wesl_const(WESL, "VEG_SHEEN_NEAR") < wesl_const(WESL, "VEG_SHEEN_FAR"));
    }

    /// The response in the shader's own terms: dry leaves every surface as it was; the sheen fades
    /// out with distance (so the far levels never shimmer) while the darkening holds.
    #[test]
    fn the_look_fades_its_sheen_with_distance_and_leaves_dry_alone() {
        let look = |w: f32, darken: f32, sheen: f32, far: f32| {
            let fade = 1.0 - smoothstep(wesl_const(WESL, "VEG_SHEEN_NEAR"), wesl_const(WESL, "VEG_SHEEN_FAR"), far);
            (1.0 - darken * w, sheen * w * fade)
        };
        assert!(WESL.contains("let fade = 1.0 - smoothstep(VEG_SHEEN_NEAR, VEG_SHEEN_FAR, far);"));
        assert!(WESL.contains("return vec2<f32>(1.0 - darken * wet, sheen * wet * fade);"));
        assert_eq!(look(0.0, 0.4, 1.0, 10.0), (1.0, 0.0));
        let near = look(1.0, 0.18, 1.0, 100.0);
        let far = look(1.0, 0.18, 1.0, 5000.0);
        assert_eq!(near.0, far.0, "the same darkening at every distance");
        assert!(near.1 > 0.9 && far.1 == 0.0);
    }

    #[test]
    fn the_push_is_the_shaders() {
        let field = include_str!("wind_field.wesl");
        assert!(field.contains("return pow(max(strength, 0.0), 0.75) * (0.08 + 0.92 * gust);"));
        assert!((push(1.0, 0.5) - 0.54).abs() < 1e-6);
        assert_eq!(push(0.0, 1.0), 0.0);
    }

    #[test]
    fn a_drops_fall_is_the_same_in_one_step_or_many() {
        let start = VegDrop { position: Vec3::new(0.0, 500.0, 0.0), velocity: Vec3::ZERO, age: 0.0, floor: 0.0 };
        let air = Vec3::new(300.0, 0.0, -100.0);
        let mut one = start;
        one.fall(air, 0.5);
        let mut many = start;
        for _ in 0..72 {
            many.fall(air, 0.5 / 72.0);
        }
        assert!(one.position.distance(many.position) < 0.05, "{:?} {:?}", one.position, many.position);
        assert!(one.velocity.distance(many.velocity) < 0.05);
        // It falls, downwind, towards the terminal speed.
        assert!(one.position.y < 500.0 && one.position.x > 0.0);
        let mut long = start;
        long.fall(air, 2.0);
        assert!(long.dead() || long.velocity.y < -0.9 * GRAVITY / DRAG);
        let mut low = start;
        low.position.y = -1.0;
        assert!(low.dead(), "dies at its plant's foot");
    }

    fn shedder(i: u32) -> Shedder {
        Shedder::new(Entity::from_raw_u32(i + 1).unwrap(), Vec3::new(i as f32 * 50.0, 0.0, 100.0), Vec3::new(i as f32 * 50.0, 150.0, 100.0), 80.0)
    }

    /// A gust signal crossing the threshold every few seconds, sampled at `fps` for `secs`: the
    /// drops shed.
    fn shed_over(fps: f32, secs: f32) -> u64 {
        let mut d = VegDrops::default();
        d.found(shedder(0), Vec3::ZERO);
        let dt = 1.0 / fps;
        let mut t = 0.0;
        let mut total = 0;
        while t < secs {
            t += dt;
            let p = 0.4 + 0.3 * (t * 0.9).sin();
            d.step(dt, Vec3::ZERO, |_| (p, 1.0));
            total = d.shed;
            // Keep the pool from filling: this counts sheds, not room.
            d.drops.clear();
            for w in &mut d.watched {
                w.seen = 0.0;
            }
        }
        total
    }

    #[test]
    fn shedding_counts_agree_at_any_frame_rate() {
        let counts = [30.0, 60.0, 144.0].map(|fps| shed_over(fps, 40.0));
        assert!(counts[0] > 0, "{counts:?}");
        // Bursts start on the frame the push crosses the threshold; each burst sheds the same.
        let per = (SHED_RATE * BURST_SECS).floor() as u64;
        for c in counts {
            assert_eq!(c % per, 0, "{counts:?}");
        }
        assert_eq!(counts[0], counts[1], "{counts:?}");
        assert_eq!(counts[1], counts[2], "{counts:?}");
    }

    #[test]
    fn a_steady_gale_sheds_once_until_the_push_falls() {
        let mut s = shedder(0);
        let dt = 1.0 / 60.0;
        let mut total = 0;
        for _ in 0..(60 * 30) {
            total += s.tick(0.9, 1.0, dt);
        }
        assert_eq!(total, (SHED_RATE * BURST_SECS).floor() as u32, "one burst in thirty seconds of gale");
        // A lull re-arms it; after the cooldown a new crest sheds again.
        s.tick(0.1, 1.0, dt);
        let mut again = 0;
        for _ in 0..60 {
            again += s.tick(0.9, 1.0, dt);
        }
        assert!(again > 0);
        // Dry foliage never sheds.
        let mut dry = shedder(1);
        let mut n = 0;
        for _ in 0..600 {
            n += dry.tick(0.9, SHED_WET * 0.5, dt);
        }
        assert_eq!(n, 0);
    }

    #[test]
    fn the_pool_and_the_watch_are_bounded() {
        let mut d = VegDrops::default();
        for i in 0..40 {
            d.found(shedder(i), Vec3::ZERO);
        }
        assert_eq!(d.watched.len(), CANDIDATES);
        assert!(d.watched.iter().all(|w| w.crown.x <= (CANDIDATES as f32 + 1.0) * 50.0), "the nearest kept");
        let far = Shedder::new(Entity::from_raw_u32(999).unwrap(), Vec3::ZERO, Vec3::new(SHED_REACH * 2.0, 0.0, 0.0), 50.0);
        d.found(far, Vec3::ZERO);
        assert!(d.watched.iter().all(|w| w.entity != far.entity));
        for _ in 0..600 {
            d.step(1.0 / 60.0, Vec3::ZERO, |_| (0.9, 1.0));
            for w in &mut d.watched {
                w.seen = 0.0;
                w.cooldown = 0.0;
                w.armed = true;
            }
            assert!(d.drops.len() <= MAX_DROPS);
        }
        // Not seen by the search: dropped.
        d.step(STALE_SECS + 0.1, Vec3::ZERO, |_| (0.0, 0.0));
        assert!(d.watched.is_empty());
        d.found(shedder(0), Vec3::ZERO);
        d.clear();
        assert!(d.drops().is_empty() && d.watched.is_empty(), "travel empties it");
    }

    #[test]
    fn the_aid_reads() {
        assert_eq!(parse_aid(Some("0")), Aid::Off);
        assert_eq!(parse_aid(Some(" FULL ")), Aid::Full);
        assert_eq!(parse_aid(None), Aid::None);
    }
}
