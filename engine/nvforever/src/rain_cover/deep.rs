//! The cover's second surfaces (rain_cover.rs; docs/design/weather-wind.md §4 "Roofs"): what lies
//! under a known top where one place has two levels, a road under a bridge's deck, a step under a
//! balcony, a doorway under its lintel, a floor under a broken roof.
//!
//! - **Why** [design]: the grid holds the highest surface a place, so anything below it is "under
//!   it", and a slanted path is tested against a slab of [`super::SLAB`] under each top whatever the
//!   roof's real thickness: a deep deck or a lintel lets the path through, a thin awning blocks too
//!   much. The wind-aligned layer (slant.rs) measures the path near the camera; past it, while the
//!   wind turns, and for the lower receiver's own surface (its height and kind) nothing did. Far Cry
//!   6's rain occlusion is a rain-aligned static shadow map that "handles overhangs" [documented:
//!   Weick and Zhou, "Simulating Tropical Weather in Far Cry 6", GDC 2022, slide 118 / guide §42,
//!   and the wetness shadow's "gaps under balconies and rooms", slide 33 / guide §07; no code or
//!   numbers taken]. A depth pass would answer the shaders only (no synchronous readback for the
//!   CPU's actors, ground and sound), so this NVForever adaptation measures the second surface with
//!   the same physics rays, only where a place is ambiguous [design].
//! - **A column** is one sub-square ([`super::FINE`] units) under a known top. Two rays straight
//!   up and down: up from a seed height below the top to the top (its first hit is the underside
//!   of what stands over the seed), then down from just under that underside (its first hit is the
//!   lower floor). A clear height of [`GAP`] or more between them is a second level
//!   ([`Under::Gap`]: the slab over it runs from the underside to the top, the floor below receives
//!   rain only along the slant). Anything else is [`Under::Solid`]: the up ray began inside
//!   something (a wall, a building, the ground), found nothing, or the clear height is less than
//!   [`GAP`] (a table, a low pipe); the column is then solid down from its top.
//! - **Which columns** (the ambiguity flags): a sub-square whose top stands [`GAP`] + [`LIFT`] or more
//!   over the lowest known top about it (its square's eight neighbours and its own sub-squares),
//!   seeded [`LIFT`] over that lowest top; the four neighbours of a column found to have a gap whose
//!   tops stand as high over its floor (the space under a deck is followed in from its rim), seeded
//!   over that floor; the camera's own column when the camera is [`GAP`] under its top; and places
//!   a consumer asked about ([`Depths::ask`], [`super::RainCover::exposure_at_level`]: a point
//!   [`GAP`] under its top whose column is not held), at most [`ASKS`] a frame. Only within
//!   [`DEEP_REACH`] squares of the camera, at most [`DEEP_CAP`] columns at once.
//! - **Rays**: at most [`DEEP_RAYS`] a frame, out of the grid's [`super::RAYS_PER_FRAME`] (taken
//!   after the layer's share, before the grid's); columns never measured nearest the camera first,
//!   then those due again every [`super::REFRESH_SECS`], oldest first.
//! - **Stale data**: a column is kept only while the grid's top over it is the one it was measured
//!   under (within [`MARGIN`]) and it lies within reach: a door, a script change, streamed collision
//!   or the ring moving on drops it in the same frame (`Depths::refresh`, after the grid's rays); a
//!   world change forgets every column with the grid's ([`Depths::forget`]).
//! - **On the GPU**: the texture's rows from [`super::DEEP_ROW`], one texel a sub-square at the
//!   grid's own texel place ([`Depths::texels_into`]): x the underside ([`NO_TOP`]: solid), y the lower
//!   floor ([`NO_TOP`]: none), z the top it was measured under (the shaders take it only where the grid
//!   texel's top is that one), w 1 + the floor's surface class; all 0 where nothing is measured.
//!   Read by rain_cover.wesl `nvf_rain_deep` and the `_level` functions.
//! - **Limits** [design]: two levels a place (a third storey is taken as part of the second's slab);
//!   static collision only (as the grid); the lowest top about a column seeds its up ray, so a lower
//!   level more than [`DEEP_DROP`] under that seed is not found; the terrain seen from under it (a
//!   cliff's foot) reads as solid, as no floor is found under it.
//!
//! Cost [counted, not measured]: a frame's flags walk at most (2 x [`DEEP_REACH`] + 1)² squares with
//! eight neighbours and sixteen sub-squares each (4,056 reads), the held columns once (at most
//! [`DEEP_CAP`]), and cast at most [`DEEP_RAYS`] rays. Memory: an index of [`super::SQUARES`] x
//! [`super::SUBS`] slots (18 KB) and at most [`DEEP_CAP`] columns (about 40 KB); 147 KB of texels
//! written in a frame the columns' answers changed.

use super::{slot, square_of, CoverGrid, Surface, FINE, FINE_SIDE, INSIDE, MARGIN, NO_TOP, REFRESH_SECS, SQUARES, SUB, SUBS};
use bevy::prelude::*;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// The least clear height between a lower floor and the underside over it for the two to be two
/// levels, units [design: about a metre; below it the space (a table, a low pipe, a crawlway)
/// counts as solid].
pub const GAP: f32 = 72.0;
/// How far over the lowest top about a column (or over a found floor) its up ray starts, units
/// [design: over a kerb or a step, under any ceiling].
pub const LIFT: f32 = 16.0;
/// How far under the up ray's start the down ray looks for the floor, units [design: two storeys'
/// stairs; a void deeper than that is not a floor].
pub const DEEP_DROP: f32 = 256.0;
/// The thinnest slab a measured underside makes for a slanted path, units [design: as thick as a
/// fine path step's height at a 45° lean, so no step crosses a thin roof unseen].
pub const THIN: f32 = 32.0;
/// Columns are flagged only this many squares (each way) from the camera's [design: the splashes',
/// the near streaks' and the actors' reach; past it the grid's slab stands].
pub const DEEP_REACH: i32 = 6;
/// Rays a frame for the columns at most [design: two columns a frame, 120 a second at 60 frames].
pub const DEEP_RAYS: usize = 4;
/// Columns held at once at most [design: under a deck 512 units wide across the whole reach].
pub const DEEP_CAP: usize = 1024;
/// Places consumers may ask about a frame [design].
pub const ASKS: usize = 16;
const NONE: u16 = u16::MAX;
const SLOTS: usize = SQUARES * SUBS;
const _: () = assert!(DEEP_CAP < NONE as usize, "a column's index fits its slot");

/// What lies under a column's top (module notes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Under {
    /// Solid from the top down, as far as rain is concerned.
    Solid,
    /// A second level: the slab over it runs from `under` up to the top (game z), the floor at
    /// `floor` (game z) is made of `surface`, and between them is [`GAP`] or more of air.
    Gap { under: f32, floor: f32, surface: Surface },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Column {
    /// Its sub-square on the world's lattice of [`FINE`] steps (game x, y).
    fine: (i32, i32),
    /// The grid's top it stands under (game z): another top voids it.
    top: f32,
    /// Where its up ray starts (game z).
    seed: f32,
    /// What was found; `None`: not measured yet.
    found: Option<Under>,
    /// Seconds since it was measured; infinite: never.
    since: f32,
}

/// The sub-square holding game (x, y), in [`FINE`] steps; `None` for a value not finite or out of
/// range.
pub(crate) fn fine_of(x: f32, y: f32) -> Option<(i32, i32)> {
    let (a, b) = ((x / FINE).floor(), (y / FINE).floor());
    let range = -1.0e9..1.0e9;
    (range.contains(&a) && range.contains(&b)).then_some((a as i32, b as i32))
}

fn square_at(fine: (i32, i32)) -> (i32, i32) {
    (fine.0.div_euclid(SUB), fine.1.div_euclid(SUB))
}

fn sub_k(fine: (i32, i32)) -> usize {
    (fine.1.rem_euclid(SUB) * SUB + fine.0.rem_euclid(SUB)) as usize
}

fn index(fine: (i32, i32)) -> usize {
    slot(square_at(fine)) * SUBS + sub_k(fine)
}

fn fine_centre(fine: (i32, i32)) -> Vec2 {
    Vec2::new((fine.0 as f32 + 0.5) * FINE, (fine.1 as f32 + 0.5) * FINE)
}

/// The grid's top over a sub-square (`CoverGrid::top` there).
fn top_at(grid: &CoverGrid, fine: (i32, i32)) -> Option<f32> {
    grid.square(square_at(fine))?.top(sub_k(fine))
}

fn reach(at: (i32, i32), centre: (i32, i32)) -> i32 {
    (at.0 - centre.0).abs().max((at.1 - centre.1).abs())
}

/// Places asked about this frame, from systems that hold the cover shared (`&RainCover`): a fixed
/// table filled without a lock, emptied by the frame's own update (module notes).
pub struct Asks {
    places: [AtomicU64; ASKS],
    heights: [AtomicU32; ASKS],
    used: AtomicUsize,
}

impl Default for Asks {
    fn default() -> Self {
        Asks { places: std::array::from_fn(|_| AtomicU64::new(0)), heights: std::array::from_fn(|_| AtomicU32::new(0)), used: AtomicUsize::new(0) }
    }
}

/// A frame's asks are its own: a copy starts with none.
impl Clone for Asks {
    fn clone(&self) -> Self {
        Asks::default()
    }
}

impl std::fmt::Debug for Asks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asks").field("used", &self.used.load(Ordering::Relaxed).min(ASKS)).finish()
    }
}

impl Asks {
    fn push(&self, fine: (i32, i32), z: f32) {
        if self.used.load(Ordering::Relaxed) >= ASKS {
            return;
        }
        let n = self.used.fetch_add(1, Ordering::Relaxed);
        if n < ASKS {
            self.places[n].store((u64::from(fine.0 as u32) << 32) | u64::from(fine.1 as u32), Ordering::Relaxed);
            self.heights[n].store(z.to_bits(), Ordering::Relaxed);
        }
    }

    /// The asks held, and the table emptied.
    #[allow(clippy::type_complexity)]
    fn take(&mut self) -> ([((i32, i32), f32); ASKS], usize) {
        let n = (*self.used.get_mut()).min(ASKS);
        *self.used.get_mut() = 0;
        let mut out = [((0, 0), 0.0); ASKS];
        for (k, o) in out.iter_mut().enumerate().take(n) {
            let p = *self.places[k].get_mut();
            *o = ((((p >> 32) as u32) as i32, (p as u32) as i32), f32::from_bits(*self.heights[k].get_mut()));
        }
        (out, n)
    }

    fn clear(&mut self) {
        *self.used.get_mut() = 0;
    }
}

/// The columns (module notes).
#[derive(Clone, Debug)]
pub struct Depths {
    /// A ring slot's sub-square to its column in `cols`, or [`NONE`].
    index: Vec<u16>,
    cols: Vec<Column>,
    generation: u64,
    /// The columns to measure this frame: (rank, key, column).
    order: Vec<(u8, f32, u16)>,
    picked: Vec<u16>,
    asks: Asks,
}

impl Default for Depths {
    fn default() -> Self {
        Depths { index: vec![NONE; SLOTS], cols: Vec::with_capacity(DEEP_CAP), generation: 0, order: Vec::new(), picked: Vec::new(), asks: Asks::default() }
    }
}

impl Depths {
    /// Bumped whenever [`Depths::texels_into`] may differ.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The columns held now (flagged or measured).
    #[cfg(test)]
    pub fn live(&self) -> usize {
        self.cols.len()
    }

    /// The columns measured now.
    #[cfg(test)]
    pub fn answered(&self) -> usize {
        self.cols.iter().filter(|c| c.found.is_some()).count()
    }

    fn find(&self, fine: (i32, i32)) -> Option<&Column> {
        let i = self.index[index(fine)];
        if i == NONE {
            return None;
        }
        self.cols.get(usize::from(i)).filter(|c| c.fine == fine)
    }

    /// What lies under the grid's top over game (x, y), measured under that same top; `None` where
    /// nothing is (then the grid's slab of [`super::SLAB`] stands).
    pub fn under(&self, grid: &CoverGrid, x: f32, y: f32) -> Option<Under> {
        let fine = fine_of(x, y)?;
        let c = self.find(fine)?;
        let top = top_at(grid, fine)?;
        if (top - c.top).abs() > MARGIN {
            return None;
        }
        c.found
    }

    /// A consumer wants to know about game place (x, y) at height `z` (game z): its column is
    /// flagged at the next frame's update, seeded at `z` (module notes). Nothing when the column is
    /// held already or this frame's [`ASKS`] are used.
    pub fn ask(&self, x: f32, y: f32, z: f32) {
        if let Some(fine) = fine_of(x, y) {
            if z.is_finite() && self.find(fine).is_none() {
                self.asks.push(fine, z + MARGIN);
            }
        }
    }

    fn remove(&mut self, n: usize) {
        let gone = self.cols.swap_remove(n);
        self.index[index(gone.fine)] = NONE;
        if gone.found.is_some() {
            self.generation += 1;
        }
        if let Some(moved) = self.cols.get(n) {
            self.index[index(moved.fine)] = n as u16;
        }
    }

    /// Hold a column for sub-square `fine`, its up ray from `seed`: only within reach of the
    /// camera's square `centre`, under a known top at least [`GAP`] over the seed, not held yet, and
    /// while fewer than [`DEEP_CAP`] are held.
    fn flag(&mut self, grid: &CoverGrid, fine: (i32, i32), seed: f32, centre: (i32, i32)) {
        if self.cols.len() >= DEEP_CAP || !seed.is_finite() || reach(square_at(fine), centre) > DEEP_REACH {
            return;
        }
        let Some(top) = top_at(grid, fine) else { return };
        let i = index(fine);
        if self.index[i] != NONE || seed > top - GAP {
            return;
        }
        self.index[i] = self.cols.len() as u16;
        self.cols.push(Column { fine, top, seed, found: None, since: f32::INFINITY });
    }

    /// After the grid's rays, about game `eye`: drop the columns whose top changed or that left the
    /// reach, then flag the asked places, the camera's column and the grid's ambiguous sub-squares.
    pub fn refresh(&mut self, grid: &CoverGrid, eye: Vec3) {
        let (Some(centre), true) = (square_of(eye.x, eye.y), eye.is_finite()) else { return };
        let mut n = 0;
        while n < self.cols.len() {
            let c = self.cols[n];
            if reach(square_at(c.fine), centre) <= DEEP_REACH + 1 && top_at(grid, c.fine).is_some_and(|t| (t - c.top).abs() <= MARGIN) {
                n += 1;
            } else {
                self.remove(n);
            }
        }
        let (asks, count) = self.asks.take();
        for &(fine, z) in &asks[..count] {
            self.flag(grid, fine, z, centre);
        }
        if let Some(fine) = fine_of(eye.x, eye.y) {
            self.flag(grid, fine, eye.z, centre);
        }
        for dy in -DEEP_REACH..=DEEP_REACH {
            for dx in -DEEP_REACH..=DEEP_REACH {
                let at = (centre.0 + dx, centre.1 + dy);
                let Some(s) = grid.square(at).filter(|s| s.height.is_some()) else { continue };
                let mut low = f32::INFINITY;
                for (nx, ny) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                    if let Some(h) = grid.square((at.0 + nx, at.1 + ny)).and_then(|n| n.height) {
                        low = low.min(h);
                    }
                }
                for k in 0..SUBS {
                    if let Some(t) = s.top(k) {
                        low = low.min(t);
                    }
                }
                if !low.is_finite() {
                    continue;
                }
                for k in 0..SUBS {
                    if s.top(k).is_some_and(|t| t >= low + GAP + LIFT) {
                        let fine = (at.0 * SUB + (k % SUB as usize) as i32, at.1 * SUB + (k / SUB as usize) as i32);
                        self.flag(grid, fine, low + LIFT, centre);
                    }
                }
            }
        }
    }

    /// Measure at most `budget` rays' worth of columns about game `eye` (two rays a column at most)
    /// with `cast` (a segment's start and end, game space, to its first hit's height and kind; the
    /// cover's own, as the grid's); the rays cast.
    pub fn sample(&mut self, grid: &CoverGrid, eye: Vec3, budget: usize, mut cast: impl FnMut(Vec3, Vec3) -> Option<(f32, Surface)>) -> usize {
        if budget < 2 || self.cols.is_empty() || !eye.is_finite() {
            return 0;
        }
        let Some(centre) = square_of(eye.x, eye.y) else { return 0 };
        let here = eye.truncate();
        self.order.clear();
        for (n, c) in self.cols.iter().enumerate() {
            if c.since.is_infinite() {
                self.order.push((0, fine_centre(c.fine).distance_squared(here), n as u16));
            } else if c.since >= REFRESH_SECS {
                self.order.push((1, -c.since, n as u16));
            }
        }
        let columns = budget / 2;
        let rank = |a: &(u8, f32, u16), b: &(u8, f32, u16)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2));
        if self.order.len() > columns {
            self.order.select_nth_unstable_by(columns - 1, rank);
        }
        self.order.truncate(columns);
        self.order.sort_unstable_by(rank);
        let mut picked = std::mem::take(&mut self.picked);
        picked.clear();
        picked.extend(self.order.iter().map(|o| o.2));
        let mut rays = 0;
        // Flags made here only push columns: the picked indices stay put.
        for &n in &picked {
            let n = usize::from(n);
            let c = self.cols[n];
            let p = fine_centre(c.fine);
            rays += 1;
            let up = cast(p.extend(c.seed), p.extend(c.top + MARGIN)).map(|f| f.0).filter(|h| h.is_finite());
            let found = match up {
                Some(under) if under > c.seed + INSIDE => {
                    rays += 1;
                    match cast(p.extend(under - 2.0 * INSIDE), p.extend(c.seed - DEEP_DROP)).filter(|f| f.0.is_finite()) {
                        Some((floor, surface)) if under - floor >= GAP => Under::Gap { under: under.min(c.top), floor, surface },
                        _ => Under::Solid,
                    }
                }
                _ => Under::Solid,
            };
            if c.found != Some(found) {
                self.generation += 1;
            }
            self.cols[n].found = Some(found);
            self.cols[n].since = 0.0;
            if let Under::Gap { floor, .. } = found {
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let next = (c.fine.0 + dx, c.fine.1 + dy);
                    if top_at(grid, next).is_some_and(|t| t >= floor + GAP + LIFT) {
                        self.flag(grid, next, floor + LIFT, centre);
                    }
                }
            }
        }
        self.picked = picked;
        rays
    }

    /// `dt` seconds on.
    pub fn age(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 {
            for c in &mut self.cols {
                c.since += dt;
            }
        }
    }

    /// Every measured column due at once, its answer kept until then (streamed collision).
    pub fn stale(&mut self) {
        for c in self.cols.iter_mut().filter(|c| c.since.is_finite()) {
            c.since = c.since.max(REFRESH_SECS);
        }
    }

    /// Every column and ask gone (a world change, Advanced weather off); nothing written when
    /// nothing was held.
    pub fn forget(&mut self) {
        self.asks.clear();
        if self.cols.is_empty() {
            return;
        }
        if self.cols.iter().any(|c| c.found.is_some()) {
            self.generation += 1;
        }
        for c in &self.cols {
            self.index[index(c.fine)] = NONE;
        }
        self.cols.clear();
    }

    /// The columns' rows of the cover texture ([`FINE_SIDE`] x [`FINE_SIDE`], row by row, each
    /// measured column at its sub-square's grid texel place): the underside, the floor, the top it
    /// was measured under, 1 + the floor's class; a solid column [`NO_TOP`], [`NO_TOP`], its top, 1;
    /// all 0 elsewhere.
    #[cfg(test)]
    pub fn texels(&self) -> Vec<[f32; 4]> {
        let mut out = Vec::new();
        self.texels_into(&mut out);
        out
    }

    /// [`Self::texels`] written into `out`, its storage kept (the upload's staging).
    pub fn texels_into(&self, out: &mut Vec<[f32; 4]>) {
        let side = FINE_SIDE as usize;
        out.clear();
        out.resize(side * side, [0.0; 4]);
        for c in &self.cols {
            let Some(found) = c.found else { continue };
            let (fx, fy) = (c.fine.0.rem_euclid(FINE_SIDE) as usize, c.fine.1.rem_euclid(FINE_SIDE) as usize);
            out[fy * side + fx] = match found {
                Under::Solid => [NO_TOP, NO_TOP, c.top, 1.0],
                Under::Gap { under, floor, surface } => [under, floor, c.top, (1 + surface.code()) as f32],
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::slant::scene::Scene;
    use super::super::RAYS_PER_FRAME;
    use super::*;

    fn kind(h: f32) -> Surface {
        if h > 1.0 {
            Surface::Hard
        } else {
            Surface::Absorbent
        }
    }

    /// The grid filled from `scene` about `eye`, then the columns measured until nothing is due;
    /// every frame within [`DEEP_RAYS`]. The columns' rays.
    fn settle(grid: &mut CoverGrid, deep: &mut Depths, scene: &Scene, eye: Vec3) -> usize {
        for _ in 0..SQUARES * 3 {
            if grid.sample(eye.truncate(), RAYS_PER_FRAME, |p| scene.top(p)) == 0 {
                break;
            }
        }
        let mut rays = 0;
        for _ in 0..4000 {
            deep.refresh(grid, eye);
            assert!(deep.live() <= DEEP_CAP);
            let n = deep.sample(grid, eye, DEEP_RAYS, |a, b| scene.cast(a, b).map(|h| (h, kind(h))));
            assert!(n <= DEEP_RAYS, "{n}");
            rays += n;
            if n == 0 {
                break;
            }
        }
        rays
    }

    fn bridge() -> Scene {
        Scene::new(0.0).with(Vec3::new(512.0, -5000.0, 200.0), Vec3::new(1024.0, 5000.0, 400.0))
    }

    /// Under a bridge's deck: the underside and the road found under the whole deck within reach
    /// (in from the rims), the road beside it never asked about, every column measured.
    #[test]
    fn the_road_under_a_bridge_is_found() {
        let (mut grid, mut deep) = (CoverGrid::default(), Depths::default());
        let rays = settle(&mut grid, &mut deep, &bridge(), Vec3::new(300.0, 0.0, 150.0));
        let gap = Some(Under::Gap { under: 200.0, floor: 0.0, surface: Surface::Absorbent });
        for (x, y) in [(520.0, 10.0), (768.0, 20.0), (1000.0, -300.0), (700.0, 700.0)] {
            assert_eq!(deep.under(&grid, x, y), gap, "{x} {y}");
        }
        assert_eq!(deep.under(&grid, 300.0, 20.0), None, "the open road");
        assert_eq!(deep.under(&grid, 1200.0, 20.0), None);
        assert_eq!(deep.answered(), deep.live());
        assert!(deep.live() <= DEEP_CAP && rays <= 2 * deep.live(), "{} {rays}", deep.live());
        // Nothing due: no ray; the texels hold the gap at the grid texel's place.
        assert_eq!(deep.sample(&grid, Vec3::new(300.0, 0.0, 150.0), DEEP_RAYS, |_, _| Some((0.0, Surface::Hard))), 0);
        let t = deep.texels();
        let (fx, fy) = ((768.0f32 / FINE).floor() as usize % FINE_SIDE as usize, (20.0f32 / FINE).floor() as usize);
        assert_eq!(t[fy * FINE_SIDE as usize + fx], [200.0, 0.0, 400.0, (1 + Surface::Absorbent.code()) as f32]);
    }

    /// A block solid to the ground, an overhang too low to stand under, and one high enough.
    #[test]
    fn solid_low_and_high_overhangs() {
        let scene = Scene::new(0.0)
            .with(Vec3::new(0.0, 0.0, 0.0), Vec3::new(128.0, 128.0, 300.0))
            .with(Vec3::new(256.0, 0.0, 50.0), Vec3::new(384.0, 128.0, 300.0))
            .with(Vec3::new(512.0, 0.0, 150.0), Vec3::new(640.0, 128.0, 300.0));
        let (mut grid, mut deep) = (CoverGrid::default(), Depths::default());
        settle(&mut grid, &mut deep, &scene, Vec3::new(300.0, -200.0, 100.0));
        assert_eq!(deep.under(&grid, 64.0, 64.0), Some(Under::Solid), "the up ray began inside");
        assert_eq!(deep.under(&grid, 320.0, 64.0), Some(Under::Solid), "50 clear: under GAP");
        assert_eq!(deep.under(&grid, 576.0, 64.0), Some(Under::Gap { under: 150.0, floor: 0.0, surface: Surface::Absorbent }));
        let t = deep.texels();
        let at = |x: f32, y: f32| t[(y / FINE).floor() as usize * FINE_SIDE as usize + (x / FINE).floor() as usize];
        assert_eq!(at(64.0, 64.0), [NO_TOP, NO_TOP, 300.0, 1.0]);
        assert_eq!(at(200.0, 64.0), [0.0; 4], "open ground: none");
    }

    /// A deck wider than the reach: the columns under it stop at the cap, every frame within the
    /// rays; flat ground flags nothing and casts nothing.
    #[test]
    fn the_flags_and_the_rays_are_bounded() {
        let scene = Scene::new(0.0).with(Vec3::new(-5000.0, -5000.0, 200.0), Vec3::new(5000.0, 5000.0, 400.0));
        let (mut grid, mut deep) = (CoverGrid::default(), Depths::default());
        // The camera under it: its own column, then the space followed in all ways.
        settle(&mut grid, &mut deep, &scene, Vec3::new(10.0, 10.0, 150.0));
        assert_eq!(deep.live(), DEEP_CAP, "held up to the cap, never more");
        assert_eq!(deep.under(&grid, 10.0, 10.0), Some(Under::Gap { under: 200.0, floor: 0.0, surface: Surface::Absorbent }));
        let (mut grid, mut deep) = (CoverGrid::default(), Depths::default());
        assert_eq!(settle(&mut grid, &mut deep, &Scene::new(0.0), Vec3::new(10.0, 10.0, 150.0)), 0);
        assert_eq!((deep.live(), deep.generation()), (0, 0));
    }

    /// A consumer's ask under a deck no edge and no camera flags; the asks a frame are capped.
    #[test]
    fn an_ask_flags_its_column() {
        let scene = Scene::new(0.0).with(Vec3::new(-5000.0, -5000.0, 200.0), Vec3::new(5000.0, 5000.0, 400.0));
        let (mut grid, mut deep) = (CoverGrid::default(), Depths::default());
        let eye = Vec3::new(10.0, 10.0, 450.0);
        settle(&mut grid, &mut deep, &scene, eye);
        assert_eq!(deep.live(), 0, "on the deck: nothing ambiguous");
        for k in 0..40 {
            deep.ask(100.0 + k as f32 * FINE, 20.0, 1.0);
        }
        deep.refresh(&grid, eye);
        assert_eq!(deep.live(), ASKS, "a frame's asks are capped");
        let mut deep = Depths::default();
        deep.ask(100.0, 20.0, 1.0);
        deep.ask(100.0, 20.0, 450.0);
        settle(&mut grid, &mut deep, &scene, eye);
        assert_eq!(deep.under(&grid, 100.0, 20.0), Some(Under::Gap { under: 200.0, floor: 0.0, surface: Surface::Absorbent }));
        assert!(deep.live() > 1, "followed under the deck from the asked column");
    }

    /// A changed top (the deck gone) drops its columns at the next refresh, written once; the ring
    /// moving away drops the rest; a world change forgets all, and forgetting nothing writes nothing.
    #[test]
    fn stale_columns_are_dropped() {
        let (mut grid, mut deep) = (CoverGrid::default(), Depths::default());
        let eye = Vec3::new(300.0, 0.0, 150.0);
        settle(&mut grid, &mut deep, &bridge(), eye);
        let at = square_of(768.0, 20.0).unwrap();
        let before = deep.generation();
        grid.put(slot(at), Some((0.0, Surface::Hard)));
        deep.refresh(&grid, eye);
        assert_eq!(deep.under(&grid, 768.0, 20.0), None);
        assert!(deep.generation() > before);
        assert!(deep.texels()[(20.0f32 / FINE) as usize * FINE_SIDE as usize + (768.0f32 / FINE) as usize] == [0.0; 4]);
        assert!(deep.live() > 0);
        let far = Vec3::new(-40_000.0, 9000.0, 150.0);
        grid.follow(far.truncate());
        deep.refresh(&grid, far);
        assert_eq!(deep.live(), 0, "left behind");
        settle(&mut grid, &mut deep, &bridge(), eye);
        // Streamed collision: every column due again, its answer kept.
        deep.stale();
        assert!(deep.sample(&grid, eye, DEEP_RAYS, |a, b| bridge().cast(a, b).map(|h| (h, kind(h)))) > 0);
        assert!(deep.answered() == deep.live());
        let before = deep.generation();
        deep.forget();
        assert_eq!((deep.live(), deep.texels().iter().all(|t| t[3] == 0.0)), (0, true));
        assert_eq!(deep.generation(), before + 1);
        deep.forget();
        assert_eq!(deep.generation(), before + 1, "nothing held: nothing written");
    }

    /// Columns due again every REFRESH_SECS, not before.
    #[test]
    fn columns_are_measured_again_when_due() {
        let (mut grid, mut deep) = (CoverGrid::default(), Depths::default());
        let eye = Vec3::new(300.0, 0.0, 150.0);
        settle(&mut grid, &mut deep, &bridge(), eye);
        let cast = |a: Vec3, b: Vec3| bridge().cast(a, b).map(|h| (h, kind(h)));
        deep.age(REFRESH_SECS * 0.5);
        assert_eq!(deep.sample(&grid, eye, DEEP_RAYS, cast), 0);
        deep.age(REFRESH_SECS * 0.5);
        assert_eq!(deep.sample(&grid, eye, DEEP_RAYS, cast), DEEP_RAYS, "two columns, two rays each");
        assert_eq!(deep.sample(&grid, eye, 1, cast), 0, "a column needs two rays' room");
    }
}
