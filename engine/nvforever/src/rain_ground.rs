//! The ground's own wetness about the camera (docs/design/weather-wind.md §4 "Wet ground"):
//! a bounded, world-anchored map of how wet the topmost surface is, so a passing shower leaves
//! wet patches where the rain reached and the ground under shelter stays dry after it. An
//! engineering choice of NVForever's own [design; the concept of a local wetting mask driven by
//! the rain, Weick and Zhou, Far Cry 6, slides 56-57; their height-field splatter simulation is
//! not used, no code or numbers taken].
//!
//! - **The map** ([`RainGround`]): [`SIDE`] x [`SIDE`] cells of [`CELL`] units, fixed in the
//!   world and kept about the camera as a ring (a cell's slot is its place modulo [`SIDE`] both
//!   ways, as rain_cover.rs keeps its squares), so moving on gives up the cells left behind and
//!   takes new ones without moving the rest; the camera turning changes nothing. Each cell holds
//!   its own film and standing water (`RainWetness`, kept apart as the weather-wide stores keep
//!   them, by the same law and time constants), the wet clock's time of its last step and how far
//!   its shelter is known.
//! - **A step** ([`RainGround::step_with`]): a frame visits at most [`budget`] cells, in ring order
//!   (the whole map in about [`SWEEP_SECS`] at any frame rate). A visited cell is stepped exactly
//!   over the whole time since its last visit (`RainWetness::step`, `relax`) with what holds
//!   there now: the weather's rain times the rain field's share at the place (`RainField::rate_at`
//!   over its intensity, read on a 5 x 5 lattice across the map) times its exposure
//!   (`RainCover::exposure` just above the cover grid's top there, in the streaks' slant; where the
//!   grid knows nothing, [`crate::rain_wet::UNKNOWN_OPEN`]). Inputs held over the visit's span: the
//!   result does not depend on the frame rate while they stay, and lags them by at most a sweep
//!   when they change.
//! - **New cells** (scrolled in, or after a reset) hold nothing until their first visit, which
//!   gives them the weather-wide stores times their exposure times how far an arriving storm
//!   front's rain has reached the place (storm_front.rs `FrontNow::reached`: land ahead of the
//!   front starts dry, land behind it from the regional stores; 1 where the field is not known),
//!   never a neighbour's old state. Until then the shader shows the weather-wide stores there.
//! - **Runoff** (rain_runoff.rs `Runoff::feed_at`): drips landing in a cell's square at the
//!   cell's own top (the lower receiver, never the slab they fall from) add to the rain the
//!   cell takes, after the single multiplication by the field's share: `((rain x share).min(1)
//!   x exposure + feed).min(1)` [design: an NVForever adaptation]. A cell under an awning's drip
//!   line wets while the rain itself is kept off it.
//! - **One layer**: a cell stands for the cover grid's top there (a roof, a balcony's floor, the
//!   open road). A receiver further than `LAYER_NEAR`..`LAYER_FAR` from that top (the road under
//!   a bridge or a low platform, a floor under a balcony, a wall's foot) is not on the map's layer
//!   and takes the weather-wide stores by its own exposure, as before the map; so does a face not
//!   turned up. The map stands in whole only within `LAYER_NEAR` (its own surface); in the band
//!   to `LAYER_FAR` its share is scaled by the place's own exposure (and, for the puddles, by its
//!   own receiver test: rain_wet.wesl), so a sheltered floor a low platform's height under a wet
//!   top takes none of its film or water while an open slope blends smoothly ([`yielded`]).
//! - **The slant**: every exposure here is asked along the streaks' own slant
//!   (`rain_cover::local_slant`), as the cover's rays, the wet pass and the gear ask.
//! - **The rim**: from [`RIM_FROM`] to [`RIM_TO`] cells from the ring's middle the map gives way
//!   to the weather-wide stores, so no square edge shows; a bilinear read never reaches a slot
//!   the ring's wrap gave to the far side.
//! - **Turns** (rain_wet.rs `WetTurn`, the weather-wide stores' own): indoors the map holds (its
//!   clock stops); another world or a travel empties it (a save loaded is one); game time skipped
//!   in a wait is in the step's seconds, and a step that long ([`ALL_AT_ONCE_SECS`]) visits every
//!   cell; Advanced weather off empties it once and then stops every visit, walk and upload
//!   (whether the map holds or shows anything is a count kept as texels change, never a walk).
//!   Dry outdoors (no rain, neither the stores nor the map showing anything) it is emptied once
//!   and then costs nothing. Stepped in PostUpdate, after the frame's turn and cover (Update) and
//!   its rain field (rain_haze.rs `follow_weather`).
//! - **On the GPU** ([`GroundGpu`]): one Rgba8Unorm texture of [`SIDE`]², repeating, read through
//!   a filtering sampler (rain_wet.wesl `wet_ground`): r the film and g the water, each times b,
//!   the shelter's confidence, so a filtered read divides it back out over the known cells only;
//!   a 1 where a cell holds a value. Written in `PrepareResources` only when a texel changed (8
//!   bits each). No readback, no compute pass.
//! - **On the CPU**: [`RainGround::wetness_at`] gives what an upward face at a place holds, as the
//!   shader does without its spots.
//! - **Footsteps** ([`RainGround::disturb`], puddle_step.rs): a foot in a puddle pushes some of a
//!   cell's standing water aside for a moment. The cell keeps a dip, the share of its water hidden
//!   from the texel. A step takes [`DIP_STEP`] of the headroom left under [`DIP_MOST`] times its
//!   strength, so the water shown never falls below 1 − [`DIP_MOST`] of what the cell holds,
//!   however many steps land. The dip then decays exactly as e^(−t/[`DIP_SECS`]) on the wet clock.
//!   The cell's own film and water are never changed by it: walking cannot dry a puddle, and the
//!   recovery is exact at any frame rate. Up to [`DIPPED_MOST`] dipped cells have their texels
//!   written again every step, so the recovery shows smoothly rather than once a sweep. A reset or
//!   a cell given up forgets its dip [design: an NVForever adaptation; the puddle's water stays a
//!   mask (Weick and Zhou, slide 57 / guide section 23), no water is simulated or conserved].
//!
//! Chosen over a compute pass [design]: the rain field and the exposure are CPU answers already
//! (a GPU pass would need the cover grid's texture and the rain field again), the map is small,
//! the work bounded and the GPU only reads one texel group a pixel. Persistence: the map lives for
//! the session's world only; it is not saved (a load starts from the weather-wide stores).
//!
//! Cost [design, not measured; counted from the code]: a frame visits a 1/15 of the cells at 60
//! frames (about 270; every one of the 4,096 in a frame after a wait), each one cover query and
//! two exact relaxations. A cover query (`RainCover::exposure`) is the layer's line (one lookup)
//! and, where the line does not hold, the grid's slanted path: at most nine lookups and a
//! confidence lookup, each a slot's square and sub-square; the grid's highest known top it may
//! need is cached once a grid change (rain_cover.rs), not walked a query. So about 270 x 11
//! lookups a frame at most, 4,096 x 11 after a wait. 25 rain-field reads; 16 KB copied into the
//! upload's kept staging and written when anything changed (in rain about every frame); on the
//! GPU one filtered read and one cover-grid read a drawn pixel, and fewer exposure paths where
//! the map holds the place.

use crate::fly::FlyCam;
use crate::rain_cover::{Exposure, RainCover};
use crate::rain_wet::{RainWetness, Turn, WetTurn, UNKNOWN_OPEN};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AddressMode, Extent3d, FilterMode, Sampler, SamplerDescriptor, TexelCopyBufferLayout, Texture, TextureDataOrder, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureView, TextureViewDescriptor,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};

/// A cell's side (units) [design: about 0.7 m, finer than a cover square, as fine as the cover
/// grid's sub-squares about edges].
pub const CELL: f32 = 48.0;
/// Cells along each side of the map [design: 3,072 units across, as the cover grid].
pub const SIDE: i32 = 64;
pub const CELLS: usize = (SIDE * SIDE) as usize;
const HALF: i32 = SIDE / 2;
/// The rim (cells from the ring's middle) over which the map gives way to the weather-wide
/// stores (rain_wet.wesl `GROUND_RIM_FROM`, `GROUND_RIM_TO`) [design: gone a cell before a
/// bilinear read touches the ring's last cell].
#[cfg_attr(not(test), allow(dead_code))]
pub const RIM_FROM: f32 = 22.0;
#[cfg_attr(not(test), allow(dead_code))]
pub const RIM_TO: f32 = 30.0;
/// How far (units) a receiver may lie from the cover grid's top and still be on the map's layer:
/// whole within the first, none past the second (rain_wet.wesl `LAYER_NEAR`, `LAYER_FAR`)
/// [design: the map's water belongs to the surface the grid's ray hit; a road or a floor a low
/// platform's or a deck's height under it (from about a step up) is another surface and takes
/// its own shelter. On a steep slope within one coarse square the map gives way to the
/// weather-wide stores by the place's own exposure, which never wets a sheltered place].
#[cfg_attr(not(test), allow(dead_code))]
pub const LAYER_NEAR: f32 = 16.0;
#[cfg_attr(not(test), allow(dead_code))]
pub const LAYER_FAR: f32 = 48.0;
/// How far above the top a cell's exposure is read (rain_wet.wesl `COVER_LIFT_UP`).
pub const LIFT: f32 = 12.0;
/// The least confidence a read counts as any (rain_wet.wesl `GROUND_LEAST`).
#[cfg_attr(not(test), allow(dead_code))]
pub const LEAST: f32 = 0.02;
/// Seconds for a frame's visits to cover the map, and the least a frame visits [design].
pub const SWEEP_SECS: f32 = 0.25;
pub const LEAST_A_FRAME: usize = 32;
/// A step this long (a wait, a hitch) visits every cell at once.
pub const ALL_AT_ONCE_SECS: f32 = 1.0;
/// The rain field's share is read on this many places along each side of the map.
const SHARE_SIDE: usize = 5;
/// A footstep's disturbance (module notes, "Footsteps"): the most of a cell's standing water it
/// hides, the share of the headroom left one full-strength step takes, the seconds it recovers in
/// (to 1/e) [design: a foot's push shows and is gone in about a second, never a dry hole].
pub const DIP_MOST: f32 = 0.25;
pub const DIP_STEP: f32 = 0.5;
pub const DIP_SECS: f32 = 1.2;
/// A dip below this is forgotten (well under one 8-bit step of the water).
const DIP_GONE: f32 = 1.0 / 1024.0;
/// At most this many dipped cells are written again every step [design: a few seconds of
/// running].
pub const DIPPED_MOST: usize = 16;

/// One cell's state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    /// Its place on the world's lattice of cells (Bevy x, z).
    at: (i32, i32),
    wet: RainWetness,
    /// The wet clock at its last step.
    since: f64,
    /// How far its shelter is known: 1 the cover grid knows its top, 0 not.
    confidence: f32,
    /// A footstep's dip at `dip_at` (the wet clock): the share of its water hidden then.
    dip: f32,
    dip_at: f64,
}

/// A cell's dip at the wet clock `clock`: exact decay from its last stamp.
fn dip_now(c: &Cell, clock: f64) -> f32 {
    if c.dip <= 0.0 {
        return 0.0;
    }
    let t = (clock - c.dip_at).max(0.0);
    (f64::from(c.dip) * (-t / f64::from(DIP_SECS)).exp()) as f32
}

/// What a cell's place says this frame ([`RainGround::step_with`]'s probe).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Probe {
    /// The rain's reach there (confidence 0: nothing known).
    pub exposure: Exposure,
    /// The rain field there over the weather's mean (about 1; 1 where nothing is known).
    pub share: f32,
}

/// What else reaches a cell's place this frame ([`RainGround::step_with`]), apart from the rain
/// [`Probe`] says: kept apart from the probe so its constructors elsewhere stay as they are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrival {
    /// Runoff dripping onto the cell's own surface (rain_runoff.rs `Runoff::feed_at`, 0..1, added
    /// to the rain the cell takes; 0 with none) [design].
    pub feed: f32,
    /// How far an arriving storm front's rain has reached the place (storm_front.rs
    /// `FrontNow::reached`, 0..1): a new cell starts from the weather-wide stores times this, so
    /// land the front has not reached yet starts dry; 1 with no front, where the field is not
    /// known, and about a leaving front [design].
    pub reached: f32,
}

impl Arrival {
    /// Nothing more: no runoff, the weather-wide stores as they are.
    #[cfg(test)]
    pub const NONE: Arrival = Arrival { feed: 0.0, reached: 1.0 };
}

/// The map (module notes).
#[derive(Resource, Clone, Debug)]
pub struct RainGround {
    cells: Vec<Option<Cell>>,
    /// The cell the camera was in when the ring was last moved.
    centre: Option<(i32, i32)>,
    /// The wet clock: seconds of steps taken (held indoors and while paused).
    clock: f64,
    /// The next slot to visit.
    cursor: usize,
    /// The weather-wide stores and the rain's slant at the last step.
    global: RainWetness,
    slant: Vec2,
    texels: Vec<[u8; 4]>,
    /// Bumped whenever a texel changes.
    generation: u64,
    /// The texels holding a value, and those with a film or water worth drawing: kept as each
    /// texel changes, so [`Self::holds`] and [`Self::shows`] never walk the map.
    holding: usize,
    showing: usize,
    /// The slots of cells a footstep dipped, oldest first, at most [`DIPPED_MOST`]: written again
    /// every step until their dip is gone.
    dipped: Vec<usize>,
}

impl Default for RainGround {
    fn default() -> Self {
        RainGround {
            cells: vec![None; CELLS],
            centre: None,
            clock: 0.0,
            cursor: 0,
            global: RainWetness::DRY,
            slant: Vec2::ZERO,
            texels: vec![[0; 4]; CELLS],
            generation: 0,
            holding: 0,
            showing: 0,
            dipped: Vec::with_capacity(DIPPED_MOST),
        }
    }
}

/// The least film or water byte a texel shows ([`crate::rain_wet::SHOWN`]).
fn least_shown() -> u8 {
    (crate::rain_wet::SHOWN * 255.0).ceil() as u8
}

/// Whether a texel holds a value, and whether it shows anything.
fn tally(t: [u8; 4]) -> (bool, bool) {
    let least = least_shown();
    (t[3] > 0, t[0] > least || t[1] > least)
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

/// The cell of the ring about `centre` that slot `i` holds.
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

/// The share of the rain a place gets by its exposure: as measured or inferred over the part the
/// cover knows (at any confidence level, `Exposure::known`; so a known blocked path stays
/// blocked), [`UNKNOWN_OPEN`] over the part it does not, counted once (`Exposure::share`): between
/// them only where the layer's line fades over a square not known. rain_wet.wesl's
/// `wet_exposure` takes the same rule: the grid's answer wherever `nvf_rain_known`, else the
/// layer's line as far as it holds and `UNKNOWN_OPEN` for the rest.
pub fn open_share(e: Exposure) -> f32 {
    e.share(UNKNOWN_OPEN)
}

/// The share the map stands for at a place `dy` units off the cover grid's top whose own shelter
/// gives `own` (0..1): the map's `share` whole within [`LAYER_NEAR`] (the map's own surface),
/// beyond it only as far as the place's own test lets the rain in, so the band
/// [`LAYER_NEAR`]..[`LAYER_FAR`] never overrides a blocked place or a failed receiver test
/// while an open slope still blends smoothly (rain_wet.wesl `wet_ground`'s w, rain_puddle.wesl
/// `wet_ground_map`'s `own`).
#[cfg_attr(not(test), allow(dead_code))]
pub fn yielded(share: f32, dy: f32, own: f32) -> f32 {
    if dy.abs() <= LAYER_NEAR {
        share
    } else {
        share * if own.is_finite() { own.clamp(0.0, 1.0) } else { 0.0 }
    }
}

/// A cell as the texture holds it at the wet clock `clock`: its water less a footstep's dip.
fn texel(cell: Option<&Cell>, clock: f64) -> [u8; 4] {
    let q = |v: f32| {
        let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        (v * 255.0).round() as u8
    };
    match cell {
        None => [0; 4],
        Some(c) => {
            let k = c.confidence.clamp(0.0, 1.0);
            let shown = 1.0 - dip_now(c, clock).clamp(0.0, DIP_MOST);
            [q(c.wet.film * k), q(c.wet.water * shown * k), q(k), 255]
        }
    }
}

/// How many cells a frame of `dt` seconds visits: none for no time, every one from
/// [`ALL_AT_ONCE_SECS`], else enough to cover the map in [`SWEEP_SECS`].
pub fn budget(dt: f32) -> usize {
    if !dt.is_finite() || dt <= 0.0 {
        return 0;
    }
    if dt >= ALL_AT_ONCE_SECS {
        return CELLS;
    }
    ((CELLS as f32 * dt / SWEEP_SECS).ceil() as usize).clamp(LEAST_A_FRAME, CELLS)
}

impl RainGround {
    /// Keep the ring about `eye` (Bevy x, z): cells that left it give up their slots, which hold
    /// nothing until visited.
    pub fn follow(&mut self, eye: Vec2) {
        let Some(c) = cell_of(eye.x, eye.y) else { return };
        if self.centre == Some(c) {
            return;
        }
        self.centre = Some(c);
        let gone: Vec<usize> = self.cells.iter().enumerate().filter(|(_, cell)| cell.is_some_and(|cell| !in_ring(c, cell.at))).map(|(i, _)| i).collect();
        for i in gone {
            self.cells[i] = None;
            self.put_texel(i);
        }
    }

    /// Every cell empty (another world, a travel); the ring and the clock kept.
    pub fn reset(&mut self) {
        // Cells are made only by `step`, which sets the centre first, so an unmoored empty map
        // is left without a walk.
        if self.centre.is_some() || self.holding > 0 {
            if self.cells.iter().any(Option::is_some) {
                self.cells.fill(None);
                self.texels.fill([0; 4]);
                self.generation += 1;
            }
            self.holding = 0;
            self.showing = 0;
        }
        self.dipped.clear();
        self.cursor = 0;
    }

    /// Everything forgotten (Advanced weather off).
    pub fn clear(&mut self) {
        self.reset();
        self.centre = None;
        self.clock = 0.0;
        self.global = RainWetness::DRY;
    }

    /// Whether any cell holds a value (a count kept as texels change: no walk).
    pub fn holds(&self) -> bool {
        self.holding > 0
    }

    /// Whether any cell holds a film or water worth drawing (a cell under a heavier share of the
    /// rain can outlast the weather-wide stores; a count kept as texels change: no walk).
    pub fn shows(&self) -> bool {
        self.showing > 0
    }

    /// Bumped whenever the texture's texels change.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The texels, row by row (z), x fastest: slot order.
    pub fn texels(&self) -> &[[u8; 4]] {
        &self.texels
    }

    fn put_texel(&mut self, i: usize) {
        let t = texel(self.cells[i].as_ref(), self.clock);
        let old = self.texels[i];
        if old != t {
            let ((held, shown), (holds, shows)) = (tally(old), tally(t));
            self.holding = self.holding + usize::from(holds) - usize::from(held);
            self.showing = self.showing + usize::from(shows) - usize::from(shown);
            self.texels[i] = t;
            self.generation += 1;
        }
    }

    /// One frame outdoors: the ring kept about `eye` (Bevy x, z); `dt` seconds on (the wet
    /// clock's) with the weather's `rain` and `storm` held; `global` the weather-wide stores
    /// after this frame's step; `slant` the rain's; `budget` cells visited from the cursor, each
    /// stepped over its own time since its last visit with what `probe` (a cell's middle, Bevy
    /// x, z) says there now (module notes); no runoff and no front ([`Arrival::NONE`]).
    #[cfg(test)]
    pub fn step(&mut self, eye: Vec2, weather: (f32, f32, f32), stores: (RainWetness, Vec2), budget: usize, mut probe: impl FnMut(Vec2) -> Probe) {
        self.step_with(eye, weather, stores, budget, |xz| (probe(xz), Arrival::NONE));
    }

    /// One frame outdoors (as the tests' `step` has it) with what else reaches each cell
    /// ([`Arrival`]): the rain a visited cell
    /// takes is the weather's times the field's share there (once: `(rain x share).min(1)`) times
    /// its exposure, plus the runoff dripping onto it, at most 1; a new cell starts from the
    /// weather-wide stores times its exposure times how far an arriving front has reached it.
    pub fn step_with(&mut self, eye: Vec2, (rain, storm, dt): (f32, f32, f32), (global, slant): (RainWetness, Vec2), budget: usize, mut probe: impl FnMut(Vec2) -> (Probe, Arrival)) {
        self.follow(eye);
        self.global = global;
        self.slant = slant;
        if dt.is_finite() && dt > 0.0 {
            self.clock += f64::from(dt);
        }
        let Some(centre) = self.centre else { return };
        let rain = if rain.is_finite() { rain.clamp(0.0, 1.0) } else { 0.0 };
        let n = budget.min(CELLS);
        for k in 0..n {
            let i = (self.cursor + k) % CELLS;
            let at = at_of(centre, i);
            let (p, more) = probe(middle(at));
            let open = open_share(p.exposure);
            let share = if p.share.is_finite() { p.share.max(0.0) } else { 1.0 };
            let feed = if more.feed.is_finite() { more.feed.clamp(0.0, 1.0) } else { 0.0 };
            // The one multiplication by the local share; the runoff landing here on top of it.
            let here = ((rain * share).min(1.0) * open + feed).min(1.0);
            let confidence = if p.exposure.confidence.is_finite() { p.exposure.confidence.clamp(0.0, 1.0) } else { 0.0 };
            let old = self.cells[i].filter(|cell| cell.at == at);
            let wet = match old {
                Some(cell) => cell.wet.step(here, storm, (self.clock - cell.since).max(0.0) as f32),
                // New: the weather-wide stores where the rain reaches it, and only as far as an
                // arriving front's rain has reached the place (ahead of it dry).
                None => {
                    let reached = if more.reached.is_finite() { more.reached.clamp(0.0, 1.0) } else { 1.0 };
                    RainWetness { film: global.film * open * reached, water: global.water * open * reached }
                }
            };
            // A footstep's dip goes on decaying from its own stamp; a new cell has none.
            let (dip, dip_at) = old.map_or((0.0, self.clock), |cell| (cell.dip, cell.dip_at));
            self.cells[i] = Some(Cell { at, wet, since: self.clock, confidence, dip, dip_at });
            self.put_texel(i);
        }
        self.cursor = (self.cursor + n) % CELLS;
        self.refresh_dips();
    }

    /// The dipped cells' texels written again at this clock; a dip gone (or its cell given up)
    /// leaves the list.
    fn refresh_dips(&mut self) {
        let clock = self.clock;
        let mut k = 0;
        while k < self.dipped.len() {
            let i = self.dipped[k];
            let gone = match self.cells[i].as_mut() {
                Some(c) => {
                    let done = dip_now(c, clock) < DIP_GONE;
                    if done {
                        c.dip = 0.0;
                    }
                    done
                }
                None => true,
            };
            self.put_texel(i);
            if gone {
                self.dipped.remove(k);
            } else {
                k += 1;
            }
        }
    }

    /// A footstep of `strength` 0..1 at `xz` (Bevy x, z) disturbs the standing water of the cell
    /// under it (module notes, "Footsteps"): its dip now, plus [`DIP_STEP`] of the headroom left
    /// under [`DIP_MOST`] times the strength, from this clock. The cell's texel is written at once.
    /// Returns the dip after it; `None` where the ring holds no cell there (off the map, not yet
    /// visited, nothing known).
    pub fn disturb(&mut self, xz: Vec2, strength: f32) -> Option<f32> {
        let centre = self.centre?;
        let at = cell_of(xz.x, xz.y).filter(|at| in_ring(centre, *at))?;
        let i = slot(at);
        let clock = self.clock;
        let s = if strength.is_finite() { strength.clamp(0.0, 1.0) } else { 0.0 };
        let cell = self.cells[i].as_mut().filter(|c| c.at == at)?;
        let now = dip_now(cell, clock).clamp(0.0, DIP_MOST);
        let next = now + (DIP_MOST - now) * DIP_STEP * s;
        cell.dip = next;
        cell.dip_at = clock;
        if !self.dipped.contains(&i) {
            if self.dipped.len() >= DIPPED_MOST {
                // The oldest goes on recovering by the sweep's visits.
                self.dipped.remove(0);
            }
            self.dipped.push(i);
        }
        self.put_texel(i);
        Some(next)
    }

    /// The dip of the cell at `xz` (Bevy x, z) at the wet clock now, 0 where none.
    #[cfg(test)]
    fn dip_at(&self, xz: Vec2) -> f32 {
        let Some(at) = cell_of(xz.x, xz.y) else { return 0.0 };
        self.cells[slot(at)].filter(|c| c.at == at).map_or(0.0, |c| dip_now(&c, self.clock))
    }

    /// rain_wet.rs `RainWet::ground`: the ring's middle (Bevy x, z) and 1, or 0 while it holds
    /// nothing. The ring about cell c holds c − [`SIDE`]/2 .. c + [`SIDE`]/2 − 1: its middle is
    /// c's corner.
    pub fn uniform(&self) -> Vec4 {
        match self.centre {
            Some(c) if self.holds() => Vec4::new(c.0 as f32 * CELL, c.1 as f32 * CELL, 1.0, 0.0),
            _ => Vec4::ZERO,
        }
    }

    /// The texture as the shader's filtering, repeating sampler reads it at Bevy (x, z): texels
    /// 0..1, bilinear between their middles.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn sample(&self, xz: Vec2) -> Vec4 {
        if !xz.is_finite() {
            return Vec4::ZERO;
        }
        let g = xz / CELL - 0.5;
        let base = g.floor();
        let f = g - base;
        let (x0, z0) = (base.x as i32, base.y as i32);
        let t = |dx: i32, dz: i32| {
            let i = ((z0 + dz).rem_euclid(SIDE) * SIDE + (x0 + dx).rem_euclid(SIDE)) as usize;
            Vec4::from_array(self.texels[i].map(|b| f32::from(b) / 255.0))
        };
        t(0, 0).lerp(t(1, 0), f.x).lerp(t(0, 1).lerp(t(1, 1), f.x), f.y)
    }

    /// The map's film and water for an upward face at `world` (Bevy) whose cover-grid top is
    /// `top`, and the share they stand for (rain_wet.wesl `wet_ground`): 0 off the map, beyond
    /// its rim, off its layer or where nothing there is known.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn held_at(&self, world: Vec3, top: Option<f32>) -> (RainWetness, f32) {
        let none = (RainWetness::DRY, 0.0);
        let Some(c) = self.centre.filter(|_| world.is_finite() && self.holds()) else { return none };
        let reach = (world.x - c.0 as f32 * CELL).abs().max((world.z - c.1 as f32 * CELL).abs()) / CELL;
        let rim = 1.0 - smoothstep(RIM_FROM, RIM_TO, reach);
        let layer = top.map_or(0.0, |t| 1.0 - smoothstep(LAYER_NEAR, LAYER_FAR, (world.y - t).abs()));
        if rim <= 0.0 || layer <= 0.0 {
            return none;
        }
        let s = self.sample(Vec2::new(world.x, world.z));
        let known = s.z.clamp(0.0, 1.0);
        if known < LEAST {
            return none;
        }
        (RainWetness { film: (s.x / known).clamp(0.0, 1.0), water: (s.y / known).clamp(0.0, 1.0) }, rim * layer * known)
    }

    /// What an upward face at `world` (Bevy) holds, as the wet ground shows it without its spots
    /// (and before the shader's receiver test of its puddles): the map's own where it stands for
    /// the place, else the weather-wide stores by the rain's reach there (`cover`, in the last
    /// step's slant). Off the map's own surface (past [`LAYER_NEAR`]) the map's share yields to
    /// that reach ([`yielded`]), as rain_wet.wesl's composite does. The reach is the cover's
    /// level-aware answer ([`RainCover::exposure_at_level`], the one actors, effects and sound
    /// share): a place under a measured second level (the road under a deck) is wetted only where
    /// the slant carries the rain in under the rim, never through the deck's body [design].
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn wetness_at(&self, world: Vec3, cover: &RainCover) -> RainWetness {
        let open = open_share(cover.exposure_at_level(world + Vec3::Y * LIFT, self.slant));
        let top = cover.height(world.x, -world.z);
        let (held, share) = self.held_at(world, top);
        let share = top.map_or(0.0, |t| yielded(share, world.y - t, open));
        let mix = |a: f32, b: f32| a + (b - a) * share;
        RainWetness { film: mix(self.global.film * open, held.film), water: mix(self.global.water * open, held.water) }
    }
}

/// The rain field's share across the map this frame, and how far an arriving front's rain has
/// reached each place, between which the cells read them.
struct Shares {
    lo: Vec2,
    step: f32,
    values: [f32; SHARE_SIDE * SHARE_SIDE],
    reached: [f32; SHARE_SIDE * SHARE_SIDE],
}

impl Shares {
    /// Read about `middle` (Bevy x, z) at height `y`: the rain at a place over the weather's
    /// intensity, 1 where the field knows nothing; and the front's reach there
    /// (storm_front.rs `FrontNow::reached`), 1 where the field knows nothing (the regional
    /// stores are the fallback).
    fn new(field: Option<&crate::rain_haze::RainField>, middle: Vec2, y: f32) -> Self {
        let span = SIDE as f32 * CELL;
        let lo = middle - Vec2::splat(span * 0.5);
        let step = span / (SHARE_SIDE - 1) as f32;
        let place = |k: usize| lo + Vec2::new((k % SHARE_SIDE) as f32, (k / SHARE_SIDE) as f32) * step;
        let field = field.filter(|f| f.intensity > 0.0);
        let values = std::array::from_fn(|k| {
            let at = place(k);
            match field {
                Some(f) => {
                    let r = f.rate_at(Vec3::new(at.x, y, at.y)) / f.intensity;
                    if r.is_finite() {
                        r
                    } else {
                        1.0
                    }
                }
                None => 1.0,
            }
        });
        let reached = std::array::from_fn(|k| field.map_or(1.0, |f| f.front.reached(place(k))));
        Shares { lo, step, values, reached }
    }

    /// The share at `xz` (Bevy x, z), bilinear between the lattice's places.
    fn at(&self, xz: Vec2) -> f32 {
        self.lerp(&self.values, xz)
    }

    /// The front's reach at `xz` (Bevy x, z), bilinear between the lattice's places.
    fn reached_at(&self, xz: Vec2) -> f32 {
        self.lerp(&self.reached, xz)
    }

    fn lerp(&self, values: &[f32; SHARE_SIDE * SHARE_SIDE], xz: Vec2) -> f32 {
        let last = (SHARE_SIDE - 1) as f32;
        let g = ((xz - self.lo) / self.step).clamp(Vec2::ZERO, Vec2::splat(last));
        let base = g.floor().min(Vec2::splat(last - 1.0));
        let f = g - base;
        let (x, z) = (base.x as usize, base.y as usize);
        let v = |dx: usize, dz: usize| values[(z + dz) * SHARE_SIDE + x + dx];
        let a = v(0, 0) + (v(1, 0) - v(0, 0)) * f.x;
        let b = v(0, 1) + (v(1, 1) - v(0, 1)) * f.x;
        a + (b - a) * f.y
    }
}

/// Each frame: the map follows the weather-wide stores' turn ([`WetTurn`]): stepped outdoors,
/// held indoors, emptied on a reset, cleared with Advanced weather off (once; then nothing is
/// walked). In PostUpdate, after this frame's turn (rain_wet.rs `integrate`, Update), cover
/// (rain_cover.rs `update_cover`, Update), rain field (rain_haze.rs `follow_weather`) and runoff
/// (rain_runoff.rs `update_runoff`, ordered before this system there), and before the camera's
/// uniform takes the map (rain_wet.rs `follow_camera`).
#[allow(clippy::type_complexity)]
pub(crate) fn update_ground(
    mut ground: ResMut<RainGround>,
    (turn, wetness, runoff): (Res<WetTurn>, Res<RainWetness>, Option<Res<crate::rain_runoff::Runoff>>),
    (field, cover, wind, sky): (Option<Res<crate::rain_haze::RainField>>, Option<Res<RainCover>>, Option<Res<crate::wind_field::WindState>>, Option<Res<crate::sky::SkyState>>),
    camera: Query<&GlobalTransform, With<FlyCam>>,
) {
    match turn.0 {
        Turn::Off => {
            if ground.centre.is_some() || ground.holds() {
                ground.clear();
            }
        }
        Turn::Reset => ground.reset(),
        Turn::Hold => {}
        Turn::Step(rain, storm, dt) => {
            // Dry, and nothing falling: emptied once, then no work (rain starts from the
            // weather-wide stores, as dry as the map was).
            let falling = rain.is_finite() && rain > 0.0;
            // Runoff still dripping after the rain wets the cells it lands on.
            let dripping = runoff.as_deref().is_some_and(|r| r.listener.dripping > 0);
            if !falling && !dripping && !wetness.shows() && !ground.shows() {
                if ground.holds() {
                    ground.reset();
                }
                return;
            }
            let Ok(cam) = camera.single() else { return };
            let eye = cam.translation();
            // The streaks' slant, as every local shelter query takes it.
            let slant = crate::rain_cover::local_slant(sky.as_deref(), wind.as_deref());
            let middle = cell_of(eye.x, eye.z).map_or(Vec2::new(eye.x, eye.z), |c| Vec2::new(c.0 as f32, c.1 as f32) * CELL);
            let shares = Shares::new(field.as_deref(), middle, eye.y);
            let cover = cover.as_deref();
            // Each cell's topmost surface by the cover's level-aware answer, as `wetness_at` asks
            // it: the path upwind meets a deck's or a balcony's measured slab, not a 64-unit one
            // [design; counted, not measured: the fine path stops once it rises over the highest
            // top, a handful of steps of two lookups each in a usual scene, against the coarse
            // path's two or three; at most 35 steps].
            // The runoff only while a site drips: its landings within the cell's square, at the
            // cell's own top (the lower receiver the drops fall to, not a deck over it).
            let drips = runoff.as_deref().filter(|r| r.listener.dripping > 0);
            ground.step_with(Vec2::new(eye.x, eye.z), (rain, storm, dt), (*wetness, slant), budget(dt), |xz| {
                let top = cover.and_then(|c| c.height(xz.x, -xz.y));
                let exposure = cover.zip(top).map_or(Exposure::UNKNOWN, |(c, top)| c.exposure_at_level(Vec3::new(xz.x, top + LIFT, xz.y), slant));
                // Bevy (x, z) to game (x, y): y = -z.
                let feed = drips.zip(top).map_or(0.0, |(r, top)| r.feed_at(Vec2::new(xz.x, -xz.y), 0.5 * CELL, top));
                (Probe { exposure, share: shares.at(xz) }, Arrival { feed, reached: shares.reached_at(xz) })
            });
        }
    }
}

/// The map's texture in the render world (module notes).
#[derive(Resource)]
pub struct GroundGpu {
    pub texture: Texture,
    pub view: TextureView,
    pub sampler: Sampler,
}

/// The texels to write, in the render world, and the map's generation they are of; the staging
/// vector is kept from write to write.
#[derive(Resource, Default)]
struct GroundUpload {
    generation: Option<u64>,
    pending: bool,
    texels: Vec<[u8; 4]>,
}

pub struct RainGroundPlugin;

impl Plugin for RainGroundPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RainGround>()
            .add_systems(PostUpdate, update_ground.after(crate::rain_haze::follow_weather).before(crate::rain_wet::follow_camera));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<GroundUpload>()
            .add_systems(RenderStartup, init_ground)
            .add_systems(ExtractSchedule, extract_ground)
            .add_systems(Render, write_ground.in_set(RenderSystems::PrepareResources));
    }
}

fn init_ground(mut commands: Commands, device: Res<RenderDevice>, queue: Res<RenderQueue>) {
    let texture = device.create_texture_with_data(
        &queue,
        &TextureDescriptor {
            label: Some("rain_ground"),
            size: Extent3d { width: SIDE as u32, height: SIDE as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        TextureDataOrder::LayerMajor,
        // Nothing held: the weather-wide stores everywhere.
        &vec![0u8; CELLS * 4],
    );
    let view = texture.create_view(&TextureViewDescriptor::default());
    let sampler = device.create_sampler(&SamplerDescriptor {
        label: Some("rain_ground_sampler"),
        address_mode_u: AddressMode::Repeat,
        address_mode_v: AddressMode::Repeat,
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    commands.insert_resource(GroundGpu { texture, view, sampler });
}

/// The texels when they changed since the last write.
fn extract_ground(mut upload: ResMut<GroundUpload>, ground: Extract<Option<Res<RainGround>>>) {
    let Some(ground) = ground.as_deref() else { return };
    if upload.generation != Some(ground.generation()) {
        upload.generation = Some(ground.generation());
        upload.texels.clear();
        upload.texels.extend_from_slice(ground.texels());
        upload.pending = true;
    }
}

/// The texels into the texture, before the frame is drawn.
fn write_ground(mut upload: ResMut<GroundUpload>, gpu: Option<Res<GroundGpu>>, queue: Res<RenderQueue>) {
    let Some(gpu) = gpu else { return };
    if !std::mem::take(&mut upload.pending) || upload.texels.len() != CELLS {
        return;
    }
    queue.write_texture(
        gpu.texture.as_image_copy(),
        upload.texels.as_flattened(),
        TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIDE as u32 * 4), rows_per_image: Some(SIDE as u32) },
        Extent3d { width: SIDE as u32, height: SIDE as u32, depth_or_array_layers: 1 },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: Probe = Probe { exposure: Exposure { open: 1.0, confidence: 1.0, known_share: 1.0, measured: 1.0 }, share: 1.0 };
    const SHELTERED: Probe = Probe { exposure: Exposure { open: 0.0, confidence: 1.0, known_share: 1.0, measured: 0.0 }, share: 1.0 };

    /// Runs `secs` at `fps` about `eye` with `rain` held, the weather-wide stores stepped beside,
    /// `probe` for every cell. The weather-wide stores after.
    fn run(g: &mut RainGround, mut global: RainWetness, eye: Vec2, (fps, secs, rain): (f32, f32, f32), probe: impl Fn(Vec2) -> Probe) -> RainWetness {
        let dt = 1.0 / fps;
        for _ in 0..(secs * fps).round() as usize {
            global = global.step(rain, 0.0, dt);
            g.step(eye, (rain, 0.0, dt), (global, Vec2::ZERO), budget(dt), &probe);
        }
        global
    }

    /// A roof over Bevy x in [0, 480): sheltered below it.
    fn roofed(xz: Vec2) -> Probe {
        if (0.0..480.0).contains(&xz.x) {
            SHELTERED
        } else {
            OPEN
        }
    }

    fn at(g: &RainGround, x: f32, z: f32) -> RainWetness {
        g.held_at(Vec3::new(x, 0.0, z), Some(0.0)).0
    }

    #[test]
    fn slots_hold_the_rings_own_cells() {
        for centre in [(0, 0), (-7, 13), (1000, -2000), (-33, -1)] {
            let mut seen = std::collections::HashSet::new();
            for i in 0..CELLS {
                let at = at_of(centre, i);
                assert!(in_ring(centre, at), "{centre:?} {i}");
                assert_eq!(slot(at), i);
                seen.insert(at);
            }
            assert_eq!(seen.len(), CELLS);
        }
        assert_eq!(cell_of(f32::NAN, 0.0), None);
        assert_eq!(cell_of(-1.0, 47.9), Some((-1, 0)));
    }

    #[test]
    fn the_budget_covers_the_map_in_a_sweep_at_any_frame_rate() {
        for fps in [30.0, 60.0, 144.0, 240.0] {
            let frames = (SWEEP_SECS * fps).ceil() as usize;
            assert!(budget(1.0 / fps) * frames >= CELLS, "{fps}");
            assert!(budget(1.0 / fps) < CELLS / 4, "bounded at {fps}");
        }
        assert_eq!(budget(0.0), 0, "a pause visits nothing");
        assert_eq!(budget(f32::NAN), 0);
        assert_eq!(budget(-1.0), 0);
        assert_eq!(budget(ALL_AT_ONCE_SECS), CELLS, "a wait visits every cell");
        assert_eq!(budget(1.0e-6), LEAST_A_FRAME);
    }

    /// The map's answer agrees at 30, 60 and 144 frames, open and sheltered, in rain and after.
    #[test]
    fn cells_agree_across_frame_rates() {
        let eye = Vec2::new(10.0, 10.0);
        let mut results = Vec::new();
        for fps in [30.0, 60.0, 144.0] {
            let mut g = RainGround::default();
            let mut global = RainWetness::DRY;
            global = run(&mut g, global, eye, (fps, 60.0, 1.0), roofed);
            let wet = (at(&g, -200.0, 0.0), at(&g, 200.0, 0.0));
            run(&mut g, global, eye, (fps, 120.0, 0.0), roofed);
            results.push((wet, (at(&g, -200.0, 0.0), at(&g, 200.0, 0.0))));
        }
        for r in &results[1..] {
            for (a, b) in [(r.0 .0, results[0].0 .0), (r.0 .1, results[0].0 .1), (r.1 .0, results[0].1 .0), (r.1 .1, results[0].1 .1)] {
                // 8-bit texels and a lag of at most a sweep apart.
                assert!((a.film - b.film).abs() < 0.03 && (a.water - b.water).abs() < 0.03, "{a:?} {b:?}");
            }
        }
    }

    /// A shower over open ground and a roof: the open ground wets, the sheltered stays dry, and
    /// after the shower the open ground stays wet a while (film then water).
    #[test]
    fn a_shower_leaves_the_open_ground_wet_and_the_sheltered_dry() {
        let eye = Vec2::new(10.0, 10.0);
        let mut g = RainGround::default();
        let global = run(&mut g, RainWetness::DRY, eye, (60.0, 90.0, 1.0), roofed);
        let (open, under) = (at(&g, -200.0, 0.0), at(&g, 200.0, 0.0));
        assert!(open.film > 0.9 && open.water > 0.1, "{open:?}");
        assert!(under.film < 0.01 && under.water < 0.01, "{under:?}");
        run(&mut g, global, eye, (60.0, 30.0, 0.0), roofed);
        let (open, under) = (at(&g, -200.0, 0.0), at(&g, 200.0, 0.0));
        assert!(open.film > 0.6 && under.film < 0.01, "{open:?} {under:?}");
    }

    /// A share of the rain field: a heavier band wets faster.
    #[test]
    fn a_passing_band_wets_its_own_cells() {
        let eye = Vec2::new(10.0, 10.0);
        let mut g = RainGround::default();
        let band = |xz: Vec2| Probe { share: if xz.y < 0.0 { 1.5 } else { 0.4 }, ..OPEN };
        run(&mut g, RainWetness::DRY, eye, (60.0, 10.0, 0.5), band);
        let (heavy, light) = (at(&g, 0.0, -300.0), at(&g, 0.0, 300.0));
        assert!(heavy.film > light.film + 0.15, "{heavy:?} {light:?}");
    }

    /// Cells scrolled in hold nothing until visited, then start from the weather-wide stores
    /// where exposed, never from the slot's old cell.
    #[test]
    fn recycled_cells_start_from_the_weather_wide_stores() {
        let mut g = RainGround::default();
        let wet = RainWetness { film: 0.9, water: 0.5 };
        g.step(Vec2::ZERO, (1.0, 0.0, 1.0), (wet, Vec2::ZERO), CELLS, |_| OPEN);
        assert!((at(&g, 100.0, 100.0).film - 0.9).abs() < 0.01);
        // A step of a whole ring east: every slot recycled, nothing held yet.
        let far = Vec2::new(SIDE as f32 * CELL, 0.0);
        g.follow(far);
        assert!(!g.holds() && g.uniform() == Vec4::ZERO);
        // The weather-wide stores dried meanwhile; the new cells start there, sheltered ones dry.
        let dry = RainWetness { film: 0.2, water: 0.1 };
        g.step(far, (0.0, 0.0, 0.0), (dry, Vec2::ZERO), CELLS, |xz| if xz.y > 0.0 { SHELTERED } else { OPEN });
        let open = at(&g, far.x + 100.0, -100.0);
        let under = at(&g, far.x + 100.0, 100.0);
        assert!((open.film - 0.2).abs() < 0.01 && (open.water - 0.1).abs() < 0.01, "{open:?}");
        assert!(under.film < 0.01, "{under:?}");
        // Unknown places start at the unknown share.
        let mut h = RainGround::default();
        h.step(Vec2::ZERO, (0.0, 0.0, 0.0), (RainWetness::FULL, Vec2::ZERO), CELLS, |_| Probe { exposure: Exposure::UNKNOWN, share: 1.0 });
        assert_eq!(h.held_at(Vec3::ZERO, Some(0.0)).1, 0.0, "nothing known: the shader falls back");
        assert!(h.holds());
    }

    /// A new cell starts from the weather-wide stores only as far as an arriving front's rain has
    /// reached it: ahead of the front dry, behind it the regional stores, and the regional stores
    /// where the reach is not known. A cell already held is not scaled again.
    #[test]
    fn new_cells_ahead_of_a_front_start_dry() {
        let wet = RainWetness { film: 0.8, water: 0.4 };
        let mut g = RainGround::default();
        // The front's edge at x = 0: reached behind it (x < 0), not ahead of it.
        g.step_with(Vec2::ZERO, (0.0, 0.0, 0.0), (wet, Vec2::ZERO), CELLS, |xz| (OPEN, Arrival { reached: if xz.x < 0.0 { 1.0 } else { 0.0 }, ..Arrival::NONE }));
        let (behind, ahead) = (at(&g, -200.0, 0.0), at(&g, 200.0, 0.0));
        assert!((behind.film - 0.8).abs() < 0.01 && (behind.water - 0.4).abs() < 0.01, "{behind:?}");
        assert_eq!((ahead.film, ahead.water), (0.0, 0.0), "{ahead:?}");
        // The same cells visited again, the front now everywhere unreached: held as they are.
        g.step_with(Vec2::ZERO, (0.0, 0.0, 0.0), (wet, Vec2::ZERO), CELLS, |_| (OPEN, Arrival { reached: 0.0, ..Arrival::NONE }));
        assert_eq!(at(&g, -200.0, 0.0), behind);
        // A reach that is no number: the regional stores.
        let mut h = RainGround::default();
        h.step_with(Vec2::ZERO, (0.0, 0.0, 0.0), (wet, Vec2::ZERO), CELLS, |_| (OPEN, Arrival { reached: f32::NAN, ..Arrival::NONE }));
        assert!((at(&h, 100.0, 100.0).film - 0.8).abs() < 0.01);
    }

    /// The lattice reads the front's reach from the field: all of it behind a front, none ahead,
    /// falling across the edge; 1 without a field or with nothing falling (the regional stores).
    #[test]
    fn the_lattice_reads_the_fronts_reach() {
        use crate::storm_front::FrontNow;
        let front = |lead: f32| FrontNow { at: Vec4::new(0.0, 0.0, 1.0, 0.0), edge: Vec4::new(lead, -1.0e8, 2.0, 0.0), bend: Vec4::ZERO };
        let field = |lead: f32, intensity: f32| crate::rain_haze::RainField { intensity, front: front(lead), ..Default::default() };
        let span = 0.5 * SIDE as f32 * CELL;
        let corners = [Vec2::new(-span, -span), Vec2::new(span, span), Vec2::ZERO];
        let behind = Shares::new(Some(&field(50_000.0, 0.5)), Vec2::ZERO, 0.0);
        let ahead = Shares::new(Some(&field(-50_000.0, 0.5)), Vec2::ZERO, 0.0);
        let none = Shares::new(None, Vec2::ZERO, 0.0);
        let dry = Shares::new(Some(&field(-50_000.0, 0.0)), Vec2::ZERO, 0.0);
        for p in corners {
            assert_eq!(behind.reached_at(p), 1.0, "{p}");
            assert_eq!(ahead.reached_at(p), 0.0, "{p}");
            assert_eq!(none.reached_at(p), 1.0, "{p}");
            assert_eq!(dry.reached_at(p), 1.0, "{p}");
        }
        let across = Shares::new(Some(&field(0.0, 0.5)), Vec2::ZERO, 0.0);
        assert!(across.reached_at(Vec2::new(-span, 0.0)) > across.reached_at(Vec2::new(span, 0.0)));
    }

    /// Runoff landing on a cell wets it even where the rain itself does not reach (an awning's
    /// drip line in the lee of a wall), on top of the rain where it does, never past the full
    /// rain; a cell with none stays as the rain leaves it.
    #[test]
    fn runoff_wets_the_cells_it_lands_on() {
        let mut g = RainGround::default();
        let fed = |xz: Vec2| if (0.0..48.0).contains(&xz.x) && (0.0..48.0).contains(&xz.y) { 0.6 } else { 0.0 };
        for _ in 0..(120 * 60) {
            g.step_with(Vec2::ZERO, (1.0, 0.0, 1.0 / 60.0), (RainWetness::DRY, Vec2::ZERO), budget(1.0 / 60.0), |xz| (SHELTERED, Arrival { feed: fed(xz), ..Arrival::NONE }));
        }
        let (under, beside) = (at(&g, 24.0, 24.0), at(&g, 24.0 + 3.0 * CELL, 24.0));
        assert!(under.film > 0.5 && under.water > 0.05, "{under:?}");
        assert_eq!((beside.film, beside.water), (0.0, 0.0), "{beside:?}");
        // Open and fed: the rain and the feed together, held to the full rain.
        let mut o = RainGround::default();
        let mut full = RainGround::default();
        for _ in 0..(60 * 60) {
            o.step_with(Vec2::ZERO, (1.0, 0.0, 1.0 / 60.0), (RainWetness::DRY, Vec2::ZERO), budget(1.0 / 60.0), |_| (OPEN, Arrival { feed: 1.0, ..Arrival::NONE }));
            full.step(Vec2::ZERO, (1.0, 0.0, 1.0 / 60.0), (RainWetness::DRY, Vec2::ZERO), budget(1.0 / 60.0), |_| OPEN);
        }
        assert!((at(&o, 24.0, 24.0).water - at(&full, 24.0, 24.0).water).abs() < 0.01, "never past the full rain");
    }

    /// The rim gives way to the weather-wide stores smoothly, before a read can touch a slot from
    /// the ring's far side; off the layer (a road under a deck) the map stands for nothing.
    #[test]
    fn the_rim_and_the_layer() {
        let mut g = RainGround::default();
        g.step(Vec2::new(5.0, 5.0), (1.0, 0.0, 1.0), (RainWetness::FULL, Vec2::ZERO), CELLS, |_| OPEN);
        let share = |x: f32| g.held_at(Vec3::new(x, 0.0, 0.0), Some(0.0)).1;
        assert!((share(0.0) - 1.0).abs() < 1e-3);
        let mut last = 1.0;
        for k in 0..=40 {
            let s = share(k as f32 * CELL);
            assert!(s <= last + 1e-5, "{k}");
            last = s;
        }
        assert!(share(RIM_FROM * CELL - 1.0) > 0.99 && share(RIM_TO * CELL) == 0.0);
        const { assert!(RIM_TO + 1.0 < HALF as f32, "the rim inside the ring's last cell") };
        // Off the layer: a receiver 300 units under its top, or a low platform's height under it.
        assert_eq!(g.held_at(Vec3::new(0.0, -300.0, 0.0), Some(0.0)).1, 0.0);
        assert_eq!(g.held_at(Vec3::new(0.0, -LAYER_FAR, 0.0), Some(0.0)).1, 0.0, "a platform's height under it");
        assert_eq!(g.held_at(Vec3::ZERO, None).1, 0.0, "no top known");
        assert!(g.held_at(Vec3::new(0.0, -12.0, 0.0), Some(0.0)).1 > 0.99, "a gentle slope's spread");
    }

    /// A platform 60 units over the road (within the layer's old reach of 64) and a low one 32
    /// over it (halfway through the layer's fade band, where the map's raw share is a half),
    /// rained on: with the cover grid's real squares, the platform's top takes the map's water
    /// and the sheltered road under it none of it; the map's share yields to the road's own
    /// blocked exposure.
    #[test]
    fn the_ground_under_a_wet_platform_takes_none_of_its_water() {
        use crate::rain_cover::{RAYS_PER_FRAME, SQUARES};
        for platform_y in [60.0_f32, 32.0] {
            let mut cover = RainCover::default();
            // Game (x, y): the platform over x in [0, 480), the road at 0 elsewhere (one height
            // a place: the grid sees the platform, the road under it is only known to be under it).
            let top = |p: Vec2| if (0.0..480.0).contains(&p.x) { platform_y } else { 0.0 };
            for _ in 0..SQUARES * 2 {
                cover.grid.sample(Vec2::new(10.0, 10.0), RAYS_PER_FRAME, |p| Some(top(p)));
            }
            let probe = |xz: Vec2| Probe { exposure: cover.height(xz.x, -xz.y).map_or(Exposure::UNKNOWN, |t| cover.exposure(Vec3::new(xz.x, t + LIFT, xz.y), Vec2::ZERO)), share: 1.0 };
            let mut g = RainGround::default();
            run(&mut g, RainWetness::DRY, Vec2::new(10.0, -10.0), (60.0, 300.0, 1.0), probe);
            let platform = g.wetness_at(Vec3::new(200.0, platform_y, 0.0), &cover);
            assert!(platform.film > 0.9 && platform.water > 0.5, "{platform_y}: {platform:?}");
            // The road under it: past the map's own surface, so the map yields to the road's
            // own exposure (sheltered): none of the platform's film or water.
            let road = Vec3::new(200.0, 0.0, 0.0);
            let road_top = cover.height(road.x, -road.z);
            assert!(road_top.is_some_and(|t| (t - platform_y).abs() < 1e-3), "{platform_y}: {road_top:?}");
            let raw = g.held_at(road, road_top).1;
            let own = open_share(cover.exposure(road + Vec3::Y * LIFT, Vec2::ZERO));
            assert_eq!(own, 0.0, "{platform_y}: the road's own test: blocked");
            assert_eq!(yielded(raw, road.y - platform_y, own), 0.0, "{platform_y}: not the platform's water");
            if platform_y < LAYER_FAR {
                assert!((raw - 0.5).abs() < 0.02, "{platform_y}: halfway through the fade band the raw share is a half: {raw}");
            } else {
                assert_eq!(raw, 0.0, "{platform_y}: not the platform's layer");
            }
            let under = g.wetness_at(road, &cover);
            assert!(under.film < 0.01 && under.water < 0.01, "{platform_y}: {under:?}");
            // The open road beside it stays wet.
            let beside = g.wetness_at(Vec3::new(-300.0, 0.0, 0.0), &cover);
            assert!(beside.film > 0.9, "{platform_y}: {beside:?}");
        }
        // The band's rule alone: whole within the near tolerance whatever the place's own test,
        // scaled by it beyond (an open slope blends as before, a blocked place takes nothing).
        assert_eq!(yielded(0.7, LAYER_NEAR, 0.0), 0.7);
        assert_eq!(yielded(0.7, -LAYER_NEAR, 0.0), 0.7);
        assert_eq!(yielded(0.5, 32.0, 1.0), 0.5);
        assert_eq!(yielded(0.5, -32.0, 0.0), 0.0);
        assert_eq!(yielded(0.5, 32.0, f32::NAN), 0.0);
        assert!((yielded(0.5, 32.0, 0.4) - 0.2).abs() < 1e-6);
    }

    /// A known blocked place takes no rain at any confidence level the cover gives; only a place
    /// nothing is known of takes the unknown share.
    #[test]
    fn a_known_blocked_place_stays_dry() {
        use crate::rain_cover::{CONFIDENCE_DOWN, CONFIDENCE_SLANT, CONFIDENCE_STALE};
        for confidence in [CONFIDENCE_SLANT, CONFIDENCE_DOWN, CONFIDENCE_STALE] {
            assert_eq!(open_share(Exposure::new(0.0, confidence)), 0.0, "{confidence}");
            assert_eq!(open_share(Exposure::new(1.0, confidence)), 1.0, "{confidence}");
        }
        let fading = open_share(Exposure::new(0.0, CONFIDENCE_STALE * 0.5));
        assert!(fading > 0.0 && fading < UNKNOWN_OPEN, "{fading}");
        // A blocked line fading at half over a square never sampled (the shaders' blend: open
        // 0.5 at confidence 0.5): the unknown half at the unknown share once, not as open first.
        let half = Exposure::blend(0.0, 0.5, 1.0, 0.0);
        assert!((open_share(half) - 0.5 * UNKNOWN_OPEN).abs() < 1e-6, "{}", open_share(half));
        // A cell sheltered by an inferred answer holds nothing after a minute of rain.
        let mut g = RainGround::default();
        run(&mut g, RainWetness::DRY, Vec2::ZERO, (60.0, 60.0, 1.0), |_| Probe { exposure: Exposure::new(0.0, CONFIDENCE_DOWN), share: 1.0 });
        let dry = at(&g, 0.0, 0.0);
        assert!(dry.film < 1e-4 && dry.water < 1e-4, "{dry:?}");
    }

    /// The counts behind `holds` and `shows` follow the texels through steps, a move, a reset
    /// and a clear, as a walk of the texels finds them.
    #[test]
    fn the_counts_follow_the_texels() {
        let walk = |g: &RainGround| {
            let (held, shown): (Vec<bool>, Vec<bool>) = g.texels.iter().map(|t| tally(*t)).unzip();
            (held.iter().filter(|b| **b).count(), shown.iter().filter(|b| **b).count())
        };
        let mut g = RainGround::default();
        assert_eq!((g.holding, g.showing), walk(&g));
        let half = |xz: Vec2| if xz.x < 0.0 { OPEN } else { SHELTERED };
        run(&mut g, RainWetness::DRY, Vec2::ZERO, (60.0, 30.0, 1.0), half);
        assert_eq!((g.holding, g.showing), walk(&g));
        assert!(g.holds() && g.shows() && g.showing < g.holding, "only the open half shows");
        g.follow(Vec2::new(SIDE as f32 * CELL * 0.5, 0.0));
        assert_eq!((g.holding, g.showing), walk(&g));
        run(&mut g, RainWetness::DRY, Vec2::new(SIDE as f32 * CELL * 0.5, 0.0), (60.0, 1.0, 0.0), half);
        assert_eq!((g.holding, g.showing), walk(&g));
        g.reset();
        assert_eq!((g.holding, g.showing), (0, 0));
        assert!(!g.holds() && !g.shows() && walk(&g) == (0, 0));
        run(&mut g, RainWetness::DRY, Vec2::ZERO, (60.0, 1.0, 1.0), half);
        g.clear();
        assert_eq!((g.holding, g.showing, walk(&g)), (0, 0, (0, 0)));
        // Cleared and unmoored: the next clear or reset has nothing to walk.
        assert!(g.centre.is_none());
    }

    /// The map is stepped in PostUpdate after this frame's rain field and before the camera's
    /// uniform takes it (the turn and the cover are Update's).
    #[test]
    fn the_map_steps_after_the_frames_rain_field() {
        let source = include_str!("rain_ground.rs");
        assert!(source.contains(concat!(".add_systems(PostUpdate, update_", "ground.after(crate::rain_haze::follow_weather).before(crate::rain_wet::follow_camera));")));
        assert!(!source.contains(concat!("add_systems(Update, update_", "ground")), "not before the field is published");
        // The runoff's stores are stepped before the map takes their drips (ordered there, so
        // this file names nothing that follows the map).
        assert!(include_str!("rain_runoff.rs").contains("update_runoff.before(crate::rain_ground::update_ground)"));
    }

    /// Indoors holds (no clock, no visit), a reset empties, Advanced weather off clears; a wait
    /// is one step over its whole time.
    #[test]
    fn turns_hold_reset_and_integrate_a_wait_in_one_step() {
        let mut g = RainGround::default();
        let global = run(&mut g, RainWetness::DRY, Vec2::ZERO, (60.0, 60.0, 1.0), |_| OPEN);
        let before = at(&g, 0.0, 0.0);
        // (Indoors nothing calls step: the clock and the cells stay as they are.)
        // A wait of eight game hours outside after a dry spell: one step dries it.
        let wait = 8.0 * crate::cloud_archetypes::GAME_HOUR_TO_CLOUD_SECS as f32;
        g.step(Vec2::ZERO, (0.0, 0.0, wait), (global.step(0.0, 0.0, wait), Vec2::ZERO), budget(wait), |_| OPEN);
        let after = at(&g, 0.0, 0.0);
        assert!(before.film > 0.9 && after.film < 0.01 && after.water < 0.05, "{before:?} {after:?}");
        g.reset();
        assert!(!g.holds() && g.uniform() == Vec4::ZERO);
        g.step(Vec2::ZERO, (1.0, 0.0, 0.016), (RainWetness::DRY, Vec2::ZERO), 10, |_| OPEN);
        assert!(g.holds());
        g.clear();
        assert!(!g.holds() && g.centre.is_none() && g.clock == 0.0);
    }

    /// The CPU's bilinear read matches a cell's own value at its middle and blends only known
    /// cells (r and g are times b).
    #[test]
    fn the_texture_reads_as_the_shader_reads_it() {
        let mut g = RainGround::default();
        g.step(Vec2::ZERO, (0.0, 0.0, 0.0), (RainWetness { film: 0.6, water: 0.2 }, Vec2::ZERO), CELLS, |xz| {
            if xz.x < 0.0 {
                Probe { exposure: Exposure::UNKNOWN, share: 1.0 }
            } else {
                OPEN
            }
        });
        let s = g.sample(middle((3, 3)));
        assert!((s.x - 0.6).abs() < 0.01 && (s.z - 1.0).abs() < 1e-3, "{s}");
        // Across the known edge (x = 0): the confidence blends, the value does not.
        let edge = g.held_at(Vec3::new(0.0, 0.0, CELL * 3.5), Some(0.0));
        assert!((edge.0.film - 0.6).abs() < 0.01 && (edge.1 - 0.5).abs() < 0.05, "{edge:?}");
        assert_eq!(g.sample(Vec2::new(f32::NAN, 0.0)), Vec4::ZERO);
    }

    /// `wetness_at` with a real cover grid: open ground and a roof's top from the map, the ground
    /// under the roof from the weather-wide stores by its exposure (dry), beyond the map the
    /// weather-wide stores at the unknown share.
    #[test]
    fn the_cpu_query_answers_as_the_shader_does() {
        use crate::rain_cover::{RAYS_PER_FRAME, SQUARES};
        let mut cover = RainCover::default();
        // Game (x, y): a roof 300 high over x in [0, 480), the ground at 0 elsewhere.
        let roof = |p: Vec2| if (0.0..480.0).contains(&p.x) { 300.0 } else { 0.0 };
        for _ in 0..SQUARES * 2 {
            cover.grid.sample(Vec2::new(10.0, 10.0), RAYS_PER_FRAME, |p| Some(roof(p)));
        }
        let probe = |xz: Vec2| Probe { exposure: cover.height(xz.x, -xz.y).map_or(Exposure::UNKNOWN, |top| cover.exposure(Vec3::new(xz.x, top + LIFT, xz.y), Vec2::ZERO)), share: 1.0 };
        let mut g = RainGround::default();
        run(&mut g, RainWetness::DRY, Vec2::new(10.0, -10.0), (60.0, 60.0, 1.0), probe);
        let ground = g.wetness_at(Vec3::new(-300.0, 0.0, 0.0), &cover);
        let top = g.wetness_at(Vec3::new(200.0, 300.0, 0.0), &cover);
        assert!(ground.film > 0.9 && top.film > 0.9, "{ground:?} {top:?}");
        let under = g.wetness_at(Vec3::new(200.0, 0.0, 0.0), &cover);
        assert!(under.film < 0.01 && under.water < 0.01, "{under:?}");
        let far = g.wetness_at(Vec3::new(50_000.0, 0.0, 0.0), &cover);
        assert!((far.film - g.global.film * UNKNOWN_OPEN).abs() < 1e-4, "{far:?}");
    }

    /// The road under a bridge's deck (game z 200 to 400 over x 512 to 1024, the road at 0), the
    /// rain leaning in from the open side (slant 0.5 towards +x): with the deck's underside
    /// measured (rain_cover/deep.rs), a place 128 units in is sheltered by the deck's body, which
    /// the grid's 64-unit slab under the top let the path pass under; a place just inside the rim
    /// takes the rain blown in; `wetness_at` follows the level-aware answer (the map holds the
    /// deck's top, so the road takes the weather-wide film by it).
    #[test]
    fn the_road_under_a_deck_is_wet_only_under_its_rim() {
        use crate::rain_cover::slant::scene::Scene;
        use crate::rain_cover::{Surface, Under, WorldKey};
        let scene = Scene::new(0.0).with(Vec3::new(512.0, -5000.0, 200.0), Vec3::new(1024.0, 5000.0, 400.0));
        let mut cover = RainCover::default();
        cover.observe(WorldKey { space: nvf_play::phys::cells::Space::Exterior, worldspace: 7, travel: 0 }, 0);
        // The camera on the road beside the deck (game space), as rain_cover/deep.rs's test.
        let eye = Vec3::new(300.0, 0.0, 150.0);
        for _ in 0..3000 {
            if cover.sample(eye, Vec2::ZERO, |a, b| scene.cast(a, b).map(|h| (h, if h > 1.0 { Surface::Hard } else { Surface::Absorbent }))) == 0 {
                break;
            }
        }
        assert!(matches!(cover.under(640.0, 20.0), Some(Under::Gap { .. })), "{:?}", cover.under(640.0, 20.0));
        let slant = Vec2::new(0.5, 0.0);
        // Bevy (x, y up, z) = game (x, z, -y); LIFT over the road, as `wetness_at` asks.
        let inside = Vec3::new(640.0, LIFT + 1.0, -20.0);
        let rim = Vec3::new(530.0, LIFT + 1.0, -20.0);
        assert_eq!(cover.exposure(inside, slant).open, 1.0, "the plain slab: through the deck's lower body");
        assert_eq!(cover.exposure_at_level(inside, slant).open, 0.0, "the measured slab shelters it");
        assert_eq!(cover.exposure_at_level(rim, slant).open, 1.0, "blown in under the rim");
        // Straight rain: both levels sheltered under the deck, the deck's top open.
        assert_eq!(cover.exposure_at_level(rim, Vec2::ZERO).open, 0.0);
        assert_eq!(cover.exposure_at_level(Vec3::new(640.0, 401.0 + LIFT, -20.0), slant).open, 1.0);
        let mut g = RainGround { global: RainWetness { film: 1.0, water: 0.5 }, slant, ..RainGround::default() };
        assert_eq!(g.wetness_at(Vec3::new(640.0, 1.0, -20.0), &cover).film, 0.0);
        assert_eq!(g.wetness_at(Vec3::new(530.0, 1.0, -20.0), &cover).film, 1.0);
        g.slant = Vec2::ZERO;
        assert_eq!(g.wetness_at(Vec3::new(530.0, 1.0, -20.0), &cover).film, 0.0, "straight down: the deck shelters all of it");
    }

    /// A soaked map about the origin (the water at its goal under steady rain).
    fn soaked() -> RainGround {
        let mut g = RainGround::default();
        let wet = RainWetness { film: 1.0, water: 0.8 };
        g.step(Vec2::ZERO, (0.0, 0.0, 0.0), (wet, Vec2::ZERO), CELLS, |_| OPEN);
        g
    }

    /// A footstep dips the cell's water shown at once, bounded by `DIP_MOST` and by the headroom
    /// rule; the cell's own water is untouched; off the ring, or before the ring exists, nothing.
    #[test]
    fn a_footstep_dips_the_water_shown_within_its_bound() {
        let mut g = soaked();
        let foot = Vec2::new(100.0, -60.0);
        let before = g.held_at(Vec3::new(middle((2, -2)).x, 0.0, middle((2, -2)).y), Some(0.0)).0.water;
        assert!((before - 0.8).abs() < 0.01, "{before}");
        let d = g.disturb(foot, 1.0).expect("a cell there");
        assert!((d - DIP_MOST * DIP_STEP).abs() < 1e-6, "{d}");
        // The texel at the cell's middle shows the dip; its own store is as it was.
        let at = cell_of(foot.x, foot.y).unwrap();
        let mid = middle(at);
        let shown = g.held_at(Vec3::new(mid.x, 0.0, mid.y), Some(0.0)).0.water;
        assert!((shown - 0.8 * (1.0 - d)).abs() < 0.01, "{shown}");
        assert!((g.cells[slot(at)].unwrap().wet.water - 0.8).abs() < 1e-6, "the store untouched");
        // A weak step dips less; a step of no strength, none more.
        let mut h = soaked();
        assert!(h.disturb(foot, 0.3).unwrap() < d);
        let mut z = soaked();
        assert_eq!(z.disturb(foot, 0.0), Some(0.0));
        assert_eq!(z.disturb(foot, f32::NAN), Some(0.0));
        // Off the ring, and an unmoored map: none.
        assert_eq!(g.disturb(Vec2::new(SIDE as f32 * CELL * 3.0, 0.0), 1.0), None);
        assert_eq!(RainGround::default().disturb(foot, 1.0), None);
    }

    /// However many steps land at once, the dip stays under `DIP_MOST`: the water shown never
    /// falls below 1 − `DIP_MOST` of the cell's (an 8-bit step aside).
    #[test]
    fn many_steps_cannot_empty_a_puddle() {
        let mut g = soaked();
        let foot = Vec2::new(10.0, 10.0);
        for _ in 0..10_000 {
            let d = g.disturb(foot, 1.0).unwrap();
            assert!(d <= DIP_MOST, "{d}");
        }
        let mid = middle(cell_of(foot.x, foot.y).unwrap());
        let shown = g.held_at(Vec3::new(mid.x, 0.0, mid.y), Some(0.0)).0.water;
        assert!(shown >= 0.8 * (1.0 - DIP_MOST) - 1.0 / 255.0, "{shown}");
        // Steps every frame while frames pass: still bounded.
        for _ in 0..600 {
            g.step(Vec2::ZERO, (1.0, 0.0, 1.0 / 60.0), (RainWetness { film: 1.0, water: 0.8 }, Vec2::ZERO), budget(1.0 / 60.0), |_| OPEN);
            assert!(g.disturb(foot, 1.0).unwrap() <= DIP_MOST);
        }
        const { assert!(DIP_MOST > 0.0 && DIP_MOST <= 0.3 && DIP_STEP > 0.0 && DIP_STEP <= 1.0, "a dip, never a dry hole") };
    }

    /// The dip recovers as d e^(−t/DIP_SECS) on the wet clock, the same at 30, 60 and 144 frames
    /// and in one long step; the texel follows every step (a dipped cell is written again), and a
    /// recovered dip leaves the list.
    #[test]
    fn a_dip_recovers_exactly_at_any_frame_rate() {
        let foot = Vec2::new(-30.0, 75.0);
        let wet = RainWetness { film: 1.0, water: 0.8 };
        let mut seen = Vec::new();
        for fps in [30.0_f32, 60.0, 144.0] {
            let mut g = soaked();
            let d0 = g.disturb(foot, 1.0).unwrap();
            let dt = 1.0 / fps;
            for _ in 0..fps.round() as usize {
                g.step(Vec2::ZERO, (0.0, 0.0, dt), (wet, Vec2::ZERO), budget(dt), |_| OPEN);
            }
            let want = d0 * (-1.0 / DIP_SECS).exp();
            let d = g.dip_at(foot);
            assert!((d - want).abs() < 1e-4, "{fps}: {d} {want}");
            // The texel shows the recovered dip (within 8 bits), not the stamp's.
            let mid = middle(cell_of(foot.x, foot.y).unwrap());
            let cell_water = g.cells[slot(cell_of(foot.x, foot.y).unwrap())].unwrap().wet.water;
            let shown = g.held_at(Vec3::new(mid.x, 0.0, mid.y), Some(0.0)).0.water;
            assert!((shown - cell_water * (1.0 - d)).abs() < 1.5 / 255.0, "{fps}: {shown}");
            seen.push(d);
        }
        assert!((seen[0] - seen[2]).abs() < 1e-4);
        // One long step lands where the frames do; after long enough the dip is gone and listed
        // no more.
        let mut g = soaked();
        let d0 = g.disturb(foot, 1.0).unwrap();
        g.step(Vec2::ZERO, (0.0, 0.0, 0.5), (wet, Vec2::ZERO), budget(0.5), |_| OPEN);
        assert!((g.dip_at(foot) - d0 * (-0.5 / DIP_SECS).exp()).abs() < 1e-5);
        g.step(Vec2::ZERO, (0.0, 0.0, 30.0), (wet, Vec2::ZERO), budget(30.0), |_| OPEN);
        assert!(g.dipped.is_empty() && g.dip_at(foot) == 0.0);
    }

    /// The dipped list is capped; a reset, a clear or a cell given up forgets every dip.
    #[test]
    fn dips_are_capped_and_forgotten_on_a_reset() {
        let mut g = soaked();
        for k in 0..(DIPPED_MOST + 5) {
            g.disturb(Vec2::new(k as f32 * CELL - 400.0, 20.0), 1.0).unwrap();
        }
        assert_eq!(g.dipped.len(), DIPPED_MOST);
        g.reset();
        assert!(g.dipped.is_empty() && g.dip_at(Vec2::new(-400.0, 20.0)) == 0.0);
        let mut h = soaked();
        let foot = Vec2::new(10.0, 10.0);
        h.disturb(foot, 1.0).unwrap();
        // The ring moved a whole ring away: the cell is given up, its dip with it.
        h.follow(Vec2::new(SIDE as f32 * CELL * 2.0, 0.0));
        h.step(Vec2::new(SIDE as f32 * CELL * 2.0, 0.0), (0.0, 0.0, 0.016), (RainWetness::FULL, Vec2::ZERO), 1, |_| OPEN);
        assert!(h.dipped.is_empty());
        let mut c = soaked();
        c.disturb(foot, 1.0).unwrap();
        c.clear();
        assert!(c.dipped.is_empty());
    }

    /// The constants rain_wet.wesl shares with this file are checked there
    /// (`the_shader_declares_the_uniform_the_bindings_and_the_constants`); the unknown share here
    /// is the shader's.
    #[test]
    fn unknown_places_take_the_shaders_share() {
        assert_eq!(open_share(Exposure::UNKNOWN), UNKNOWN_OPEN);
        assert_eq!(open_share(Exposure::new(1.0, 0.0)), UNKNOWN_OPEN);
        assert_eq!(open_share(Exposure::new(0.0, 1.0)), 0.0);
        assert_eq!(open_share(Exposure::new(f32::NAN, f32::NAN)), UNKNOWN_OPEN);
    }
}
