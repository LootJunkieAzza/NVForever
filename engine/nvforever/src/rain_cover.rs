//! Where the weather's drops cannot fall: the highest solid surface around the camera, so
//! that drops below it are not drawn and no splash lands under it (docs/design/weather-wind.md
//! §4, "Roofs").
//!
//! - **The grid.** [`SIDE`] x [`SIDE`] squares of [`SQUARE`] units, fixed in the world and
//!   kept about the camera as a ring (a square's slot is its index modulo [`SIDE`] both
//!   ways), so moving on gives up the squares left behind and takes the new ones as not
//!   known, without moving the rest. Game space: x, y across, z up.
//! - **A sample** is one ray straight down, from [`RAY_RISE`] above the camera, against the
//!   static collision buildings and terrain use: no actors, no loose bodies, nothing the
//!   camera and sight pass through, no invisible walls (`fnv_phys::layers::melee_ignores`).
//!   Its first hit is the surface there. Each square has one through its centre.
//! - **Edges** [design]: a known square whose height differs from a known neighbour's (any of
//!   eight) by more than [`EDGE_STEP`] is an edge: a roof's or a bridge's rim, a wall, a lamp
//!   post. Within [`REFINE_REACH`] squares of the camera an edge square is sampled again
//!   through each of its [`SUB`] x [`SUB`] sub-squares ([`FINE`] units), and those heights
//!   stand for it ([`CoverGrid::top`]), so a roof's rim is right to half a sub-square
//!   (16 units) instead of half a square (64), and a lamp post roofs [`FINE`]² instead of a
//!   whole square. Any other square within that reach has [`PROBES`] sampled after the rest:
//!   an awning or a deck that runs between the centres makes it an edge too. The rays go where
//!   the roofs are [Remember Me's and Far Cry 6's rain occlusion maps hold the occluders at
//!   finer steps than the effects they gate; here the grid stays coarse where nothing is in
//!   the way (docs/design/weather-wind.md §4)].
//! - **Known or not.** A square is known once a ray hit something there. Not known: never
//!   sampled, no hit, a cell not loaded yet, a ray that began inside something. Drops over
//!   a square not known draw as before; over a known one they go below its surface (less
//!   [`MARGIN`]). Under a roof or a bridge it is dry, and no streak runs through the
//!   ground; a camera under a roof still sees the rain over the open squares beyond. A
//!   sub-square whose ray found nothing takes its square's height.
//! - **Rays a frame**: at most [`RAYS_PER_FRAME`], in this order: squares never sampled
//!   nearest the camera first; edge sub-squares never sampled, then probes, nearest first; squares
//!   due again, oldest first (known ones every [`REFRESH_SECS`]: doors, script changes; the others
//!   every [`RETRY_SECS`]); edge sub-squares and probes due again (every [`REFRESH_SECS`]). A square
//!   whose height changed by more than [`MARGIN`] forgets its sub-squares. Only while the
//!   weather's precipitation falls outdoors, or with Advanced weather while any rain or snow
//!   falls or the ground is wet from it (rain_wet.rs).
//! - **On the GPU** (rain_cover_gpu.rs, rain_cover.wesl): one texel a sub-square
//!   ([`CoverGrid::fine_texels`]), the true surface height (no margin), the square's place
//!   (the shaders check the slot holds the place's own square) and 1, or all 0 where not known;
//!   an extra row holds the highest known top. Written only when the grid changed
//!   ([`CoverGrid::generation`]). Wind-slanted rain is tested along the drop's path upwind
//!   there (`nvf_rain_open`): a drop under an eave is wetted from the side, one whose path
//!   crosses a roof's slab ([`SLAB`] under its top) is not.
//! - **A world change** (a travel, another worldspace or interior) forgets every square;
//!   collision streamed in (`PhysState::refs_built` grew) makes every known square due
//!   again but keeps its height until the new sample.
//! - **Never waits for physics**: no physics state, or its step still running off the
//!   frame's chain (`DeferredWorld::pending`), and no ray is cast that frame.
//! - **Limits** [design]: one height a place, so the space between a bridge's deck and the
//!   road is only known to be under something; a slab of [`SLAB`] stands for every roof's
//!   thickness, so a path that passes more than that below a roof's top (under a deep deck, or
//!   low through a wall thinner than a sub-square) counts as open. A camera on a bridge sees
//!   the rain fall past the deck where the deck's squares end; under it the deck's squares
//!   are dry. Squares beyond [`REFINE_REACH`] keep one sample.
//!
//! Cost a frame: a pass over the [`SQUARES`] slots and their sub-squares to pick the rays
//! (with the edge test, eight neighbours a square), and at most [`RAYS_PER_FRAME`] vertical
//! rays; each weather drop looks up its sub-square (a division and a compare). Nothing
//! measured yet.

use crate::world::bevy_to_game;
use bevy::prelude::*;
use nvf_play::phys::cells::Space;
use nvf_play::phys::PhysState;

/// A square's side, units [design: about two metres, under most roofs' width].
pub const SQUARE: f32 = 128.0;
/// Squares along each side of the grid [design: 3,072 units across, beyond the weather's
/// drops about the camera].
pub const SIDE: i32 = 24;
/// The grid's squares.
pub const SQUARES: usize = (SIDE * SIDE) as usize;
/// Sub-squares along each side of an edge square, their count and their side (units)
/// [design: 32 units, half a metre].
pub const SUB: i32 = 4;
pub const SUBS: usize = (SUB * SUB) as usize;
pub const FINE: f32 = SQUARE / SUB as f32;
/// Texels along each side of the GPU texture's grid ([`CoverGrid::fine_texels`]); one more row
/// holds the summary.
pub const FINE_SIDE: i32 = SIDE * SUB;
pub const TEXTURE_WIDTH: u32 = FINE_SIDE as u32;
pub const TEXTURE_HEIGHT: u32 = FINE_SIDE as u32 + 1;
/// Rays cast a frame at most [design: the whole grid's squares in about 0.4 s at 60 frames,
/// then its edges].
pub const RAYS_PER_FRAME: usize = 24;
/// Two neighbours' heights further apart than this make both edges (units) [design: about a
/// storey's ceiling over a person's head; a 37° slope between centres stays flat].
pub const EDGE_STEP: f32 = 96.0;
/// Edge squares are refined only this many squares (each way) from the camera's [design:
/// beyond the near rain's box and the splashes' reach].
pub const REFINE_REACH: i32 = 10;
/// How far above the camera a ray starts, and how far below the camera it reaches, units
/// [design: above the roofs of the tallest buildings near a camera, down to a canyon's floor].
pub const RAY_RISE: f32 = 6000.0;
pub const RAY_DROP: f32 = 6000.0;
/// A hit nearer the ray's start than this means the ray began inside something: not known.
const INSIDE: f32 = 1.0;
/// Seconds before a known square is sampled again, and one not known [design].
pub const REFRESH_SECS: f32 = 10.0;
pub const RETRY_SECS: f32 = 1.0;
/// How far below a known surface a drop may go before it is hidden, units [design: a drop
/// meets the ground, not a hair above it].
pub const MARGIN: f32 = 8.0;
/// How thick a known surface is taken to be for a slanted drop's path (units) [design: a
/// roof's or a deck's thickness; rain_cover.wesl `NVF_RAIN_SLAB`, which the shaders use].
#[cfg_attr(not(test), allow(dead_code))]
pub const SLAB: f32 = 64.0;
/// What [`CoverGrid::fine_texels`]' summary and `nvf_rain_top` give where nothing is known.
pub const NO_TOP: f32 = -1.0e30;
/// The sub-squares sampled in a square that is no edge, for what stands between the centres (an
/// awning, a narrow deck) [design: one in each row and each column, so a strip along either axis as
/// wide as a sub-square meets one].
const PROBES: [usize; 4] = [2, 4, 11, 13];
/// A sub-square's index meaning the square's own centre.
const CENTRE: u8 = u8::MAX;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Square {
    /// Its place on the world's lattice of squares.
    at: (i32, i32),
    /// Its surface's height at its centre; `None`: not known.
    height: Option<f32>,
    /// Seconds since it was sampled; infinite: never.
    since: f32,
    /// Its height differs from a known neighbour's, or from one of its own sub-squares', by more
    /// than [`EDGE_STEP`].
    edge: bool,
    /// Its sub-squares' heights (x fastest), and the seconds since each was sampled (infinite:
    /// never).
    subs: [Option<f32>; SUBS],
    sub_since: [f32; SUBS],
}

impl Square {
    fn new(at: (i32, i32)) -> Self {
        Square { at, height: None, since: f32::INFINITY, edge: false, subs: [None; SUBS], sub_since: [f32::INFINITY; SUBS] }
    }

    /// The height sub-square `k` stands at: its own where the square is an edge and it is
    /// known, else the square's.
    fn top(&self, k: usize) -> Option<f32> {
        let h = self.height?;
        Some(if self.edge { self.subs[k].unwrap_or(h) } else { h })
    }
}

/// The ring of squares about the camera (module notes).
#[derive(Clone, Debug)]
pub struct CoverGrid {
    squares: Vec<Option<Square>>,
    /// The square the camera was in when the ring was last moved.
    centre: Option<(i32, i32)>,
    /// The samples to take this frame ([`CoverGrid::plan`]): (rank, key, slot, sub-square or
    /// [`CENTRE`]).
    order: Vec<(u8, f32, usize, u8)>,
    /// Bumped whenever what the texels show changes.
    generation: u64,
}

impl Default for CoverGrid {
    fn default() -> Self {
        CoverGrid { squares: vec![None; SQUARES], centre: None, order: Vec::new(), generation: 0 }
    }
}

/// The square holding (x, y); `None` for a value not finite or out of range.
fn square_of(x: f32, y: f32) -> Option<(i32, i32)> {
    let (a, b) = ((x / SQUARE).floor(), (y / SQUARE).floor());
    let range = -1.0e9..1.0e9;
    (range.contains(&a) && range.contains(&b)).then_some((a as i32, b as i32))
}

/// The sub-square of its square that holds (x, y), x fastest.
fn sub_of(at: (i32, i32), x: f32, y: f32) -> usize {
    let fx = ((x - at.0 as f32 * SQUARE) / FINE).floor().clamp(0.0, (SUB - 1) as f32) as usize;
    let fy = ((y - at.1 as f32 * SQUARE) / FINE).floor().clamp(0.0, (SUB - 1) as f32) as usize;
    fy * SUB as usize + fx
}

fn slot(at: (i32, i32)) -> usize {
    (at.1.rem_euclid(SIDE) * SIDE + at.0.rem_euclid(SIDE)) as usize
}

fn centre_of(at: (i32, i32)) -> Vec2 {
    Vec2::new((at.0 as f32 + 0.5) * SQUARE, (at.1 as f32 + 0.5) * SQUARE)
}

fn sub_centre(at: (i32, i32), k: usize) -> Vec2 {
    let (fx, fy) = ((k % SUB as usize) as f32, (k / SUB as usize) as f32);
    Vec2::new(at.0 as f32 * SQUARE + (fx + 0.5) * FINE, at.1 as f32 * SQUARE + (fy + 0.5) * FINE)
}

impl CoverGrid {
    fn square(&self, at: (i32, i32)) -> Option<&Square> {
        self.squares.get(slot(at)).and_then(Option::as_ref).filter(|s| s.at == at)
    }

    /// The known surface's height at the centre of the square over (x, y), game space (one
    /// sample a square, before its edges are refined).
    #[cfg(test)]
    pub fn height(&self, x: f32, y: f32) -> Option<f32> {
        self.square(square_of(x, y)?).and_then(|s| s.height)
    }

    /// The known surface over (x, y), game space: its sub-square's where the square is an
    /// edge, else the square's (as [`CoverGrid::fine_texels`] has it).
    pub fn top(&self, x: f32, y: f32) -> Option<f32> {
        let at = square_of(x, y)?;
        self.square(at)?.top(sub_of(at, x, y))
    }

    /// The grid as rain_cover.wesl reads it ([`TEXTURE_WIDTH`] x [`TEXTURE_HEIGHT`], row by
    /// row): texel (column, row) = the sub-square's game (x, y) in [`FINE`] steps modulo
    /// [`FINE_SIDE`], each the surface's true height there ([`CoverGrid::top`]), the square's x
    /// and y, and 1, or all 0 where not known. The last row's first texel: the highest known
    /// top, the known squares, 0, and 1 when any is known (else [`NO_TOP`], 0, 0, 0).
    pub fn fine_texels(&self) -> Vec<[f32; 4]> {
        let side = FINE_SIDE as usize;
        let mut out = vec![[0.0; 4]; side * (side + 1)];
        let (mut highest, mut known) = (NO_TOP, 0usize);
        for s in self.squares.iter().flatten().filter(|s| s.height.is_some()) {
            known += 1;
            for k in 0..SUBS {
                let Some(h) = s.top(k) else { continue };
                highest = highest.max(h);
                let fx = (s.at.0 * SUB + (k % SUB as usize) as i32).rem_euclid(FINE_SIDE) as usize;
                let fy = (s.at.1 * SUB + (k / SUB as usize) as i32).rem_euclid(FINE_SIDE) as usize;
                out[fy * side + fx] = [h, s.at.0 as f32, s.at.1 as f32, 1.0];
            }
        }
        out[side * side] = if known > 0 { [highest, known as f32, 0.0, 1.0] } else { [NO_TOP, 0.0, 0.0, 0.0] };
        out
    }

    /// Bumped whenever [`CoverGrid::fine_texels`] may differ.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The squares known now.
    pub fn known(&self) -> usize {
        self.squares.iter().flatten().filter(|s| s.height.is_some()).count()
    }

    /// The edge squares now, and of them the sub-squares sampled.
    #[cfg(test)]
    pub fn edges(&self) -> (usize, usize) {
        let edges = self.squares.iter().flatten().filter(|s| s.edge);
        edges.fold((0, 0), |(n, k), s| (n + 1, k + s.sub_since.iter().filter(|t| t.is_finite()).count()))
    }

    /// Keep the ring about `eye` (game x, y): squares that left it give their slots to the
    /// ones that came in, not known.
    pub fn follow(&mut self, eye: Vec2) {
        let Some(c) = square_of(eye.x, eye.y) else { return };
        if self.centre == Some(c) {
            return;
        }
        self.centre = Some(c);
        let half = SIDE / 2;
        let mut changed = false;
        for dy in -half..SIDE - half {
            for dx in -half..SIDE - half {
                let at = (c.0 + dx, c.1 + dy);
                let s = &mut self.squares[slot(at)];
                if s.is_none_or(|s| s.at != at) {
                    changed |= s.is_some_and(|s| s.height.is_some());
                    *s = Some(Square::new(at));
                }
            }
        }
        if changed {
            self.generation += 1;
        }
    }

    /// Every square not known and never sampled (a world change).
    pub fn forget(&mut self) {
        self.squares.fill(None);
        self.centre = None;
        self.generation += 1;
    }

    /// Every square due for a sample at once, known heights kept until then.
    pub fn stale(&mut self) {
        for s in self.squares.iter_mut().flatten() {
            s.since = s.since.max(REFRESH_SECS);
            for t in s.sub_since.iter_mut().filter(|t| t.is_finite()) {
                *t = t.max(REFRESH_SECS);
            }
        }
    }

    /// `dt` seconds on.
    pub fn age(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 {
            for s in self.squares.iter_mut().flatten() {
                s.since += dt;
                for t in &mut s.sub_since {
                    *t += dt;
                }
            }
        }
    }

    /// Mark the edges: a known square whose height differs from a known neighbour's, or from one
    /// of its own sub-squares', by more than [`EDGE_STEP`].
    fn mark_edges(&mut self) {
        let mut flipped = false;
        for i in 0..SQUARES {
            let Some(s) = self.squares[i] else { continue };
            let edge = s.height.is_some_and(|h| {
                (-1..=1).any(|dy| (-1..=1).any(|dx| (dx, dy) != (0, 0) && self.square((s.at.0 + dx, s.at.1 + dy)).and_then(|n| n.height).is_some_and(|n| (n - h).abs() > EDGE_STEP)))
                    || s.subs.iter().flatten().any(|t| (t - h).abs() > EDGE_STEP)
            });
            if edge != s.edge {
                flipped = true;
                if let Some(s) = self.squares[i].as_mut() {
                    s.edge = edge;
                }
            }
        }
        if flipped {
            self.generation += 1;
        }
    }

    /// The samples to take now, at most `budget`: (slot, sub-square or `None` for the square's
    /// centre, the place). Squares never sampled nearest `eye` first, then within
    /// [`REFINE_REACH`] edge sub-squares and then the other squares' [`PROBES`] never sampled,
    /// nearest first, then those due again in the same order, oldest first.
    pub fn plan(&mut self, eye: Vec2, budget: usize) -> impl Iterator<Item = (usize, Option<usize>, Vec2)> + '_ {
        self.mark_edges();
        self.order.clear();
        let near = square_of(eye.x, eye.y);
        for (i, s) in self.squares.iter().enumerate() {
            let Some(s) = s else { continue };
            let every = if s.height.is_some() { REFRESH_SECS } else { RETRY_SECS };
            if s.since.is_infinite() {
                self.order.push((0, centre_of(s.at).distance_squared(eye), i, CENTRE));
            } else if s.since >= every {
                self.order.push((3, -s.since, i, CENTRE));
            }
            let reach = near.is_some_and(|c| (s.at.0 - c.0).abs().max((s.at.1 - c.1).abs()) <= REFINE_REACH);
            if s.height.is_none() || !reach {
                continue;
            }
            let later = u8::from(!s.edge);
            for (k, &t) in s.sub_since.iter().enumerate().filter(|(k, _)| s.edge || PROBES.contains(k)) {
                if t.is_infinite() {
                    self.order.push((1 + later, sub_centre(s.at, k).distance_squared(eye), i, k as u8));
                } else if t >= REFRESH_SECS {
                    self.order.push((4 + later, -t, i, k as u8));
                }
            }
        }
        let rank = |a: &(u8, f32, usize, u8), b: &(u8, f32, usize, u8)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3));
        if self.order.len() > budget && budget > 0 {
            self.order.select_nth_unstable_by(budget - 1, rank);
        }
        self.order.truncate(budget);
        self.order.sort_unstable_by(rank);
        let squares = &self.squares;
        self.order.iter().filter_map(move |&(.., i, k)| {
            let s = squares[i]?;
            Some(if k == CENTRE { (i, None, centre_of(s.at)) } else { (i, Some(usize::from(k)), sub_centre(s.at, usize::from(k))) })
        })
    }

    /// What the ray through slot `i`'s centre found: the surface's height, or `None`. A
    /// change of more than [`MARGIN`] forgets the square's sub-squares.
    pub fn put(&mut self, i: usize, height: Option<f32>) {
        if let Some(Some(s)) = self.squares.get_mut(i) {
            let height = height.filter(|h| h.is_finite());
            let moved = match (s.height, height) {
                (Some(a), Some(b)) => (a - b).abs() > MARGIN,
                (a, b) => a.is_some() != b.is_some(),
            };
            if moved {
                s.subs = [None; SUBS];
                s.sub_since = [f32::INFINITY; SUBS];
            }
            if s.height != height {
                self.generation += 1;
            }
            s.height = height;
            s.since = 0.0;
        }
    }

    /// What the ray through sub-square `k` of slot `i` found.
    pub fn put_sub(&mut self, i: usize, k: usize, height: Option<f32>) {
        if let Some(Some(s)) = self.squares.get_mut(i) {
            if k < SUBS {
                let height = height.filter(|h| h.is_finite());
                // Only an edge shows its sub-squares ([`Square::top`]).
                if s.edge && s.subs[k] != height {
                    self.generation += 1;
                }
                s.subs[k] = height;
                s.sub_since[k] = 0.0;
            }
        }
    }

    /// Sample at most `budget` places about `eye` (game space) with `sample` (a place to the
    /// height found there); the samples taken.
    pub fn sample(&mut self, eye: Vec2, budget: usize, mut sample: impl FnMut(Vec2) -> Option<f32>) -> usize {
        self.follow(eye);
        let picked: Vec<(usize, Option<usize>, Vec2)> = self.plan(eye, budget).collect();
        for &(i, k, at) in &picked {
            let h = sample(at);
            match k {
                None => self.put(i, h),
                Some(k) => self.put_sub(i, k, h),
            }
        }
        picked.len()
    }
}

/// Whether rain reaches a place, as the CPU knows it ([`RainCover::exposure`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Exposure {
    /// 1 open to the rain, 0 sheltered.
    pub open: f32,
    /// How far `open` can be trusted: 1 measured there, 0 nothing known.
    pub confidence: f32,
}

/// What the squares belong to: a change of any of these forgets them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldKey {
    pub space: Space,
    pub worldspace: u32,
    pub travel: u64,
}

/// The weather's cover (module notes).
#[derive(Resource, Default, Debug, Clone)]
pub struct RainCover {
    pub grid: CoverGrid,
    world: Option<WorldKey>,
    /// `PhysState::refs_built` when last seen.
    built: u64,
    /// Rays cast so far, and the most squares known at once (the exit report).
    pub rays: u64,
    pub most_known: usize,
}

impl RainCover {
    /// The known surface's height over (x, y), game space: its sub-square's at an edge.
    pub fn height(&self, x: f32, y: f32) -> Option<f32> {
        self.grid.top(x, y)
    }

    /// Whether a drop at `pos` (game space) is under known cover by more than [`MARGIN`].
    pub fn covers(&self, pos: Vec3) -> bool {
        if !crate::wind_field::advanced() {
            return false;
        }
        self.height(pos.x, pos.y).is_some_and(|h| pos.z < h - MARGIN)
    }

    /// Whether rain falling with `slant` (units across, Bevy x, z, per unit of fall) reaches
    /// `world` (Bevy): the slab test of rain_cover.wesl's coarse path, without its soft edges.
    /// Where nothing is known: open, with no confidence.
    pub fn exposure(&self, world: Vec3, slant: Vec2) -> Exposure {
        let at = Vec2::new(world.x, -world.z);
        let confidence = if self.grid.top(at.x, at.y).is_some() { 1.0 } else { 0.0 };
        let blocks = |g: Vec2, lo: f32, hi: f32| self.grid.top(g.x, g.y).is_some_and(|top| hi.min(top - MARGIN) > lo.max(top - SLAB));
        let s = slant.length();
        if !world.is_finite() || !s.is_finite() {
            return Exposure { open: 1.0, confidence: 0.0 };
        }
        if s <= 1.0e-4 {
            return Exposure { open: if blocks(at, world.y, f32::INFINITY) { 0.0 } else { 1.0 }, confidence };
        }
        let way = Vec2::new(-slant.x, slant.y) / s;
        let (mut gone, mut stride) = (0.5 * FINE, FINE);
        let mut hi = world.y + gone / s;
        let mut shut = blocks(at, world.y, hi);
        for _ in 1..9 {
            if shut {
                break;
            }
            let lo = hi;
            hi = world.y + (gone + stride) / s;
            shut = blocks(at + way * (gone + 0.5 * stride), lo, hi);
            gone += stride;
            stride *= 1.5;
        }
        Exposure { open: if shut { 0.0 } else { 1.0 }, confidence }
    }

    /// Take this frame's world: another one forgets the squares, streamed collision makes
    /// them due again.
    pub fn observe(&mut self, world: WorldKey, built: u64) {
        if self.world != Some(world) {
            if self.world.is_some() {
                info!("rain cover: the world changed: every square forgotten");
            }
            self.grid.forget();
            self.world = Some(world);
            self.built = built;
        } else if built != self.built {
            self.built = built;
            self.grid.stale();
        }
    }

    /// Forget everything (no physics).
    pub fn clear(&mut self) {
        if self.world.is_some() || self.grid.known() > 0 {
            self.grid.forget();
        }
        self.world = None;
    }
}

/// The surface a downward ray's hit gives: none when the ray began inside something.
fn surface(hit: Option<fnv_phys::RayHit>) -> Option<f32> {
    hit.filter(|h| h.distance > INSIDE).map(|h| h.point[2]).filter(|z| z.is_finite())
}

/// Sample the squares about the camera while the weather's precipitation falls outdoors or the
/// ground is wet from it.
pub fn update_cover(
    mut cover: ResMut<RainCover>,
    phys: Option<ResMut<PhysState>>,
    fx: Option<Res<crate::weather_fx::WeatherFx>>,
    sky: Option<Res<crate::sky::SkyState>>,
    wetness: Option<Res<crate::rain_wet::RainWetness>>,
    camera: Query<&Transform, crate::fly::WorldCamera>,
    time: Res<Time>,
) {
    let cover = &mut *cover;
    let Some(mut phys) = phys else {
        cover.clear();
        return;
    };
    cover.observe(WorldKey { space: phys.space, worldspace: phys.worldspace, travel: phys.travel_serial }, phys.refs_built);
    cover.grid.age(time.delta_secs());
    if !crate::wind_field::advanced() {
        // Nothing asks for the roofs then.
        return;
    }
    // The weather's own drops, or with Advanced weather any rain or snow (a Rainy weather without
    // a model, its rain drawn as streaks: rain_streaks.rs).
    let sky = sky.as_deref();
    let streaks = crate::wind_field::advanced() && sky.is_some_and(|s| crate::rain_haze::sky_fall(s).intensity > 0.0);
    // And while the ground is still wet after it (rain_wet.rs): what lies under a roof stays dry.
    let wet = wetness.is_some_and(|w| w.shows());
    let falling = (fx.is_some_and(|f| f.precipitation_falls()) || streaks || wet) && sky.is_some_and(|s| s.interior.is_none());
    let Ok(cam) = camera.single() else { return };
    // A step still running off the frame's chain: no wait, no ray this frame.
    if !falling || phys.world.pending() {
        return;
    }
    let eye = bevy_to_game(cam.translation);
    let filter = fnv_phys::Filter { no_actors: true, no_dynamic: true, exclude_layers: fnv_phys::layers::melee_ignores(), ..Default::default() };
    let rays = cover.grid.sample(eye.truncate(), RAYS_PER_FRAME, |at| {
        // A cell not loaded yet has no collision to find: not known, tried again later.
        if !phys.ready_at([at.x, at.y, eye.z]) {
            return None;
        }
        surface(phys.ray([at.x, at.y, eye.z + RAY_RISE], [0.0, 0.0, -1.0], RAY_RISE + RAY_DROP, filter.clone()))
    });
    cover.rays += rays as u64;
    cover.most_known = cover.most_known.max(cover.grid.known());
}

pub struct RainCoverPlugin;

impl Plugin for RainCoverPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RainCover>().add_systems(
            Update,
            update_cover.after(nvf_play::PlaySet::Physics).before(crate::particles::simulate).run_if(nvf_play::photo_mode::view_live),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(travel: u64) -> WorldKey {
        WorldKey { space: Space::Exterior, worldspace: 0xDA726, travel }
    }

    /// Fills the grid about `eye` with `ground` everywhere and `roof` over the places whose
    /// x lies in `roofed` (each sample's own place: squares' centres and sub-squares').
    fn fill(grid: &mut CoverGrid, eye: Vec2, ground: f32, roof: (f32, std::ops::Range<f32>)) {
        for _ in 0..SQUARES * 2 {
            grid.sample(eye, RAYS_PER_FRAME, |at| Some(if roof.1.contains(&at.x) { roof.0 } else { ground }));
        }
    }

    #[test]
    fn the_ring_wraps_and_forgets_what_it_left() {
        let mut g = CoverGrid::default();
        let eye = Vec2::new(-70.0, 300.0);
        fill(&mut g, eye, 10.0, (0.0, 0.0..0.0));
        assert_eq!(g.known(), SQUARES);
        assert_eq!(g.height(-70.0, 300.0), Some(10.0));
        // Across the lattice's origin and its negative side the same way.
        assert_eq!(g.height(-1000.0, -1000.0), Some(10.0));
        assert_eq!(g.top(-1000.0, -1000.0), Some(10.0));
        // Beyond the ring: not known, though its slot is.
        assert_eq!(g.height(-70.0 + SQUARE * SIDE as f32, 300.0), None);
        assert_eq!(g.top(-70.0 + SQUARE * SIDE as f32, 300.0), None);
        // Moved five squares east: the five columns left behind are new squares, not known;
        // the rest keep their heights.
        let east = eye + Vec2::new(SQUARE * 5.0, 0.0);
        let before = g.generation();
        g.follow(east);
        assert!(g.generation() > before, "the texels change");
        assert_eq!(g.known(), SQUARES - 5 * SIDE as usize);
        assert_eq!(g.height(east.x, east.y), Some(10.0));
        assert_eq!(g.height(east.x + SQUARE * 11.0, east.y), None, "a new square");
        assert_eq!(g.height(eye.x - SQUARE * 12.0, eye.y), None, "left behind");
        assert_eq!(g.height(f32::NAN, 0.0), None);
        assert_eq!(g.top(f32::INFINITY, 0.0), None);
    }

    /// A teleport far away (negative coordinates) leaves nothing of the old place: every slot
    /// holds a new square, and the old place's heights are not read at the new one's slots.
    #[test]
    fn a_teleport_keeps_no_stale_square() {
        let mut g = CoverGrid::default();
        fill(&mut g, Vec2::new(500.0, 500.0), 900.0, (0.0, 0.0..0.0));
        let far = Vec2::new(-81_237.0, -40_001.0);
        g.follow(far);
        assert_eq!(g.known(), 0);
        assert!(g.fine_texels().iter().all(|t| t[3] == 0.0), "nothing known: every texel empty, the summary too");
        // The same slot as an old square: not that square's height.
        let old = Vec2::new(500.0 + SQUARE * SIDE as f32 * 3.0, 500.0);
        assert_eq!(g.top(old.x, old.y), None);
        fill(&mut g, far, -300.0, (0.0, 0.0..0.0));
        assert_eq!(g.top(far.x, far.y), Some(-300.0));
        assert_eq!(g.top(far.x - SQUARE * 11.5, far.y - SQUARE * 11.5), Some(-300.0));
    }

    #[test]
    fn rays_are_budgeted_nearest_first_then_oldest() {
        let mut g = CoverGrid::default();
        let eye = Vec2::new(64.0, 64.0);
        let mut seen = Vec::new();
        assert_eq!(g.sample(eye, RAYS_PER_FRAME, |at| {
            seen.push(at);
            Some(0.0)
        }), RAYS_PER_FRAME);
        // The first rays are the camera's square and its nearest neighbours.
        assert_eq!(seen[0], Vec2::new(64.0, 64.0));
        assert!(seen.iter().all(|at| at.distance(eye) <= SQUARE * 3.0), "{seen:?}");
        assert!(seen.windows(2).all(|w| w[0].distance(eye) <= w[1].distance(eye)), "{seen:?}");
        // The whole grid in its share of frames, never more than the budget a frame.
        let mut frames = 1;
        while g.known() < SQUARES {
            assert!(g.sample(eye, RAYS_PER_FRAME, |_| Some(0.0)) <= RAYS_PER_FRAME);
            frames += 1;
        }
        assert_eq!(frames, SQUARES.div_ceil(RAYS_PER_FRAME));
        // Flat: no edges, the probes about the camera, then nothing due, no rays, and the texture as
        // it was. Then the refresh, oldest first, within the budget.
        assert_eq!(g.edges(), (0, 0));
        let before = g.generation();
        let probes: usize = std::iter::from_fn(|| Some(g.sample(eye, RAYS_PER_FRAME, |_| Some(0.0))).filter(|n| *n > 0)).sum();
        assert_eq!(probes, ((2 * REFINE_REACH + 1) * (2 * REFINE_REACH + 1)) as usize * PROBES.len());
        assert_eq!(g.generation(), before);
        g.age(REFRESH_SECS);
        assert_eq!(g.sample(eye, RAYS_PER_FRAME, |_| Some(0.0)), RAYS_PER_FRAME);
    }

    #[test]
    fn not_known_squares_draw_and_are_tried_again() {
        let mut g = CoverGrid::default();
        let eye = Vec2::ZERO;
        fill(&mut g, eye, 0.0, (0.0, 0.0..0.0));
        // A cell not loaded, a ray from inside something, no hit: not known.
        g.forget();
        for _ in 0..SQUARES {
            g.sample(eye, RAYS_PER_FRAME, |_| None);
        }
        assert_eq!(g.known(), 0);
        assert_eq!(g.sample(eye, RAYS_PER_FRAME, |_| Some(5.0)), 0, "not before the retry");
        g.age(RETRY_SECS);
        assert_eq!(g.sample(eye, RAYS_PER_FRAME, |_| Some(5.0)), RAYS_PER_FRAME);
        let hit = |distance: f32, z: f32| fnv_phys::RayHit { owner: fnv_phys::Owner::Terrain { x: 0, y: 0 }, distance, point: [0.0, 0.0, z], normal: [0.0, 0.0, 1.0], material: None, shell: 0.0 };
        assert_eq!(surface(Some(hit(400.0, 120.0))), Some(120.0));
        assert_eq!(surface(Some(hit(0.0, 6000.0))), None, "began inside");
        assert_eq!(surface(None), None);
    }

    #[test]
    fn a_world_change_forgets_and_streaming_refreshes() {
        let mut c = RainCover::default();
        c.observe(key(1), 7);
        fill(&mut c.grid, Vec2::ZERO, 3.0, (0.0, 0.0..0.0));
        assert_eq!(c.grid.known(), SQUARES);
        // Collision streamed in: heights kept, every square due again.
        c.observe(key(1), 9);
        assert_eq!(c.height(0.0, 0.0), Some(3.0));
        assert_eq!(c.grid.sample(Vec2::ZERO, RAYS_PER_FRAME, |_| Some(4.0)), RAYS_PER_FRAME);
        // A travel, another worldspace, an interior: nothing known.
        for k in [key(2), WorldKey { worldspace: 1, ..key(2) }, WorldKey { space: Space::Interior(0x1234), ..key(2) }] {
            fill(&mut c.grid, Vec2::ZERO, 3.0, (0.0, 0.0..0.0));
            let before = c.grid.generation();
            c.observe(k, 9);
            assert_eq!(c.grid.known(), 0, "{k:?}");
            assert!(c.grid.generation() > before, "the texture is written again");
            assert_eq!(c.height(0.0, 0.0), None);
        }
    }

    /// The fine texels hold every sub-square's top at (game x, y in FINE steps) modulo
    /// FINE_SIDE, with its square's place, and the summary the highest top.
    #[test]
    fn the_fine_texels_hold_each_sub_square_at_its_place() {
        let mut g = CoverGrid::default();
        let eye = Vec2::new(-700.0, 1300.0);
        fill(&mut g, eye, 50.0, (300.0, -900.0..-500.0));
        let texels = g.fine_texels();
        assert_eq!(texels.len(), (TEXTURE_WIDTH * TEXTURE_HEIGHT) as usize);
        for (x, y) in [(-700.0, 1300.0), (-2000.0, 100.0), (-899.0, 1300.0), (-501.0, 1290.0), (-490.0, 1290.0), (-905.0, 1310.0)] {
            let at = square_of(x, y).unwrap();
            let (fx, fy) = (((x / FINE).floor() as i32).rem_euclid(FINE_SIDE), ((y / FINE).floor() as i32).rem_euclid(FINE_SIDE));
            let t = texels[(fy * FINE_SIDE + fx) as usize];
            assert_eq!((t[1], t[2], t[3]), (at.0 as f32, at.1 as f32, 1.0), "{x} {y}");
            assert_eq!(Some(t[0]), g.top(x, y), "{x} {y}");
        }
        let summary = texels[(FINE_SIDE * FINE_SIDE) as usize];
        assert_eq!((summary[0], summary[1], summary[3]), (300.0, SQUARES as f32, 1.0));
    }

    /// An eave's rim inside a square: one sample a square has it wrong by up to half a square;
    /// the edge's sub-squares put it right to half a sub-square, within the ray budget, and
    /// flat squares get no extra rays.
    #[test]
    fn an_edge_is_refined_within_the_budget() {
        let mut g = CoverGrid::default();
        let eye = Vec2::new(10.0, 10.0);
        // A roof at 300 over x in [0, 200): its rim lies inside the square [128, 256).
        let at = |p: Vec2| if (0.0..200.0).contains(&p.x) && (-300.0..300.0).contains(&p.y) { Some(300.0) } else { Some(0.0) };
        let mut frames = 0;
        let mut rays = 0;
        loop {
            let n = g.sample(eye, RAYS_PER_FRAME, at);
            assert!(n <= RAYS_PER_FRAME);
            rays += n;
            frames += 1;
            if n == 0 || frames > 2000 {
                break;
            }
        }
        // Coarse: the square's centre (192) is under the roof, so it says roofed at 220.
        assert_eq!(g.height(220.0, 10.0), Some(300.0));
        // Refined: the sub-squares say open past the rim, roofed before it.
        assert_eq!(g.top(220.0, 10.0), Some(0.0));
        assert_eq!(g.top(180.0, 10.0), Some(300.0));
        assert_eq!(g.top(-10.0, 10.0), Some(0.0));
        let (edges, subs) = g.edges();
        assert!(edges > 0 && subs == edges * SUBS, "{edges} {subs}");
        let probes: usize = g.squares.iter().flatten().filter(|s| !s.edge).map(|s| s.sub_since.iter().filter(|t| t.is_finite()).count()).sum();
        assert!(probes <= SQUARES * PROBES.len());
        assert_eq!(rays, SQUARES + subs + probes, "one ray a square, sixteen an edge square, the probes, nothing else");
        assert!(edges < SQUARES / 8, "only about the roof: {edges}");
        // Nothing due: no more rays; a refresh resamples within the budget.
        assert_eq!(g.sample(eye, RAYS_PER_FRAME, at), 0);
        g.age(REFRESH_SECS);
        assert_eq!(g.sample(eye, RAYS_PER_FRAME, at), RAYS_PER_FRAME);
    }

    /// An awning no square's centre lies under is found by the probes, along either axis.
    #[test]
    fn a_narrow_roof_between_the_centres_is_found() {
        for along_x in [false, true] {
            let mut g = CoverGrid::default();
            let eye = Vec2::new(10.0, 10.0);
            for _ in 0..SQUARES {
                g.sample(eye, RAYS_PER_FRAME, |p| Some(if (0.0..32.0).contains(&if along_x { p.y } else { p.x }) { 300.0 } else { 0.0 }));
            }
            let at = |across: f32, along: f32| if along_x { g.top(along, across) } else { g.top(across, along) };
            for along in [-600.0, -40.0, 10.0, 500.0] {
                assert_eq!((at(16.0, along), at(48.0, along), at(-16.0, along)), (Some(300.0), Some(0.0), Some(0.0)), "{along_x} {along}");
            }
        }
    }

    /// Edges beyond the refinement's reach keep one sample.
    #[test]
    fn far_edges_are_not_refined() {
        let mut g = CoverGrid::default();
        let eye = Vec2::new(10.0, 10.0);
        let far = SQUARE * (REFINE_REACH as f32 + 0.5);
        fill(&mut g, eye, 0.0, (500.0, far..far + SQUARE * 0.6));
        assert!(g.edges().0 > 0);
        assert!(g.squares.iter().flatten().filter(|s| s.edge).all(|s| {
            let c = square_of(eye.x, eye.y).unwrap();
            let reach = (s.at.0 - c.0).abs().max((s.at.1 - c.1).abs()) <= REFINE_REACH;
            reach || s.sub_since.iter().all(|t| t.is_infinite())
        }));
    }

    /// A square whose height changed (a door opened) forgets its sub-squares.
    #[test]
    fn a_changed_square_forgets_its_sub_squares() {
        let mut g = CoverGrid::default();
        let eye = Vec2::new(10.0, 10.0);
        fill(&mut g, eye, 0.0, (300.0, 0.0..200.0));
        let i = slot(square_of(192.0, 10.0).unwrap());
        assert!(g.squares[i].unwrap().subs.iter().all(Option::is_some));
        g.put(i, Some(0.0));
        assert!(g.squares[i].unwrap().subs.iter().all(Option::is_none));
    }

    /// A roof over x 0..256 at 400, ground at 0: a drop under it goes, one beside it and
    /// one over the roof stay, and nothing over a square not known goes.
    #[test]
    fn a_drop_under_a_roof_goes_and_beside_it_stays() {
        let mut c = RainCover::default();
        c.observe(key(1), 0);
        fill(&mut c.grid, Vec2::ZERO, 0.0, (400.0, 0.0..256.0));
        assert!(c.covers(Vec3::new(100.0, 40.0, 200.0)), "under the roof");
        assert!(!c.covers(Vec3::new(100.0, 40.0, 450.0)), "over the roof");
        assert!(!c.covers(Vec3::new(-100.0, 40.0, 200.0)), "beside it");
        assert!(!c.covers(Vec3::new(-100.0, 40.0, -MARGIN + 1.0)), "at the ground");
        assert!(c.covers(Vec3::new(-100.0, 40.0, -MARGIN - 1.0)), "below the ground");
        assert!(!c.covers(Vec3::new(5000.0, 40.0, -900.0)), "not known: drawn");
    }
}
