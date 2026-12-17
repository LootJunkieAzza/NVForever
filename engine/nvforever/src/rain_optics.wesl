// Water optics for the puddles of wet ground (rain_optics.rs; docs/design/weather-wind.md §4
// "Wet ground"): the moving surface of standing water and what it reflects. Imported as
// `nvforever::rain_optics` by the wet pass (rain_wet.wesl). rain_optics.rs holds the same
// functions for the CPU, line for line, and its tests compare the two.
//
// - `nvf_puddle_slope`: the water's slope along world x and z. Rings struck by the rain falling
//   at the place, and wind ripples: eight fixed families of crests, one every 45 degrees, read at
//   the place minus the wind's summed displacement (a share of it, `NVF_OPTICS_CARRY`) and
//   weighted by how far each runs with the wind. A change of wind changes the weights, never a
//   coordinate's scale or turn, so the pattern neither jumps nor swims; the gust field
//   (nvforever::wind_field) makes them come and go in patches. Every crest is a whole number of
//   waves across a tile of `NVF_OPTICS_TILE` units, the share of the gusts' period the carried
//   displacement wraps at, so no wrap shows. Each part fades out where a pixel covers too much
//   of it to hold still.
// - `nvf_puddle_reflect`: a short screen-space trace of the depth prepass along the reflected
//   view, read in the opaque picture's copy where it hits, with a confidence that falls to 0 at
//   the picture's edge, the march's end, a thick or doubtful hit, rays turned back at the camera
//   and the first-person shapes; what it does not find comes from the view's reflection cube
//   when there is a valid one (`nvf_puddle_env`). The result is in the picture's own units; its
//   alpha is the confidence, by which the caller fades to its own sky colour.
//
// No bindings here: every function takes the textures it reads. The two depth variants of
// `nvf_puddle_reflect` (MULTISAMPLED or not) have the same body. Places are Bevy world (y up),
// offsets from the camera where so named. An engineering choice of NVForever's own, not the
// original game's [design].

import nvforever::wind_field::nvf_wind_gust;
import nvf_assets::first_person_depth::FIRST_PERSON_DEPTH_SHARE;

// The wet pass's camera and its reflection cube, built by the caller from its own uniform.
struct NvfPuddleView {
    // xyz: the camera's right in the world; w: the projection's x scale.
    view_x: vec4<f32>,
    // xyz: the camera's up; w: the projection's y scale.
    view_y: vec4<f32>,
    // xyz: the camera's back (+z); w: the near plane (reverse infinite depth: view depth =
    // near / depth).
    view_z: vec4<f32>,
    // xy: the main pass's origin in the target (pixels); zw: its size.
    viewport: vec4<f32>,
    // xy: the projection's shift off the view's middle (the temporal jitter in it).
    shift: vec4<f32>,
    // x: what a cube texel is in the picture (the light's intensity times the view's exposure),
    // 0 without a valid cube; y: the cube's smallest specular mip level; z: the trust in the
    // cube 0..1 (rain_optics.rs `CubeGuard`); w unused.
    env: vec4<f32>,
    // The cube's rotation as Bevy hands it to the forward shading (the inverse of
    // EnvironmentMapLight::rotation), x, y, z, w.
    env_rotation: vec4<f32>,
}

// --- Ripples ---------------------------------------------------------------------------------

// Rain rings: two offset lattices of cells (units), one drop a cell and period (seconds) where
// the rain falls (NVF_RIPPLE_SHARE of the cells at full rain), a ring growing to
// NVF_RIPPLE_RADIUS (within its cell), its width and height [design]. The clock's wrap in periods
// (rain_wet.rs CLOCK_WRAP / NVF_RIPPLE_PERIOD): the strikes are numbered within it.
const NVF_RIPPLE_LAYERS: u32 = 2u;
const NVF_RIPPLE_CELL: f32 = 40.0;
const NVF_RIPPLE_PERIOD: f32 = 0.8;
const NVF_RIPPLE_WRAP: i32 = 1280;
const NVF_RIPPLE_SHARE: f32 = 0.7;
const NVF_RIPPLE_RADIUS: f32 = 9.0;
const NVF_RIPPLE_WIDTH: f32 = 1.6;
const NVF_RIPPLE_HEIGHT: f32 = 0.6;
// The share of the gusts' carried displacement the wind ripples travel by, and the tile they
// repeat on: the gusts' period (wind_field.wesl NVF_WIND_PERIOD) times that share, so the
// displacement's wrap moves them by a whole tile [design: about 27 units a second at strength 1,
// a ripple's pace, where the gusts cross at 1,700].
const NVF_OPTICS_CARRY: f32 = 0.015625;
const NVF_OPTICS_TILE: f32 = 4096.0;
// Waves a tile along a family's lattice vector, straight (x) and diagonal (y; the straight one
// over the square root of 2, rounded): long crests some 16 units apart, short ones some 6.5, and
// the slow bend along each crest some 64 [design: larger than real wind ripples, so that they
// read at a standing player's distance].
const NVF_OPTICS_LONG: vec2<f32> = vec2<f32>(256.0, 181.0);
const NVF_OPTICS_SHORT: vec2<f32> = vec2<f32>(630.0, 445.0);
const NVF_OPTICS_BEND: vec2<f32> = vec2<f32>(64.0, 45.0);
// How far a crest bends, in waves [design].
const NVF_OPTICS_BEND_SHARE: f32 = 0.15;
// Each octave's own beat (cycles a second): a whole number in rain_wet.rs CLOCK_WRAP seconds
// [design].
const NVF_OPTICS_BEAT: vec2<f32> = vec2<f32>(0.75, 1.5);
// The slope each octave reaches at full wind and the gust's mean [design].
const NVF_OPTICS_SLOPE_LONG: f32 = 0.09;
const NVF_OPTICS_SLOPE_SHORT: f32 = 0.06;
// No wind ripples below NVF_OPTICS_CALM of the wind's strength, all from NVF_OPTICS_BREEZE; a
// lull keeps NVF_OPTICS_LULL of them, the gust's crest 2 - NVF_OPTICS_LULL [design].
const NVF_OPTICS_CALM: f32 = 0.03;
const NVF_OPTICS_BREEZE: f32 = 0.4;
const NVF_OPTICS_LULL: f32 = 0.3;
// A family's weight less this share; one left with none is not evaluated [design].
const NVF_OPTICS_FAMILY_LEAST: f32 = 0.02;
// A feature is drawn whole from NVF_OPTICS_RESOLVE_TO pixels across, not at all below
// NVF_OPTICS_RESOLVE_FROM (two pixels a wave: the most a picture holds still) [design].
const NVF_OPTICS_RESOLVE_FROM: f32 = 2.0;
const NVF_OPTICS_RESOLVE_TO: f32 = 4.0;
// The footprint's stretch at a grazing look is held to this cosine [design].
const NVF_OPTICS_GRAZE_LEAST: f32 = 0.05;
// The slope's length never passes this [design].
const NVF_OPTICS_SLOPE_MOST: f32 = 0.6;

// --- Reflection ------------------------------------------------------------------------------

// The caller traces only where its puddle's weight times the Fresnel share reaches this
// (rain_optics.rs `REFLECT_WORTH`), and gives a puddle this perceptual roughness [design:
// smooth, never a mirror].
const NVF_PUDDLE_REFLECT_WORTH: f32 = 0.03;
const NVF_PUDDLE_ROUGH: f32 = 0.1;
// The march: NVF_OPTICS_STEPS steps along the reflected ray, the first NVF_OPTICS_FIRST_UNITS
// plus NVF_OPTICS_FIRST_SHARE of the surface's distance long, each NVF_OPTICS_GROW times the
// one before (some 218 first steps in all), then NVF_OPTICS_REFINE halvings of the step that
// went behind a surface. The start is lifted off the water along the ground's normal [design].
const NVF_OPTICS_STEPS: i32 = 16;
const NVF_OPTICS_REFINE: i32 = 4;
const NVF_OPTICS_FIRST_UNITS: f32 = 4.0;
const NVF_OPTICS_FIRST_SHARE: f32 = 0.015;
const NVF_OPTICS_GROW: f32 = 1.3;
const NVF_OPTICS_LIFT_UNITS: f32 = 1.0;
const NVF_OPTICS_LIFT_SHARE: f32 = 0.002;
// A ray rises off the ground at least this much (cosine); a hit no higher above the water's
// plane than NVF_OPTICS_PLANE_UNITS (and NVF_OPTICS_PLANE_SHARE of the way) is the ground itself
// [design].
const NVF_OPTICS_GRAZE: f32 = 0.03;
const NVF_OPTICS_PLANE_UNITS: f32 = 2.0;
const NVF_OPTICS_PLANE_SHARE: f32 = 0.005;
// A hit lies behind the depth by no more than NVF_OPTICS_THICK_UNITS plus NVF_OPTICS_THICK_SHARE
// of the depth there [design].
const NVF_OPTICS_THICK_UNITS: f32 = 12.0;
const NVF_OPTICS_THICK_SHARE: f32 = 0.03;
// The confidence's fades: the hit's distance from the picture's edge (in its share of the
// picture), the share of the march spent, rays turned back at the camera (the cosine with its
// back) [design].
const NVF_OPTICS_EDGE: f32 = 0.06;
const NVF_OPTICS_REACH_FADE: f32 = 0.6;
const NVF_OPTICS_TOWARD_FROM: f32 = 0.3;
const NVF_OPTICS_TOWARD_TO: f32 = 0.7;
// The cone: the tangent of its half-angle is NVF_OPTICS_CONE times the roughness squared, the
// roughness at least NVF_OPTICS_ROUGH_LEAST; read as four more taps from NVF_OPTICS_BLUR_FROM
// pixels across, at most NVF_OPTICS_BLUR_MOST, each kept only on the hit's own surface (within
// NVF_OPTICS_LEAK of its depth) [design].
const NVF_OPTICS_CONE: f32 = 1.0;
const NVF_OPTICS_ROUGH_LEAST: f32 = 0.08;
const NVF_OPTICS_BLUR_FROM: f32 = 0.75;
const NVF_OPTICS_BLUR_MOST: f32 = 4.0;
const NVF_OPTICS_LEAK: f32 = 0.05;
// No reflected channel brighter than this in the picture's units: the sun's disc in a cube, a
// lamp's core [design].
const NVF_OPTICS_RADIANCE_MOST: f32 = 32.0;
// Depth values in the first-person share are the arms and the weapon.
const NVF_OPTICS_FIRST_PERSON_FROM: f32 = 1.0 - FIRST_PERSON_DEPTH_SHARE;
const NVF_OPTICS_TAU: f32 = 6.2831853;

// An integer hash: PCG [documented: Jarzynski and Olano 2020, "Hash Functions for GPU
// Rendering", JCGT 9(3)].
fn nvf_optics_hash(n: u32) -> u32 {
    let state = n * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn nvf_optics_cell_hash(c: vec2<i32>, seed: u32) -> u32 {
    return nvf_optics_hash(bitcast<u32>(c.x) ^ nvf_optics_hash(bitcast<u32>(c.y) ^ nvf_optics_hash(seed)));
}

// A hash to [0, 1).
fn nvf_optics_unit(h: u32) -> f32 {
    return f32(h >> 8u) / 16777216.0;
}

// How much of a feature `feature` units across is drawn where a pixel covers `footprint` units.
fn nvf_optics_resolve(feature: f32, footprint: f32) -> f32 {
    if footprint <= 0.0 {
        return 1.0;
    }
    return smoothstep(NVF_OPTICS_RESOLVE_FROM, NVF_OPTICS_RESOLVE_TO, feature / footprint);
}

// The world units a pixel covers on a surface `dist` from the camera seen at cosine `cos_view`
// (the geometric mean of its two sides), for a view of y scale `view_y_scale` and `height` pixels.
fn nvf_puddle_footprint(dist: f32, cos_view: f32, view_y_scale: f32, height: f32) -> f32 {
    let pixel = 2.0 / max(view_y_scale * height, 1.0);
    return max(dist, 0.0) * pixel / sqrt(clamp(cos_view, NVF_OPTICS_GRAZE_LEAST, 1.0));
}

// The slope of the rain's rings on standing water at `xz`, `rain` 0..1, `seconds` within the
// clock's wrap.
fn nvf_optics_rings(xz: vec2<f32>, rain: f32, seconds: f32) -> vec2<f32> {
    var slope = vec2<f32>(0.0);
    for (var layer = 0u; layer < NVF_RIPPLE_LAYERS; layer++) {
        let q = xz / NVF_RIPPLE_CELL + vec2<f32>(0.5, 0.35) * f32(layer);
        let cell = vec2<i32>(floor(q));
        // Each cell strikes once a period, at a phase of its own; each strike lands elsewhere.
        let clock = max(seconds, 0.0) / NVF_RIPPLE_PERIOD + nvf_optics_unit(nvf_optics_cell_hash(cell, 70u + layer));
        let strike = floor(clock);
        let age = clock - strike;
        let h = nvf_optics_cell_hash(cell, bitcast<u32>(i32(strike) % NVF_RIPPLE_WRAP) * 4u + layer);
        if nvf_optics_unit(h) >= rain * NVF_RIPPLE_SHARE {
            continue;
        }
        let at = vec2<f32>(cell) + 0.25 + 0.5 * vec2<f32>(nvf_optics_unit(nvf_optics_hash(h)), nvf_optics_unit(nvf_optics_hash(h ^ 2654435769u)));
        let d = (q - at) * NVF_RIPPLE_CELL;
        let r = length(d);
        if r < 1.0e-3 {
            continue;
        }
        let x = (r - age * NVF_RIPPLE_RADIUS) / NVF_RIPPLE_WIDTH;
        let fade = (1.0 - age) * (1.0 - age);
        // The ring is a crest exp(-x^2) moving out; its slope along the radius.
        slope += d / r * (-2.0 * x * exp(-x * x) / NVF_RIPPLE_WIDTH) * fade;
    }
    return slope * NVF_RIPPLE_HEIGHT;
}

// Family `k`'s (0..7, one every 45 degrees) lattice vector of `size` (straight, diagonal).
fn nvf_optics_wave(k: u32, size: vec2<f32>) -> vec2<f32> {
    let a = f32(k) * 0.7853982;
    let s = vec2<f32>(round(cos(a)), round(sin(a)));
    return s * select(size.y, size.x, (k & 1u) == 0u);
}

// One octave of a family: the slope of the crests of lattice vector `k` at `u` (the place in
// tiles), bent along them by `bend` waves with the bend's own slope `lean` along `m`, at beat
// `beat`; slope 1 at a crest's steepest.
fn nvf_optics_crest(u: vec2<f32>, k: vec2<f32>, m: vec2<f32>, bend: f32, lean: f32, beat: f32) -> vec2<f32> {
    let phase = fract(dot(u, k)) + bend - beat;
    return cos(NVF_OPTICS_TAU * phase) * (k + lean * m) / length(k);
}

// The slope of the wind's ripples at `xz` (module notes).
fn nvf_optics_wind(xz: vec2<f32>, footprint: f32, seconds: f32, wind: vec4<f32>) -> vec2<f32> {
    let strength = length(wind.zw);
    let calm = smoothstep(NVF_OPTICS_CALM, NVF_OPTICS_BREEZE, strength);
    if calm <= 0.0 {
        return vec2<f32>(0.0);
    }
    let long_fade = nvf_optics_resolve(NVF_OPTICS_TILE / NVF_OPTICS_LONG.x, footprint);
    let short_fade = nvf_optics_resolve(NVF_OPTICS_TILE / NVF_OPTICS_SHORT.x, footprint);
    if long_fade <= 0.0 {
        return vec2<f32>(0.0);
    }
    let way = wind.zw / strength;
    // Each family by the sixth power of its cosine with the wind, the weights summing to 1.
    var total = 0.0;
    for (var k = 0u; k < 8u; k++) {
        let c = max(dot(normalize(nvf_optics_wave(k, vec2<f32>(1.0))), way), 0.0);
        let c2 = c * c;
        total += c2 * c2 * c2;
    }
    let gust = nvf_wind_gust(xz, wind.xy, strength, 0.0);
    let amount = calm * (0.6 + 0.4 * min(strength, 1.0)) * (NVF_OPTICS_LULL + 2.0 * (1.0 - NVF_OPTICS_LULL) * gust);
    let p = xz - wind.xy * NVF_OPTICS_CARRY;
    let u = (p - floor(p / NVF_OPTICS_TILE) * NVF_OPTICS_TILE) / NVF_OPTICS_TILE;
    let beat = fract(max(seconds, 0.0) * NVF_OPTICS_BEAT);
    var slope = vec2<f32>(0.0);
    for (var k = 0u; k < 8u; k++) {
        let s = nvf_optics_wave(k, vec2<f32>(1.0));
        let c = max(dot(normalize(s), way), 0.0);
        let c2 = c * c;
        // Less the threshold, so a family fades in and out of the sum without a step.
        let w = c2 * c2 * c2 / max(total, 1.0e-6) - NVF_OPTICS_FAMILY_LEAST;
        if w <= 0.0 {
            continue;
        }
        let m = vec2<f32>(-s.y, s.x) * select(NVF_OPTICS_BEND.y, NVF_OPTICS_BEND.x, (k & 1u) == 0u);
        let psi = NVF_OPTICS_TAU * fract(dot(u, m));
        let bend = NVF_OPTICS_BEND_SHARE * sin(psi);
        let lean = NVF_OPTICS_BEND_SHARE * NVF_OPTICS_TAU * cos(psi);
        slope += w * long_fade * NVF_OPTICS_SLOPE_LONG * nvf_optics_crest(u, nvf_optics_wave(k, NVF_OPTICS_LONG), m, bend, lean, beat.x);
        if short_fade > 0.0 {
            slope += w * short_fade * NVF_OPTICS_SLOPE_SHORT * nvf_optics_crest(u, nvf_optics_wave(k, NVF_OPTICS_SHORT), m, bend, lean, beat.y);
        }
    }
    return slope * amount;
}

// The water's slope (d height / d x, d height / d z) at world `xz`: `footprint` the world units a
// pixel covers there (`nvf_puddle_footprint`), `rain` 0..1 falling at the place, `seconds`
// within rain_wet.rs CLOCK_WRAP, `wind` xy the gusts' carried displacement within their period
// (wind_field.wesl NVF_WIND_PERIOD), zw the way the wind blows times its strength
// (rain_optics.rs `puddle_wind`). 0 when dry and calm; its length at most NVF_OPTICS_SLOPE_MOST.
fn nvf_puddle_slope(xz: vec2<f32>, footprint: f32, rain: f32, seconds: f32, wind: vec4<f32>) -> vec2<f32> {
    var slope = vec2<f32>(0.0);
    let r = clamp(rain, 0.0, 1.0);
    if r > 0.0 {
        let fade = nvf_optics_resolve(2.0 * NVF_RIPPLE_WIDTH, footprint);
        if fade > 0.0 {
            slope += nvf_optics_rings(xz, r, seconds) * fade;
        }
    }
    if dot(wind.zw, wind.zw) > 0.0 {
        slope += nvf_optics_wind(xz, footprint, seconds, wind);
    }
    let len = length(slope);
    if !(len <= NVF_OPTICS_SLOPE_MOST) {
        // Past the bound, or not a number.
        slope = select(vec2<f32>(0.0), slope * (NVF_OPTICS_SLOPE_MOST / len), len > NVF_OPTICS_SLOPE_MOST);
    }
    return slope;
}

// --- Reflection ------------------------------------------------------------------------------

// The reflected ray off the water: its start (an offset from the camera), way, the ground's
// normal, its first step and the march's whole length.
struct NvfOpticsRay {
    start: vec3<f32>,
    dir: vec3<f32>,
    ground: vec3<f32>,
    first: f32,
    total: f32,
}

// `v` turned by the unit quaternion `q` (x, y, z, w).
fn nvf_optics_rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn nvf_optics_ray(at: vec3<f32>, n: vec3<f32>, ground: vec3<f32>) -> NvfOpticsRay {
    let dist = max(length(at), 1.0e-3);
    var dir = reflect(at / dist, n);
    // Never under the water's plane, nor along it.
    let rise = dot(dir, ground);
    if rise < NVF_OPTICS_GRAZE {
        dir = normalize(dir + ground * (NVF_OPTICS_GRAZE - rise));
    }
    let first = NVF_OPTICS_FIRST_UNITS + NVF_OPTICS_FIRST_SHARE * dist;
    let total = first * (pow(NVF_OPTICS_GROW, f32(NVF_OPTICS_STEPS)) - 1.0) / (NVF_OPTICS_GROW - 1.0);
    let start = at + ground * (NVF_OPTICS_LIFT_UNITS + NVF_OPTICS_LIFT_SHARE * dist);
    return NvfOpticsRay(start, dir, ground, first, total);
}

// Where the point `q` (an offset from the camera) lands: xy the pixel (the target's pixels), z
// its view depth, w 1 within the main pass's rectangle (0 there and behind the camera).
fn nvf_optics_project(view: NvfPuddleView, q: vec3<f32>) -> vec4<f32> {
    let z = -dot(q, view.view_z.xyz);
    if z <= view.view_z.w {
        return vec4<f32>(0.0);
    }
    let at = vec2<f32>(dot(q, view.view_x.xyz), dot(q, view.view_y.xyz)) / z;
    let ndc = at * vec2<f32>(view.view_x.w, view.view_y.w) - view.shift.xy;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let inside = uv.x >= 0.0 && uv.y >= 0.0 && uv.x < 1.0 && uv.y < 1.0;
    return vec4<f32>(view.viewport.xy + uv * view.viewport.zw, z, select(0.0, 1.0, inside));
}

// The texel under `pixel`, within the main pass's rectangle and the texture (`dims`).
fn nvf_optics_texel(view: NvfPuddleView, pixel: vec2<f32>, dims: vec2<u32>) -> vec2<i32> {
    let lo = vec2<i32>(view.viewport.xy);
    let hi = min(lo + vec2<i32>(view.viewport.zw), vec2<i32>(dims)) - vec2<i32>(1);
    return clamp(vec2<i32>(floor(pixel)), lo, max(hi, lo));
}

// 1 where a ray at view depth `z` lies behind the world surface of raw depth `d`; 0 in front of
// it, at the sky and at the first-person shapes (nothing known behind them).
fn nvf_optics_behind(view: NvfPuddleView, z: f32, d: f32) -> f32 {
    if d <= 0.0 || d > NVF_OPTICS_FIRST_PERSON_FROM {
        return 0.0;
    }
    return select(0.0, 1.0, z > view.view_z.w / d);
}

// How near the picture's edge `pixel` lies: 0 on it, 1 from NVF_OPTICS_EDGE in.
fn nvf_optics_edge(view: NvfPuddleView, pixel: vec2<f32>) -> f32 {
    let uv = (pixel - view.viewport.xy) / max(view.viewport.zw, vec2<f32>(1.0));
    let e = min(min(uv.x, uv.y), min(1.0 - uv.x, 1.0 - uv.y));
    return smoothstep(0.0, NVF_OPTICS_EDGE, e);
}

// The confidence in a hit at `t` along the ray, `e` its projection, `d` the raw depth there.
fn nvf_optics_trust(view: NvfPuddleView, ray: NvfOpticsRay, t: f32, e: vec4<f32>, d: f32) -> f32 {
    if e.w < 0.5 || d <= 0.0 || d > NVF_OPTICS_FIRST_PERSON_FROM {
        return 0.0;
    }
    let surface = view.view_z.w / d;
    let gap = e.z - surface;
    let thick = NVF_OPTICS_THICK_UNITS + NVF_OPTICS_THICK_SHARE * surface;
    if gap < 0.0 || gap > thick {
        return 0.0;
    }
    // The water's own ground.
    if t * dot(ray.dir, ray.ground) < NVF_OPTICS_PLANE_UNITS + NVF_OPTICS_PLANE_SHARE * t {
        return 0.0;
    }
    let near_gap = 1.0 - smoothstep(0.5, 1.0, gap / thick);
    let reach = 1.0 - smoothstep(NVF_OPTICS_REACH_FADE, 1.0, t / ray.total);
    let toward = 1.0 - smoothstep(NVF_OPTICS_TOWARD_FROM, NVF_OPTICS_TOWARD_TO, dot(ray.dir, view.view_z.xyz));
    return near_gap * reach * toward * nvf_optics_edge(view, e.xy);
}

// The cone's half-width in pixels at a hit `travel` along the ray and `surface` deep in the view,
// 0 below NVF_OPTICS_BLUR_FROM.
fn nvf_optics_spread(view: NvfPuddleView, rough: f32, travel: f32, surface: f32) -> f32 {
    let r = max(rough, NVF_OPTICS_ROUGH_LEAST);
    let pixel = 2.0 / max(view.view_y.w * view.viewport.w, 1.0);
    let px = NVF_OPTICS_CONE * r * r * travel / max(surface * pixel, 1.0e-6);
    if px < NVF_OPTICS_BLUR_FROM {
        return 0.0;
    }
    return min(px, NVF_OPTICS_BLUR_MOST);
}

// The four taps about a hit, on the diagonals.
fn nvf_optics_corner(j: i32) -> vec2<f32> {
    return vec2<f32>(select(-0.7, 0.7, (j & 1) == 1), select(-0.7, 0.7, (j & 2) == 2));
}

// Whether raw depth `d` lies on the surface `surface` deep (the hit's).
fn nvf_optics_same(view: NvfPuddleView, surface: f32, d: f32) -> bool {
    return d > 0.0 && d <= NVF_OPTICS_FIRST_PERSON_FROM && abs(view.view_z.w / d / max(surface, 1.0e-6) - 1.0) < NVF_OPTICS_LEAK;
}

// The view's reflection cube along `dir` (world) at perceptual roughness `rough`, as the forward
// shading reads it (bevy_pbr environment_map.wesl: the light's rotation, z negated, the level
// the roughness times the smallest mip), in the picture's units; 0 without a valid cube. Usable
// alone, without a trace, for a rough film's sheen.
fn nvf_puddle_env(cube: texture_cube<f32>, cube_sampler: sampler, view: NvfPuddleView, dir: vec3<f32>, rough: f32) -> vec3<f32> {
    if !(view.env.x > 0.0) {
        return vec3<f32>(0.0);
    }
    var d = nvf_optics_rotate(view.env_rotation, dir);
    d.z = -d.z;
    let level = clamp(max(rough, NVF_OPTICS_ROUGH_LEAST), 0.0, 1.0) * max(view.env.y, 0.0);
    let c = textureSampleLevel(cube, cube_sampler, d, level).rgb * view.env.x;
    return min(max(c, vec3<f32>(0.0)), vec3<f32>(NVF_OPTICS_RADIANCE_MOST));
}

// The hit's colour `seen` at confidence `found`, the cube filling what it leaves by its trust:
// rgb the mix, a the confidence of the two together.
fn nvf_optics_blend(cube: texture_cube<f32>, cube_sampler: sampler, view: NvfPuddleView, dir: vec3<f32>, rough: f32, seen: vec3<f32>, found: f32) -> vec4<f32> {
    let hit = clamp(found, 0.0, 1.0);
    let env_w = select(0.0, clamp(view.env.z, 0.0, 1.0), view.env.x > 0.0) * (1.0 - hit);
    var sum = min(max(seen, vec3<f32>(0.0)), vec3<f32>(NVF_OPTICS_RADIANCE_MOST)) * hit;
    if env_w > 0.0 {
        sum += nvf_puddle_env(cube, cube_sampler, view, dir, rough) * env_w;
    }
    let a = hit + env_w;
    if a <= 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(sum / a, a);
}

// What the water at `at` (an offset from the camera, on a surface of the depth prepass) reflects:
// rgb linear light in the picture's units, a the confidence that it is a real reflection (the
// caller fades to its sky colour by it). `n` the water's normal (its ripples in it), `ground` the
// surface's geometric normal, `rough` its perceptual roughness (NVF_PUDDLE_ROUGH). `depth` the
// depth prepass (sample 0 read), `scene` the opaque picture's copy (one sample a pixel, no mips),
// `cube` and `cube_sampler` the view's reflection cube (any cube when `view.env.x` is 0).
@if(!MULTISAMPLED)
fn nvf_puddle_reflect(depth: texture_depth_2d, scene: texture_2d<f32>, cube: texture_cube<f32>, cube_sampler: sampler, view: NvfPuddleView, at: vec3<f32>, n: vec3<f32>, ground: vec3<f32>, rough: f32) -> vec4<f32> {
    let dims = textureDimensions(depth);
    let ray = nvf_optics_ray(at, n, ground);
    // xy the hit's pixel, z its travel, w its confidence.
    var hit = vec4<f32>(0.0);
    var t = 0.0;
    var stride = ray.first;
    var front = 0.0;
    var armed = true;
    for (var i = 0; i < NVF_OPTICS_STEPS; i++) {
        t += stride;
        stride *= NVF_OPTICS_GROW;
        let s = nvf_optics_project(view, ray.start + ray.dir * t);
        if s.w < 0.5 {
            break;
        }
        let d = textureLoad(depth, nvf_optics_texel(view, s.xy, dims), 0);
        if nvf_optics_behind(view, s.z, d) < 0.5 {
            armed = true;
            front = t;
            continue;
        }
        // Halve only the step that went behind from in front: once a surface.
        if !armed {
            continue;
        }
        armed = false;
        var lo = front;
        var hi = t;
        for (var k = 0; k < NVF_OPTICS_REFINE; k++) {
            let mid = 0.5 * (lo + hi);
            let m = nvf_optics_project(view, ray.start + ray.dir * mid);
            let dm = textureLoad(depth, nvf_optics_texel(view, m.xy, dims), 0);
            if m.w > 0.5 && nvf_optics_behind(view, m.z, dm) > 0.5 {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        let e = nvf_optics_project(view, ray.start + ray.dir * hi);
        let de = textureLoad(depth, nvf_optics_texel(view, e.xy, dims), 0);
        let c = nvf_optics_trust(view, ray, hi, e, de);
        if c > 0.0 {
            hit = vec4<f32>(e.xy, hi, c);
            break;
        }
    }
    var seen = vec3<f32>(0.0);
    if hit.w > 0.0 {
        let centre = nvf_optics_texel(view, hit.xy, dims);
        let surface = view.view_z.w / max(textureLoad(depth, centre, 0), 1.0e-9);
        seen = textureLoad(scene, centre, 0).rgb;
        let spread = nvf_optics_spread(view, rough, hit.z, surface);
        if spread > 0.0 {
            var sum = seen;
            var count = 1.0;
            for (var j = 0; j < 4; j++) {
                let tap = nvf_optics_texel(view, hit.xy + nvf_optics_corner(j) * spread, dims);
                if nvf_optics_same(view, surface, textureLoad(depth, tap, 0)) {
                    sum += textureLoad(scene, tap, 0).rgb;
                    count += 1.0;
                }
            }
            seen = sum / count;
        }
    }
    return nvf_optics_blend(cube, cube_sampler, view, ray.dir, rough, seen, hit.w);
}

@if(MULTISAMPLED)
fn nvf_puddle_reflect(depth: texture_depth_multisampled_2d, scene: texture_2d<f32>, cube: texture_cube<f32>, cube_sampler: sampler, view: NvfPuddleView, at: vec3<f32>, n: vec3<f32>, ground: vec3<f32>, rough: f32) -> vec4<f32> {
    let dims = textureDimensions(depth);
    let ray = nvf_optics_ray(at, n, ground);
    // xy the hit's pixel, z its travel, w its confidence.
    var hit = vec4<f32>(0.0);
    var t = 0.0;
    var stride = ray.first;
    var front = 0.0;
    var armed = true;
    for (var i = 0; i < NVF_OPTICS_STEPS; i++) {
        t += stride;
        stride *= NVF_OPTICS_GROW;
        let s = nvf_optics_project(view, ray.start + ray.dir * t);
        if s.w < 0.5 {
            break;
        }
        let d = textureLoad(depth, nvf_optics_texel(view, s.xy, dims), 0);
        if nvf_optics_behind(view, s.z, d) < 0.5 {
            armed = true;
            front = t;
            continue;
        }
        // Halve only the step that went behind from in front: once a surface.
        if !armed {
            continue;
        }
        armed = false;
        var lo = front;
        var hi = t;
        for (var k = 0; k < NVF_OPTICS_REFINE; k++) {
            let mid = 0.5 * (lo + hi);
            let m = nvf_optics_project(view, ray.start + ray.dir * mid);
            let dm = textureLoad(depth, nvf_optics_texel(view, m.xy, dims), 0);
            if m.w > 0.5 && nvf_optics_behind(view, m.z, dm) > 0.5 {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        let e = nvf_optics_project(view, ray.start + ray.dir * hi);
        let de = textureLoad(depth, nvf_optics_texel(view, e.xy, dims), 0);
        let c = nvf_optics_trust(view, ray, hi, e, de);
        if c > 0.0 {
            hit = vec4<f32>(e.xy, hi, c);
            break;
        }
    }
    var seen = vec3<f32>(0.0);
    if hit.w > 0.0 {
        let centre = nvf_optics_texel(view, hit.xy, dims);
        let surface = view.view_z.w / max(textureLoad(depth, centre, 0), 1.0e-9);
        seen = textureLoad(scene, centre, 0).rgb;
        let spread = nvf_optics_spread(view, rough, hit.z, surface);
        if spread > 0.0 {
            var sum = seen;
            var count = 1.0;
            for (var j = 0; j < 4; j++) {
                let tap = nvf_optics_texel(view, hit.xy + nvf_optics_corner(j) * spread, dims);
                if nvf_optics_same(view, surface, textureLoad(depth, tap, 0)) {
                    sum += textureLoad(scene, tap, 0).rgb;
                    count += 1.0;
                }
            }
            seen = sum / count;
        }
    }
    return nvf_optics_blend(cube, cube_sampler, view, ray.dir, rough, seen, hit.w);
}
