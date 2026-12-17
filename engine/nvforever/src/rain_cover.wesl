// The weather's cover on the GPU (rain_cover.rs, rain_cover_gpu.rs; docs/design/weather-wind.md
// §4 "Roofs"): where a drop or a splash is out of the rain. Imported as `nvforever::rain_cover`
// by every shader that draws rain near the camera; rain_cover_gpu.rs holds the same functions for
// the CPU, line for line, and its tests compare them.
//
// The texture (rain_cover_gpu.rs `CoverGpu`, Rgba32Float, read with textureLoad) holds one texel
// a sub-square of 32 units, (column, row) = the place's game (x, y) in those steps modulo the
// side: x the known surface's true height (game z, Bevy y), yz the square's place on the lattice
// (the slot must hold the place's own square: a ring wraps), w 1 where known. Its last row's
// first texel: x the highest known top, w 1 when anything is known.
//
// No bindings and no conditions here: each function takes the texture. Places are Bevy world
// (y up); game (x, y) is Bevy (x, -z). An engineering choice of NVForever's own, not the
// original game's [design].

// rain_cover.rs SUB, FINE, FINE_SIDE, MARGIN, SLAB, NO_TOP.
const NVF_RAIN_SUB: f32 = 4.0;
const NVF_RAIN_FINE: f32 = 32.0;
const NVF_RAIN_FINE_SIDE: i32 = 96;
const NVF_RAIN_MARGIN: f32 = 8.0;
const NVF_RAIN_SLAB: f32 = 64.0;
const NVF_RAIN_NO_TOP: f32 = -1.0e30;
// How far (in height) a path must run into a slab to be wholly blocked, and how near a sub-square's
// side its neighbour starts to count, units [design: soft, never a hard line].
const NVF_RAIN_SOFT: f32 = 6.0;
const NVF_RAIN_SOFT_EDGE: f32 = 4.0;
// The path upwind: this many samples. The first ones are this far apart across (units: half a
// sub-square), so for some 390 units the path misses no more than a sub-square's corner; each after those is
// this much longer than the last, to some 1,280 units in all, where a roof narrower than a step can
// be missed [design].
const NVF_RAIN_STEPS: i32 = 35;
const NVF_RAIN_STEP: f32 = 16.0;
const NVF_RAIN_EVEN: i32 = 24;
const NVF_RAIN_GROW: f32 = 1.3;
// The coarse path (`nvf_rain_open_coarse`), for what is asked at every pixel: fewer samples, a
// sub-square apart from the start and each longer than the last, as far as the fine path [design].
const NVF_RAIN_COARSE_STEPS: i32 = 9;
const NVF_RAIN_COARSE_STEP: f32 = 32.0;
const NVF_RAIN_COARSE_GROW: f32 = 1.5;
// Larger than any place or height the grid holds.
const NVF_RAIN_FAR: f32 = 1.0e8;

// The texel of game place `g` (x, y) where its slot holds that place's own square; 0 otherwise.
fn nvf_rain_texel(cover: texture_2d<f32>, g: vec2<f32>) -> vec4<f32> {
    let fine = floor(g / NVF_RAIN_FINE);
    if !all(abs(fine) < vec2<f32>(NVF_RAIN_FAR)) {
        return vec4<f32>(0.0);
    }
    let f = vec2<i32>(fine);
    let side = vec2<i32>(NVF_RAIN_FINE_SIDE);
    let t = textureLoad(cover, ((f % side) + side) % side, 0);
    let square = vec2<i32>(floor(fine / NVF_RAIN_SUB));
    if t.w > 0.5 && i32(t.y) == square.x && i32(t.z) == square.y {
        return t;
    }
    return vec4<f32>(0.0);
}

// How much the slab under the known top of texel `t` blocks a path that runs between heights `lo`
// and `hi` over it: 0 clear, 1 blocked. A place not known blocks nothing.
fn nvf_rain_block(t: vec4<f32>, lo: f32, hi: f32) -> f32 {
    if t.w < 0.5 {
        return 0.0;
    }
    let overlap = min(hi, t.x - NVF_RAIN_MARGIN) - max(lo, t.x - NVF_RAIN_SLAB);
    return smoothstep(0.0, NVF_RAIN_SOFT, overlap);
}

// As `nvf_rain_block` at `g`, blended with the neighbouring sub-squares within NVF_RAIN_SOFT_EDGE
// of its sides, so the answer is soft across an edge (half and half on the line).
fn nvf_rain_block_soft(cover: texture_2d<f32>, g: vec2<f32>, lo: f32, hi: f32) -> f32 {
    let q = g / NVF_RAIN_FINE;
    let f = q - floor(q);
    let toward = select(vec2<f32>(-1.0), vec2<f32>(1.0), f >= vec2<f32>(0.5));
    let edge = min(f, vec2<f32>(1.0) - f) * NVF_RAIN_FINE;
    let w = 0.5 * (vec2<f32>(1.0) - clamp(edge / NVF_RAIN_SOFT_EDGE, vec2<f32>(0.0), vec2<f32>(1.0)));
    let b = nvf_rain_block(nvf_rain_texel(cover, g), lo, hi);
    if max(w.x, w.y) <= 0.0 {
        return b;
    }
    let next = toward * NVF_RAIN_FINE;
    let bx = nvf_rain_block(nvf_rain_texel(cover, g + vec2<f32>(next.x, 0.0)), lo, hi);
    let by = nvf_rain_block(nvf_rain_texel(cover, g + vec2<f32>(0.0, next.y)), lo, hi);
    let bxy = nvf_rain_block(nvf_rain_texel(cover, g + next), lo, hi);
    return mix(mix(b, bx, w.x), mix(by, bxy, w.x), w.y);
}

// 1 where rain reaches `world`, 0 sheltered, soft across an edge. `slant` is how far a drop moves
// across (Bevy x, z) per unit it falls, so its path back up runs against it. The path is followed
// upwind for up to some 1,280 units across, each sample over the height span the path has there; it is
// blocked where that span runs into the slab under a known top (NVF_RAIN_SLAB). So a drop under an
// eave is wetted from the side and one under a bridge's deck is dry, unless the wind blows it in
// past the rim before it would have to pass the deck; straight down, anything known above blocks.
// A place not known is open.
fn nvf_rain_open(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> f32 {
    return nvf_rain_path(cover, world, slant, NVF_RAIN_STEPS, NVF_RAIN_STEP, NVF_RAIN_EVEN, NVF_RAIN_GROW);
}

// As `nvf_rain_open` in a quarter of the reads; a roof narrower than its steps can be missed.
fn nvf_rain_open_coarse(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> f32 {
    return nvf_rain_path(cover, world, slant, NVF_RAIN_COARSE_STEPS, NVF_RAIN_COARSE_STEP, 1, NVF_RAIN_COARSE_GROW);
}

// The path of both: `steps` samples, `first` apart, each from the `even`th on `grow` times longer.
fn nvf_rain_path(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>, steps: i32, first: f32, even: i32, grow: f32) -> f32 {
    let summary = textureLoad(cover, vec2<i32>(0, NVF_RAIN_FINE_SIDE), 0);
    if summary.w < 0.5 {
        return 1.0;
    }
    let highest = summary.x - NVF_RAIN_MARGIN;
    let g = vec2<f32>(world.x, -world.z);
    let s = length(slant);
    let leans = s > 1.0e-4;
    // Upwind in game (x, y): against the drift, Bevy (x, z) to game (x, -z).
    let way = select(vec2<f32>(0.0), vec2<f32>(-slant.x, slant.y) / max(s, 1.0e-4), leans);
    let rise = 1.0 / max(s, 1.0e-4);
    // How far across the path has been followed, and the next sample's share of it.
    var gone = 0.5 * first;
    var stride = first;
    var hi = world.y + select(NVF_RAIN_FAR, gone * rise, leans);
    var blocked = nvf_rain_block_soft(cover, g, world.y, hi);
    for (var k = 1; k < steps; k++) {
        let lo = hi;
        if lo > highest || blocked >= 1.0 {
            break;
        }
        hi = world.y + (gone + stride) * rise;
        blocked = max(blocked, nvf_rain_block(nvf_rain_texel(cover, g + way * (gone + 0.5 * stride)), lo, hi));
        gone += stride;
        if k >= even {
            stride *= grow;
        }
    }
    return 1.0 - blocked;
}

// x: `nvf_rain_open`; y: how far that answer can be trusted, 1 measured here, 0 nothing known (the
// answer is then "open", and the caller picks its own fallback).
fn nvf_rain_shelter(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(nvf_rain_open(cover, world, slant), nvf_rain_known(cover, world));
}

// As `nvf_rain_shelter` by the coarse path.
fn nvf_rain_shelter_coarse(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(nvf_rain_open_coarse(cover, world, slant), nvf_rain_known(cover, world));
}

// 1 where the square under `world` has been sampled, else 0.
fn nvf_rain_known(cover: texture_2d<f32>, world: vec3<f32>) -> f32 {
    return select(0.0, 1.0, nvf_rain_texel(cover, vec2<f32>(world.x, -world.z)).w > 0.5);
}

// The known surface's true height under `world` (Bevy y), or NVF_RAIN_NO_TOP.
fn nvf_rain_top(cover: texture_2d<f32>, world: vec3<f32>) -> f32 {
    let t = nvf_rain_texel(cover, vec2<f32>(world.x, -world.z));
    return select(NVF_RAIN_NO_TOP, t.x, t.w > 0.5);
}
