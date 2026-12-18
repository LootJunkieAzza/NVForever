// Where puddles stand (rain_wet.rs; imported as `nvforever::rain_puddle`): world-anchored
// low-frequency noise filled from its peaks outward as standing water builds up. No bindings, so
// any rain shader can ask (the wet ground draws them, the impacts may ask where they land). Also
// a footstep's rings on them (`wet_step_rings`, puddle_step.rs),
// the small hash and value noise the wet ground shares, and the ground map's lookup
// (`wet_ground_map`: the caller passes the map, its sampler and its uniform). An engineering choice of NVForever's own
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

// The ground's map (rain_ground.rs; the texture `GroundGpu`, filtered and repeating): a cell's
// side (units) and the ring's side (cells); the rim, in cells from the ring's middle, over which
// it gives way to the weather-wide stores; how far a receiver may lie from the cover grid's top
// and still be on the map's layer (full within the first, none past the second); the least
// confidence read as any (rain_ground.rs CELL, SIDE, RIM_FROM, RIM_TO, LAYER_NEAR, LAYER_FAR,
// LEAST; a test ties them).
const GROUND_MAP_CELL: f32 = 48.0;
const GROUND_MAP_SIDE: f32 = 64.0;
const GROUND_MAP_RIM_FROM: f32 = 22.0;
const GROUND_MAP_RIM_TO: f32 = 30.0;
const GROUND_MAP_LAYER_NEAR: f32 = 16.0;
const GROUND_MAP_LAYER_FAR: f32 = 48.0;
const GROUND_MAP_LEAST: f32 = 0.02;

// The ground's own history at `world` (Bevy) for a face of normal `n`, from the map `map` read
// through `map_sampler`, `centre` the map's uniform (rain_ground.rs `RainGround::uniform`: xy the
// ring's middle, world x, z; z 1 while it holds anything) and `top` the cover grid's top there
// (rain_cover.wesl `nvf_rain_top`): x the film, y the standing water, z the share they stand for
// (0 with an empty map, off it, past its rim, off its layer, facing sideways or nothing known
// there). The caller mixes the weather-wide stores towards x and y by z. Its film and water hold
// the place's shelter already. Whole only on the map's own surface (within
// GROUND_MAP_LAYER_NEAR of the top); beyond it, in the layer's fade, the share is scaled by
// `own`, the place's own shelter share 0..1 (the caller's test: an impact's `nvf_rain_open`), so
// the map never overrides a blocked place under a wet top (rain_ground.rs `yielded`).
// rain_wet.wesl `wet_ground` is the same lookup.
fn wet_ground_map(map: texture_2d<f32>, map_sampler: sampler, centre: vec4<f32>, world: vec3<f32>, n: vec3<f32>, top: f32, own: f32) -> vec3<f32> {
    if centre.z < 0.5 {
        return vec3<f32>(0.0);
    }
    let up = smoothstep(0.5, 0.8, n.y);
    let reach = max(abs(world.x - centre.x), abs(world.z - centre.y)) / GROUND_MAP_CELL;
    let rim = 1.0 - smoothstep(GROUND_MAP_RIM_FROM, GROUND_MAP_RIM_TO, reach);
    if up <= 0.0 || rim <= 0.0 {
        return vec3<f32>(0.0);
    }
    // One layer: the cover grid's top there (a balcony's floor, not the road under it).
    let layer = 1.0 - smoothstep(GROUND_MAP_LAYER_NEAR, GROUND_MAP_LAYER_FAR, abs(world.y - top));
    if layer <= 0.0 {
        return vec3<f32>(0.0);
    }
    let s = textureSampleLevel(map, map_sampler, world.xz / (GROUND_MAP_CELL * GROUND_MAP_SIDE), 0.0);
    let known = clamp(s.b, 0.0, 1.0);
    if known < GROUND_MAP_LEAST {
        return vec3<f32>(0.0);
    }
    let held = clamp(s.rg / known, vec2<f32>(0.0), vec2<f32>(1.0));
    let whole = abs(world.y - top) <= GROUND_MAP_LAYER_NEAR;
    return vec3<f32>(held, up * rim * layer * known * select(clamp(own, 0.0, 1.0), 1.0, whole));
}

// A footstep's rings on a puddle (puddle_step.rs, its CPU twin `ring_slope`): the first ring's
// radius starts at STEP_RING_START (about the foot) and grows at STEP_RING_SPEED units a second;
// a second follows STEP_RING_GAP seconds behind at STEP_RING_SECOND of its height; each is a crest
// exp(-x^2) STEP_RING_WIDTH wide; both fade as (1 - age / STEP_RING_LIFE)^2; the slope at full
// strength reaches about STEP_RING_HEIGHT * 0.86 / STEP_RING_WIDTH [design: an NVForever
// adaptation, the rain rings' closed form (rain_optics.wesl) for one foot; wider and slower than a
// drop's, larger than real so they read at a standing player's distance].
const STEP_RING_START: f32 = 5.0;
const STEP_RING_SPEED: f32 = 30.0;
const STEP_RING_WIDTH: f32 = 2.5;
const STEP_RING_LIFE: f32 = 1.6;
const STEP_RING_GAP: f32 = 0.22;
const STEP_RING_SECOND: f32 = 0.55;
const STEP_RING_HEIGHT: f32 = 1.0;

// The slope (d height / d x, d height / d z) of one footstep's rings at offset `d` from the foot
// (world x, z units), `age` seconds after it landed, `strength` 0..1. 0 before it, after
// STEP_RING_LIFE, beyond the outer ring's reach and at the foot itself.
fn wet_step_rings(d: vec2<f32>, age: f32, strength: f32) -> vec2<f32> {
    if !(age >= 0.0 && age < STEP_RING_LIFE && strength > 0.0) {
        return vec2<f32>(0.0);
    }
    let r = length(d);
    if r < 1.0e-3 || r > STEP_RING_START + STEP_RING_LIFE * STEP_RING_SPEED + 3.0 * STEP_RING_WIDTH {
        return vec2<f32>(0.0);
    }
    let life = 1.0 - age / STEP_RING_LIFE;
    var slope = 0.0;
    for (var k = 0u; k < 2u; k++) {
        let a = age - f32(k) * STEP_RING_GAP;
        if a < 0.0 {
            continue;
        }
        let x = (r - (STEP_RING_START + a * STEP_RING_SPEED)) / STEP_RING_WIDTH;
        slope += -2.0 * x * exp(-x * x) / STEP_RING_WIDTH * select(1.0, STEP_RING_SECOND, k == 1u);
    }
    return d / r * (slope * life * life * min(strength, 1.0) * STEP_RING_HEIGHT);
}

// At world (x, z) `xz` with standing water `w` 0..1: x, how much of the ground is under a puddle
// 0..1; y, the damp band about it 0..1. The caller decides whether the place can hold water at
// all (nearly flat, the topmost surface).
fn wet_puddle(xz: vec2<f32>, w: f32) -> vec2<f32> {
    let n = PUDDLE_LARGE_SHARE * wet_noise(xz / PUDDLE_LARGE, 61u) + (1.0 - PUDDLE_LARGE_SHARE) * wet_noise(xz / PUDDLE_SMALL, 62u);
    let level = wet_puddle_level(w);
    return vec2<f32>(smoothstep(level, level + PUDDLE_SHORE, n), smoothstep(level - PUDDLE_DAMP, level, n));
}

// The shown shoreline (second play test: hard puddle edges) [design: an NVForever adaptation]. The
// puddles' noise as above, its shore measured in world units, not in noise: the signed distance
// into the water is the noise over its level (from the middle of `wet_puddle`'s shore,
// PUDDLE_SHORE_MIDDLE over it) by the noise's slope (never under PUDDLE_SHORE_SLOPE_LEAST a unit,
// so a nearly level noise does not throw the shore far), broken by grain: a world noise of
// PUDDLE_GRAIN_LARGE units moving it up to PUDDLE_GRAIN_LARGE_UNITS either way, a finer one of
// PUDDLE_GRAIN_SMALL units up to PUDDLE_GRAIN_SMALL_UNITS (gone where a pixel covers a quarter to
// half its cell), and the caller's `grain` -1..1 (the surface's own shade) up to
// PUDDLE_GRAIN_SHADE_UNITS; less PUDDLE_SHORE_SINK units on ground short of level. The water
// rises from none to whole over PUDDLE_SHORE_UNITS (never under PUDDLE_SHORE_PX pixels); the damp
// band reaches PUDDLE_DAMP_UNITS further out; the wind's ripples stand only PUDDLE_STILL_UNITS
// in from the shore's inner side (none on its thin edge).
const PUDDLE_SHORE_MIDDLE: f32 = 0.015;
const PUDDLE_SHORE_SLOPE_LEAST: f32 = 0.0004;
const PUDDLE_SHORE_UNITS: f32 = 16.0;
const PUDDLE_SHORE_PX: f32 = 2.5;
const PUDDLE_GRAIN_LARGE: f32 = 40.0;
const PUDDLE_GRAIN_SMALL: f32 = 12.0;
const PUDDLE_GRAIN_LARGE_UNITS: f32 = 7.0;
const PUDDLE_GRAIN_SMALL_UNITS: f32 = 3.0;
const PUDDLE_GRAIN_SHADE_UNITS: f32 = 3.0;
const PUDDLE_SHORE_SINK: f32 = 24.0;
const PUDDLE_DAMP_UNITS: f32 = 40.0;
const PUDDLE_STILL_UNITS: f32 = 24.0;
// The signed distance given where no water stands at all [design].
const PUDDLE_SHORE_FAR: f32 = 10000.0;

// `wet_noise` (x, the same value) with its slope along p's x and y (y, z), on the unit lattice.
fn wet_noise_slope(p: vec2<f32>, seed: u32) -> vec3<f32> {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let du = 6.0 * f * (1.0 - f);
    let c = vec2<i32>(i);
    let a = wet_unit(wet_cell_hash(c, seed));
    let b = wet_unit(wet_cell_hash(c + vec2<i32>(1, 0), seed));
    let d = wet_unit(wet_cell_hash(c + vec2<i32>(0, 1), seed));
    let e = wet_unit(wet_cell_hash(c + vec2<i32>(1, 1), seed));
    let k = a - b - d + e;
    let value = mix(mix(a, b, u.x), mix(d, e, u.x), u.y);
    return vec3<f32>(value, du.x * (b - a + k * u.y), du.y * (d - a + k * u.x));
}

// At world (x, z) `xz` with standing water `w` 0..1, a pixel covering `footprint` units there,
// `level01` 0..1 how level the ground is (1 level enough for a whole puddle) and the surface's
// shade `grain` -1..1 (darker more): x the water's share 0..1, y the damp band 0..1, z the share
// standing deep and level enough for the wind's ripples 0..1, w the signed distance into the
// water (units; negative outside). rain_wet.rs `shore_twin::shore`.
fn wet_puddle_shore(xz: vec2<f32>, w: f32, footprint: f32, level01: f32, grain: f32) -> vec4<f32> {
    if !(w > 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, -PUDDLE_SHORE_FAR);
    }
    let large = wet_noise_slope(xz / PUDDLE_LARGE, 61u);
    let small = wet_noise_slope(xz / PUDDLE_SMALL, 62u);
    let n = PUDDLE_LARGE_SHARE * large.x + (1.0 - PUDDLE_LARGE_SHARE) * small.x;
    let slope = PUDDLE_LARGE_SHARE * large.yz / PUDDLE_LARGE + (1.0 - PUDDLE_LARGE_SHARE) * small.yz / PUDDLE_SMALL;
    let level = wet_puddle_level(w);
    var s = (n - level - PUDDLE_SHORE_MIDDLE) / max(length(slope), PUDDLE_SHORE_SLOPE_LEAST);
    let fine = 1.0 - smoothstep(0.25, 0.5, max(footprint, 0.0) / PUDDLE_GRAIN_SMALL);
    s += PUDDLE_GRAIN_LARGE_UNITS * (2.0 * wet_noise(xz / PUDDLE_GRAIN_LARGE, 63u) - 1.0);
    if fine > 0.0 {
        s += fine * PUDDLE_GRAIN_SMALL_UNITS * (2.0 * wet_noise(xz / PUDDLE_GRAIN_SMALL, 64u) - 1.0);
    }
    s += PUDDLE_GRAIN_SHADE_UNITS * clamp(grain, -1.0, 1.0);
    s -= PUDDLE_SHORE_SINK * (1.0 - clamp(level01, 0.0, 1.0));
    let rim = 0.5 * max(PUDDLE_SHORE_UNITS, PUDDLE_SHORE_PX * max(footprint, 0.0));
    let pool = smoothstep(-rim, rim, s);
    let damp = smoothstep(-rim - PUDDLE_DAMP_UNITS, -rim, s);
    let still = smoothstep(rim, rim + PUDDLE_STILL_UNITS, s) * clamp(level01, 0.0, 1.0);
    return vec4<f32>(pool, max(damp, pool), still, s);
}
