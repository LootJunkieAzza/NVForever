//! Where the weather's drops cannot fall: the highest solid surface around the camera, so
//! that drops below it are not drawn (docs/design/weather-wind.md §4, "Roofs").
//!
//! - **The grid.** [`SIDE`] x [`SIDE`] squares of [`SQUARE`] units, fixed in the world and
//!   kept about the camera as a ring (a square's slot is its index modulo [`SIDE`] both
//!   ways), so moving on gives up the squares left behind and takes the new ones as not
//!   known, without moving the rest. Game space: x, y across, z up.
//! - **A sample** is one ray straight down through a square's centre, from [`RAY_RISE`]
//!   above the camera, against the static collision buildings and terrain use: no actors,
//!   no loose bodies, nothing the camera and sight pass through, no invisible walls
//!   (`fnv_phys::layers::melee_ignores`). Its first hit is the square's surface.
//! - **Known or not.** A square is known once a ray hit something there. Not known: never
//!   sampled, no hit, a cell not loaded yet, a ray that began inside something. Drops over
//!   a square not known draw as before; over a known one they go below its surface (less
//!   [`MARGIN`]). Under a roof or a bridge it is dry, and no streak runs through the
//!   ground; a camera under a roof still sees the rain over the open squares beyond.
//! - **Rays a frame**: at most [`RAYS_PER_FRAME`], squares never sampled nearest the camera
//!   first, then the oldest due again: known ones every [`REFRESH_SECS`] (doors, script
//!   changes), the others every [`RETRY_SECS`]. Only while the weather's precipitation falls
//!   outdoors, or with Advanced weather while any rain or snow falls (rain_streaks.rs reads
//!   the grid as a texture, [`CoverGrid::texels`]).
//! - **A world change** (a travel, another worldspace or interior) forgets every square;
//!   collision streamed in (`PhysState::refs_built` grew) makes every known square due
//!   again but keeps its height until the new sample.
//! - **Never waits for physics**: no physics state, or its step still running off the
//!   frame's chain (`DeferredWorld::pending`), and no ray is cast that frame.
//! - **Limits** [design]: one sample a square, so a square half under a roof edge is wholly
//!   roofed or wholly open as its centre is, and a lamp post or a sign standing at a
//!   square's centre roofs the square. A camera on a bridge sees the rain fall past the
//!   deck where the deck's squares end; under it the deck's squares are dry.
//!
//! Cost a frame: a pass over the [`SQUARES`] slots to pick the rays, and at most
//! [`RAYS_PER_FRAME`] vertical rays; each weather drop looks up its square (a division and
//! a compare). Nothing measured yet.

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
/// Rays cast a frame at most [design: the whole grid in about half a second at 60 frames].
pub const RAYS_PER_FRAME: usize = 16;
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

#[derive(Clone, Copy, Debug, PartialEq)]
struct Square {
    /// Its place on the world's lattice of squares.
    at: (i32, i32),
    /// Its surface's height; `None`: not known.
    height: Option<f32>,
    /// Seconds since it was sampled; infinite: never.
    since: f32,
}

/// The ring of squares about the camera (module notes).
#[derive(Clone, Debug)]
pub struct CoverGrid {
    squares: Vec<Option<Square>>,
    /// The square the camera was in when the ring was last moved.
    centre: Option<(i32, i32)>,
    /// The squares to sample this frame ([`CoverGrid::plan`]): (rank, key, slot).
    order: Vec<(u8, f32, usize)>,
}

impl Default for CoverGrid {
    fn default() -> Self {
        CoverGrid { squares: vec![None; SQUARES], centre: None, order: Vec::new() }
    }
}

/// The square holding (x, y); `None` for a value not finite or out of range.
fn square_of(x: f32, y: f32) -> Option<(i32, i32)> {
    let (a, b) = ((x / SQUARE).floor(), (y / SQUARE).floor());
    let range = -1.0e9..1.0e9;
    (range.contains(&a) && range.contains(&b)).then_some((a as i32, b as i32))
}

fn slot(at: (i32, i32)) -> usize {
    (at.1.rem_euclid(SIDE) * SIDE + at.0.rem_euclid(SIDE)) as usize
}

fn centre_of(at: (i32, i32)) -> Vec2 {
    Vec2::new((at.0 as f32 + 0.5) * SQUARE, (at.1 as f32 + 0.5) * SQUARE)
}

impl CoverGrid {
    /// The known surface's height over (x, y), game space.
    pub fn height(&self, x: f32, y: f32) -> Option<f32> {
        let at = square_of(x, y)?;
        self.squares.get(slot(at)).copied().flatten().filter(|s| s.at == at).and_then(|s| s.height)
    }

    /// The grid as the rain streaks' cover texture has it (rain_streaks.wesl `streak_covered`):
    /// one texel a slot, the texel (column, row) = (x, y) of the square modulo [`SIDE`], so the
    /// slot of [`slot`]; each the surface's height less [`MARGIN`], the square's x and y (the
    /// shader checks that the slot holds the drop's own square) and 1, or all 0 where not known.
    pub fn texels(&self) -> Vec<[f32; 4]> {
        self.squares
            .iter()
            .map(|s| match s {
                Some(Square { at, height: Some(h), .. }) => [h - MARGIN, at.0 as f32, at.1 as f32, 1.0],
                _ => [0.0; 4],
            })
            .collect()
    }

    /// The squares known now.
    pub fn known(&self) -> usize {
        self.squares.iter().flatten().filter(|s| s.height.is_some()).count()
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
        for dy in -half..SIDE - half {
            for dx in -half..SIDE - half {
                let at = (c.0 + dx, c.1 + dy);
                let s = &mut self.squares[slot(at)];
                if s.is_none_or(|s| s.at != at) {
                    *s = Some(Square { at, height: None, since: f32::INFINITY });
                }
            }
        }
    }

    /// Every square not known and never sampled (a world change).
    pub fn forget(&mut self) {
        self.squares.fill(None);
        self.centre = None;
    }

    /// Every square due for a sample at once, known heights kept until then.
    pub fn stale(&mut self) {
        for s in self.squares.iter_mut().flatten() {
            s.since = s.since.max(REFRESH_SECS);
        }
    }

    /// `dt` seconds on.
    pub fn age(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 {
            for s in self.squares.iter_mut().flatten() {
                s.since += dt;
            }
        }
    }

    /// The slots to sample now, at most `budget`: never sampled nearest `eye` first, then
    /// the ones due again, oldest first.
    pub fn plan(&mut self, eye: Vec2, budget: usize) -> impl Iterator<Item = (usize, Vec2)> + '_ {
        self.order.clear();
        for (i, s) in self.squares.iter().enumerate() {
            let Some(s) = s else { continue };
            let every = if s.height.is_some() { REFRESH_SECS } else { RETRY_SECS };
            if s.since.is_infinite() {
                self.order.push((0, centre_of(s.at).distance_squared(eye), i));
            } else if s.since >= every {
                self.order.push((1, -s.since, i));
            }
        }
        let rank = |a: &(u8, f32, usize), b: &(u8, f32, usize)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2));
        if self.order.len() > budget && budget > 0 {
            self.order.select_nth_unstable_by(budget - 1, rank);
        }
        self.order.truncate(budget);
        self.order.sort_unstable_by(rank);
        let squares = &self.squares;
        self.order.iter().filter_map(move |&(.., i)| squares[i].map(|s| (i, centre_of(s.at))))
    }

    /// What the ray through slot `i`'s centre found: the surface's height, or `None`.
    pub fn put(&mut self, i: usize, height: Option<f32>) {
        if let Some(Some(s)) = self.squares.get_mut(i) {
            s.height = height.filter(|h| h.is_finite());
            s.since = 0.0;
        }
    }

    /// Sample at most `budget` squares about `eye` (game space) with `sample` (a square's
    /// centre to the height found there); the samples taken.
    pub fn sample(&mut self, eye: Vec2, budget: usize, mut sample: impl FnMut(Vec2) -> Option<f32>) -> usize {
        self.follow(eye);
        let picked: Vec<(usize, Vec2)> = self.plan(eye, budget).collect();
        for &(i, at) in &picked {
            let h = sample(at);
            self.put(i, h);
        }
        picked.len()
    }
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
    /// The known surface's height over (x, y), game space.
    pub fn height(&self, x: f32, y: f32) -> Option<f32> {
        self.grid.height(x, y)
    }

    /// Whether a drop at `pos` (game space) is under known cover by more than [`MARGIN`].
    pub fn covers(&self, pos: Vec3) -> bool {
        if !crate::wind_field::advanced() {
            return false;
        }
        self.height(pos.x, pos.y).is_some_and(|h| pos.z < h - MARGIN)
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
        self.grid.forget();
        self.world = None;
    }
}

/// The surface a downward ray's hit gives: none when the ray began inside something.
fn surface(hit: Option<fnv_phys::RayHit>) -> Option<f32> {
    hit.filter(|h| h.distance > INSIDE).map(|h| h.point[2]).filter(|z| z.is_finite())
}

/// Sample the squares about the camera while the weather's precipitation falls outdoors.
pub fn update_cover(
    mut cover: ResMut<RainCover>,
    phys: Option<ResMut<PhysState>>,
    fx: Option<Res<crate::weather_fx::WeatherFx>>,
    sky: Option<Res<crate::sky::SkyState>>,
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
    let falling = (fx.is_some_and(|f| f.precipitation_falls()) || streaks) && sky.is_some_and(|s| s.interior.is_none());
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

    /// Fills the grid about `eye` with `ground` everywhere and `roof` over the squares whose
    /// centres lie in `roofed`.
    fn fill(grid: &mut CoverGrid, eye: Vec2, ground: f32, roof: (f32, std::ops::Range<f32>)) {
        for _ in 0..SQUARES {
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
        // Beyond the ring: not known, though its slot is.
        assert_eq!(g.height(-70.0 + SQUARE * SIDE as f32, 300.0), None);
        // Moved five squares east: the five columns left behind are new squares, not known;
        // the rest keep their heights.
        let east = eye + Vec2::new(SQUARE * 5.0, 0.0);
        g.follow(east);
        assert_eq!(g.known(), SQUARES - 5 * SIDE as usize);
        assert_eq!(g.height(east.x, east.y), Some(10.0));
        assert_eq!(g.height(east.x + SQUARE * 11.0, east.y), None, "a new square");
        assert_eq!(g.height(eye.x - SQUARE * 12.0, eye.y), None, "left behind");
        assert_eq!(g.height(f32::NAN, 0.0), None);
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
        // Nothing due: no rays. Then the refresh, oldest first, within the budget.
        assert_eq!(g.sample(eye, RAYS_PER_FRAME, |_| Some(0.0)), 0);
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
            c.observe(k, 9);
            assert_eq!(c.grid.known(), 0, "{k:?}");
            assert_eq!(c.height(0.0, 0.0), None);
        }
    }

    /// The texels hold each known square at its ring slot, with its own place for the
    /// shader's check, and nothing where not known.
    #[test]
    fn the_texels_hold_each_square_at_its_slot() {
        let mut g = CoverGrid::default();
        let eye = Vec2::new(-700.0, 1300.0);
        fill(&mut g, eye, 50.0, (300.0, -900.0..-500.0));
        let texels = g.texels();
        assert_eq!(texels.len(), SQUARES);
        for (x, y) in [(-700.0, 1300.0), (-2000.0, 100.0), (600.0, 2400.0), (-640.0, 1300.0)] {
            let at = square_of(x, y).unwrap();
            let t = texels[slot(at)];
            assert_eq!((t[1], t[2], t[3]), (at.0 as f32, at.1 as f32, 1.0), "{x} {y}");
            assert_eq!(t[0], g.height(x, y).unwrap() - MARGIN);
        }
        // Texel (column, row) = the square's (x, y) modulo SIDE.
        let at = square_of(-2000.0, 100.0).unwrap();
        assert_eq!(slot(at), (at.1.rem_euclid(SIDE) * SIDE + at.0.rem_euclid(SIDE)) as usize);
        g.forget();
        assert!(g.texels().iter().all(|t| *t == [0.0; 4]));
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
