//! Water optics for wet ground in the rain (docs/design/weather-wind.md §4 "Wet ground"): the
//! moving surface of the puddles and what they reflect, as shader functions the wet pass
//! (rain_wet.wesl) calls. The module rain_optics.wesl, imported as `nvforever::rain_optics`,
//! has no bindings: each function takes the textures it reads. Its CPU twins here (under test)
//! run the same arithmetic for the tests. An engineering choice of NVForever's own, not a fact
//! about the original game [design; concepts from Weick and Zhou, Far Cry 6 (puddle normals fed
//! by the rain and the wind, screen-space reflections falling back to a cube); no code or
//! numbers taken].
//!
//! - **The surface** (`nvf_puddle_slope`, `nvf_puddle_slope_still`): the rain's rings where it
//!   falls (two offset lattices, one drop a cell a period, as the wet pass drew them before) and
//!   the wind's ripples. Before (first play test): eight families every 45 degrees weighed by the
//!   sixth power of their cosine with the wind, so one family carried about 80 % of a single
//!   wavelength over every puddle, read as evenly spaced scan lines, and the footprint fade took
//!   the geometric mean of the pixel's sides, so at a grazing look crests across the view aliased.
//!   After (second play test) [design: an NVForever adaptation; cat's-paws after Weick and Zhou,
//!   Far Cry 6, GDC 2022, guide section 53, concept only]: twelve fixed families every 30 degrees,
//!   each weighed by 1 - its angle to the wind over 50 degrees (two or three trains 30 degrees
//!   apart, the main one about half), each with its own long and short wavelengths (14 and 5.5
//!   units times 0.8..1.25 by a golden-ratio sequence, rounded to whole waves across the tile)
//!   and its own beat; its crests broken along their length by a value noise of 32-unit cells
//!   carried with them; the whole lying calm and rippled in world-anchored patches of some 300
//!   units (cat's-paws) and patched again by the gust field (wind_field.wesl `nvf_wind_gust`);
//!   lower overall (0.07 and 0.045 at a crest, from 0.09 and 0.06). A train fades out from 6 to 3
//!   pixels a wave measured along its own way over the pixel's footprint on the ground
//!   (`nvf_puddle_aniso`: long along the view at a grazing look). The puddles scale the wind's
//!   part by `still`, how deep and level the water stands (rain_wet.wesl: none on a thin film, at
//!   a shore or on a slope); open water (water.wesl) takes `nvf_puddle_slope`, deep and round.
//!   A turn of the wind changes weights only, never a coordinate's scale or turn, so nothing
//!   jumps or swims; the displacement's wrap at the gusts' period moves the crests and their
//!   breaking noise by a whole tile ([`TILE`]), and the clock's wrap (rain_wet.rs `CLOCK_WRAP`)
//!   by whole beats. In calm the ripples are gone; after the rain they stay as long as the wind
//!   blows. Dry and calm costs nothing past two tests.
//! - **Why procedural, not an atlas** [design]: the talk's puddle normals are a 256 x 256
//!   texture written every frame from flipbooks and a scrolling wind map. Here that would be a
//!   render pass of 65,536 texels a frame (about 256 KB, 341 KB with mips) and a sampler and a
//!   texture more on the wet pass, paid while it is dry too unless gated, to save some 20
//!   hashes and 12 trigonometric calls on each near puddle pixel. It also cannot follow the
//!   world-anchored gust field (one tile for the whole view), repeats every tile, and a scroll
//!   along the wind turns its coordinates when the wind turns. Procedurally, only puddle pixels
//!   pay, nothing exists when dry, and the footprint fade stands in for the atlas's mips.
//! - **The reflection** (`nvf_puddle_reflect`): a bounded screen-space trace (16 growing steps,
//!   4 halvings of the step that first went behind a surface, a thickness test, the
//!   first-person shapes and the sky never hit) in the depth prepass and the opaque picture's
//!   copy the wet pass already binds, the copy read at the hit (four more taps on the hit's own
//!   surface when the cone is wider than a pixel: the copy has no mips). Its confidence falls
//!   to 0 at the picture's edge, the march's end, a thick hit and rays turned back at the
//!   camera. What it leaves comes from the view's reflection cube where one is valid (the
//!   camera's `EnvironmentMapLight`: the scene cube, the synthetic sky-and-room cube or the
//!   Physical lighting's sky), read as the forward shading reads it, by its trust
//!   ([`CubeGuard`]); else the caller's sky colour. No history: nothing ghosts.
//! - **Cuts** ([`CubeGuard`]): after the camera jumps, the scene cube still shows the place
//!   left until its next capture and fade; the cube's trust falls to 0 and comes back over
//!   [`CUBE_SECS`] and [`CUBE_FRAMES`], the trace and the sky colour standing in.
//!
//! Cost [design, not measured; counted from the code]: the slope, on puddle pixels only, the
//! rings' 2 lattices (about 8 hashes, 2 exponentials) and the wind's: one atan2, the patch noise
//! (4 hashes), the gust, and for each of at most four families (two or three in practice) one
//! breaking noise (4 hashes), a sine and a cosine and two crest cosines: about 20 hashes and 13
//! trigonometric calls in all, as before;
//! the reflection, only where a puddle's weight times its Fresnel share reaches
//! `NVF_PUDDLE_REFLECT_WORTH`, at most 16 + 4 depth reads a surface crossed (usually 8 to 20 in
//! all), one or five reads of the copy and one cube read. No texture, buffer or pass of its own.

use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::math::DVec2;
use bevy::prelude::*;

const SHADER: Handle<Shader> = uuid_handle!("e41b7c39-5d2a-4f86-a0c3-7b9e15d24f68");

/// The share of the gusts' summed displacement the wind ripples travel by (rain_optics.wesl
/// `NVF_OPTICS_CARRY`).
#[cfg(test)]
pub const CARRY: f32 = 0.015625;
/// The tile the wind ripples repeat on: the gusts' period times [`CARRY`] (`NVF_OPTICS_TILE`).
#[cfg(test)]
pub const TILE: f32 = 4096.0;
/// A camera jump longer than this (units), and than [`CUT_SPEED`] times the frame's seconds, is a
/// cut [design: farther than a sprint covers in a hitch].
pub const CUT_JUMP: f32 = 400.0;
pub const CUT_SPEED: f32 = 2000.0;
/// After a cut the cube is trusted again only after both [`CUBE_SECS`] and [`CUBE_FRAMES`], from
/// halfway on [design: the scene cube's capture takes six frames, its filter two or three and its
/// fade half a second, its next start up to half a second after a move; scene_cube.rs].
pub const CUBE_SECS: f32 = 1.5;
pub const CUBE_FRAMES: f32 = 72.0;

pub struct RainOpticsPlugin;

impl Plugin for RainOpticsPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "rain_optics.wesl", |s, _| Shader::from_wesl(s, "embedded://nvforever/rain_optics.wesl"));
    }
}

/// The wind as `nvf_puddle_slope` takes it: xy the gusts' summed displacement (Bevy x, z) within
/// their period, zw the way the wind blows times its strength. Zero without a wind.
pub fn puddle_wind(wind: Option<&crate::wind_field::WindState>) -> Vec4 {
    wind.map_or(Vec4::ZERO, |w| wind_input(w.drift(), w.velocity()))
}

/// [`puddle_wind`] from the summed displacement and the gusts' velocity (units a second).
pub fn wind_input(drift: DVec2, velocity: Vec2) -> Vec4 {
    let carried = drift.rem_euclid(DVec2::splat(crate::rain_haze::NOISE_PERIOD)).as_vec2();
    let blow = velocity / crate::wind_field::GUST_SPEED;
    if !carried.is_finite() || !blow.is_finite() {
        return Vec4::ZERO;
    }
    Vec4::new(carried.x, carried.y, blow.x, blow.y)
}

/// The trust in the view's reflection cube after a cut (module notes, "Cuts").
#[derive(Clone, Copy, Debug, Default)]
pub struct CubeGuard {
    /// The camera last frame.
    last: Option<Vec3>,
    /// Seconds and frames since the last cut; none since the start.
    since: Option<(f32, f32)>,
}

impl CubeGuard {
    /// One frame on: the camera at `eye`, `dt` real seconds since the last. The trust 0..1.
    pub fn step(&mut self, eye: Vec3, dt: f32) -> f32 {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        if !eye.is_finite() {
            self.last = None;
            self.since = Some((0.0, 0.0));
            return 0.0;
        }
        let cut = self.last.is_some_and(|last| eye.distance(last) > CUT_JUMP.max(CUT_SPEED * dt));
        self.since = if cut { Some((0.0, 0.0)) } else { self.since.map(|(s, f)| (s + dt, f + 1.0)) };
        self.last = Some(eye);
        self.trust()
    }

    /// A cut whatever the camera does: for the frames the wet pass is off (indoors, under water),
    /// since the cube shown on the way back may hold the place left.
    pub fn cut(&mut self) {
        self.last = None;
        self.since = Some((0.0, 0.0));
    }

    /// The trust now: 1 with no cut seen.
    pub fn trust(&self) -> f32 {
        self.since.map_or(1.0, |(s, f)| {
            let x = (s / CUBE_SECS).min(f / CUBE_FRAMES);
            let t = ((x - 0.5) / 0.5).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        })
    }
}

/// The view's reflection cube as the wet pass hands it to `nvf_puddle_reflect`.
#[derive(Clone, Copy, Debug)]
pub struct EnvCube {
    /// `EnvironmentMapLight::intensity`.
    pub intensity: f32,
    /// The view's exposure (`ExtractedCamera::exposure`).
    pub exposure: f32,
    /// The specular image's mip levels.
    pub levels: u32,
    /// `EnvironmentMapLight::rotation`.
    pub rotation: Quat,
}

/// `NvfPuddleView`'s `env` and `env_rotation` for `cube` (none: no valid cube) at `trust`.
pub fn env_uniform(cube: Option<EnvCube>, trust: f32) -> (Vec4, Vec4) {
    let trust = if trust.is_finite() { trust.clamp(0.0, 1.0) } else { 0.0 };
    match cube {
        Some(c) if c.intensity.is_finite() && c.exposure.is_finite() && c.intensity * c.exposure > 0.0 && c.rotation.is_finite() => {
            let r = c.rotation.inverse();
            (Vec4::new(c.intensity * c.exposure, c.levels.saturating_sub(1) as f32, trust, 0.0), Vec4::new(r.x, r.y, r.z, r.w))
        }
        _ => (Vec4::ZERO, Vec4::W),
    }
}

// rain_optics.wesl's functions, line for line (for the tests). ---------------------------------

#[cfg(test)]
mod twin {
    use bevy::prelude::*;

    pub const RIPPLE_LAYERS: u32 = 2;
    pub const RIPPLE_CELL: f32 = 40.0;
    pub const RIPPLE_PERIOD: f32 = 0.8;
    pub const RIPPLE_WRAP: i32 = 1280;
    pub const RIPPLE_SHARE: f32 = 0.7;
    pub const RIPPLE_RADIUS: f32 = 9.0;
    pub const RIPPLE_WIDTH: f32 = 1.6;
    pub const RIPPLE_HEIGHT: f32 = 0.6;
    pub const FAMILIES: i32 = 12;
    pub const TURN: f32 = std::f32::consts::PI / 6.0;
    pub const SPREAD: f32 = std::f32::consts::PI * 5.0 / 18.0;
    pub const LONG_WAVE: f32 = 14.0;
    pub const SHORT_WAVE: f32 = 5.5;
    pub const WAVE_LEAST: f32 = 0.8;
    pub const WAVE_MOST: f32 = 1.25;
    pub const JITTER_LONG: f32 = 0.618034;
    pub const JITTER_SHORT: f32 = 0.381966;
    pub const BEAT_LONG: f32 = 0.625;
    pub const BEAT_STEP: f32 = 0.125;
    pub const SLOPE_LONG: f32 = 0.07;
    pub const SLOPE_SHORT: f32 = 0.045;
    pub const BREAK_CELLS: i32 = 128;
    pub const BREAK_FROM: f32 = 0.25;
    pub const BREAK_TO: f32 = 0.6;
    pub const PATCH: f32 = 300.0;
    pub const PATCH_CELLS: i32 = 65536;
    pub const PATCH_CALM: f32 = 0.35;
    pub const PATCH_FULL: f32 = 0.7;
    pub const WAVE_PX_FROM: f32 = 3.0;
    pub const WAVE_PX_TO: f32 = 6.0;
    pub const CALM: f32 = 0.03;
    pub const BREEZE: f32 = 0.4;
    pub const LULL: f32 = 0.3;
    pub const FAMILY_LEAST: f32 = 0.02;
    pub const RESOLVE_FROM: f32 = 2.0;
    pub const RESOLVE_TO: f32 = 4.0;
    pub const GRAZE_LEAST: f32 = 0.05;
    pub const SLOPE_MOST: f32 = 0.6;
    pub const REFLECT_WORTH: f32 = 0.03;
    pub const PUDDLE_ROUGH: f32 = 0.1;
    pub const STEPS: i32 = 16;
    pub const REFINE: i32 = 4;
    pub const FIRST_UNITS: f32 = 4.0;
    pub const FIRST_SHARE: f32 = 0.015;
    pub const GROW: f32 = 1.3;
    pub const LIFT_UNITS: f32 = 1.0;
    pub const LIFT_SHARE: f32 = 0.002;
    pub const GRAZE: f32 = 0.03;
    pub const PLANE_UNITS: f32 = 2.0;
    pub const PLANE_SHARE: f32 = 0.005;
    pub const THICK_UNITS: f32 = 12.0;
    pub const THICK_SHARE: f32 = 0.03;
    pub const EDGE: f32 = 0.06;
    pub const REACH_FADE: f32 = 0.6;
    pub const TOWARD_FROM: f32 = 0.3;
    pub const TOWARD_TO: f32 = 0.7;
    pub const CONE: f32 = 1.0;
    pub const ROUGH_LEAST: f32 = 0.08;
    pub const BLUR_FROM: f32 = 0.75;
    pub const BLUR_MOST: f32 = 4.0;
    pub const LEAK: f32 = 0.05;
    pub const RADIANCE_MOST: f32 = 32.0;
    pub const FIRST_PERSON_FROM: f32 = 1.0 - nvf_assets::nif_material::FIRST_PERSON_DEPTH_SHARE;
    const TAU: f32 = std::f32::consts::TAU;

    pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    fn fract(x: f32) -> f32 {
        x - x.floor()
    }

    fn hash(n: u32) -> u32 {
        let state = n.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
        (word >> 22) ^ word
    }

    fn cell_hash(c: IVec2, seed: u32) -> u32 {
        hash((c.x as u32) ^ hash((c.y as u32) ^ hash(seed)))
    }

    fn unit(h: u32) -> f32 {
        (h >> 8) as f32 / 16_777_216.0
    }

    pub fn resolve(feature: f32, footprint: f32) -> f32 {
        if footprint <= 0.0 {
            return 1.0;
        }
        smoothstep(RESOLVE_FROM, RESOLVE_TO, feature / footprint)
    }

    pub fn footprint(dist: f32, cos_view: f32, view_y_scale: f32, height: f32) -> f32 {
        let pixel = 2.0 / (view_y_scale * height).max(1.0);
        dist.max(0.0) * pixel / cos_view.clamp(GRAZE_LEAST, 1.0).sqrt()
    }

    pub fn rings(xz: Vec2, rain: f32, seconds: f32) -> Vec2 {
        let mut slope = Vec2::ZERO;
        for layer in 0..RIPPLE_LAYERS {
            let q = xz / RIPPLE_CELL + Vec2::new(0.5, 0.35) * layer as f32;
            let cell = q.floor().as_ivec2();
            let clock = seconds.max(0.0) / RIPPLE_PERIOD + unit(cell_hash(cell, 70 + layer));
            let strike = clock.floor();
            let age = clock - strike;
            let h = cell_hash(cell, (((strike as i32) % RIPPLE_WRAP) as u32).wrapping_mul(4).wrapping_add(layer));
            if unit(h) >= rain * RIPPLE_SHARE {
                continue;
            }
            let at = cell.as_vec2() + 0.25 + 0.5 * Vec2::new(unit(hash(h)), unit(hash(h ^ 2_654_435_769)));
            let d = (q - at) * RIPPLE_CELL;
            let r = d.length();
            if r < 1.0e-3 {
                continue;
            }
            let x = (r - age * RIPPLE_RADIUS) / RIPPLE_WIDTH;
            let fade = (1.0 - age) * (1.0 - age);
            slope += d / r * (-2.0 * x * (-x * x).exp() / RIPPLE_WIDTH) * fade;
        }
        slope * RIPPLE_HEIGHT
    }

    /// `nvf_puddle_aniso`.
    pub fn aniso(at: Vec3, cos_view: f32, view_y_scale: f32, height: f32) -> Vec4 {
        let pixel = 2.0 / (view_y_scale * height).max(1.0);
        let across = at.length() * pixel;
        let level = Vec2::new(at.x, at.z);
        let reach = level.length();
        let way = if reach > 1.0e-6 { level / reach.max(1.0e-6) } else { Vec2::X };
        Vec4::new(way.x, way.y, across / cos_view.clamp(GRAZE_LEAST, 1.0), across)
    }

    /// `nvf_optics_spanned`.
    pub fn spanned(aniso: Vec4, dir: Vec2) -> f32 {
        let along = dir.dot(aniso.xy());
        let across = dir.x * aniso.y - dir.y * aniso.x;
        (along * along * aniso.z * aniso.z + across * across * aniso.w * aniso.w).sqrt()
    }

    /// `nvf_optics_noise`.
    pub fn noise(q: Vec2, cells: i32, seed: u32) -> f32 {
        let i = q.floor();
        let f = q - i;
        let s = f * f * (3.0 - 2.0 * f);
        let c = i.as_ivec2();
        let fold = |c: IVec2| IVec2::new(c.x.rem_euclid(cells), c.y.rem_euclid(cells));
        let a = unit(cell_hash(fold(c), seed));
        let b = unit(cell_hash(fold(c + IVec2::new(1, 0)), seed));
        let d = unit(cell_hash(fold(c + IVec2::new(0, 1)), seed));
        let e = unit(cell_hash(fold(c + IVec2::new(1, 1)), seed));
        let lo = a + (b - a) * s.x;
        let hi = d + (e - d) * s.x;
        lo + (hi - lo) * s.y
    }

    /// `nvf_optics_train`.
    pub fn train(u: Vec2, dir: Vec2, wave: f32, aniso: Vec4, beat: f32) -> Vec2 {
        // WGSL's round takes a half to the even.
        let k = dir * (super::TILE / wave);
        let k = Vec2::new(k.x.round_ties_even(), k.y.round_ties_even());
        let len = k.length().max(1.0);
        let fade = smoothstep(WAVE_PX_FROM, WAVE_PX_TO, super::TILE / len / spanned(aniso, dir).max(1.0e-6));
        if fade <= 0.0 {
            return Vec2::ZERO;
        }
        let phase = fract(u.dot(k)) - beat;
        (TAU * phase).cos() * fade * (k / len)
    }

    /// The families `nvf_optics_wind` weighs for the wind's unit way `way`: the first's number
    /// (unfolded: `k0 - 1`) and the four weights, before they are shared out.
    pub fn families(way: Vec2) -> (i32, [f32; 4]) {
        let theta = way.y.atan2(way.x);
        let k0 = (theta / TURN).floor() as i32;
        let mut weight = [0.0f32; 4];
        for (j, w) in weight.iter_mut().enumerate() {
            *w = (1.0 - (theta - (k0 - 1 + j as i32) as f32 * TURN).abs() / SPREAD).max(0.0);
        }
        (k0 - 1, weight)
    }

    /// A family's two wavelengths and its long beat.
    pub fn family_waves(family: i32) -> (f32, f32, f32) {
        let n = (family + 1) as f32;
        let long = LONG_WAVE * (WAVE_LEAST + (WAVE_MOST - WAVE_LEAST) * fract(JITTER_LONG * n));
        let short = SHORT_WAVE * (WAVE_LEAST + (WAVE_MOST - WAVE_LEAST) * fract(JITTER_SHORT * n + 0.5));
        (long, short, BEAT_LONG + BEAT_STEP * (family % 4) as f32)
    }

    /// `nvf_optics_wind`.
    pub fn wind(xz: Vec2, aniso: Vec4, seconds: f32, w: Vec4, still: f32) -> Vec2 {
        let strength = w.zw().length();
        let calm = smoothstep(CALM, BREEZE, strength);
        let keep = still.clamp(0.0, 1.0);
        if calm.is_nan() || calm <= 0.0 || keep.is_nan() || keep <= 0.0 {
            return Vec2::ZERO;
        }
        if LONG_WAVE * WAVE_MOST * 1.01 < WAVE_PX_FROM * aniso.z.min(aniso.w) {
            return Vec2::ZERO;
        }
        let way = w.zw() / strength;
        let (first, weight) = families(way);
        let total: f32 = weight.iter().sum();
        let gust = crate::wind_field::gust(xz, w.xy(), strength, 0.0);
        let patch = smoothstep(PATCH_CALM, PATCH_FULL, noise(xz / PATCH, PATCH_CELLS, 95));
        let amount = calm * keep * patch * (0.6 + 0.4 * strength.min(1.0)) * (LULL + 2.0 * (1.0 - LULL) * gust);
        if amount.is_nan() || amount <= 0.0 {
            return Vec2::ZERO;
        }
        let p = xz - w.xy() * super::CARRY;
        let u = (p - (p / super::TILE).floor() * super::TILE) / super::TILE;
        let clock = seconds.max(0.0);
        let mut slope = Vec2::ZERO;
        for (j, wj) in weight.iter().enumerate() {
            let share = wj / total.max(1.0e-6) - FAMILY_LEAST;
            if share <= 0.0 {
                continue;
            }
            let kk = first + j as i32;
            let family = kk.rem_euclid(FAMILIES);
            let broken = smoothstep(BREAK_FROM, BREAK_TO, noise(u * BREAK_CELLS as f32, BREAK_CELLS, 100 + family as u32));
            if broken <= 0.0 {
                continue;
            }
            let a = kk as f32 * TURN;
            let dir = Vec2::new(a.cos(), a.sin());
            let (long, short, beat) = family_waves(family);
            let crests = SLOPE_LONG * train(u, dir, long, aniso, fract(clock * beat)) + SLOPE_SHORT * train(u, dir, short, aniso, fract(clock * 2.0 * beat));
            slope += share * broken * crests;
        }
        slope * amount
    }

    /// `nvf_puddle_slope`: deep, level water seen with a round footprint.
    pub fn puddle_slope(xz: Vec2, footprint: f32, rain: f32, seconds: f32, w: Vec4) -> Vec2 {
        puddle_slope_still(xz, footprint, Vec4::new(1.0, 0.0, footprint, footprint), rain, seconds, w, 1.0)
    }

    /// `nvf_puddle_slope_still`.
    pub fn puddle_slope_still(xz: Vec2, footprint: f32, aniso: Vec4, rain: f32, seconds: f32, w: Vec4, still: f32) -> Vec2 {
        let mut slope = Vec2::ZERO;
        let r = rain.clamp(0.0, 1.0);
        if r > 0.0 {
            let fade = resolve(2.0 * RIPPLE_WIDTH, footprint);
            if fade > 0.0 {
                slope += rings(xz, r, seconds) * fade;
            }
        }
        if w.zw().dot(w.zw()) > 0.0 {
            slope += wind(xz, aniso, seconds, w, still);
        }
        let len = slope.length();
        if len.is_nan() {
            return Vec2::ZERO;
        }
        if len > SLOPE_MOST {
            slope *= SLOPE_MOST / len;
        }
        slope
    }

    /// `NvfPuddleView`.
    #[derive(Clone, Copy, Debug)]
    pub struct PuddleView {
        pub view_x: Vec4,
        pub view_y: Vec4,
        pub view_z: Vec4,
        pub viewport: Vec4,
        pub shift: Vec4,
        pub env: Vec4,
    }

    pub struct OpticsRay {
        pub start: Vec3,
        pub dir: Vec3,
        pub ground: Vec3,
        pub first: f32,
        pub total: f32,
    }

    fn reflect(e1: Vec3, e2: Vec3) -> Vec3 {
        e1 - 2.0 * e2.dot(e1) * e2
    }

    pub fn ray(at: Vec3, n: Vec3, ground: Vec3) -> OpticsRay {
        let dist = at.length().max(1.0e-3);
        let mut dir = reflect(at / dist, n);
        let rise = dir.dot(ground);
        if rise < GRAZE {
            dir = (dir + ground * (GRAZE - rise)).normalize();
        }
        let first = FIRST_UNITS + FIRST_SHARE * dist;
        let total = first * (GROW.powf(STEPS as f32) - 1.0) / (GROW - 1.0);
        let start = at + ground * (LIFT_UNITS + LIFT_SHARE * dist);
        OpticsRay { start, dir, ground, first, total }
    }

    pub fn project(v: &PuddleView, q: Vec3) -> Vec4 {
        let z = -q.dot(v.view_z.xyz());
        if z <= v.view_z.w {
            return Vec4::ZERO;
        }
        let at = Vec2::new(q.dot(v.view_x.xyz()), q.dot(v.view_y.xyz())) / z;
        let ndc = at * Vec2::new(v.view_x.w, v.view_y.w) - v.shift.xy();
        let uv = Vec2::new(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        let inside = uv.x >= 0.0 && uv.y >= 0.0 && uv.x < 1.0 && uv.y < 1.0;
        (v.viewport.xy() + uv * v.viewport.zw()).extend(z).extend(if inside { 1.0 } else { 0.0 })
    }

    pub fn texel(v: &PuddleView, pixel: Vec2, dims: UVec2) -> IVec2 {
        let lo = v.viewport.xy().as_ivec2();
        let hi = (lo + v.viewport.zw().as_ivec2()).min(dims.as_ivec2()) - IVec2::ONE;
        pixel.floor().as_ivec2().max(lo).min(hi.max(lo))
    }

    fn behind(v: &PuddleView, z: f32, d: f32) -> bool {
        if d <= 0.0 || d > FIRST_PERSON_FROM {
            return false;
        }
        z > v.view_z.w / d
    }

    pub fn edge(v: &PuddleView, pixel: Vec2) -> f32 {
        let uv = (pixel - v.viewport.xy()) / v.viewport.zw().max(Vec2::ONE);
        let e = uv.x.min(uv.y).min((1.0 - uv.x).min(1.0 - uv.y));
        smoothstep(0.0, EDGE, e)
    }

    fn trust(v: &PuddleView, ray: &OpticsRay, t: f32, e: Vec4, d: f32) -> f32 {
        if e.w < 0.5 || d <= 0.0 || d > FIRST_PERSON_FROM {
            return 0.0;
        }
        let surface = v.view_z.w / d;
        let gap = e.z - surface;
        let thick = THICK_UNITS + THICK_SHARE * surface;
        if !(0.0..=thick).contains(&gap) {
            return 0.0;
        }
        if t * ray.dir.dot(ray.ground) < PLANE_UNITS + PLANE_SHARE * t {
            return 0.0;
        }
        let near_gap = 1.0 - smoothstep(0.5, 1.0, gap / thick);
        let reach = 1.0 - smoothstep(REACH_FADE, 1.0, t / ray.total);
        let toward = 1.0 - smoothstep(TOWARD_FROM, TOWARD_TO, ray.dir.dot(v.view_z.xyz()));
        near_gap * reach * toward * edge(v, e.xy())
    }

    pub fn spread(v: &PuddleView, rough: f32, travel: f32, surface: f32) -> f32 {
        let r = rough.max(ROUGH_LEAST);
        let pixel = 2.0 / (v.view_y.w * v.viewport.w).max(1.0);
        let px = CONE * r * r * travel / (surface * pixel).max(1.0e-6);
        if px < BLUR_FROM {
            return 0.0;
        }
        px.min(BLUR_MOST)
    }

    /// `nvf_puddle_reflect`'s march: the hit (xy pixel, z travel, w confidence); `depth` reads
    /// sample 0 of a texel.
    pub fn trace(v: &PuddleView, dims: UVec2, at: Vec3, n: Vec3, ground: Vec3, mut depth: impl FnMut(IVec2) -> f32) -> Vec4 {
        let ray = ray(at, n, ground);
        let mut hit = Vec4::ZERO;
        let mut t = 0.0;
        let mut stride = ray.first;
        let mut front = 0.0;
        let mut armed = true;
        for _ in 0..STEPS {
            t += stride;
            stride *= GROW;
            let s = project(v, ray.start + ray.dir * t);
            if s.w < 0.5 {
                break;
            }
            let d = depth(texel(v, s.xy(), dims));
            if !behind(v, s.z, d) {
                armed = true;
                front = t;
                continue;
            }
            if !armed {
                continue;
            }
            armed = false;
            let (mut lo, mut hi) = (front, t);
            for _ in 0..REFINE {
                let mid = 0.5 * (lo + hi);
                let m = project(v, ray.start + ray.dir * mid);
                let dm = depth(texel(v, m.xy(), dims));
                if m.w > 0.5 && behind(v, m.z, dm) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            let e = project(v, ray.start + ray.dir * hi);
            let de = depth(texel(v, e.xy(), dims));
            let c = trust(v, &ray, hi, e, de);
            if c > 0.0 {
                hit = Vec4::new(e.x, e.y, hi, c);
                break;
            }
        }
        hit
    }

    /// `nvf_optics_blend` with the cube's colour `env` given.
    pub fn blend(v: &PuddleView, env: Vec3, seen: Vec3, found: f32) -> Vec4 {
        let hit = found.clamp(0.0, 1.0);
        let env_w = (if v.env.x > 0.0 { v.env.z.clamp(0.0, 1.0) } else { 0.0 }) * (1.0 - hit);
        let mut sum = seen.max(Vec3::ZERO).min(Vec3::splat(RADIANCE_MOST)) * hit;
        if env_w > 0.0 {
            sum += env * env_w;
        }
        let a = hit + env_w;
        if a <= 0.0 {
            return Vec4::ZERO;
        }
        (sum / a).extend(a)
    }
}

#[cfg(test)]
mod tests {
    use super::twin::*;
    use super::*;

    /// A small deterministic generator for the sweeps.
    struct Lcg(u64);

    impl Lcg {
        fn draw(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 40) as f32 / 16_777_216.0
        }
    }

    fn wind(carried: Vec2, degrees: f32, strength: f32) -> Vec4 {
        let a = degrees.to_radians();
        Vec4::new(carried.x, carried.y, a.cos() * strength, a.sin() * strength)
    }

    const NEAR_FOOTPRINT: f32 = 0.3;
    const CLOCK: f32 = crate::rain_wet::CLOCK_WRAP as f32;
    const PERIOD: f32 = crate::rain_haze::NOISE_PERIOD as f32;

    fn places() -> Vec<Vec2> {
        let mut g = Lcg(7);
        (0..200).map(|_| Vec2::new(g.draw() * 6000.0 - 3000.0 + 150_000.0, g.draw() * 6000.0 - 3000.0 - 90_000.0)).collect()
    }

    #[test]
    fn flat_when_dry_and_calm() {
        for p in places() {
            assert_eq!(puddle_slope(p, NEAR_FOOTPRINT, 0.0, 12.3, Vec4::ZERO), Vec2::ZERO);
            assert_eq!(puddle_slope(p, NEAR_FOOTPRINT, 0.0, 12.3, wind(Vec2::new(5000.0, 70.0), 40.0, 0.02)), Vec2::ZERO, "below the calm");
            assert_eq!(puddle_slope(p, NEAR_FOOTPRINT, -1.0, 12.3, Vec4::ZERO), Vec2::ZERO);
            // Far, where a pixel covers more than a ring or a ripple: nothing either.
            assert_eq!(puddle_slope(p, 50.0, 1.0, 12.3, wind(Vec2::new(5000.0, 70.0), 40.0, 1.0)), Vec2::ZERO);
        }
    }

    #[test]
    fn the_slope_is_bounded_for_any_input() {
        let mut g = Lcg(11);
        for _ in 0..4000 {
            let p = Vec2::new(g.draw() * 4.0e5 - 2.0e5, g.draw() * 4.0e5 - 2.0e5);
            let w = wind(Vec2::new(g.draw() * PERIOD, g.draw() * PERIOD), g.draw() * 360.0, g.draw() * 1.2);
            let s = puddle_slope(p, g.draw() * 2.0, g.draw() * 1.5, g.draw() * CLOCK, w);
            assert!(s.is_finite() && s.length() <= SLOPE_MOST + 1e-6, "{p} {w}: {s}");
        }
        let nan = puddle_slope(Vec2::new(1.0, 2.0), NEAR_FOOTPRINT, f32::NAN, 1.0, Vec4::new(0.0, 0.0, f32::NAN, 1.0));
        assert!(nan.is_finite() && nan.length() <= SLOPE_MOST, "{nan}");
    }

    /// The carried displacement's wrap at the gusts' period and the clock's wrap leave the
    /// surface as it was.
    #[test]
    fn the_wraps_leave_no_seam() {
        for p in places().into_iter().take(60) {
            for (near_period, degrees) in [(0.3, 10.0), (1.7, 200.0)] {
                let before = puddle_slope(p, NEAR_FOOTPRINT, 0.8, 300.0, wind(Vec2::new(PERIOD - near_period, 12_345.0), degrees, 0.7));
                let after = puddle_slope(p, NEAR_FOOTPRINT, 0.8, 300.0, wind(Vec2::new(-near_period, 12_345.0), degrees, 0.7));
                assert!((before - after).length() < 2e-3, "{p}: {before} {after}");
            }
            let end = puddle_slope(p, NEAR_FOOTPRINT, 0.8, CLOCK, wind(Vec2::new(900.0, 40.0), 70.0, 0.5));
            let start = puddle_slope(p, NEAR_FOOTPRINT, 0.8, 0.0, wind(Vec2::new(900.0, 40.0), 70.0, 0.5));
            assert!((end - start).length() < 2e-3, "{p}: {end} {start}");
        }
        // Every crest is a whole number of waves across the tile (`train` rounds its lattice
        // vector), the breaking noise a whole number of cells across it, and the tile is the
        // gusts' period's share; every beat a whole number of cycles in the clock's wrap.
        assert_eq!(f64::from(TILE), crate::rain_haze::NOISE_PERIOD * f64::from(CARRY));
        assert_eq!(TILE as i32 % BREAK_CELLS, 0);
        for family in 0..FAMILIES {
            let (_, _, beat) = family_waves(family);
            for b in [beat, 2.0 * beat] {
                let cycles = f64::from(b) * crate::rain_wet::CLOCK_WRAP;
                assert_eq!(cycles, cycles.round(), "{family}");
            }
        }
        // The breaking noise is the same a tile on.
        for p in places().into_iter().take(20) {
            let q = (p / TILE).fract().abs() * BREAK_CELLS as f32;
            assert!((noise(q, BREAK_CELLS, 103) - noise(q + Vec2::new(BREAK_CELLS as f32, -(BREAK_CELLS as f32)), BREAK_CELLS, 103)).abs() < 1e-4, "{p}");
        }
        let strikes = crate::rain_wet::CLOCK_WRAP / f64::from(RIPPLE_PERIOD);
        assert!((strikes - strikes.round()).abs() < 1e-3 && f64::from(RIPPLE_WRAP) == strikes.round(), "{strikes}");
    }

    /// A turn of the wind changes how the families are weighed, never where a crest is: as the
    /// way sweeps round in small steps, the slope moves in small steps.
    #[test]
    fn a_turn_of_the_wind_makes_no_jump() {
        for p in places().into_iter().take(40) {
            let mut last = None;
            for step in 0..=1440 {
                let s = puddle_slope(p, NEAR_FOOTPRINT, 0.0, 77.0, wind(Vec2::new(3000.0, -800.0), step as f32 * 0.25, 0.8));
                if let Some(l) = last {
                    let jump: Vec2 = s - l;
                    assert!(jump.length() < 0.01, "{p} at {} degrees: {l} to {s}", step as f32 * 0.25);
                }
                last = Some(s);
            }
        }
        // Two or more trains always run: the main one never more than about half, the next at
        // least a fifth, 30 degrees off it.
        let mut g = Lcg(3);
        for _ in 0..200 {
            let way = Vec2::from_angle(g.draw() * std::f32::consts::TAU);
            let (_, weight) = families(way);
            let total: f32 = weight.iter().sum();
            assert!(total > 1.5, "{way}: {weight:?}");
            let mut shares: Vec<f32> = weight.iter().map(|w| w / total).collect();
            shares.sort_by(|a, b| b.total_cmp(a));
            assert!(shares[0] < 0.6 && shares[1] > 0.2, "{way}: {shares:?}: never one train alone");
        }
    }

    /// The scan lines of the first play test: along the wind, across the crests, the ripples do
    /// not repeat. A single train repeats at its wavelength (an autocorrelation of 1 there); the
    /// sum of the trains, broken along their crests, stays well under that at every lag from 6 to
    /// 40 units.
    #[test]
    fn ripples_are_not_periodic_along_the_wind() {
        let w = wind(Vec2::new(1234.0, -567.0), 0.0, 0.9);
        let round = Vec4::new(1.0, 0.0, NEAR_FOOTPRINT, NEAR_FOOTPRINT);
        let (step, n, most) = (0.5f32, 1024usize, 80usize);
        let mut sums = vec![0.0f64; most + 1];
        for start in places().into_iter().take(40) {
            let line: Vec<Vec2> = (0..n).map(|i| puddle_slope_still(start + Vec2::X * (i as f32 * step), NEAR_FOOTPRINT, round, 0.0, 41.0, w, 1.0)).collect();
            let mean = line.iter().copied().sum::<Vec2>() / n as f32;
            let line: Vec<Vec2> = line.iter().map(|s| *s - mean).collect();
            for (lag, sum) in sums.iter_mut().enumerate() {
                *sum += (0..n - lag).map(|i| f64::from(line[i].dot(line[i + lag]))).sum::<f64>() / (n - lag) as f64;
            }
        }
        assert!(sums[0] > 0.0, "the wind ripples the water");
        // Near (a wave or two on: 6 to 20 units) the crests still echo a little; past the
        // breaking noise's cells (20 to 40 units) the echo is gone [design bounds, not measured].
        let peak = |from: usize, to: usize| (from..=to).map(|lag| sums[lag] / sums[0]).fold(f64::MIN, f64::max);
        assert!(peak(12, 40) < 0.85, "{}: the ripples repeat", peak(12, 40));
        assert!(peak(41, most) < 0.5, "{}: the ripples repeat far on", peak(41, most));
        // A single train for comparison: it repeats.
        let (long, _, _) = family_waves(0);
        let one: Vec<f32> = (0..n).map(|i| train(Vec2::new(i as f32 * step / TILE, 0.3), Vec2::X, long, round, 0.0).x).collect();
        let lag = (TILE / (TILE / long).round_ties_even() / step).round() as usize;
        let r = (0..n - lag).map(|i| one[i] * one[i + lag]).sum::<f32>() / (0..n - lag).map(|i| one[i] * one[i]).sum::<f32>();
        assert!(r > 0.9, "{r}: the check would see a single train");
    }

    /// Far, or at a grazing look along the crests' way, a train whose wavelength spans fewer than
    /// three pixels is gone, not aliased; across the view at the same distance it stays.
    #[test]
    fn ripples_fade_under_three_pixels_a_wave() {
        let w = |degrees: f32| wind(Vec2::new(70_000.0, 3.0), degrees, 0.9);
        let gone = LONG_WAVE * WAVE_MOST * 1.01 / WAVE_PX_FROM;
        for p in places() {
            for degrees in [0.0, 37.0, 90.0, 200.0] {
                assert_eq!(puddle_slope(p, gone, 0.0, 41.0, w(degrees)), Vec2::ZERO, "{p} {degrees}");
                assert_eq!(puddle_slope_still(p, 0.3, Vec4::new(1.0, 0.0, gone, gone), 0.0, 41.0, w(degrees), 1.0), Vec2::ZERO);
            }
        }
        // A grazing look along x: the pixel spans 8 units along the view, 0.5 across it. Crests
        // running along x (wind along x and its neighbours) are gone; along z they stay.
        let graze = Vec4::new(1.0, 0.0, 8.0, 0.5);
        let sum = |degrees: f32| places().iter().map(|p| puddle_slope_still(*p, 0.5, graze, 0.0, 41.0, w(degrees), 1.0).length()).sum::<f32>();
        assert_eq!(sum(0.0), 0.0);
        assert!(sum(90.0) > 0.0);
        // The footprint: round looking straight down, stretched along the view at a grazing look.
        let py = 1.0 / 37.5f32.to_radians().tan();
        let down = aniso(Vec3::new(0.0, -300.0, 0.0), 1.0, py, 960.0);
        assert!((down.z - down.w).abs() < 1e-6 && (down.w - 300.0 * 2.0 / (py * 960.0)).abs() < 1e-4);
        let along = aniso(Vec3::new(300.0, -40.0, 400.0), 0.08, py, 960.0);
        assert!((along.xy() - Vec2::new(0.6, 0.8)).length() < 1e-5 && along.z > 10.0 * along.w, "{along}");
        assert!((spanned(along, along.xy()) - along.z).abs() < 1e-3 && (spanned(along, along.xy().perp()) - along.w).abs() < 1e-4);
    }

    /// Ripples only where water stands deep and level: none at `still` 0 (a thin film, a shore, a
    /// slope), the rain's rings whatever it says; between, in proportion.
    #[test]
    fn no_wind_ripples_on_a_thin_film() {
        let w = wind(Vec2::new(500.0, 9.0), 120.0, 0.9);
        let round = Vec4::new(1.0, 0.0, NEAR_FOOTPRINT, NEAR_FOOTPRINT);
        let mut rippled = 0.0;
        for p in places() {
            assert_eq!(puddle_slope_still(p, NEAR_FOOTPRINT, round, 0.0, 41.0, w, 0.0), Vec2::ZERO, "{p}");
            assert_eq!(puddle_slope_still(p, NEAR_FOOTPRINT, round, 0.8, 41.0, w, 0.0), puddle_slope_still(p, NEAR_FOOTPRINT, round, 0.8, 41.0, Vec4::ZERO, 1.0), "rings alone");
            let full = puddle_slope_still(p, NEAR_FOOTPRINT, round, 0.0, 41.0, w, 1.0);
            let half = puddle_slope_still(p, NEAR_FOOTPRINT, round, 0.0, 41.0, w, 0.5);
            assert!((half - full * 0.5).length() < 1e-6, "{p}: {half} {full}");
            rippled += full.length();
        }
        assert!(rippled > 0.0);
        // Deep water seen round is the puddles' with `still` 1.
        for p in places().into_iter().take(30) {
            assert_eq!(puddle_slope(p, 0.7, 0.4, 12.0, w), puddle_slope_still(p, 0.7, Vec4::new(1.0, 0.0, 0.7, 0.7), 0.4, 12.0, w, 1.0));
        }
    }

    /// Calm water is nearly flat, a wind roughens it, and it stays rough after the rain stops.
    #[test]
    fn the_wind_roughens_the_water_with_or_without_rain() {
        let mean = |strength: f32, rain: f32| {
            let ps = places();
            ps.iter().map(|p| puddle_slope(*p, NEAR_FOOTPRINT, rain, 41.0, wind(Vec2::new(70_000.0, 3.0), 120.0, strength)).length()).sum::<f32>() / ps.len() as f32
        };
        let (calm, breeze, gale) = (mean(0.05, 0.0), mean(0.3, 0.0), mean(0.9, 0.0));
        assert!(calm < 0.15 * gale, "{calm} {gale}");
        assert!(breeze > calm && gale > breeze, "{calm} {breeze} {gale}");
        // Lower than the first play test's (a mean slope of some 0.05 at a gale), patchy: calm
        // patches and broken crests lower the mean [counted from the constants, a bound only].
        assert!(gale > 0.002 && gale < 0.05, "a strong wind after the rain: {gale}");
        assert!(mean(0.0, 1.0) > 0.0, "the rain's rings alone");
        // The far ripples fade before the near ones: a longer footprint, less slope (the short
        // trains gone past a footprint of some 2.3, the long ones past 5.9).
        let at = |footprint: f32| places().iter().map(|p| puddle_slope(*p, footprint, 0.0, 41.0, wind(Vec2::ZERO, 0.0, 0.9)).length_squared()).sum::<f32>();
        let gone = LONG_WAVE * WAVE_MOST * 1.01 / WAVE_PX_FROM;
        assert!(at(0.3) > at(2.0) && at(2.0) > 0.0 && at(gone) == 0.0, "{} {} {}", at(0.3), at(2.0), at(gone));
    }

    /// The footprint grows with distance and at a grazing look, within bounds.
    #[test]
    fn the_footprint_grows_with_distance_and_grazing() {
        let py = 1.0 / 37.5f32.to_radians().tan();
        let f = |d: f32, c: f32| footprint(d, c, py, 1080.0);
        assert!(f(300.0, 1.0) < f(600.0, 1.0) && f(300.0, 0.2) > f(300.0, 1.0));
        assert_eq!(f(300.0, 0.0), f(300.0, GRAZE_LEAST));
        assert!((f(300.0, 1.0) - 300.0 * 2.0 / (py * 1080.0)).abs() < 1e-6);
        assert_eq!(resolve(1.0, 0.0), 1.0);
        assert_eq!(resolve(1.0, 1.0), 0.0);
        assert_eq!(resolve(4.0, 1.0), 1.0);
    }

    // The trace --------------------------------------------------------------------------------

    const NEAR: f32 = 10.0;

    /// A camera at the world's origin turned by `rotation`, 75 degrees high, 16:9, `viewport`.
    fn view(rotation: Quat, viewport: Vec4, shift: Vec2) -> PuddleView {
        let py = 1.0 / 37.5f32.to_radians().tan();
        let px = py / (16.0 / 9.0);
        PuddleView {
            view_x: (rotation * Vec3::X).extend(px),
            view_y: (rotation * Vec3::Y).extend(py),
            view_z: (rotation * Vec3::Z).extend(NEAR),
            viewport,
            shift: shift.extend(0.0).extend(0.0),
            env: Vec4::ZERO,
        }
    }

    /// The way through texel `p`'s middle, as rain_wet.wesl `wet_place` makes it (view depth 1).
    fn way(v: &PuddleView, p: IVec2) -> Vec3 {
        let uv = (p.as_vec2() + 0.5 - v.viewport.xy()) / v.viewport.zw();
        let ndc = Vec2::new(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        let at = (ndc + v.shift.xy()) / Vec2::new(v.view_x.w, v.view_y.w);
        v.view_x.xyz() * at.x + v.view_y.xyz() * at.y - v.view_z.xyz()
    }

    /// A depth prepass of a ground at y = -120 and a wall at z = -1500 facing the camera.
    fn street(v: &PuddleView, p: IVec2) -> f32 {
        let r = way(v, p);
        let mut s = f32::INFINITY;
        if r.y < 0.0 {
            s = s.min(-120.0 / r.y);
        }
        if r.z < 0.0 {
            s = s.min(-1500.0 / r.z);
        }
        if s.is_finite() { NEAR / s } else { 0.0 }
    }

    const PUDDLE: Vec3 = Vec3::new(0.0, -120.0, -400.0);
    const FULL: Vec4 = Vec4::new(0.0, 0.0, 1920.0, 1080.0);
    const DIMS: UVec2 = UVec2::new(1920, 1080);

    #[test]
    fn a_point_projects_back_to_its_pixel() {
        for (viewport, shift) in [(FULL, Vec2::ZERO), (Vec4::new(100.0, 50.0, 800.0, 600.0), Vec2::new(0.0007, -0.0004))] {
            let v = view(Quat::from_euler(EulerRot::YXZ, 0.4, -0.2, 0.0), viewport, shift);
            for p in [IVec2::new(120, 70), IVec2::new(500, 300), IVec2::new(880, 640)] {
                let q = way(&v, p) * 700.0;
                let s = project(&v, q);
                assert_eq!(s.xy().floor().as_ivec2(), p, "{viewport} {shift}");
                assert!((s.z - 700.0).abs() < 0.05 && s.w == 1.0);
            }
            assert_eq!(project(&v, v.view_z.xyz() * 50.0), Vec4::ZERO, "behind the camera");
        }
    }

    #[test]
    fn the_puddle_finds_the_wall_and_trusts_it_in_the_middle() {
        let v = view(Quat::IDENTITY, FULL, Vec2::ZERO);
        let hit = trace(&v, DIMS, PUDDLE, Vec3::Y, Vec3::Y, |p| street(&v, p));
        assert!(hit.w > 0.9, "{hit}");
        // Where the mirror image of the wall lies: some 212 units up it, 1,500 away.
        let r = ray(PUDDLE, Vec3::Y, Vec3::Y);
        let at = r.start + r.dir * hit.z;
        assert!((at.z + 1500.0).abs() < 30.0 && (at.y - 212.0).abs() < 15.0, "{at}");
        // Nothing but sky, or the first-person shapes everywhere: no hit.
        assert_eq!(trace(&v, DIMS, PUDDLE, Vec3::Y, Vec3::Y, |_| 0.0).w, 0.0);
        assert_eq!(trace(&v, DIMS, PUDDLE, Vec3::Y, Vec3::Y, |_| 0.999).w, 0.0);
    }

    /// Looking down, the wall's mirror image climbs to the picture's top edge: the confidence
    /// falls to 0 before it leaves, and stays 0 after.
    #[test]
    fn the_confidence_falls_to_0_at_the_edge() {
        let at = |degrees: f32| {
            let v = view(Quat::from_rotation_x(-degrees.to_radians()), FULL, Vec2::ZERO);
            trace(&v, DIMS, PUDDLE, Vec3::Y, Vec3::Y, |p| street(&v, p)).w
        };
        assert!(at(0.0) > 0.9 && at(20.0) > 0.9);
        assert!(at(28.5) < at(20.0) * 0.8, "{} {}", at(28.5), at(20.0));
        for d in [30.0, 31.0, 34.0, 40.0] {
            assert_eq!(at(d), 0.0, "{d}");
        }
        let v = view(Quat::IDENTITY, FULL, Vec2::ZERO);
        assert_eq!(edge(&v, Vec2::new(0.0, 540.0)), 0.0);
        assert_eq!(edge(&v, Vec2::new(1920.0, 540.0)), 0.0);
        assert_eq!(edge(&v, Vec2::new(960.0, 1080.0)), 0.0);
        assert_eq!(edge(&v, Vec2::new(960.0, 540.0)), 1.0);
    }

    /// Every texel the trace reads lies within the main pass's rectangle and the texture, for
    /// any camera, place, ripple and viewport.
    #[test]
    fn the_trace_reads_only_within_the_picture() {
        let mut g = Lcg(5);
        for case in 0..600 {
            let viewport = if case % 2 == 0 { FULL } else { Vec4::new(64.0, 32.0, 1800.0, 1000.0) };
            let dims = if case % 3 == 0 { DIMS } else { UVec2::new(1830, 1010) };
            let v = view(Quat::from_euler(EulerRot::YXZ, g.draw() * 6.3, -g.draw() * 1.2 + 0.3, 0.0), viewport, Vec2::new(g.draw() - 0.5, g.draw() - 0.5) * 0.002);
            let at = Vec3::new(g.draw() * 2000.0 - 1000.0, -120.0, g.draw() * 2000.0 - 1000.0);
            let n = Vec3::new(g.draw() - 0.5, 2.0, g.draw() - 0.5).normalize();
            let (lo, hi) = (viewport.xy().as_ivec2(), (viewport.xy() + viewport.zw()).as_ivec2().min(dims.as_ivec2()) - IVec2::ONE);
            let hit = trace(&v, dims, at, n, Vec3::Y, |p| {
                assert!(p.cmpge(lo).all() && p.cmple(hi).all(), "case {case}: {p} outside {lo}..{hi}");
                street(&v, p)
            });
            assert!((0.0..=1.0).contains(&hit.w), "case {case}: {hit}");
        }
    }

    /// The hit, the cube by its trust, or nothing: the confidence is what is real, and a hit
    /// leaves the cube only what it does not cover.
    #[test]
    fn the_blend_falls_back_to_the_cube_then_to_nothing() {
        let mut v = view(Quat::IDENTITY, FULL, Vec2::ZERO);
        let (seen, cube) = (Vec3::new(2.0, 1.0, 0.5), Vec3::new(0.1, 0.2, 0.4));
        assert_eq!(blend(&v, cube, seen, 0.0), Vec4::ZERO, "no cube, no hit");
        assert_eq!(blend(&v, cube, seen, 1.0), seen.extend(1.0));
        v.env = Vec4::new(1.0, 7.0, 1.0, 0.0);
        assert_eq!(blend(&v, cube, seen, 0.0), cube.extend(1.0));
        let half = blend(&v, cube, seen, 0.5);
        assert!((half - ((seen + cube) * 0.5).extend(1.0)).length() < 1e-6, "{half}");
        // A cube not trusted after a cut: the hit alone.
        v.env.z = 0.0;
        assert_eq!(blend(&v, cube, seen, 0.5), seen.extend(0.5));
        // Never brighter than the bound.
        assert_eq!(blend(&v, cube, Vec3::splat(1.0e6), 1.0).x, RADIANCE_MOST);
    }

    #[test]
    fn the_cone_widens_with_roughness_and_travel() {
        let v = view(Quat::IDENTITY, FULL, Vec2::ZERO);
        assert_eq!(spread(&v, 0.0, 50.0, 1000.0), 0.0, "a short travel: one texel");
        assert!(spread(&v, 0.3, 50.0, 1000.0) > spread(&v, 0.15, 50.0, 1000.0) && spread(&v, 0.15, 50.0, 1000.0) > 0.0);
        assert_eq!(spread(&v, 1.0, 1.0e5, 10.0), BLUR_MOST);
    }

    #[test]
    fn the_cube_is_trusted_again_only_after_a_cut_settles() {
        let mut g = CubeGuard::default();
        let dt = 1.0 / 60.0;
        let mut eye = Vec3::ZERO;
        for _ in 0..120 {
            eye += Vec3::X * 8.0;
            assert_eq!(g.step(eye, dt), 1.0, "walking and sprinting are no cut");
        }
        // A hitch while running is no cut either.
        assert_eq!(g.step(eye + Vec3::X * 900.0, 0.6), 1.0);
        eye += Vec3::X * 900.0;
        // A fast travel.
        eye += Vec3::new(20_000.0, 0.0, -5_000.0);
        assert_eq!(g.step(eye, dt), 0.0);
        let mut last = 0.0;
        let mut frames = 0;
        while g.trust() < 1.0 {
            let t = g.step(eye, dt);
            assert!(t >= last, "it only comes back");
            last = t;
            frames += 1;
            assert!(frames < 1000);
        }
        assert!(frames as f32 >= CUBE_FRAMES - 1.0, "{frames}");
        // At a low frame rate the frames count: 72 frames at 20 a second.
        let mut slow = CubeGuard::default();
        slow.step(Vec3::ZERO, 0.05);
        slow.step(Vec3::splat(1.0e4), 0.05);
        for _ in 0..40 {
            slow.step(Vec3::splat(1.0e4), 0.05);
        }
        assert!(slow.trust() < 1.0, "{}", slow.trust());
        // Not a place: nothing trusted.
        assert_eq!(g.step(Vec3::NAN, dt), 0.0);
        // Back out of a door: a cut, however near the camera stands to where it was.
        let mut door = CubeGuard::default();
        door.step(Vec3::ZERO, dt);
        door.cut();
        assert_eq!(door.trust(), 0.0);
        assert_eq!(door.step(Vec3::ZERO, dt), 0.0);
        assert_eq!(CubeGuard::default().trust(), 1.0);
    }

    #[test]
    fn the_uniforms_hold_the_cube_and_the_wind() {
        let rotation = Quat::from_rotation_y(0.7);
        let (env, rot) = env_uniform(Some(EnvCube { intensity: 500.0, exposure: 0.25, levels: 8, rotation }), 0.5);
        assert_eq!(env, Vec4::new(125.0, 7.0, 0.5, 0.0));
        let inverse = rotation.inverse();
        assert_eq!(rot, Vec4::new(inverse.x, inverse.y, inverse.z, inverse.w));
        assert_eq!(env_uniform(None, 1.0), (Vec4::ZERO, Vec4::W));
        assert_eq!(env_uniform(Some(EnvCube { intensity: 0.0, exposure: 1.0, levels: 8, rotation }), 1.0).0, Vec4::ZERO);
        assert_eq!(env_uniform(Some(EnvCube { intensity: f32::NAN, exposure: 1.0, levels: 8, rotation }), 1.0).0, Vec4::ZERO);
        assert_eq!(env_uniform(Some(EnvCube { intensity: 1.0, exposure: 1.0, levels: 0, rotation }), f32::NAN).0, Vec4::new(1.0, 0.0, 0.0, 0.0));
        // The wind: wrapped at the gusts' period, the strength along the way it blows.
        let w = wind_input(DVec2::new(crate::rain_haze::NOISE_PERIOD * 3.0 + 10.0, -5.0), Vec2::new(0.0, crate::wind_field::GUST_SPEED * 0.4));
        assert!((w.x - 10.0).abs() < 1e-3 && (w.y - (PERIOD - 5.0)).abs() < 1e-2, "{w}");
        assert!((w.zw() - Vec2::new(0.0, 0.4)).length() < 1e-6);
        assert_eq!(wind_input(DVec2::new(f64::NAN, 0.0), Vec2::ZERO), Vec4::ZERO);
        assert_eq!(puddle_wind(None), Vec4::ZERO);
    }

    // The shader --------------------------------------------------------------------------------

    fn source() -> String {
        include_str!("rain_optics.wesl").replace("\r\n", "\n")
    }

    #[test]
    fn the_shader_holds_the_constants_the_twins_use() {
        let source = source();
        for (name, value) in [
            ("NVF_RIPPLE_CELL", RIPPLE_CELL),
            ("NVF_RIPPLE_PERIOD", RIPPLE_PERIOD),
            ("NVF_RIPPLE_SHARE", RIPPLE_SHARE),
            ("NVF_RIPPLE_RADIUS", RIPPLE_RADIUS),
            ("NVF_RIPPLE_WIDTH", RIPPLE_WIDTH),
            ("NVF_RIPPLE_HEIGHT", RIPPLE_HEIGHT),
            ("NVF_OPTICS_CARRY", CARRY),
            ("NVF_OPTICS_TILE", TILE),
            ("NVF_OPTICS_LONG_WAVE", LONG_WAVE),
            ("NVF_OPTICS_SHORT_WAVE", SHORT_WAVE),
            ("NVF_OPTICS_WAVE_LEAST", WAVE_LEAST),
            ("NVF_OPTICS_WAVE_MOST", WAVE_MOST),
            ("NVF_OPTICS_BEAT_LONG", BEAT_LONG),
            ("NVF_OPTICS_BEAT_STEP", BEAT_STEP),
            ("NVF_OPTICS_BREAK_FROM", BREAK_FROM),
            ("NVF_OPTICS_BREAK_TO", BREAK_TO),
            ("NVF_OPTICS_PATCH", PATCH),
            ("NVF_OPTICS_PATCH_CALM", PATCH_CALM),
            ("NVF_OPTICS_PATCH_FULL", PATCH_FULL),
            ("NVF_OPTICS_WAVE_PX_FROM", WAVE_PX_FROM),
            ("NVF_OPTICS_WAVE_PX_TO", WAVE_PX_TO),
            ("NVF_OPTICS_SLOPE_LONG", SLOPE_LONG),
            ("NVF_OPTICS_SLOPE_SHORT", SLOPE_SHORT),
            ("NVF_OPTICS_CALM", CALM),
            ("NVF_OPTICS_BREEZE", BREEZE),
            ("NVF_OPTICS_LULL", LULL),
            ("NVF_OPTICS_FAMILY_LEAST", FAMILY_LEAST),
            ("NVF_OPTICS_RESOLVE_FROM", RESOLVE_FROM),
            ("NVF_OPTICS_RESOLVE_TO", RESOLVE_TO),
            ("NVF_OPTICS_GRAZE_LEAST", GRAZE_LEAST),
            ("NVF_OPTICS_SLOPE_MOST", SLOPE_MOST),
            ("NVF_PUDDLE_REFLECT_WORTH", REFLECT_WORTH),
            ("NVF_PUDDLE_ROUGH", PUDDLE_ROUGH),
            ("NVF_OPTICS_FIRST_UNITS", FIRST_UNITS),
            ("NVF_OPTICS_FIRST_SHARE", FIRST_SHARE),
            ("NVF_OPTICS_GROW", GROW),
            ("NVF_OPTICS_LIFT_UNITS", LIFT_UNITS),
            ("NVF_OPTICS_LIFT_SHARE", LIFT_SHARE),
            ("NVF_OPTICS_GRAZE", GRAZE),
            ("NVF_OPTICS_PLANE_UNITS", PLANE_UNITS),
            ("NVF_OPTICS_PLANE_SHARE", PLANE_SHARE),
            ("NVF_OPTICS_THICK_UNITS", THICK_UNITS),
            ("NVF_OPTICS_THICK_SHARE", THICK_SHARE),
            ("NVF_OPTICS_EDGE", EDGE),
            ("NVF_OPTICS_REACH_FADE", REACH_FADE),
            ("NVF_OPTICS_TOWARD_FROM", TOWARD_FROM),
            ("NVF_OPTICS_TOWARD_TO", TOWARD_TO),
            ("NVF_OPTICS_CONE", CONE),
            ("NVF_OPTICS_ROUGH_LEAST", ROUGH_LEAST),
            ("NVF_OPTICS_BLUR_FROM", BLUR_FROM),
            ("NVF_OPTICS_BLUR_MOST", BLUR_MOST),
            ("NVF_OPTICS_LEAK", LEAK),
            ("NVF_OPTICS_RADIANCE_MOST", RADIANCE_MOST),
        ] {
            assert!(source.contains(&format!("const {name}: f32 = {value:?};")), "{name} = {value:?}");
        }
        // Angles and the golden-ratio fractions, by value (their text is longer than an f32's).
        let parsed = |name: &str| -> f32 {
            let start = source.find(&format!("const {name}: f32 = ")).unwrap_or_else(|| panic!("{name}")) + format!("const {name}: f32 = ").len();
            source[start..start + source[start..].find(';').unwrap()].parse().unwrap_or_else(|_| panic!("{name}"))
        };
        for (name, value) in [("NVF_OPTICS_TURN", TURN), ("NVF_OPTICS_SPREAD", SPREAD), ("NVF_OPTICS_JITTER_LONG", JITTER_LONG), ("NVF_OPTICS_JITTER_SHORT", JITTER_SHORT)] {
            assert!((parsed(name) - value).abs() < 1e-6, "{name}: {} {value}", parsed(name));
        }
        assert!((TURN - 30f32.to_radians()).abs() < 1e-6 && (SPREAD - 50f32.to_radians()).abs() < 1e-6);
        assert!((FAMILIES as f32 * TURN - std::f32::consts::TAU).abs() < 1e-5, "the families go round once");
        for (name, value) in [
            ("NVF_RIPPLE_WRAP", RIPPLE_WRAP),
            ("NVF_OPTICS_STEPS", STEPS),
            ("NVF_OPTICS_REFINE", REFINE),
            ("NVF_OPTICS_FAMILIES", FAMILIES),
            ("NVF_OPTICS_BREAK_CELLS", BREAK_CELLS),
            ("NVF_OPTICS_PATCH_CELLS", PATCH_CELLS),
        ] {
            assert!(source.contains(&format!("const {name}: i32 = {value};")), "{name}");
        }
        // The lines the twins mirror.
        for line in [
            "let k0 = i32(floor(theta / NVF_OPTICS_TURN));",
            "let w = max(1.0 - abs(theta - f32(k0 - 1 + j) * NVF_OPTICS_TURN) / NVF_OPTICS_SPREAD, 0.0);",
            "let family = ((kk % NVF_OPTICS_FAMILIES) + NVF_OPTICS_FAMILIES) % NVF_OPTICS_FAMILIES;",
            "let broken = smoothstep(NVF_OPTICS_BREAK_FROM, NVF_OPTICS_BREAK_TO, nvf_optics_noise(u * f32(NVF_OPTICS_BREAK_CELLS), NVF_OPTICS_BREAK_CELLS, 100u + u32(family)));",
            "let paws = smoothstep(NVF_OPTICS_PATCH_CALM, NVF_OPTICS_PATCH_FULL, nvf_optics_noise(xz / NVF_OPTICS_PATCH, NVF_OPTICS_PATCH_CELLS, 95u));",
            "let long_wave = NVF_OPTICS_LONG_WAVE * mix(NVF_OPTICS_WAVE_LEAST, NVF_OPTICS_WAVE_MOST, fract(NVF_OPTICS_JITTER_LONG * n));",
            "let short_wave = NVF_OPTICS_SHORT_WAVE * mix(NVF_OPTICS_WAVE_LEAST, NVF_OPTICS_WAVE_MOST, fract(NVF_OPTICS_JITTER_SHORT * n + 0.5));",
            "let beat = NVF_OPTICS_BEAT_LONG + NVF_OPTICS_BEAT_STEP * f32(family % 4);",
            "let k = round(dir * (NVF_OPTICS_TILE / wave));",
            "let fade = smoothstep(NVF_OPTICS_WAVE_PX_FROM, NVF_OPTICS_WAVE_PX_TO, NVF_OPTICS_TILE / len / max(nvf_optics_spanned(aniso, dir), 1.0e-6));",
            "return sqrt(along * along * aniso.z * aniso.z + across * across * aniso.w * aniso.w);",
            "return vec4<f32>(way, across / clamp(cos_view, NVF_OPTICS_GRAZE_LEAST, 1.0), across);",
            "return nvf_puddle_slope_still(xz, footprint, vec4<f32>(1.0, 0.0, footprint, footprint), rain, seconds, wind, 1.0);",
        ] {
            assert!(source.contains(line), "{line}");
        }
        assert!(source.contains(&format!("const NVF_RIPPLE_LAYERS: u32 = {RIPPLE_LAYERS}u;")));
        assert!(source.contains("const NVF_OPTICS_FIRST_PERSON_FROM: f32 = 1.0 - FIRST_PERSON_DEPTH_SHARE;"));
        // The rings as the wet pass drew them before.
        let wet = include_str!("rain_wet.wesl");
        for name in ["CELL", "PERIOD", "SHARE", "RADIUS", "WIDTH", "HEIGHT", "WRAP"] {
            let ours = source.lines().find(|l| l.starts_with(&format!("const NVF_RIPPLE_{name}:"))).expect(name).replacen("NVF_", "", 1);
            assert!(!wet.contains("const RIPPLE_") || wet.contains(&ours), "{ours}");
        }
        // The interface the wet pass calls, and no bindings of its own.
        assert!(source.contains("fn nvf_puddle_slope(xz: vec2<f32>, footprint: f32, rain: f32, seconds: f32, wind: vec4<f32>) -> vec2<f32>"));
        assert!(source.contains("fn nvf_puddle_footprint(dist: f32, cos_view: f32, view_y_scale: f32, height: f32) -> f32"));
        assert!(source.contains("fn nvf_puddle_env(cube: texture_cube<f32>, cube_sampler: sampler, view: NvfPuddleView, dir: vec3<f32>, rough: f32) -> vec3<f32>"));
        assert!(!source.contains("@group") && !source.contains("@binding") && !source.contains("var<storage"));
        assert!(!source.contains("textureSample(") && !source.contains("dpdx") && !source.contains("fwidth"), "no derivatives: callable anywhere");
        assert!(source.contains("import nvforever::wind_field::nvf_wind_gust;"));
    }

    /// The two depth variants of `nvf_puddle_reflect` are the same function.
    #[test]
    fn both_depth_variants_have_one_body() {
        let source = source() + "\n";
        let body = |head: &str| {
            let start = source.find(head).unwrap_or_else(|| panic!("{head}"));
            let open = start + source[start..].find('{').unwrap();
            let end = open + source[open..].find("\n}\n").unwrap();
            source[open..end].to_string()
        };
        let single = body("@if(!MULTISAMPLED)\nfn nvf_puddle_reflect(depth: texture_depth_2d, scene: texture_2d<f32>, cube: texture_cube<f32>, cube_sampler: sampler, view: NvfPuddleView, at: vec3<f32>, n: vec3<f32>, ground: vec3<f32>, rough: f32) -> vec4<f32>");
        let multi = body("@if(MULTISAMPLED)\nfn nvf_puddle_reflect(depth: texture_depth_multisampled_2d, scene: texture_2d<f32>, cube: texture_cube<f32>, cube_sampler: sampler, view: NvfPuddleView, at: vec3<f32>, n: vec3<f32>, ground: vec3<f32>, rough: f32) -> vec4<f32>");
        assert_eq!(single, multi);
        assert!(single.len() > 1000);
    }

    /// The module composed into a fragment shader that binds what the wet pass binds and calls
    /// every function, as Bevy composes it, validates with naga with either depth.
    #[test]
    fn the_module_composes_and_validates_with_either_depth() {
        use crate::mesh_blend_shader_tests::{compose, vendored_modules};
        use bevy::shader::ShaderDefVal;
        let check = r"
import nvforever::rain_optics::{NvfPuddleView, nvf_puddle_slope, nvf_puddle_reflect, nvf_puddle_footprint, nvf_puddle_env, NVF_PUDDLE_REFLECT_WORTH, NVF_PUDDLE_ROUGH};

@group(0) @binding(0) var<uniform> u: array<vec4<f32>, 8>;
@if(MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var scene: texture_2d<f32>;
@group(0) @binding(3) var cube: texture_cube<f32>;
@group(0) @binding(4) var cube_sampler: sampler;

@fragment
fn check(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let view = NvfPuddleView(u[0], u[1], u[2], u[3], u[4], u[5], u[6]);
    let at = vec3<f32>(position.x, -120.0, -position.y);
    let fp = nvf_puddle_footprint(length(at), 0.3, u[1].w, u[3].w);
    let s = nvf_puddle_slope(at.xz, fp, u[7].x, u[7].y, u[7]);
    let n = normalize(vec3<f32>(-s.x, 1.0, -s.y));
    var r = vec4<f32>(nvf_puddle_env(cube, cube_sampler, view, n, 0.5), 0.0);
    if u[7].z > NVF_PUDDLE_REFLECT_WORTH {
        r = nvf_puddle_reflect(depth, scene, cube, cube_sampler, view, at, n, vec3<f32>(0.0, 1.0, 0.0), NVF_PUDDLE_ROUGH);
    }
    return r;
}
";
        let mut modules = vendored_modules();
        for (name, text) in [
            ("nvforever/rain_optics_check", check.to_string()),
            ("nvforever/rain_optics", include_str!("rain_optics.wesl").to_string()),
            ("nvforever/wind_field", include_str!("wind_field.wesl").to_string()),
            ("nvf_assets/first_person_depth", include_str!("../../nvf-assets/src/first_person_depth.wesl").to_string()),
        ] {
            modules.push((format!("embedded://{name}.wesl"), text));
        }
        for multi in [false, true] {
            let defs = vec![ShaderDefVal::Bool("MULTISAMPLED".into(), multi)];
            let composed = compose(&modules, "embedded://nvforever/rain_optics_check.wesl", &defs);
            let module = wgpu::naga::front::wgsl::parse_str(&composed).unwrap_or_else(|e| panic!("multi={multi}: {}", e.emit_to_string(&composed)));
            assert!(module.entry_points.iter().any(|e| e.name == "check"), "multi={multi}");
            wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all())
                .validate(&module)
                .unwrap_or_else(|e| panic!("multi={multi}: {e:?}"));
        }
    }
}
