// The weather's cover on the GPU (rain_cover.rs, rain_cover_gpu.rs; docs/design/weather-wind.md
// §4 "Roofs"): where a drop or a splash is out of the rain. Imported as `nvforever::rain_cover`
// by every shader that draws rain near the camera; rain_cover_gpu.rs holds the same functions for
// the CPU, line for line, and its tests compare them.
//
// The texture (rain_cover_gpu.rs `CoverGpu`, Rgba32Float, read with textureLoad) holds one texel
// a sub-square of 32 units, (column, row) = the place's game (x, y) in those steps modulo the
// side: x the known surface's true height (game z, Bevy y), yz the square's place on the lattice
// (the slot must hold the place's own square: a ring wraps), w its mark where known (above a half:
// 1 + the surface's class, 4 more when stale; rain_cover.rs `mark`), 0 otherwise. The next row's
// first texel: x the highest known top, w 1 when anything is known. Below that, the wind-aligned
// layer (rain_cover/slant.rs): one texel a line of the rain's slant, (column, row - SLANT_ROW) its
// lattice place modulo the layer's side: x its first hit's height, yz its place, w 1; the first
// layer row's texel at column SLANT_SIDE: xy the slant the lines were cast along (Bevy x, z), z the
// height their places are taken at (Bevy y), w 1 while the layer holds lines. From NVF_RAIN_DEEP_ROW
// the second surfaces (rain_cover/deep.rs): one texel a sub-square at its grid texel's place, x the
// underside of the slab under the top (NVF_RAIN_NO_TOP: solid down), y the lower floor, z the top it
// was measured under (taken only while the grid texel's top is that one), w 1 + the floor's class;
// 0 where nothing is measured. Only the `_level` functions and `nvf_rain_receiver` read them.
//
// Confidence (`nvf_rain_shelter`'s y): NVF_RAIN_SURE measured along this slant (a layer line, or
// the grid's straight-down sample for straight rain), NVF_RAIN_DOWN measured straight down with
// the slanted path inferred, NVF_RAIN_STALE a stale square, 0 nothing known (open), and between
// them where a line's answer fades into the grid's.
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
// rain_cover.rs SLANT_ROW; rain_cover/slant.rs SLANT_SIDE, SLANT_CELL, SLANT_MIN, SLANT_TOL.
const NVF_RAIN_SLANT_ROW: i32 = 97;
const NVF_RAIN_SLANT_SIDE: i32 = 32;
const NVF_RAIN_SLANT_CELL: f32 = 40.0;
const NVF_RAIN_SLANT_MIN: f32 = 0.08;
const NVF_RAIN_SLANT_TOL: f32 = 16.0;
// rain_cover.rs DEEP_ROW; rain_cover/deep.rs THIN.
const NVF_RAIN_DEEP_ROW: i32 = 129;
const NVF_RAIN_THIN: f32 = 32.0;
// rain_cover.rs CONFIDENCE_SLANT, CONFIDENCE_DOWN, CONFIDENCE_STALE.
const NVF_RAIN_SURE: f32 = 1.0;
const NVF_RAIN_DOWN: f32 = 0.75;
const NVF_RAIN_STALE: f32 = 0.4;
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
    return nvf_rain_block_soft_level(cover, g, lo, hi, false);
}

// As `nvf_rain_block_soft`, each place's slab from `nvf_rain_bottom` (with `level`, the measured
// underside where one is held).
fn nvf_rain_block_soft_level(cover: texture_2d<f32>, g: vec2<f32>, lo: f32, hi: f32, level: bool) -> f32 {
    let q = g / NVF_RAIN_FINE;
    let f = q - floor(q);
    let toward = select(vec2<f32>(-1.0), vec2<f32>(1.0), f >= vec2<f32>(0.5));
    let edge = min(f, vec2<f32>(1.0) - f) * NVF_RAIN_FINE;
    let w = 0.5 * (vec2<f32>(1.0) - clamp(edge / NVF_RAIN_SOFT_EDGE, vec2<f32>(0.0), vec2<f32>(1.0)));
    let b = nvf_rain_block_at(cover, g, lo, hi, level);
    if max(w.x, w.y) <= 0.0 {
        return b;
    }
    let next = toward * NVF_RAIN_FINE;
    let bx = nvf_rain_block_at(cover, g + vec2<f32>(next.x, 0.0), lo, hi, level);
    let by = nvf_rain_block_at(cover, g + vec2<f32>(0.0, next.y), lo, hi, level);
    let bxy = nvf_rain_block_at(cover, g + next, lo, hi, level);
    return mix(mix(b, bx, w.x), mix(by, bxy, w.x), w.y);
}

// The second-surface texel of game place `g` whose grid texel is `t` (`nvf_rain_texel`, its square
// already checked), where it was measured under t's own top; 0 otherwise.
fn nvf_rain_deep(cover: texture_2d<f32>, g: vec2<f32>, t: vec4<f32>) -> vec4<f32> {
    if t.w < 0.5 {
        return vec4<f32>(0.0);
    }
    let f = vec2<i32>(floor(g / NVF_RAIN_FINE));
    let side = vec2<i32>(NVF_RAIN_FINE_SIDE);
    let d = textureLoad(cover, ((f % side) + side) % side + vec2<i32>(0, NVF_RAIN_DEEP_ROW), 0);
    if d.w > 0.5 && abs(d.z - t.x) <= NVF_RAIN_MARGIN {
        return d;
    }
    return vec4<f32>(0.0);
}

// The bottom of the slab under grid texel `t`'s top at `g` for a slanted path: with `level`, the
// measured underside where one is held (no thinner than NVF_RAIN_THIN; a solid column all the way
// down), else NVF_RAIN_SLAB under the top.
fn nvf_rain_bottom(cover: texture_2d<f32>, g: vec2<f32>, t: vec4<f32>, level: bool) -> f32 {
    if level {
        let d = nvf_rain_deep(cover, g, t);
        if d.w > 0.5 {
            return min(d.x, t.x - NVF_RAIN_THIN);
        }
    }
    return t.x - NVF_RAIN_SLAB;
}

// As `nvf_rain_block` at `g`, the slab's bottom from `nvf_rain_bottom` (without `level`, the same
// arithmetic as `nvf_rain_block`).
fn nvf_rain_block_at(cover: texture_2d<f32>, g: vec2<f32>, lo: f32, hi: f32, level: bool) -> f32 {
    let t = nvf_rain_texel(cover, g);
    if t.w < 0.5 {
        return 0.0;
    }
    let overlap = min(hi, t.x - NVF_RAIN_MARGIN) - max(lo, nvf_rain_bottom(cover, g, t, level));
    return smoothstep(0.0, NVF_RAIN_SOFT, overlap);
}

// 1 where rain reaches `world`, 0 sheltered, soft across an edge. `slant` is how far a drop moves
// across (Bevy x, z) per unit it falls, so its path back up runs against it. Near the camera, where
// the wind-aligned layer cast a line along this slant, the line's first hit says it (measured);
// elsewhere the path is followed upwind over the grid for up to some 1,280 units across, each
// sample over the height span the path has there, blocked where that span runs into the slab under
// a known top (NVF_RAIN_SLAB). So a drop under an eave is wetted from the side and one under a
// bridge's deck is dry, unless the wind blows it in past the rim before it would have to pass the
// deck; straight down, anything known above blocks. A place not known is open.
fn nvf_rain_open(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> f32 {
    return nvf_rain_measure(cover, world, slant, NVF_RAIN_STEPS, NVF_RAIN_STEP, NVF_RAIN_EVEN, NVF_RAIN_GROW).x;
}

// As `nvf_rain_open` in a quarter of the reads off the layer; a roof narrower than its steps can be
// missed.
fn nvf_rain_open_coarse(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> f32 {
    return nvf_rain_measure(cover, world, slant, NVF_RAIN_COARSE_STEPS, NVF_RAIN_COARSE_STEP, 1, NVF_RAIN_COARSE_GROW).x;
}

// Both answers: the layer's where its line holds whole (the grid's path is then not walked), the
// grid's where it holds nothing, faded between; x open, y confidence.
fn nvf_rain_measure(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>, steps: i32, first: f32, even: i32, grow: f32) -> vec2<f32> {
    return nvf_rain_measure_level(cover, world, slant, steps, first, even, grow, false);
}

// As `nvf_rain_measure`, the grid's path level-aware with `level` (`nvf_rain_path_level`).
fn nvf_rain_measure_level(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>, steps: i32, first: f32, even: i32, grow: f32, level: bool) -> vec2<f32> {
    let line = nvf_rain_slanted(cover, world, slant);
    if line.y >= 1.0 {
        return vec2<f32>(line.x, NVF_RAIN_SURE);
    }
    let open = nvf_rain_path_level(cover, world, slant, steps, first, even, grow, level);
    let sure = nvf_rain_grid_sure(cover, world, slant);
    return vec2<f32>(mix(open, line.x, line.y), mix(sure, NVF_RAIN_SURE, line.y));
}

// What a grid texel's w says: x 1 known, y 1 stale, z the surface's class (0 not told, 1
// absorbent, 2 hard, 3 metal).
fn nvf_rain_mark(t: vec4<f32>) -> vec3<f32> {
    if t.w < 0.5 {
        return vec3<f32>(0.0);
    }
    let code = max(i32(round(t.w)) - 1, 0);
    return vec3<f32>(1.0, select(0.0, 1.0, code >= 4), f32(code % 4));
}

// How far the grid's answer at `world` holds for rain of `slant`: measured along it when straight,
// inferred when slanted, less when stale, 0 not known.
fn nvf_rain_grid_sure(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> f32 {
    let m = nvf_rain_mark(nvf_rain_texel(cover, vec2<f32>(world.x, -world.z)));
    if m.x < 0.5 {
        return 0.0;
    }
    if m.y > 0.5 {
        return NVF_RAIN_STALE;
    }
    return mix(NVF_RAIN_SURE, NVF_RAIN_DOWN, smoothstep(0.0, NVF_RAIN_SLANT_MIN, length(slant)));
}

// The layer's texel of the line through place `u` (game x, y at the layer's height) where its slot
// holds that line; 0 otherwise.
fn nvf_rain_line(cover: texture_2d<f32>, u: vec2<f32>) -> vec4<f32> {
    let cell = floor(u / NVF_RAIN_SLANT_CELL);
    if !all(abs(cell) < vec2<f32>(NVF_RAIN_FAR)) {
        return vec4<f32>(0.0);
    }
    let c = vec2<i32>(cell);
    let side = vec2<i32>(NVF_RAIN_SLANT_SIDE);
    let t = textureLoad(cover, ((c % side) + side) % side + vec2<i32>(0, NVF_RAIN_SLANT_ROW), 0);
    if t.w > 0.5 && i32(t.y) == c.x && i32(t.z) == c.y {
        return t;
    }
    return vec4<f32>(0.0);
}

// Line `t`'s answer for a place at height `y`: x 1 open, 0 below its first hit (soft as the slab
// is); y how far that holds, by how far across (`drift` per unit of height) the rain now strays
// from the line at what could stop it: the hit itself, or for an open place anything up to
// `highest`. A line not known holds nothing.
fn nvf_rain_line_answer(t: vec4<f32>, y: f32, drift: f32, highest: f32) -> vec2<f32> {
    if t.w < 0.5 {
        return vec2<f32>(1.0, 0.0);
    }
    let open = 1.0 - smoothstep(0.0, NVF_RAIN_SOFT, (t.x - NVF_RAIN_MARGIN) - y);
    let reach = max(mix(highest, t.x, 1.0 - open) - y, 0.0);
    return vec2<f32>(open, 1.0 - smoothstep(0.5 * NVF_RAIN_SLANT_TOL, NVF_RAIN_SLANT_TOL, drift * reach));
}

// The layer's answer at `world` for rain of `slant`, soft across a line's side as the grid's is:
// x open, y how far it holds (0 where the layer knows nothing or idles).
fn nvf_rain_slanted(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> vec2<f32> {
    let head = textureLoad(cover, vec2<i32>(NVF_RAIN_SLANT_SIDE, NVF_RAIN_SLANT_ROW), 0);
    if head.w < 0.5 {
        return vec2<f32>(1.0, 0.0);
    }
    let summary = textureLoad(cover, vec2<i32>(0, NVF_RAIN_FINE_SIDE), 0);
    let highest = select(NVF_RAIN_FAR, summary.x, summary.w > 0.5);
    let drift = length(slant - head.xy);
    // Where the line through `world` crosses the layer's height (game x, y): down along its slant.
    let u = vec2<f32>(world.x, -world.z) + vec2<f32>(head.x, -head.y) * (world.y - head.z);
    let q = u / NVF_RAIN_SLANT_CELL;
    let f = q - floor(q);
    let toward = select(vec2<f32>(-1.0), vec2<f32>(1.0), f >= vec2<f32>(0.5));
    let edge = min(f, vec2<f32>(1.0) - f) * NVF_RAIN_SLANT_CELL;
    let w = 0.5 * (vec2<f32>(1.0) - clamp(edge / NVF_RAIN_SOFT_EDGE, vec2<f32>(0.0), vec2<f32>(1.0)));
    let a = nvf_rain_line_answer(nvf_rain_line(cover, u), world.y, drift, highest);
    if max(w.x, w.y) <= 0.0 {
        return a;
    }
    let next = toward * NVF_RAIN_SLANT_CELL;
    let bx = nvf_rain_line_answer(nvf_rain_line(cover, u + vec2<f32>(next.x, 0.0)), world.y, drift, highest);
    let by = nvf_rain_line_answer(nvf_rain_line(cover, u + vec2<f32>(0.0, next.y)), world.y, drift, highest);
    let bxy = nvf_rain_line_answer(nvf_rain_line(cover, u + next), world.y, drift, highest);
    // Each line's openness counts by how far it holds: a line that holds nothing says nothing
    // about the place, so it takes no share of the answer.
    let held = mix(mix(a.y, bx.y, w.x), mix(by.y, bxy.y, w.x), w.y);
    let open = mix(mix(a.x * a.y, bx.x * bx.y, w.x), mix(by.x * by.y, bxy.x * bxy.y, w.x), w.y);
    return vec2<f32>(select(1.0, open / held, held > 1.0e-4), held);
}

// The path of both: `steps` samples, `first` apart, each from the `even`th on `grow` times longer.
fn nvf_rain_path(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>, steps: i32, first: f32, even: i32, grow: f32) -> f32 {
    return nvf_rain_path_level(cover, world, slant, steps, first, even, grow, false);
}

// As `nvf_rain_path`; with `level` each place's slab runs from its measured underside (module notes).
fn nvf_rain_path_level(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>, steps: i32, first: f32, even: i32, grow: f32, level: bool) -> f32 {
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
    var blocked = nvf_rain_block_soft_level(cover, g, world.y, hi, level);
    for (var k = 1; k < steps; k++) {
        let lo = hi;
        if lo > highest || blocked >= 1.0 {
            break;
        }
        hi = world.y + (gone + stride) * rise;
        blocked = max(blocked, nvf_rain_block_at(cover, g + way * (gone + 0.5 * stride), lo, hi, level));
        gone += stride;
        if k >= even {
            stride *= grow;
        }
    }
    return 1.0 - blocked;
}

// x: `nvf_rain_open`; y: how far that answer can be trusted (module notes: NVF_RAIN_SURE measured
// along this slant, NVF_RAIN_DOWN measured straight down, NVF_RAIN_STALE stale, 0 nothing known: the
// answer is then "open", and the caller picks its own fallback).
fn nvf_rain_shelter(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> vec2<f32> {
    return nvf_rain_measure(cover, world, slant, NVF_RAIN_STEPS, NVF_RAIN_STEP, NVF_RAIN_EVEN, NVF_RAIN_GROW);
}

// As `nvf_rain_shelter` by the coarse path.
fn nvf_rain_shelter_coarse(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> vec2<f32> {
    return nvf_rain_measure(cover, world, slant, NVF_RAIN_COARSE_STEPS, NVF_RAIN_COARSE_STEP, 1, NVF_RAIN_COARSE_GROW);
}

// As `nvf_rain_open` for a place at any height (rain_cover.rs `RainCover::exposure_at_level`): where
// the layer's line does not hold, the path upwind meets each place's slab from its measured
// underside to its top (rain_cover/deep.rs), so the road under a deep deck is dry until the slant
// carries the rain in under the rim, the deck's top is open and the floor just inside a doorway is
// wet while the lintel shelters what lies farther in. Without second surfaces held: `nvf_rain_open`.
fn nvf_rain_open_level(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> f32 {
    return nvf_rain_measure_level(cover, world, slant, NVF_RAIN_STEPS, NVF_RAIN_STEP, NVF_RAIN_EVEN, NVF_RAIN_GROW, true).x;
}

// x: `nvf_rain_open_level`; y: its confidence, as `nvf_rain_shelter`'s.
fn nvf_rain_shelter_level(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> vec2<f32> {
    return nvf_rain_measure_level(cover, world, slant, NVF_RAIN_STEPS, NVF_RAIN_STEP, NVF_RAIN_EVEN, NVF_RAIN_GROW, true);
}

// As `nvf_rain_shelter_level` by the coarse path (a wall thinner than its steps can be missed).
fn nvf_rain_shelter_level_coarse(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> vec2<f32> {
    return nvf_rain_measure_level(cover, world, slant, NVF_RAIN_COARSE_STEPS, NVF_RAIN_COARSE_STEP, 1, NVF_RAIN_COARSE_GROW, true);
}

// The surface that receives the rain falling down `world`'s column (rain_cover.rs
// `RainCover::receiver_at`): x its height (Bevy y), y its class (as `nvf_rain_surface`), z 1 known;
// the lower floor where `world` lies more than NVF_RAIN_MARGIN under a measured second level's
// underside, else the grid's top; (NVF_RAIN_NO_TOP, 0, 0) where nothing is known.
fn nvf_rain_receiver(cover: texture_2d<f32>, world: vec3<f32>) -> vec3<f32> {
    let g = vec2<f32>(world.x, -world.z);
    let t = nvf_rain_texel(cover, g);
    if t.w < 0.5 {
        return vec3<f32>(NVF_RAIN_NO_TOP, 0.0, 0.0);
    }
    let d = nvf_rain_deep(cover, g, t);
    if d.w > 0.5 && world.y < d.x - NVF_RAIN_MARGIN {
        return vec3<f32>(d.y, f32(max(i32(round(d.w)) - 1, 0)), 1.0);
    }
    return vec3<f32>(t.x, nvf_rain_mark(t).z, 1.0);
}

// What the known surface under `world` is made of (rain_cover.rs `Surface::code`): 0 not told (or
// nothing known), 1 absorbent (soil, sand), 2 hard (stone, concrete, wood), 3 metal.
fn nvf_rain_surface(cover: texture_2d<f32>, world: vec3<f32>) -> f32 {
    return nvf_rain_mark(nvf_rain_texel(cover, vec2<f32>(world.x, -world.z))).z;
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
