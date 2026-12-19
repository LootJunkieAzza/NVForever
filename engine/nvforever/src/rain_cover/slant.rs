//! The cover's wind-aligned layer (rain_cover.rs; docs/design/weather-wind.md §4 "Roofs"): the
//! rain's own slanted path measured, not inferred, near the camera.
//!
//! - **Why** [design]: the grid holds one height a place, so a slanted drop's path is only tested
//!   against a slab of [`super::SLAB`] under each known top: a thick deck, a balcony's underside, a
//!   doorway's lintel and the room behind it are guessed. A static shadow map aligned to the rain
//!   answers that directly [documented: Weick and Zhou, "Simulating Tropical Weather in Far Cry 6",
//!   GDC 2022, slide 118: a low-frequency directional map of static geometry about the camera,
//!   fitted to the wind-driven rain and updated a few parts a frame]. NVForever has no free atlas
//!   region nor a static-only caster list to render one from, and a depth render could not be read
//!   back by the CPU's users; the same map is built here from the physics rays the grid already
//!   casts, within the same budget [design].
//! - **The lines**: every line parallel to the rain's slant is named by where it crosses a height
//!   fixed with the anchor ([`Anchor::place`]: a sheared height map, which is what a wind-aligned
//!   orthographic depth map is). [`SLANT_SIDE`] x [`SLANT_SIDE`] lines of [`SLANT_CELL`] units,
//!   kept about the camera as a ring (the grid's way), each sampled by one ray cast down along the
//!   slant from [`SLANT_RISE`] above the camera to [`SLANT_DROP`] below it. Its first hit's height
//!   is the line's: a place on the line below it is out of the rain, at or above it in the rain.
//!   So the road under a bridge, the step under a balcony and the floor inside a doorway are
//!   measured, whatever the deck's or the wall's thickness.
//! - **The slant it holds** ([`Anchor`]): the rain's slant when the lines were cast. A slant more
//!   than [`SLANT_TURN`] from it casts every line again; under [`SLANT_MIN`] the layer idles (the
//!   grid's straight-down sample is then the rain's own path). Between those, a reader whose rain
//!   strays more than [`SLANT_TOL`] across from the measured line at what could stop it takes the
//!   grid's answer instead, smoothly ([`SlantLayer::answer`]). The rain's slant follows the
//!   weather's wind (eased over seconds; the gusts change its rate, not its way), so in a steady
//!   wind the layer is exact and only a change of weather or a test sweep moves it.
//! - **Rays**: at most [`SLANT_RAYS`] of the grid's [`super::RAYS_PER_FRAME`] are kept for it,
//!   and it takes what the grid leaves; nearest lines first, then those due again (as the grid's:
//!   known ones every [`super::REFRESH_SECS`], the others every [`super::RETRY_SECS`]).
//! - **On the GPU**: rows below the grid's in the cover texture (rain_cover_gpu.rs), one texel a
//!   line (its hit, its lattice place, 1) and a head texel (the anchor's slant, its height, 1);
//!   read by rain_cover.wesl `nvf_rain_slanted`.
//! - **Limits**: one height a line, as the grid has one a place: what lies under a second floor on
//!   the same line is out of the rain, rightly. Static collision only (as the grid). Lines farther
//!   than half the layer from the camera are not known: the grid answers there.

use super::{MARGIN, REFRESH_SECS, RETRY_SECS};
use bevy::prelude::*;

/// Lines along each side of the layer, their count, and a line's spacing (units) [design: 1,280
/// units across, the near streaks' and the splashes' reach; about a third of a metre at a rim].
pub const SLANT_SIDE: i32 = 32;
pub const SLANT_LINES: usize = (SLANT_SIDE * SLANT_SIDE) as usize;
pub const SLANT_CELL: f32 = 40.0;
/// Below this slant the layer idles; it starts again at twice this [design: under about 5°, the
/// grid's straight path is within a step of the rain's over a storey].
pub const SLANT_MIN: f32 = 0.08;
/// The rain's slant may move this far from the anchor's before every line is cast again [design].
pub const SLANT_TURN: f32 = 0.05;
/// How far across (units) the rain may stray from a measured line, at the height of what could
/// stop it, before the grid answers instead; half of it is still trusted whole [design: half a
/// line's spacing].
pub const SLANT_TOL: f32 = 16.0;
/// Rays kept for the layer each frame out of the grid's budget [design: the whole layer in about
/// two seconds at 60 frames, less when the grid has nothing due].
pub const SLANT_RAYS: usize = 8;
/// How far above the camera a line's ray starts and how far below it it ends (game units, along
/// the height) [design: over a tall building near the camera, down to a ravine's floor].
pub const SLANT_RISE: f32 = 2000.0;
pub const SLANT_DROP: f32 = 1500.0;

/// The rain's slant the lines are cast along and the height their places are taken at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// Units across (Bevy x, z) per unit of fall.
    pub slant: Vec2,
    /// Game z.
    pub height: f32,
}

impl Anchor {
    /// The slant in game (x, y).
    fn way(&self) -> Vec2 {
        Vec2::new(self.slant.x, -self.slant.y)
    }

    /// Where the line through game place `p` crosses the anchor's height (game x, y): a drop at
    /// `p` lands there after falling to it.
    pub fn place(&self, p: Vec3) -> Vec2 {
        p.truncate() + self.way() * (p.z - self.height)
    }

    /// The point at game height `z` of the line through `u`.
    pub fn point(&self, u: Vec2, z: f32) -> Vec3 {
        (u - self.way() * (z - self.height)).extend(z)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Line {
    /// Its place on the lattice of lines.
    at: (i32, i32),
    /// Its first hit's height (game z); `None`: not known.
    hit: Option<f32>,
    /// Seconds since it was cast; infinite: never.
    since: f32,
}

/// The layer (module notes).
#[derive(Clone, Debug)]
pub struct SlantLayer {
    lines: Vec<Option<Line>>,
    anchor: Option<Anchor>,
    /// The line the camera's own was on when the ring was last moved.
    centre: Option<(i32, i32)>,
    /// The casts to make this frame: (rank, key, slot).
    order: Vec<(u8, f32, usize)>,
    generation: u64,
}

impl Default for SlantLayer {
    fn default() -> Self {
        SlantLayer { lines: vec![None; SLANT_LINES], anchor: None, centre: None, order: Vec::new(), generation: 0 }
    }
}

fn cell_of(u: Vec2) -> Option<(i32, i32)> {
    let (a, b) = ((u.x / SLANT_CELL).floor(), (u.y / SLANT_CELL).floor());
    let range = -1.0e9..1.0e9;
    (range.contains(&a) && range.contains(&b)).then_some((a as i32, b as i32))
}

fn slot(at: (i32, i32)) -> usize {
    (at.1.rem_euclid(SLANT_SIDE) * SLANT_SIDE + at.0.rem_euclid(SLANT_SIDE)) as usize
}

fn centre_of(at: (i32, i32)) -> Vec2 {
    Vec2::new((at.0 as f32 + 0.5) * SLANT_CELL, (at.1 as f32 + 0.5) * SLANT_CELL)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl SlantLayer {
    /// The anchor, `None` while the layer idles.
    #[cfg(test)]
    pub fn anchor(&self) -> Option<Anchor> {
        self.anchor
    }

    /// Bumped whenever [`SlantLayer::texels`] may differ.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The lines known now.
    pub fn known(&self) -> usize {
        self.lines.iter().flatten().filter(|l| l.hit.is_some()).count()
    }

    fn line(&self, at: (i32, i32)) -> Option<&Line> {
        self.lines.get(slot(at)).and_then(Option::as_ref).filter(|l| l.at == at)
    }

    /// Follow the rain's `slant` (Bevy x, z per unit of fall) with the camera at game `eye`:
    /// anchor when it leans past [`SLANT_MIN`], cast again when it moved more than
    /// [`SLANT_TURN`], idle when it stands under half of [`SLANT_MIN`].
    pub fn steer(&mut self, slant: Vec2, eye: Vec3) {
        if !eye.is_finite() {
            return;
        }
        let s = if slant.is_finite() { slant } else { Vec2::ZERO };
        let lean = s.length();
        match self.anchor {
            Some(_) if lean < 0.5 * SLANT_MIN => self.forget(),
            Some(a) if (s - a.slant).length() <= SLANT_TURN => {}
            None if lean < SLANT_MIN => {}
            _ => {
                self.forget();
                self.anchor = Some(Anchor { slant: s, height: eye.z.round() });
            }
        }
    }

    /// Every line not known and the anchor gone (a world change, an idle layer). Nothing to do,
    /// and no pass over the lines, when it holds nothing: lines are made only by [`Self::follow`],
    /// which sets the centre, and both go with the anchor here.
    pub fn forget(&mut self) {
        if self.anchor.is_none() && self.centre.is_none() {
            return;
        }
        if self.anchor.is_some() || self.lines.iter().any(Option::is_some) {
            self.generation += 1;
        }
        self.lines.fill(None);
        self.anchor = None;
        self.centre = None;
    }

    /// Every line due for a cast at once, known heights kept until then.
    pub fn stale(&mut self) {
        for l in self.lines.iter_mut().flatten() {
            l.since = l.since.max(REFRESH_SECS);
        }
    }

    /// `dt` seconds on.
    pub fn age(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 {
            for l in self.lines.iter_mut().flatten() {
                l.since += dt;
            }
        }
    }

    /// Keep the ring about the camera's own line: lines that left it give their slots to new ones.
    fn follow(&mut self, eye: Vec3) {
        let Some(a) = self.anchor else { return };
        let Some(c) = cell_of(a.place(eye)) else { return };
        if self.centre == Some(c) {
            return;
        }
        self.centre = Some(c);
        let half = SLANT_SIDE / 2;
        let mut changed = false;
        for dy in -half..SLANT_SIDE - half {
            for dx in -half..SLANT_SIDE - half {
                let at = (c.0 + dx, c.1 + dy);
                let l = &mut self.lines[slot(at)];
                if l.is_none_or(|l| l.at != at) {
                    changed |= l.is_some_and(|l| l.hit.is_some());
                    *l = Some(Line { at, hit: None, since: f32::INFINITY });
                }
            }
        }
        if changed {
            self.generation += 1;
        }
    }

    /// The casts to make now, at most `budget`: (slot, the line's place). Lines never cast nearest
    /// the camera's first, then those due again, oldest first.
    fn plan(&mut self, eye: Vec3, budget: usize) -> Vec<(usize, Vec2)> {
        let Some(a) = self.anchor else { return Vec::new() };
        let here = a.place(eye);
        self.order.clear();
        for (i, l) in self.lines.iter().enumerate() {
            let Some(l) = l else { continue };
            let every = if l.hit.is_some() { REFRESH_SECS } else { RETRY_SECS };
            if l.since.is_infinite() {
                self.order.push((0, centre_of(l.at).distance_squared(here), i));
            } else if l.since >= every {
                self.order.push((1, -l.since, i));
            }
        }
        let rank = |a: &(u8, f32, usize), b: &(u8, f32, usize)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2));
        if self.order.len() > budget && budget > 0 {
            self.order.select_nth_unstable_by(budget - 1, rank);
        }
        self.order.truncate(budget);
        self.order.sort_unstable_by(rank);
        self.order.iter().filter_map(|&(.., i)| self.lines[i].map(|l| (i, centre_of(l.at)))).collect()
    }

    /// What the cast of slot `i`'s line found: its first hit's height, or `None`.
    fn put(&mut self, i: usize, hit: Option<f32>) {
        if let Some(Some(l)) = self.lines.get_mut(i) {
            let hit = hit.filter(|h| h.is_finite());
            if l.hit != hit {
                self.generation += 1;
            }
            l.hit = hit;
            l.since = 0.0;
        }
    }

    /// Cast at most `budget` lines about game `eye` with `cast` (a segment's start and end, game
    /// space, to the height of its first hit); the casts made. None while the layer idles.
    pub fn sample(&mut self, eye: Vec3, budget: usize, mut cast: impl FnMut(Vec3, Vec3) -> Option<f32>) -> usize {
        if budget == 0 || !eye.is_finite() {
            return 0;
        }
        self.follow(eye);
        let Some(a) = self.anchor else { return 0 };
        let picked = self.plan(eye, budget);
        for &(i, u) in &picked {
            let h = cast(a.point(u, eye.z + SLANT_RISE), a.point(u, eye.z - SLANT_DROP));
            self.put(i, h);
        }
        picked.len()
    }

    /// The line's hit for Bevy place `world`, the hard edge of rain_cover.wesl's
    /// `nvf_rain_slanted`: (open 1 or 0, how far that holds for rain of `slant` 0..1). `highest`:
    /// the grid's highest known top (game z), what could stop a drop whose line is open here;
    /// asked only then (an idle layer, a line not known or a sheltered one never ask).
    pub fn answer(&self, world: Vec3, slant: Vec2, highest: impl FnOnce() -> Option<f32>) -> (f32, f32) {
        let Some(a) = self.anchor else { return (1.0, 0.0) };
        if !world.is_finite() || !slant.is_finite() {
            return (1.0, 0.0);
        }
        let game = Vec3::new(world.x, -world.z, world.y);
        let Some(top) = cell_of(a.place(game)).and_then(|c| self.line(c)).and_then(|l| l.hit) else { return (1.0, 0.0) };
        let open = if world.y < top - MARGIN { 0.0 } else { 1.0 };
        let stops = if open < 0.5 { top } else { highest().unwrap_or(super::FAR) };
        let stray = (slant - a.slant).length() * (stops - world.y).max(0.0);
        (open, 1.0 - smoothstep(0.5 * SLANT_TOL, SLANT_TOL, stray))
    }

    /// The layer's rows of the cover texture ([`SLANT_SIDE`] + 1 wide, [`SLANT_SIDE`] high, row by
    /// row): texel (column, row) = the line's lattice place modulo [`SLANT_SIDE`], each its hit's
    /// height, its place's x and y, and 1, or all 0 where not known. The first row's last texel:
    /// the anchor's slant (Bevy x, z), its height and 1, or all 0 while the layer idles.
    #[cfg(test)]
    pub fn texels(&self) -> Vec<[f32; 4]> {
        let mut out = Vec::new();
        self.texels_into(&mut out);
        out
    }

    /// [`Self::texels`] written into `out`, its storage kept (the upload's staging,
    /// rain_cover_gpu.rs).
    pub fn texels_into(&self, out: &mut Vec<[f32; 4]>) {
        let wide = (SLANT_SIDE + 1) as usize;
        out.clear();
        out.resize(wide * SLANT_SIDE as usize, [0.0; 4]);
        let Some(a) = self.anchor else { return };
        for l in self.lines.iter().flatten() {
            if let Some(h) = l.hit {
                let (x, y) = (l.at.0.rem_euclid(SLANT_SIDE) as usize, l.at.1.rem_euclid(SLANT_SIDE) as usize);
                out[y * wide + x] = [h, l.at.0 as f32, l.at.1 as f32, 1.0];
            }
        }
        out[SLANT_SIDE as usize] = [a.slant.x, a.slant.y, a.height, 1.0];
    }
}

/// A small world of boxes on flat ground for the tests: rays straight down and along the slant
/// alike (game space).
#[cfg(test)]
pub mod scene {
    use bevy::prelude::*;

    /// Boxes (game x, y, z: low corner, high corner) on ground at `ground`.
    pub struct Scene {
        pub ground: f32,
        pub boxes: Vec<(Vec3, Vec3)>,
    }

    impl Scene {
        pub fn new(ground: f32) -> Self {
            Scene { ground, boxes: Vec::new() }
        }

        pub fn with(mut self, lo: Vec3, hi: Vec3) -> Self {
            self.boxes.push((lo, hi));
            self
        }

        /// The first hit's height along the segment `from` to `to`, `None` past its end.
        pub fn cast(&self, from: Vec3, to: Vec3) -> Option<f32> {
            let d = to - from;
            let mut best = f32::INFINITY;
            if d.z < 0.0 && from.z >= self.ground {
                let t = (self.ground - from.z) / d.z;
                if t <= 1.0 {
                    best = t;
                }
            }
            for &(lo, hi) in &self.boxes {
                let (mut t0, mut t1) = (0.0f32, 1.0f32);
                for k in 0..3 {
                    if d[k].abs() < 1.0e-9 {
                        if from[k] < lo[k] || from[k] > hi[k] {
                            t1 = -1.0;
                        }
                        continue;
                    }
                    let (a, b) = ((lo[k] - from[k]) / d[k], (hi[k] - from[k]) / d[k]);
                    t0 = t0.max(a.min(b));
                    t1 = t1.min(a.max(b));
                }
                if t0 <= t1 && t0 < best {
                    best = t0;
                }
            }
            best.is_finite().then_some(from.z + d.z * best)
        }

        /// What a ray straight down through game (x, y) finds.
        pub fn top(&self, at: Vec2) -> Option<f32> {
            self.cast(at.extend(1.0e5), at.extend(-1.0e5))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::scene::Scene;
    use super::*;

    /// The wind blowing towards game +x at `s` across per unit of fall (Bevy +x).
    fn east(s: f32) -> Vec2 {
        Vec2::new(s, 0.0)
    }

    fn fill(layer: &mut SlantLayer, scene: &Scene, eye: Vec3) {
        for _ in 0..SLANT_LINES * 2 {
            if layer.sample(eye, SLANT_RAYS, |a, b| scene.cast(a, b)) == 0 {
                break;
            }
        }
    }

    fn bevy(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, z, -y)
    }

    #[test]
    fn a_line_is_named_where_it_crosses_the_anchor_height() {
        let a = Anchor { slant: Vec2::new(0.5, -0.25), height: 100.0 };
        // Game way: (0.5, 0.25) per unit of fall.
        let p = Vec3::new(10.0, 20.0, 300.0);
        let u = a.place(p);
        assert_eq!(u, Vec2::new(10.0 + 100.0, 20.0 + 50.0));
        assert_eq!(a.point(u, 300.0), p);
        // Falling along the line keeps its place.
        assert_eq!(a.place(a.point(u, -50.0)), u);
    }

    #[test]
    fn the_layer_anchors_idles_and_casts_again_on_a_turn() {
        let mut l = SlantLayer::default();
        let eye = Vec3::new(0.0, 0.0, 120.4);
        l.steer(east(0.05), eye);
        assert_eq!(l.anchor(), None, "too straight to start");
        l.steer(east(0.3), eye);
        assert_eq!(l.anchor(), Some(Anchor { slant: east(0.3), height: 120.0 }));
        let scene = Scene::new(0.0);
        fill(&mut l, &scene, eye);
        assert_eq!(l.known(), SLANT_LINES);
        // A small change holds every line.
        l.steer(east(0.3 + SLANT_TURN * 0.9), eye);
        assert_eq!(l.known(), SLANT_LINES);
        // A turn past the bound casts again.
        let before = l.generation();
        l.steer(east(-0.3), eye);
        assert_eq!(l.anchor().unwrap().slant, east(-0.3));
        assert_eq!(l.known(), 0);
        assert!(l.generation() > before);
        // Calm: idles (hysteresis: SLANT_MIN * 0.6 keeps it).
        l.steer(east(SLANT_MIN * 0.6), eye);
        assert!(l.anchor().is_some() || l.known() == 0);
        l.steer(Vec2::ZERO, eye);
        assert_eq!(l.anchor(), None);
        assert!(l.texels().iter().all(|t| t[3] == 0.0), "idle: every texel empty, the head too");
        assert_eq!(l.sample(eye, SLANT_RAYS, |_, _| Some(0.0)), 0, "no casts while idle");
        l.steer(Vec2::splat(f32::NAN), eye);
        assert_eq!(l.anchor(), None);
    }

    /// Casts within the budget, nearest the camera's line first; refreshed when due; unknown tried
    /// again sooner.
    #[test]
    fn casts_are_budgeted_nearest_first() {
        let mut l = SlantLayer::default();
        let eye = Vec3::new(500.0, -300.0, 50.0);
        l.steer(east(0.5), eye);
        let a = l.anchor().unwrap();
        let mut seen = Vec::new();
        assert_eq!(l.sample(eye, SLANT_RAYS, |from, to| {
            seen.push((from, to));
            Some(0.0)
        }), SLANT_RAYS);
        let here = a.place(eye);
        let d: Vec<f32> = seen.iter().map(|(from, _)| a.place(*from).distance(here)).collect();
        assert!(d.windows(2).all(|w| w[0] <= w[1] + 1e-3) && d[0] <= SLANT_CELL, "{d:?}");
        // Along the slant, from above the camera to below it.
        for (from, to) in &seen {
            assert_eq!((from.z, to.z), (eye.z + SLANT_RISE, eye.z - SLANT_DROP));
            assert!((a.place(*from) - a.place(*to)).length() < 1e-2);
            assert!(to.x > from.x, "the wind blows east: the drop lands east of where it started");
        }
        let mut frames = 1;
        while l.known() < SLANT_LINES {
            assert!(l.sample(eye, SLANT_RAYS, |_, _| Some(0.0)) <= SLANT_RAYS);
            frames += 1;
        }
        assert_eq!(frames, SLANT_LINES.div_ceil(SLANT_RAYS));
        assert_eq!(l.sample(eye, SLANT_RAYS, |_, _| Some(0.0)), 0, "nothing due");
        l.age(REFRESH_SECS);
        assert_eq!(l.sample(eye, SLANT_RAYS, |_, _| Some(0.0)), SLANT_RAYS);
        // Unknown lines are tried again after RETRY_SECS.
        let mut m = SlantLayer::default();
        m.steer(east(0.5), eye);
        for _ in 0..SLANT_LINES {
            m.sample(eye, SLANT_RAYS, |_, _| None);
        }
        assert_eq!(m.known(), 0);
        assert_eq!(m.sample(eye, SLANT_RAYS, |_, _| Some(0.0)), 0);
        m.age(RETRY_SECS);
        assert_eq!(m.sample(eye, SLANT_RAYS, |_, _| Some(0.0)), SLANT_RAYS);
    }

    /// A deck thicker than the grid's slab: under it near the rim with the wind blowing in, the
    /// rain's path runs into the deck's body; the layer has it sheltered.
    #[test]
    fn under_a_thick_deck_the_path_is_measured() {
        let eye = Vec3::new(0.0, 0.0, 150.0);
        // A concrete deck 200 thick (top 400) over x in [0, 512).
        let scene = Scene::new(0.0).with(Vec3::new(0.0, -5000.0, 200.0), Vec3::new(512.0, 5000.0, 400.0));
        let mut l = SlantLayer::default();
        // Wind blowing west: drops come in from the open side at +x.
        l.steer(-east(0.5), eye);
        fill(&mut l, &scene, eye);
        // 150 in from the rim, on the road: back up the path, the rim is reached at 300 high,
        // inside the deck's body.
        assert_eq!(l.answer(bevy(362.0, 0.0, 1.0), -east(0.5), || Some(400.0)), (0.0, 1.0));
        // 50 in: the path clears the deck's underside (100 high at the rim).
        assert_eq!(l.answer(bevy(462.0, 0.0, 1.0), -east(0.5), || Some(400.0)), (1.0, 1.0));
        // On the deck, beside it upwind, and in its lee (the wind carries the drops past it).
        assert_eq!(l.answer(bevy(300.0, 0.0, 401.0), -east(0.5), || Some(400.0)), (1.0, 1.0));
        assert_eq!(l.answer(bevy(560.0, 0.0, 1.0), -east(0.5), || Some(400.0)), (1.0, 1.0));
        assert_eq!(l.answer(bevy(-100.0, 0.0, 1.0), -east(0.5), || Some(400.0)), (0.0, 1.0));
        // A rain that strays from the measured line no longer holds there.
        let (_, hold) = l.answer(bevy(362.0, 0.0, 1.0), -east(0.5 - SLANT_TURN), || Some(400.0));
        assert!(hold < 1.0, "{hold}");
    }

    /// The ring wraps: a slot that belongs to another line is not read for this one.
    #[test]
    fn a_wrapped_slot_is_not_read() {
        let eye = Vec3::new(0.0, 0.0, 0.0);
        let scene = Scene::new(0.0).with(Vec3::new(-100.0, -100.0, 0.0), Vec3::new(100.0, 100.0, 300.0));
        let mut l = SlantLayer::default();
        l.steer(east(0.4), eye);
        fill(&mut l, &scene, eye);
        let span = SLANT_CELL * SLANT_SIDE as f32;
        assert_eq!(l.answer(bevy(0.0, 0.0, 1.0), east(0.4), || Some(300.0)), (0.0, 1.0));
        assert_eq!(l.answer(bevy(span, 0.0, 1.0), east(0.4), || Some(300.0)), (1.0, 0.0), "a ring away: not known");
        // Moved on: the lines left behind are new and not known.
        let far = Vec3::new(span * 0.75, 0.0, 0.0);
        l.sample(far, 1, |a, b| scene.cast(a, b));
        assert!(l.known() < SLANT_LINES);
        assert_eq!(l.answer(bevy(-span * 0.25 - 50.0, 0.0, 1.0), east(0.4), || Some(300.0)).1, 0.0);
    }

    /// The highest top is asked for only where an open line needs it; forgetting an empty layer
    /// changes nothing and leaves it empty.
    #[test]
    fn the_highest_top_is_asked_only_when_needed_and_an_empty_forget_is_nothing() {
        let mut asked = 0;
        let idle = SlantLayer::default();
        assert_eq!(idle.answer(bevy(0.0, 0.0, 1.0), east(0.4), || {
            asked += 1;
            Some(300.0)
        }), (1.0, 0.0));
        assert_eq!(asked, 0, "idle: never asked");
        let scene = Scene::new(0.0).with(Vec3::new(-100.0, -100.0, 0.0), Vec3::new(100.0, 100.0, 300.0));
        let mut l = SlantLayer::default();
        l.steer(east(0.4), Vec3::ZERO);
        fill(&mut l, &scene, Vec3::ZERO);
        l.answer(bevy(0.0, 0.0, 1.0), east(0.4), || {
            asked += 1;
            None
        });
        assert_eq!(asked, 0, "a sheltered line: never asked");
        l.answer(bevy(400.0, 0.0, 1.0), east(0.4), || {
            asked += 1;
            None
        });
        assert_eq!(asked, 1, "an open line: asked once");
        let mut empty = SlantLayer::default();
        let before = empty.generation();
        empty.forget();
        assert_eq!((empty.generation(), empty.known(), empty.anchor()), (before, 0, None));
        l.forget();
        assert_eq!(l.known(), 0);
        let after = l.generation();
        l.forget();
        assert_eq!(l.generation(), after, "forgotten twice: written once");
    }
}
