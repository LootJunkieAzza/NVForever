//! The player's footsteps in puddles (`graphics.rs` switch `advanced-weather`; docs/design/
//! weather-wind.md §4 "Wet ground"; weather phase 4, package 11). An engineering choice of
//! NVForever's own, not a fact about the original game [design; the puddle as a mask with
//! animated normals in place of a liquid, Weick and Zhou, "Simulating Tropical Weather in Far Cry
//! 6", GDC 2022, slides 57-58 / guide sections 23-24; impacts as events that spawn a response
//! where they land, slide 119 / guide section 43; no code or numbers taken. Footsteps disturbing
//! the puddles are an NVForever adaptation beyond the talk].
//!
//! - **When a foot falls**: the player's body in view tells each footfall (anim_sounds.rs
//!   [`PlayerFootstep`], its clips' `Left`/`Right` keys, first and third person alike); a landing
//!   after [`crate::anim_sounds::LAND_AIR`] seconds in the air is one too (the physics character's
//!   `grounded`, `air_time`, `vertical_speed`). Where no footfall has been told for
//!   [`FALLBACK_AFTER`] seconds (no body in view, a clip without keys), a step is taken every
//!   [`stride`] units walked on the ground instead. The foot is beside the feet's middle
//!   ([`FOOT_SIDE`]), left and right in turn, across the player's heading.
//! - **What counts** ([`PuddleSteps::footfall`]): not swimming (placed water's own ripples are
//!   ripples.rs's), not in the air (a landing excepted), moving at least [`STILL_SPEED`] (so not a
//!   foot planted while turning), at least [`MIN_GAP`] seconds and [`LEAST_MOVE`] units from the
//!   last footfall (two clips crossfading, a foot planted); then only where a puddle stands: the
//!   standing water there (rain_ground.rs `RainGround::wetness_at`, the map's own where it holds
//!   the place, as the wet pass shows it) fills the puddles' noise ([`puddle_at`], the CPU twin of
//!   rain_puddle.wesl `wet_puddle`) to at least [`STEP_IN`] at the foot. A dry cell makes no
//!   entry.
//! - **How strong** ([`gait_strength`], [`landing_strength`]): by the speed over the observed run
//!   speed, from [`STEP_LEAST`] when barely moving to 1 running; sneaking [`SNEAK_SHARE`] of that;
//!   a landing by how fast it came down; all times how deep in the puddle the foot is.
//! - **The rings**: the last [`SLOTS`] steps (a ring: the oldest replaced) go to the wet pass's
//!   uniform (rain_wet.rs `RainWet::steps`): the foot's world x, z, its age and its strength, the
//!   live ones (younger than [`RING_LIFE`]) first and their count in `look.z`. rain_wet.wesl adds
//!   their rings (rain_puddle.wesl `wet_step_rings`, closed form: two crests growing from the foot)
//!   to the puddles' water slope, on puddle pixels only: no new pass, no new texture.
//! - **The water pushed aside**: each step dips the ground map's cell under the foot
//!   (rain_ground.rs `RainGround::disturb`, its one owner): the water shown there falls a little
//!   and recovers exactly, never below 1 − `DIP_MOST` of what the cell holds.
//! - **For others** (the resource [`PuddleSteps`]): each step's serial, place, time, strength,
//!   standing water, puddle share, speed and whether it was a landing ([`Step`];
//!   [`PuddleSteps::since`]), for a splash of droplets (rain_impacts.rs may read them) and a wetter
//!   footstep sound (the sound package); and the boots' wetness ([`PuddleSteps::boots`]): soaked a
//!   little by each step, drying over [`BOOT_DRY_SECS`], for a later lower-body wetness (actor_wet
//!   keeps one store for the whole actor, so nothing here wets the body).
//! - **Off, reset**: Advanced weather off (or the wet ground's aid off) or another world: the list
//!   and the boots are emptied once and nothing more is done; indoors nothing is stepped; dry
//!   weather (nothing wet to show) costs one test. Stepped in PostUpdate after the ground's map
//!   (rain_ground.rs `update_ground`) and before the camera's uniform (rain_wet.rs
//!   `follow_camera`). Nothing is saved.
//!
//! Log lines: `puddle step: first (...)` once after each start or reset, `puddle step: boots wet
//! B` when the boots' wetness changes by a tenth at a step; each step at debug level.
//!
//! Cost [design; counted, not measured]: per frame while something is wet, a message count, a
//! few vector operations and, at a footfall (a few a second), one `wetness_at` (one cover query
//! and one bilinear read of the map), eight hashes of noise, one cell's texel. On the GPU, on
//! puddle pixels only with a live step, at most 8 steps of two crests (a length and two
//! exponentials each).

use crate::anim_sounds::PlayerFootstep;
use crate::rain_cover::RainCover;
use crate::rain_ground::RainGround;
use crate::rain_wet::{RainWetness, Turn, WetTurn};
use bevy::prelude::*;
use nvf_play::phys::PhysState;
use nvf_play::player::{Controls, MoveSpeeds, Player};

/// Steps kept and sent to the wet pass (rain_wet.wesl `STEP_SLOTS`) [design: a running player
/// lands about three a second, so this holds every ring alive].
pub const SLOTS: usize = 8;
/// The least time (seconds) and distance (units) between two footfalls that count [design: two
/// clips crossfading tell a step a frame or two apart; a planted foot does not move].
pub const MIN_GAP: f32 = 0.18;
pub const LEAST_MOVE: f32 = 10.0;
/// Below this speed (units a second) a footfall is a foot planted or a turn on the spot [design].
pub const STILL_SPEED: f32 = 15.0;
/// The least share of the foot's place under a puddle for a step in it [design].
pub const STEP_IN: f32 = 0.25;
/// A step's strength barely moving, and sneaking's share [design: running rings strongly,
/// walking clearly, sneaking faintly].
pub const STEP_LEAST: f32 = 0.2;
pub const SNEAK_SHARE: f32 = 0.4;
/// A landing's strength: whole from this speed down (units a second), never under the least
/// [design].
pub const LAND_FULL_SPEED: f32 = 600.0;
pub const LAND_LEAST: f32 = 0.5;
/// Seconds without a told footfall after which steps come from the distance walked [design].
pub const FALLBACK_AFTER: f64 = 2.0;
/// The distance walked a step (units) at walking and at running speed [design: about 0.7 m and
/// 1.7 m, 70 units a metre; the observed speeds over a step and a half to three a second].
pub const STRIDE_WALK: f32 = 48.0;
pub const STRIDE_RUN: f32 = 120.0;
/// A foot lies this far beside the feet's middle (units) [design].
pub const FOOT_SIDE: f32 = 6.0;
/// A move this long in one frame is no walk (a teleport, a load) [design].
pub const TELEPORT: f32 = 200.0;
/// The share of the boots' headroom a full step soaks, and their drying time (seconds to 1/e)
/// [design].
pub const BOOT_SOAK: f32 = 0.2;
pub const BOOT_DRY_SECS: f32 = 240.0;
/// A step's rings last this long (rain_puddle.wesl `STEP_RING_LIFE`).
pub const RING_LIFE: f32 = 1.6;

/// The rings' other constants (rain_puddle.wesl; a test ties them).
#[cfg(test)]
mod ring {
    pub const START: f32 = 5.0;
    pub const SPEED: f32 = 30.0;
    pub const WIDTH: f32 = 2.5;
    pub const GAP: f32 = 0.22;
    pub const SECOND: f32 = 0.55;
    pub const HEIGHT: f32 = 1.0;
}

/// The puddles' noise (rain_puddle.wesl `PUDDLE_*`; a test ties them).
const PUDDLE_LARGE: f32 = 700.0;
const PUDDLE_SMALL: f32 = 170.0;
const PUDDLE_LARGE_SHARE: f32 = 0.7;
const PUDDLE_EMPTY: f32 = 1.02;
const PUDDLE_FULL: f32 = 0.56;
const PUDDLE_SHORE: f32 = 0.03;
const PUDDLE_DAMP: f32 = 0.08;

fn unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// rain_puddle.wesl's noise, line for line. ------------------------------------------------------

/// `wet_hash` (PCG [documented: Jarzynski and Olano 2020, "Hash Functions for GPU Rendering",
/// JCGT 9(3)]).
fn wet_hash(n: u32) -> u32 {
    let state = n.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

/// `wet_cell_hash`.
fn wet_cell_hash(c: (i32, i32), seed: u32) -> u32 {
    wet_hash((c.0 as u32) ^ wet_hash((c.1 as u32) ^ wet_hash(seed)))
}

/// `wet_unit`.
fn wet_unit(h: u32) -> f32 {
    (h >> 8) as f32 / 16_777_216.0
}

/// `wet_noise`.
fn wet_noise(p: Vec2, seed: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let c = (i.x as i32, i.y as i32);
    let a = wet_unit(wet_cell_hash(c, seed));
    let (x1, y1) = (c.0.wrapping_add(1), c.1.wrapping_add(1));
    let b = wet_unit(wet_cell_hash((x1, c.1), seed));
    let d = wet_unit(wet_cell_hash((c.0, y1), seed));
    let e = wet_unit(wet_cell_hash((x1, y1), seed));
    let lo = a + (b - a) * u.x;
    let hi = d + (e - d) * u.x;
    lo + (hi - lo) * u.y
}

/// `wet_puddle`: at world (x, z) `xz` with standing water `w` 0..1, x how much of the ground is
/// under a puddle, y the damp band about it.
pub fn puddle_at(xz: Vec2, w: f32) -> Vec2 {
    if !xz.is_finite() {
        return Vec2::ZERO;
    }
    let n = PUDDLE_LARGE_SHARE * wet_noise(xz / PUDDLE_LARGE, 61) + (1.0 - PUDDLE_LARGE_SHARE) * wet_noise(xz / PUDDLE_SMALL, 62);
    let level = PUDDLE_EMPTY + (PUDDLE_FULL - PUDDLE_EMPTY) * unit(w);
    Vec2::new(smoothstep(level, level + PUDDLE_SHORE, n), smoothstep(level - PUDDLE_DAMP, level, n))
}

/// A step's strength at `speed` (units a second) on the ground, sneaking or not.
pub fn gait_strength(speed: f32, sneaking: bool) -> f32 {
    let gait = unit(speed / MoveSpeeds::OBSERVED.run);
    (STEP_LEAST + (1.0 - STEP_LEAST) * gait) * if sneaking { SNEAK_SHARE } else { 1.0 }
}

/// A landing's strength, having come down at `fall` units a second.
pub fn landing_strength(fall: f32) -> f32 {
    let fall = if fall.is_finite() { fall.max(0.0) } else { 0.0 };
    (fall / LAND_FULL_SPEED).clamp(LAND_LEAST, 1.0)
}

/// The distance walked a step at `speed` (units a second): [`STRIDE_WALK`] at the observed walk
/// and below, [`STRIDE_RUN`] at the run and above.
pub fn stride(speed: f32) -> f32 {
    let s = MoveSpeeds::OBSERVED;
    let t = if speed.is_finite() { ((speed - s.walk) / (s.run - s.walk)).clamp(0.0, 1.0) } else { 0.0 };
    STRIDE_WALK + (STRIDE_RUN - STRIDE_WALK) * t
}

/// One step in a puddle (module notes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// Counts every step since the start (never reset), so a reader takes each once.
    pub serial: u64,
    /// The foot (Bevy world).
    pub at: Vec3,
    /// When it landed: `Time<Virtual>`'s elapsed seconds.
    pub start: f64,
    /// 0..1: its rings' height and the water it pushes aside.
    pub strength: f32,
    /// The standing water 0..1 at the foot, as the wet pass shows it.
    pub water: f32,
    /// How much of the foot's place is under a puddle 0..1.
    pub puddle: f32,
    /// The player's speed over the ground, units a second.
    pub speed: f32,
    /// A landing from a jump or a fall.
    pub landing: bool,
}

/// What a footfall was: where and how the player was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Foot {
    /// The foot (Bevy world).
    pub at: Vec3,
    /// Over the ground, units a second.
    pub speed: f32,
    pub sneaking: bool,
    pub grounded: bool,
    pub swimming: bool,
    /// A landing: how fast it came down (units a second).
    pub landing: Option<f32>,
}

/// The recent steps in puddles and the boots' wetness (module notes): their one owner.
#[derive(Resource, Debug, Default)]
pub struct PuddleSteps {
    steps: [Option<Step>; SLOTS],
    /// The slot the next step takes (the oldest).
    next: usize,
    serial: u64,
    /// The last footfall that counted, wet or dry: its time and foot.
    last_fall: Option<(f64, Vec3)>,
    /// The boots' wetness at `boots_at`.
    boots: f32,
    boots_at: f64,
    /// Anything held (so emptying it again costs nothing).
    held: bool,
}

impl PuddleSteps {
    /// A footfall at `now` (`Time<Virtual>` seconds) with `water` (0..1) standing at the foot: the
    /// step in a puddle it makes, kept (the oldest replaced), or `None` (module notes, "What
    /// counts").
    pub fn footfall(&mut self, now: f64, foot: Foot, water: f32) -> Option<Step> {
        if !foot.at.is_finite() || !now.is_finite() || foot.swimming {
            return None;
        }
        let landing = foot.landing.filter(|v| v.is_finite());
        if !foot.grounded && landing.is_none() {
            return None;
        }
        let speed = if foot.speed.is_finite() { foot.speed.max(0.0) } else { 0.0 };
        if landing.is_none() && speed < STILL_SPEED {
            return None;
        }
        if let Some((t, at)) = self.last_fall {
            let soon = now >= t && now - t < f64::from(MIN_GAP);
            let planted = landing.is_none() && Vec2::new(foot.at.x - at.x, foot.at.z - at.z).length() < LEAST_MOVE;
            if soon || planted {
                return None;
            }
        }
        self.last_fall = Some((now, foot.at));
        self.held = true;
        let water = unit(water);
        let puddle = puddle_at(Vec2::new(foot.at.x, foot.at.z), water).x;
        if water <= 0.0 || puddle < STEP_IN {
            return None;
        }
        let strength = match landing {
            Some(fall) => landing_strength(fall),
            None => gait_strength(speed, foot.sneaking),
        } * (0.5 + 0.5 * puddle);
        self.serial += 1;
        let step = Step { serial: self.serial, at: foot.at, start: now, strength: unit(strength), water, puddle, speed, landing: landing.is_some() };
        self.steps[self.next] = Some(step);
        self.next = (self.next + 1) % SLOTS;
        let b = self.boots(now);
        self.boots = b + (1.0 - b) * BOOT_SOAK * step.strength;
        self.boots_at = now;
        Some(step)
    }

    /// The boots' wetness 0..1 at `now`: each step soaks [`BOOT_SOAK`] of what is left times its
    /// strength; they dry as e^(−t/[`BOOT_DRY_SECS`]).
    pub fn boots(&self, now: f64) -> f32 {
        if self.boots <= 0.0 {
            return 0.0;
        }
        let t = (now - self.boots_at).max(0.0);
        (f64::from(self.boots) * (-t / f64::from(BOOT_DRY_SECS)).exp()) as f32
    }

    /// The steps kept after `serial` (unordered; for a splash or a footstep's sound).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn since(&self, serial: u64) -> impl Iterator<Item = &Step> + '_ {
        self.steps.iter().flatten().filter(move |s| s.serial > serial)
    }

    /// The wet pass's slots at `now` (rain_wet.rs `RainWet::steps`): the live steps (younger than
    /// [`RING_LIFE`], of some strength) first, each the foot's world x, z, its age and strength;
    /// and how many.
    pub fn uniform(&self, now: f64) -> ([Vec4; SLOTS], usize) {
        let mut out = [Vec4::ZERO; SLOTS];
        let mut n = 0;
        for s in self.steps.iter().flatten() {
            let age = now - s.start;
            if (0.0..f64::from(RING_LIFE)).contains(&age) && s.strength > 0.0 && n < SLOTS {
                out[n] = Vec4::new(s.at.x, s.at.z, age as f32, s.strength.min(1.0));
                n += 1;
            }
        }
        (out, n)
    }

    /// Everything forgotten but the serial (another world, off).
    pub fn clear(&mut self) {
        let serial = self.serial;
        *self = PuddleSteps { serial, ..PuddleSteps::default() };
    }
}

/// What this frame does, by Advanced weather and the wet stores' turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing {
    /// Off or another world: emptied.
    Clear,
    /// Indoors: nothing stepped, the motion forgotten.
    Hold,
    /// Outdoors: the feet watched.
    Watch,
}

fn doing(advanced: bool, turn: Turn) -> Doing {
    if !advanced {
        return Doing::Clear;
    }
    match turn {
        Turn::Off | Turn::Reset => Doing::Clear,
        Turn::Hold => Doing::Hold,
        Turn::Step(..) => Doing::Watch,
    }
}

/// The feet between frames.
#[derive(Default)]
pub(crate) struct Feet {
    /// Last frame's feet (Bevy world).
    last: Option<Vec3>,
    /// Walked on the ground since the last footfall, units.
    walked: f32,
    /// When a footfall was last told.
    told: Option<f64>,
    /// In the air: the seconds and the fastest fall so far.
    air: Option<(f32, f32)>,
    /// The next foot is the left.
    left: bool,
    /// Logged: the first step, the boots' tenths.
    first_told: bool,
    boots_told: Option<i32>,
}

impl Feet {
    /// Motion forgotten (indoors, dry): no distance or landing carried across.
    fn forget(&mut self) {
        self.last = None;
        self.walked = 0.0;
        self.air = None;
    }

    /// One frame: the feet now (Bevy), on the ground or not, the seconds in the air and the
    /// vertical speed (units a second, up positive). The distance moved over the ground since
    /// the last frame (0 for a first frame or a jump past [`TELEPORT`]) and, on coming down after
    /// [`crate::anim_sounds::LAND_AIR`] seconds, the fastest fall.
    fn advance(&mut self, feet: Vec3, grounded: bool, air_time: f32, vertical: f32) -> (f32, Option<f32>) {
        let moved = self.last.map_or(0.0, |l| Vec2::new(feet.x - l.x, feet.z - l.z).length());
        let moved = if moved.is_finite() && moved <= TELEPORT { moved } else { 0.0 };
        self.last = Some(feet).filter(|f| f.is_finite());
        let landing = if grounded {
            self.walked += moved;
            self.air.take().filter(|(t, _)| *t >= crate::anim_sounds::LAND_AIR).map(|(_, fall)| fall)
        } else {
            let (t, fall) = self.air.unwrap_or((0.0, 0.0));
            let down = if vertical.is_finite() { (-vertical).max(0.0) } else { 0.0 };
            let air_time = if air_time.is_finite() { air_time } else { 0.0 };
            self.air = Some((t.max(air_time), fall.max(down)));
            None
        };
        (moved, landing)
    }

    /// Whether the distance walked makes a step: only while no footfall has been told for
    /// [`FALLBACK_AFTER`] seconds, on the ground, out of the water, moving.
    fn stride_due(&self, now: f64, speed: f32, grounded: bool, swimming: bool) -> bool {
        let telling = self.told.is_some_and(|t| (0.0..=FALLBACK_AFTER).contains(&(now - t)));
        !telling && grounded && !swimming && speed >= STILL_SPEED && self.walked >= stride(speed)
    }
}

/// Each frame (module notes): a footfall told, a landing or a stride walked, at a foot in a
/// puddle, makes a step: kept, its water at that cell dipped. After the ground's map is stepped,
/// before the camera's uniform takes the steps.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn follow_feet(
    mut steps: ResMut<PuddleSteps>,
    mut footfalls: MessageReader<PlayerFootstep>,
    (turn, wetness): (Res<WetTurn>, Res<RainWetness>),
    (ground, cover): (Option<ResMut<RainGround>>, Option<Res<RainCover>>),
    (player, phys, controls): (Option<Res<Player>>, Option<Res<PhysState>>, Option<Res<Controls>>),
    time: Res<Time<Virtual>>,
    mut track: Local<Feet>,
) {
    // Every frame, so a footfall from a dry spell is never taken later.
    let footfall = footfalls.read().count() > 0;
    match doing(crate::wind_field::advanced(), turn.0) {
        Doing::Clear => {
            if steps.held {
                steps.clear();
                *track = Feet::default();
            }
            return;
        }
        Doing::Hold => {
            track.forget();
            return;
        }
        Doing::Watch => {}
    }
    // Nothing wet to step in: one test.
    let wet_now = wetness.shows() || ground.as_deref().is_some_and(RainGround::shows);
    if !wet_now {
        track.forget();
        return;
    }
    let (Some(player), Some(mut ground), Some(cover)) = (player, ground, cover) else { return };
    let now = time.elapsed_secs_f64();
    let ch = phys.as_deref().and_then(|p| p.player.as_ref());
    let grounded = ch.is_none_or(|c| c.grounded);
    let swimming = ch.is_some_and(|c| c.swimming);
    let (air_time, vertical) = ch.map_or((0.0, 0.0), |c| (c.air_time, c.vertical_speed));
    // Game (x, y, z up) to Bevy (x, z, −y).
    let feet = Vec3::new(player.feet[0], player.feet[2], -player.feet[1]);
    let (moved, landing) = track.advance(feet, grounded, air_time, vertical);
    let dt = time.delta_secs();
    let speed = ch.map(|c| Vec2::from_array(c.velocity).length()).filter(|v| v.is_finite()).unwrap_or(if dt > 0.0 { moved / dt } else { 0.0 });
    if footfall {
        track.told = Some(now);
    }
    let by_stride = !footfall && track.stride_due(now, speed, grounded, swimming);
    let stepped = footfall || landing.is_some() || by_stride;
    if !stepped {
        return;
    }
    track.walked = 0.0;
    track.left = !track.left;
    // The foot: beside the feet's middle across the heading (compass: 0 north, game +y; the
    // right is game (cos, −sin), Bevy (cos, 0, sin)).
    let h = player.heading;
    let right = Vec3::new(h.cos(), 0.0, h.sin());
    let at = feet + right * if track.left { -FOOT_SIDE } else { FOOT_SIDE };
    let water = ground.wetness_at(at, &cover).water;
    let foot = Foot { at, speed, sneaking: controls.is_some_and(|c| c.sneaking), grounded, swimming, landing };
    let Some(step) = steps.footfall(now, foot, water) else { return };
    ground.disturb(Vec2::new(at.x, at.z), step.strength);
    debug!(
        "puddle step #{}: at ({:.0}, {:.0}), water {:.2}, puddle {:.2}, speed {:.0}, strength {:.2}{}",
        step.serial,
        step.at.x,
        step.at.z,
        step.water,
        step.puddle,
        step.speed,
        step.strength,
        if step.landing { ", landing" } else { "" }
    );
    if !track.first_told {
        track.first_told = true;
        info!("puddle step: first (water {:.2}, strength {:.2}, {})", step.water, step.strength, if footfall { "a told footfall" } else if by_stride { "the stride" } else { "a landing" });
    }
    let tenths = (steps.boots(now) * 10.0).round() as i32;
    if track.boots_told != Some(tenths) {
        track.boots_told = Some(tenths);
        info!("puddle step: boots wet {:.1}", steps.boots(now));
    }
}

/// Added with the wet ground (registered by the lead).
pub struct PuddleStepPlugin;

impl Plugin for PuddleStepPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PuddleSteps>()
            .add_message::<PlayerFootstep>()
            .add_systems(PostUpdate, follow_feet.after(crate::rain_ground::update_ground).before(crate::rain_wet::follow_camera));
    }
}

/// `ring_slope`: rain_puddle.wesl `wet_step_rings`, line for line (for the tests).
#[cfg(test)]
fn ring_radius(a: f32) -> f32 {
    ring::START + a * ring::SPEED
}

#[cfg(test)]
fn ring_slope(d: Vec2, age: f32, strength: f32) -> Vec2 {
    let alive = (0.0..RING_LIFE).contains(&age) && strength > 0.0;
    if !alive {
        return Vec2::ZERO;
    }
    let r = d.length();
    if r < 1.0e-3 || r > ring::START + RING_LIFE * ring::SPEED + 3.0 * ring::WIDTH {
        return Vec2::ZERO;
    }
    let life = 1.0 - age / RING_LIFE;
    let mut slope = 0.0;
    for k in 0..2 {
        let a = age - k as f32 * ring::GAP;
        if a < 0.0 {
            continue;
        }
        let x = (r - ring_radius(a)) / ring::WIDTH;
        slope += -2.0 * x * (-x * x).exp() / ring::WIDTH * if k == 1 { ring::SECOND } else { 1.0 };
    }
    d / r * (slope * life * life * strength.min(1.0) * ring::HEIGHT)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The value of `const NAME: f32 = v;` in a shader's source.
    fn shader_f32(source: &str, name: &str) -> f32 {
        let head = format!("const {name}: f32 = ");
        let line = source.lines().find(|l| l.starts_with(&head)).unwrap_or_else(|| panic!("{name}"));
        line[head.len()..].trim_end_matches(';').trim().parse().unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn walking(at: Vec3) -> Foot {
        Foot { at, speed: MoveSpeeds::OBSERVED.walk, sneaking: false, grounded: true, swimming: false, landing: None }
    }

    /// Places (Bevy) where full water makes a deep puddle, `apart` units from each other.
    fn wet_places(n: usize, apart: f32) -> Vec<Vec3> {
        let mut found: Vec<Vec3> = Vec::new();
        for j in 0..300 {
            for i in 0..300 {
                let p = Vec3::new(i as f32 * 15.0 - 2250.0, 0.0, j as f32 * 15.0 - 2250.0);
                if puddle_at(Vec2::new(p.x, p.z), 1.0).x > 0.9 && found.iter().all(|q| q.distance(p) >= apart) {
                    found.push(p);
                    if found.len() == n {
                        return found;
                    }
                }
            }
        }
        panic!("only {} wet places found", found.len());
    }

    /// The CPU's noise is rain_puddle.wesl's: the same constants and the same lines.
    #[test]
    fn the_puddle_twin_is_the_shaders() {
        let source = include_str!("rain_puddle.wesl").replace("\r\n", "\n");
        for (name, value) in [
            ("PUDDLE_LARGE", PUDDLE_LARGE),
            ("PUDDLE_SMALL", PUDDLE_SMALL),
            ("PUDDLE_LARGE_SHARE", PUDDLE_LARGE_SHARE),
            ("PUDDLE_EMPTY", PUDDLE_EMPTY),
            ("PUDDLE_FULL", PUDDLE_FULL),
            ("PUDDLE_SHORE", PUDDLE_SHORE),
            ("PUDDLE_DAMP", PUDDLE_DAMP),
        ] {
            assert_eq!(shader_f32(&source, name), value, "{name}");
        }
        for line in [
            "let state = n * 747796405u + 2891336453u;",
            "let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;",
            "return (word >> 22u) ^ word;",
            "return wet_hash(bitcast<u32>(c.x) ^ wet_hash(bitcast<u32>(c.y) ^ wet_hash(seed)));",
            "return f32(h >> 8u) / 16777216.0;",
            "let n = PUDDLE_LARGE_SHARE * wet_noise(xz / PUDDLE_LARGE, 61u) + (1.0 - PUDDLE_LARGE_SHARE) * wet_noise(xz / PUDDLE_SMALL, 62u);",
            "return mix(PUDDLE_EMPTY, PUDDLE_FULL, clamp(w, 0.0, 1.0));",
            "return vec2<f32>(smoothstep(level, level + PUDDLE_SHORE, n), smoothstep(level - PUDDLE_DAMP, level, n));",
        ] {
            assert!(source.contains(line), "{line}");
        }
        // The noise within 0..1; dry: no puddle anywhere.
        for k in 0..2000 {
            let p = Vec2::new(k as f32 * 37.3 - 30_000.0, k as f32 * -21.7 + 900.0);
            let n = wet_noise(p / 100.0, 61);
            assert!((0.0..=1.0).contains(&n), "{p}: {n}");
            assert_eq!(puddle_at(p, 0.0).x, 0.0, "{p}");
        }
    }

    /// A footfall where the water stands makes an entry; the same place dry, or between the
    /// puddles, none.
    #[test]
    fn a_step_in_water_makes_an_entry_and_a_dry_one_none() {
        let p = wet_places(1, 0.0)[0];
        let mut s = PuddleSteps::default();
        let step = s.footfall(10.0, walking(p), 1.0).expect("a step in a puddle");
        assert_eq!((step.serial, step.at, step.start), (1, p, 10.0));
        assert!(step.puddle > 0.9 && step.water == 1.0 && step.strength > 0.0 && !step.landing);
        let mut dry = PuddleSteps::default();
        assert_eq!(dry.footfall(10.0, walking(p), 0.0), None, "no water: no entry");
        assert_eq!(dry.since(0).count(), 0);
        // Between puddles at little water.
        let mut between = PuddleSteps::default();
        let mut q = Vec3::new(0.0, 0.0, 0.0);
        for k in 0..10_000 {
            q = Vec3::new(k as f32 * 13.0, 0.0, 7.0);
            if puddle_at(Vec2::new(q.x, q.z), 0.3).x == 0.0 {
                break;
            }
        }
        assert_eq!(between.footfall(10.0, walking(q), 0.3), None);
        // The map's own water: a soaked map gives the entry, an empty one none.
        use crate::rain_cover::Exposure;
        use crate::rain_ground::Probe;
        let mut g = RainGround::default();
        g.step(Vec2::new(p.x, p.z), (0.0, 0.0, 0.0), (RainWetness { film: 1.0, water: 1.0 }, Vec2::ZERO), crate::rain_ground::CELLS, |_| Probe { exposure: Exposure::new(1.0, 1.0), share: 1.0 });
        let water = g.held_at(p, Some(0.0)).0.water;
        assert!(water > 0.95, "{water}");
        assert!(PuddleSteps::default().footfall(1.0, walking(p), water).is_some());
        assert!(PuddleSteps::default().footfall(1.0, walking(p), RainGround::default().held_at(p, Some(0.0)).0.water).is_none());
    }

    /// The list holds `SLOTS`; the oldest is replaced; serials go on.
    #[test]
    fn the_list_is_capped_and_the_oldest_replaced() {
        let places = wet_places(SLOTS + 5, 20.0);
        let mut s = PuddleSteps::default();
        for (k, p) in places.iter().enumerate() {
            s.footfall(k as f64 * 0.5, walking(*p), 1.0).expect("each a step");
        }
        let mut serials: Vec<u64> = s.since(0).map(|x| x.serial).collect();
        serials.sort_unstable();
        assert_eq!(serials, ((6..=13).collect::<Vec<u64>>()));
        assert_eq!(s.since(11).count(), 2);
        s.clear();
        assert_eq!(s.since(0).count(), 0);
        let again = s.footfall(100.0, walking(places[0]), 1.0).unwrap();
        assert_eq!(again.serial, 14, "the serial goes on across a reset");
    }

    /// Running rings more than walking, walking more than sneaking; standing, a planted foot,
    /// the air, the water and a footfall told twice make none; a landing does.
    #[test]
    fn strength_follows_the_gait_and_still_feet_make_none() {
        let speeds = MoveSpeeds::OBSERVED;
        let (run, walk, sneak) = (gait_strength(speeds.run, false), gait_strength(speeds.walk, false), gait_strength(speeds.walk * 0.6, true));
        assert!(run > walk && walk > sneak && sneak > 0.0, "{run} {walk} {sneak}");
        assert!((run - 1.0).abs() < 1e-6, "{run}");
        let places = wet_places(3, 30.0);
        let p = places[0];
        let mut s = PuddleSteps::default();
        assert_eq!(s.footfall(1.0, Foot { speed: 0.0, ..walking(p) }, 1.0), None, "standing still");
        assert_eq!(s.footfall(1.0, Foot { grounded: false, ..walking(p) }, 1.0), None, "in the air");
        assert_eq!(s.footfall(1.0, Foot { swimming: true, ..walking(p) }, 1.0), None, "swimming");
        let first = s.footfall(1.0, walking(p), 1.0).unwrap();
        assert_eq!(s.footfall(1.05, walking(places[1]), 1.0), None, "told twice within the gap");
        assert_eq!(s.footfall(2.0, walking(p + Vec3::X * 3.0), 1.0), None, "a planted foot");
        let ran = s.footfall(3.0, Foot { speed: speeds.run, ..walking(places[1]) }, 1.0).unwrap();
        assert!(ran.strength > first.strength);
        // A landing in place counts, the harder the stronger.
        let soft = s.footfall(4.0, Foot { speed: 0.0, grounded: true, landing: Some(100.0), ..walking(places[1]) }, 1.0).unwrap();
        let hard = s.footfall(5.0, Foot { speed: 0.0, landing: Some(900.0), ..walking(places[1]) }, 1.0).unwrap();
        assert!(soft.landing && hard.landing && hard.strength > soft.strength, "{soft:?} {hard:?}");
        assert_eq!(landing_strength(f32::NAN), LAND_LEAST);
        // Not a number anywhere: none.
        assert_eq!(s.footfall(f64::NAN, walking(places[2]), 1.0), None);
        assert_eq!(s.footfall(9.0, walking(Vec3::NAN), 1.0), None);
    }

    /// The rings' closed form: nothing before the step, after its life, at no strength or beyond
    /// the outer ring; the first crest at its radius; fading with age; linear in the strength;
    /// never steeper than the composite's bound.
    #[test]
    fn the_rings_follow_their_closed_form() {
        let d = Vec2::new(20.0, 0.0);
        assert_eq!(ring_slope(d, -0.01, 1.0), Vec2::ZERO);
        assert_eq!(ring_slope(d, RING_LIFE, 1.0), Vec2::ZERO);
        assert_eq!(ring_slope(d, 0.5, 0.0), Vec2::ZERO);
        assert_eq!(ring_slope(Vec2::new(500.0, 0.0), 0.5, 1.0), Vec2::ZERO);
        assert_eq!(ring_slope(Vec2::ZERO, 0.5, 1.0), Vec2::ZERO);
        // Before the second ring starts: the crest (zero slope between the two steepest sides)
        // at the first radius.
        for age in [0.05_f32, 0.15] {
            let r = ring_radius(age);
            let at = |x: f32| ring_slope(Vec2::new(x, 0.0), age, 1.0).x;
            assert!(at(r).abs() < 1e-5, "{age}");
            assert!(at(r - ring::WIDTH * 0.7) > 0.0 && at(r + ring::WIDTH * 0.7) < 0.0, "{age}: rising inside, falling outside");
        }
        // The radius grows with age; the steepest side fades.
        assert!(ring_radius(1.0) > ring_radius(0.5));
        let steep = |age: f32| ring_slope(Vec2::new(ring_radius(age) - ring::WIDTH * std::f32::consts::FRAC_1_SQRT_2, 0.0), age, 1.0).length();
        assert!(steep(0.1) > steep(0.8) && steep(0.8) > steep(1.4) && steep(1.4) > 0.0);
        // Linear in the strength, capped at 1.
        let full = ring_slope(d, 0.4, 1.0);
        assert!((ring_slope(d, 0.4, 0.5) - full * 0.5).length() < 1e-6);
        assert_eq!(ring_slope(d, 0.4, 3.0), full);
        // Never past the composite's bound (rain_wet.wesl STEP_SLOPE_MOST, 0.6), one step alone.
        for i in 0..400 {
            for a in 0..32 {
                let s = ring_slope(Vec2::new(i as f32 * 0.2, 0.0), a as f32 * 0.05, 1.0).length();
                assert!(s < 0.6, "{i} {a}: {s}");
            }
        }
    }

    /// rain_puddle.wesl's rings are these: the same constants and the same lines.
    #[test]
    fn the_shaders_rings_are_the_twins() {
        let source = include_str!("rain_puddle.wesl").replace("\r\n", "\n");
        for (name, value) in [
            ("STEP_RING_START", ring::START),
            ("STEP_RING_SPEED", ring::SPEED),
            ("STEP_RING_WIDTH", ring::WIDTH),
            ("STEP_RING_LIFE", RING_LIFE),
            ("STEP_RING_GAP", ring::GAP),
            ("STEP_RING_SECOND", ring::SECOND),
            ("STEP_RING_HEIGHT", ring::HEIGHT),
        ] {
            assert_eq!(shader_f32(&source, name), value, "{name}");
        }
        for line in [
            "fn wet_step_rings(d: vec2<f32>, age: f32, strength: f32) -> vec2<f32> {",
            "if !(age >= 0.0 && age < STEP_RING_LIFE && strength > 0.0) {",
            "if r < 1.0e-3 || r > STEP_RING_START + STEP_RING_LIFE * STEP_RING_SPEED + 3.0 * STEP_RING_WIDTH {",
            "let life = 1.0 - age / STEP_RING_LIFE;",
            "for (var k = 0u; k < 2u; k++) {",
            "let a = age - f32(k) * STEP_RING_GAP;",
            "let x = (r - (STEP_RING_START + a * STEP_RING_SPEED)) / STEP_RING_WIDTH;",
            "slope += -2.0 * x * exp(-x * x) / STEP_RING_WIDTH * select(1.0, STEP_RING_SECOND, k == 1u);",
            "return d / r * (slope * life * life * min(strength, 1.0) * STEP_RING_HEIGHT);",
        ] {
            assert!(source.contains(line), "{line}");
        }
        assert!(!source.contains("@group") && !source.contains("@binding"), "still no bindings of its own");
    }

    /// The uniform: the live steps first with their ages on the virtual clock, the expired and
    /// the not yet landed left out; a pause (the same clock) holds them.
    #[test]
    fn the_uniform_packs_the_live_steps() {
        let places = wet_places(4, 20.0);
        let mut s = PuddleSteps::default();
        for (k, p) in places.iter().enumerate() {
            s.footfall(10.0 + k as f64 * 0.5, walking(*p), 1.0).unwrap();
        }
        // At 11.7: the first (age 1.7) is past its life; the others 1.2, 0.7, 0.2.
        let (slots, n) = s.uniform(11.7);
        assert_eq!(n, 3);
        let mut ages: Vec<f32> = slots[..n].iter().map(|v| v.z).collect();
        ages.sort_by(f32::total_cmp);
        for (a, want) in ages.iter().zip([0.2, 0.7, 1.2]) {
            assert!((a - want).abs() < 1e-5, "{ages:?}");
        }
        assert!(slots[n..].iter().all(|v| *v == Vec4::ZERO));
        let v = slots.iter().find(|v| (v.z - 0.2).abs() < 1e-5).unwrap();
        assert_eq!((v.x, v.y), (places[3].x, places[3].z), "world x, z");
        assert!(v.w > 0.0 && v.w <= 1.0);
        assert_eq!(s.uniform(11.7), s.uniform(11.7), "the same clock, the same ages");
        assert_eq!(s.uniform(5.0).1, 0, "none yet landed");
        assert_eq!(s.uniform(100.0).1, 0, "all gone");
        assert_eq!(PuddleSteps::default().uniform(0.0).1, 0);
    }

    /// The boots soak at each step, by its strength, never past 1, and dry exactly with time.
    #[test]
    fn the_boots_soak_and_dry() {
        let places = wet_places(12, 20.0);
        let mut s = PuddleSteps::default();
        let mut last = 0.0;
        for (k, p) in places.iter().enumerate() {
            let t = k as f64 * 0.2;
            s.footfall(t, Foot { speed: MoveSpeeds::OBSERVED.run, ..walking(*p) }, 1.0).unwrap();
            let b = s.boots(t);
            assert!(b > last && b < 1.0, "{k}: {b}");
            last = b;
        }
        let t = (places.len() - 1) as f64 * 0.2;
        let later = s.boots(t + f64::from(BOOT_DRY_SECS));
        assert!((later - last * (-1.0f32).exp()).abs() < 1e-5, "{later} {last}");
        s.clear();
        assert_eq!(s.boots(t), 0.0);
    }

    /// Off (Advanced weather off, the aid's off) and another world empty; indoors holds; only
    /// outdoors watches the feet.
    #[test]
    fn off_is_off_and_a_travel_resets() {
        assert_eq!(doing(false, Turn::Step(1.0, 0.0, 0.016)), Doing::Clear);
        assert_eq!(doing(true, Turn::Off), Doing::Clear);
        assert_eq!(doing(true, Turn::Reset), Doing::Clear);
        assert_eq!(doing(true, Turn::Hold), Doing::Hold);
        assert_eq!(doing(true, Turn::Step(0.0, 0.0, 0.016)), Doing::Watch);
        let p = wet_places(1, 0.0)[0];
        let mut s = PuddleSteps::default();
        s.footfall(1.0, walking(p), 1.0).unwrap();
        assert!(s.held && s.uniform(1.1).1 == 1);
        s.clear();
        assert!(!s.held && s.uniform(1.1).1 == 0 && s.boots(1.1) == 0.0 && s.last_fall.is_none());
    }

    /// The feet: the ground walked counts, a teleport does not; a landing after long enough in
    /// the air reports its fastest fall, a hop none; the stride stands in only while no footfall
    /// is told.
    #[test]
    fn the_feet_tell_landings_and_the_stride_stands_in() {
        let mut f = Feet::default();
        assert_eq!(f.advance(Vec3::ZERO, true, 0.0, 0.0), (0.0, None));
        assert_eq!(f.advance(Vec3::new(30.0, 0.0, 40.0), true, 0.0, 0.0), (50.0, None));
        assert_eq!(f.advance(Vec3::new(5000.0, 0.0, 40.0), true, 0.0, 0.0).0, 0.0, "a teleport");
        assert_eq!(f.walked, 50.0);
        // A jump: up, then down fast, half a second in the air.
        f.advance(Vec3::new(5000.0, 10.0, 40.0), false, 0.2, 200.0);
        f.advance(Vec3::new(5000.0, 5.0, 40.0), false, 0.5, -450.0);
        let (_, landing) = f.advance(Vec3::new(5000.0, 0.0, 40.0), true, 0.0, 0.0);
        assert_eq!(landing, Some(450.0));
        // A hop under the landing's time: none.
        f.advance(Vec3::new(5000.0, 3.0, 40.0), false, 0.1, -100.0);
        assert_eq!(f.advance(Vec3::new(5000.0, 0.0, 40.0), true, 0.0, 0.0).1, None);
        // The stride: due when walked far enough and no footfall told lately.
        let run = MoveSpeeds::OBSERVED.run;
        f.walked = STRIDE_RUN + 1.0;
        assert!(f.stride_due(10.0, run, true, false));
        assert!(!f.stride_due(10.0, run, false, false) && !f.stride_due(10.0, run, true, true) && !f.stride_due(10.0, 0.0, true, false));
        f.told = Some(9.0);
        assert!(!f.stride_due(10.0, run, true, false), "footfalls are told: no stride");
        assert!(f.stride_due(9.0 + FALLBACK_AFTER + 0.1, run, true, false), "none told for a while: the stride");
        f.walked = STRIDE_WALK - 1.0;
        assert!(!f.stride_due(100.0, MoveSpeeds::OBSERVED.walk, true, false));
        assert!(stride(run) == STRIDE_RUN && stride(0.0) == STRIDE_WALK && stride(f32::NAN) == STRIDE_WALK);
        f.forget();
        assert!(f.last.is_none() && f.walked == 0.0 && f.air.is_none());
    }

    /// Stepped after the ground's map and before the camera's uniform; the footfall message is
    /// registered here too (it is anim_sounds.rs's, added only with `--play`).
    #[test]
    fn the_steps_follow_the_ground_and_feed_the_camera() {
        let source = include_str!("puddle_step.rs");
        assert!(source.contains(concat!(".add_systems(PostUpdate, follow_", "feet.after(crate::rain_ground::update_ground).before(crate::rain_wet::follow_camera));")));
        assert!(source.contains(concat!(".add_message::<Player", "Footstep>()")));
        assert_eq!(SLOTS, 8, "rain_wet.wesl's array");
    }
}
