// Where puddles stand (rain_wet.rs; imported as `nvforever::rain_puddle`): world-anchored
// low-frequency noise filled from its peaks outward as standing water builds up. No bindings, so
// any rain shader can ask (the wet ground draws them, the impacts may ask where they land). Also
// the small hash and value noise the wet ground shares. An engineering choice of NVForever's own
// [design; the concept of puddle masks filled from their middle: Weick and Zhou, Far Cry 6, slide
// 57; no code or numbers taken].

// The puddles' noise: two scales (units) and their weights; the level the water fills down to
// dry and at full water (rain_wet.rs `puddle_level`), the shore's width in noise, the damp band
// about a puddle [design].
const PUDDLE_LARGE: f32 = 700.0;
const PUDDLE_SMALL: f32 = 170.0;
const PUDDLE_LARGE_SHARE: f32 = 0.7;
const PUDDLE_EMPTY: f32 = 1.02;
const PUDDLE_FULL: f32 = 0.56;
const PUDDLE_SHORE: f32 = 0.03;
const PUDDLE_DAMP: f32 = 0.08;

// An integer hash: PCG [documented: Jarzynski and Olano 2020, "Hash Functions for GPU
// Rendering", JCGT 9(3)].
fn wet_hash(n: u32) -> u32 {
    let state = n * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn wet_cell_hash(c: vec2<i32>, seed: u32) -> u32 {
    return wet_hash(bitcast<u32>(c.x) ^ wet_hash(bitcast<u32>(c.y) ^ wet_hash(seed)));
}

// A hash to [0, 1).
fn wet_unit(h: u32) -> f32 {
    return f32(h >> 8u) / 16777216.0;
}

// Value noise 0..1 on a unit lattice, smoothly interpolated.
fn wet_noise(p: vec2<f32>, seed: u32) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let c = vec2<i32>(i);
    let a = wet_unit(wet_cell_hash(c, seed));
    let b = wet_unit(wet_cell_hash(c + vec2<i32>(1, 0), seed));
    let d = wet_unit(wet_cell_hash(c + vec2<i32>(0, 1), seed));
    let e = wet_unit(wet_cell_hash(c + vec2<i32>(1, 1), seed));
    return mix(mix(a, b, u.x), mix(d, e, u.x), u.y);
}

// The level the puddles' noise is filled down to for standing water `w` (rain_wet.rs
// `puddle_level`): above every peak when dry, PUDDLE_FULL at full water.
fn wet_puddle_level(w: f32) -> f32 {
    return mix(PUDDLE_EMPTY, PUDDLE_FULL, clamp(w, 0.0, 1.0));
}

// At world (x, z) `xz` with standing water `w` 0..1: x, how much of the ground is under a puddle
// 0..1; y, the damp band about it 0..1. The caller decides whether the place can hold water at
// all (nearly flat, the topmost surface).
fn wet_puddle(xz: vec2<f32>, w: f32) -> vec2<f32> {
    let n = PUDDLE_LARGE_SHARE * wet_noise(xz / PUDDLE_LARGE, 61u) + (1.0 - PUDDLE_LARGE_SHARE) * wet_noise(xz / PUDDLE_SMALL, 62u);
    let level = wet_puddle_level(w);
    return vec2<f32>(smoothstep(level, level + PUDDLE_SHORE, n), smoothstep(level - PUDDLE_DAMP, level, n));
}
