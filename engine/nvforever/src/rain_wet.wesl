// Wet ground in the rain (rain_wet.rs; docs/design/weather-wind.md §4 "Wet ground"): one
// full-screen draw after the opaque world and its decals, before the water and every blended
// draw. It reads the depth prepass and Bevy's copy of the opaque picture (the view transmission
// texture), rebuilds each pixel's place and its surface's slope from the depth of its
// neighbours, and writes the pixel again:
// - darker where a porous surface is wet: the albedo's factor taken in linear light, less on
//   already dark pixels, none on bright or glowing ones (relative to the fog colour, which is in
//   the picture's own units in either lighting);
// - a restrained sheen: the sky's colour (the fog colour, darker in a storm, lit by a lightning
//   flash) mixed in by a Fresnel term of water, rougher and weaker on steep faces, capped;
// - shallow puddles on nearly flat ground that is the topmost surface under open sky, from
//   world-anchored low-frequency noise filled from its peaks outward as standing water builds
//   up, with rings struck by the falling rain;
// - only where the rain reaches (the cover grid, nvforever::rain_cover); beyond the grid's
//   reach an upward face is taken as mostly open and no puddle forms.
// Left alone: the sky (no depth), the first-person arms and weapon (their squeezed depth),
// silhouettes, emissive or very bright pixels, what lies under the water (the water is drawn
// after and replaces it) and what the fog hides. Entry `rain_wet`. An engineering choice of
// NVForever's own, not the original game's [design].

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import nvf_assets::first_person_depth::FIRST_PERSON_DEPTH_SHARE;
import nvforever::rain_cover::{nvf_rain_known, nvf_rain_open, nvf_rain_open_coarse};

struct Wet {
    // xyz: the camera's right in the world; w: the projection's x scale.
    view_x: vec4<f32>,
    // xyz: the camera's up in the world; w: the projection's y scale.
    view_y: vec4<f32>,
    // xyz: the camera's back (+z) in the world; w: the projection's near plane.
    view_z: vec4<f32>,
    // xyz: the camera's place in the world; w: the distance beyond which the depth is the sky
    // dome's.
    origin: vec4<f32>,
    // xy: the main pass's origin in the target (pixels); zw: its size (the render size under an
    // upscaler).
    viewport: vec4<f32>,
    // x: the surface film 0..1; y: the standing water 0..1; z: the rain falling now 0..1; w: the
    // storm 0..1.
    wet: vec4<f32>,
    // xy: the rain's slant (world x, z units across per unit of fall); z: seconds, wrapped at a
    // whole number of ripple periods; w: 1 to draw.
    air: vec4<f32>,
    // The game's fog: near, far, power, strength.
    fog: vec4<f32>,
    // rgb: the fog colour (linear, as DistanceFog has it); w: 1 to blend in display values.
    fog_colour: vec4<f32>,
    // rgb: the lightning flash (linear); w: unused.
    flash: vec4<f32>,
    // xy: the projection's shift off the view's middle, the temporal jitter in it; zw: unused.
    shift: vec4<f32>,
}

@group(0) @binding(0) var<uniform> wet: Wet;
@if(MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_2d;
// Bevy's copy of the opaque picture (one sample a pixel), read at the pixel itself.
@group(0) @binding(2) var scene: texture_2d<f32>;
// The cover grid (rain_cover_gpu.rs `CoverGpu`), read only through nvforever::rain_cover.
@group(0) @binding(3) var cover: texture_2d<f32>;

const DISPLAY_GAMMA: f32 = 2.2;
// The power of a mix's weight that stands in for it in display values (rain_haze.wesl).
const DISPLAY_OPACITY: f32 = 1.5;
// Depth values in the first-person share are the arms and the weapon (nvf_assets
// first_person_depth.wesl).
const FIRST_PERSON_FROM: f32 = 1.0 - FIRST_PERSON_DEPTH_SHARE;
// A neighbour whose view depth differs by more than this share lies across a silhouette; when
// both neighbours on an axis do, the pixel is left alone [design].
const SILHOUETTE: f32 = 0.06;
// The fog's share past which nothing is changed: the fog is taken off by dividing by its
// complement, which would magnify any mismatch with how the world shaders blended it [design].
const FOG_MOST: f32 = 0.85;
const FOG_FADE: f32 = 0.5;
// How much albedo a fully wet porous surface loses (its factor 1 - DARKEN, in linear light)
// [design; that porous surfaces darken when water fills their pores: Lagarde, "Water drop 3a",
// concept only, the number ours].
const DARKEN: f32 = 0.4;
// Relative brightness (luminance over the fog colour's): below DARK_FROM a pixel darkens only by
// DARK_KEEP of the full amount, from DARK_TO fully; from BRIGHT_FROM the effect fades, and from
// BRIGHT_TO (lamps, glows, the sun on chrome) the pixel is left alone [design].
const DARK_FROM: f32 = 0.03;
const DARK_TO: f32 = 0.2;
const DARK_KEEP: f32 = 0.5;
const BRIGHT_FROM: f32 = 2.5;
const BRIGHT_TO: f32 = 6.0;
// A vertical face's share of the film, and the share a face turned into the wind gains [design].
const SIDE_WET: f32 = 0.35;
const WIND_SIDE: f32 = 0.5;
// Beyond the cover grid (or a square not sampled yet): the exposure taken for any face [design].
const UNKNOWN_OPEN: f32 = 0.8;
// How far off the surface the exposure is read: along the normal, and up on level ground; the
// four taps' spread on level ground (a quarter of the grid's square either way) [design].
const COVER_LIFT_NORMAL: f32 = 16.0;
const COVER_LIFT_UP: f32 = 12.0;
const COVER_TAP: f32 = 40.0;
// Water's reflectance at normal incidence [documented: about 0.02 for an index of 1.33, Fresnel
// equations]. The sheen's cap, and its roughness on level and on steep faces [design].
const F0_WATER: f32 = 0.02;
const SHEEN_MOST: f32 = 0.3;
const ROUGH_FLAT: f32 = 0.3;
const ROUGH_STEEP: f32 = 0.75;
// A storm's sky is darker: the reflected fog colour's loss in a full storm [design].
const STORM_SKY: f32 = 0.15;
// Puddles: only where the surface's up component lies past FLAT_FROM (full from FLAT_TO), out to
// PUDDLE_FAR from the camera (fading from PUDDLE_FADE; well within the cover grid). A puddle's
// ground must be the topmost surface: open just above it, covered RECEIVER_SINK below it.
const FLAT_FROM: f32 = 0.95;
const FLAT_TO: f32 = 0.985;
const PUDDLE_FADE: f32 = 900.0;
const PUDDLE_FAR: f32 = 1300.0;
const RECEIVER_SINK: f32 = 40.0;
// The puddles' noise: two scales (units) and their weights; the level the water fills down to
// at full water (rain_wet.rs `puddle_level`), the shore's width in noise, the damp band around
// a puddle [design].
const PUDDLE_LARGE: f32 = 700.0;
const PUDDLE_SMALL: f32 = 170.0;
const PUDDLE_LARGE_SHARE: f32 = 0.7;
const PUDDLE_EMPTY: f32 = 1.02;
const PUDDLE_FULL: f32 = 0.56;
const PUDDLE_SHORE: f32 = 0.03;
const PUDDLE_DAMP: f32 = 0.08;
// A puddle's floor's albedo factor (soaked) and its reflection's cap: never a mirror [design].
const PUDDLE_FLOOR: f32 = 0.55;
const PUDDLE_REFLECT_MOST: f32 = 0.5;
// Rain rings: two offset lattices of cells (units), one drop a cell and period (seconds) where
// the rain falls (RIPPLE_SHARE of the cells at full rain), a ring growing to RIPPLE_RADIUS (within
// its cell), its width and height, near the camera only [design].
const RIPPLE_LAYERS: u32 = 2u;
const RIPPLE_CELL: f32 = 40.0;
const RIPPLE_PERIOD: f32 = 0.8;
// The clock's wrap in periods (rain_wet.rs CLOCK_WRAP): the strikes are numbered within it.
const RIPPLE_WRAP: i32 = 1280;
const RIPPLE_SHARE: f32 = 0.7;
const RIPPLE_RADIUS: f32 = 9.0;
const RIPPLE_WIDTH: f32 = 1.6;
const RIPPLE_HEIGHT: f32 = 0.6;
const RIPPLE_FAR: f32 = 600.0;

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

// Rec. 709 luma [documented: ITU-R BT.709].
fn wet_luma(c: vec3<f32>) -> f32 {
    return dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
}

// The working space of the fog's blend: display values where the fog blends in them, else
// linear (rain_haze.wesl).
fn wet_to_space(c: vec3<f32>) -> vec3<f32> {
    if wet.fog_colour.w > 0.5 {
        return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / DISPLAY_GAMMA));
    }
    return max(c, vec3<f32>(0.0));
}

fn wet_from_space(c: vec3<f32>) -> vec3<f32> {
    if wet.fog_colour.w > 0.5 {
        return pow(max(c, vec3<f32>(0.0)), vec3<f32>(DISPLAY_GAMMA));
    }
    return max(c, vec3<f32>(0.0));
}

// A factor on linear light, as the working space has it.
fn wet_factor_in_space(k: f32) -> f32 {
    if wet.fog_colour.w > 0.5 {
        return pow(max(k, 0.0), 1.0 / DISPLAY_GAMMA);
    }
    return max(k, 0.0);
}

// A mix's weight, as the working space has it (rain_haze.wesl: a mix in display values whitens
// dark ground more than the same weight in linear light).
fn wet_weight_in_space(w: f32) -> f32 {
    if wet.fog_colour.w > 0.5 {
        return pow(clamp(w, 0.0, 1.0), DISPLAY_OPACITY);
    }
    return clamp(w, 0.0, 1.0);
}

// The game's fog share at distance `d` (fog.rs `share`, times the fog's strength; rain_haze.wesl).
fn wet_fog_share(d: f32) -> f32 {
    let t = clamp((d - wet.fog.x) / max(wet.fog.y - wet.fog.x, 1.0), 0.0, 1.0);
    let power = select(1.0, wet.fog.z, wet.fog.z > 0.0);
    return select(0.0, pow(t, power), t > 0.0) * clamp(wet.fog.w, 0.0, 1.0);
}

// What pixel `p` shows: xyz its offset from the camera in the world, w its raw depth (reverse
// infinite: view depth = near / depth; 0 nothing drawn). Read within the main pass's rectangle.
fn wet_place(p: vec2<i32>) -> vec4<f32> {
    let lo = vec2<i32>(wet.viewport.xy);
    let hi = min(lo + vec2<i32>(wet.viewport.zw), vec2<i32>(textureDimensions(depth))) - vec2<i32>(1);
    let q = clamp(p, lo, max(hi, lo));
    let d = textureLoad(depth, q, 0);
    let uv = (vec2<f32>(q) + 0.5 - wet.viewport.xy) / wet.viewport.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let at = (ndc + wet.shift.xy) / vec2<f32>(wet.view_x.w, wet.view_y.w);
    let ray = wet.view_x.xyz * at.x + wet.view_y.xyz * at.y - wet.view_z.xyz;
    return vec4<f32>(ray * (wet.view_z.w / max(d, 1.0e-9)), d);
}

// The share of pixel `p`'s samples that show the surface at raw depth `d` (its first sample's): the
// rest belong to what lies before or behind it, and the picture's copy is their mix.
@if(MULTISAMPLED) fn wet_share(p: vec2<i32>, d: f32) -> f32 {
    let n = textureNumSamples(depth);
    var same = 0.0;
    for (var i = 0u; i < n; i++) {
        let s = textureLoad(depth, p, i32(i));
        if s > 0.0 && abs(d / s - 1.0) <= SILHOUETTE {
            same += 1.0;
        }
    }
    return same / max(f32(n), 1.0);
}
@if(!MULTISAMPLED) fn wet_share(p: vec2<i32>, d: f32) -> f32 { return 1.0; }

// The surface's step along one screen axis from the neighbour nearer in depth: xyz the step, w its
// relative change in view depth (large across a silhouette or towards the sky).
fn wet_axis(c: vec4<f32>, before: vec4<f32>, after: vec4<f32>) -> vec4<f32> {
    let rb = select(1.0e9, abs(c.w / before.w - 1.0), before.w > 0.0);
    let ra = select(1.0e9, abs(c.w / after.w - 1.0), after.w > 0.0);
    if rb < ra {
        return vec4<f32>(c.xyz - before.xyz, rb);
    }
    return vec4<f32>(after.xyz - c.xyz, ra);
}

// Fresnel after Schlick, its grazing rise held down by the roughness [documented: Schlick 1994,
// "An Inexpensive BRDF Model for Physically-based Rendering"; the roughness hold, Lagarde's
// "Water drop 3b" concept, our arithmetic].
fn wet_fresnel(cos_v: f32, rough: f32) -> f32 {
    let top = max(1.0 - rough, F0_WATER);
    return F0_WATER + (top - F0_WATER) * pow(1.0 - clamp(cos_v, 0.0, 1.0), 5.0);
}

// How much of the rain reaches a face 0..1: the cover grid's answer (four taps about level
// ground, one off a steep face), taken as UNKNOWN_OPEN where the grid does not know.
fn wet_exposure(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let level = smoothstep(0.5, 0.9, n.y);
    let at = world + n * COVER_LIFT_NORMAL + vec3<f32>(0.0, COVER_LIFT_UP * level, 0.0);
    // Most of the picture lies beyond the grid: no path to follow there.
    if nvf_rain_known(cover, at) < 0.5 {
        return UNKNOWN_OPEN;
    }
    let s = COVER_TAP * level;
    var open = 0.0;
    open += nvf_rain_open_coarse(cover, at + vec3<f32>(s, 0.0, s), wet.air.xy);
    open += nvf_rain_open_coarse(cover, at + vec3<f32>(-s, 0.0, s), wet.air.xy);
    open += nvf_rain_open_coarse(cover, at + vec3<f32>(s, 0.0, -s), wet.air.xy);
    open += nvf_rain_open_coarse(cover, at + vec3<f32>(-s, 0.0, -s), wet.air.xy);
    return clamp(open * 0.25, 0.0, 1.0);
}

// How much film a face holds 0..1 by its slope: full facing up, SIDE_WET upright (more turned
// into the wind), none facing down.
fn wet_face(n: vec3<f32>) -> f32 {
    let up = n.y;
    let slant = wet.air.xy;
    let lean = length(slant);
    var into_wind = 0.0;
    if lean > 1.0e-4 {
        into_wind = max(dot(n.xz, -slant / lean), 0.0) * min(lean, 1.0);
    }
    let side = min(SIDE_WET + WIND_SIDE * into_wind, 1.0);
    return mix(side, 1.0, smoothstep(0.0, 0.8, up)) * smoothstep(-0.5, -0.1, up);
}

// Whether `world` lies on the topmost surface under open sky (1) or not (0): open just above it,
// covered a little below; unknown anywhere is 0 (no puddle on a guess).
fn wet_receiver(world: vec3<f32>) -> f32 {
    let above = world + vec3<f32>(0.0, COVER_LIFT_UP, 0.0);
    let known = clamp(nvf_rain_known(cover, above), 0.0, 1.0) * clamp(nvf_rain_known(cover, world), 0.0, 1.0);
    let open = clamp(nvf_rain_open(cover, above, vec2<f32>(0.0)), 0.0, 1.0);
    let below = clamp(nvf_rain_open(cover, world - vec3<f32>(0.0, RECEIVER_SINK, 0.0), vec2<f32>(0.0)), 0.0, 1.0);
    return known * open * (1.0 - below);
}

// The level the puddles' noise is filled down to for standing water `w` (rain_wet.rs
// `puddle_level`): above every peak when dry, PUDDLE_FULL at full water.
fn wet_puddle_level(w: f32) -> f32 {
    return mix(PUDDLE_EMPTY, PUDDLE_FULL, clamp(w, 0.0, 1.0));
}

// x: how much of the ground at `xz` is under a puddle 0..1; y: the damp band about it 0..1.
fn wet_puddle(xz: vec2<f32>, w: f32) -> vec2<f32> {
    let n = PUDDLE_LARGE_SHARE * wet_noise(xz / PUDDLE_LARGE, 61u) + (1.0 - PUDDLE_LARGE_SHARE) * wet_noise(xz / PUDDLE_SMALL, 62u);
    let level = wet_puddle_level(w);
    return vec2<f32>(smoothstep(level, level + PUDDLE_SHORE, n), smoothstep(level - PUDDLE_DAMP, level, n));
}

// The slope (d height / d x, d height / d z) of the rain's rings on standing water at `xz`.
fn wet_ripples(xz: vec2<f32>, rain: f32) -> vec2<f32> {
    var slope = vec2<f32>(0.0);
    for (var layer = 0u; layer < RIPPLE_LAYERS; layer++) {
        let q = xz / RIPPLE_CELL + vec2<f32>(0.5, 0.35) * f32(layer);
        let cell = vec2<i32>(floor(q));
        // Each cell strikes once a period, at a phase of its own; each strike lands elsewhere.
        let clock = max(wet.air.z, 0.0) / RIPPLE_PERIOD + wet_unit(wet_cell_hash(cell, 70u + layer));
        let strike = floor(clock);
        let age = clock - strike;
        let h = wet_cell_hash(cell, bitcast<u32>(i32(strike) % RIPPLE_WRAP) * 4u + layer);
        if wet_unit(h) >= clamp(rain, 0.0, 1.0) * RIPPLE_SHARE {
            continue;
        }
        let at = vec2<f32>(cell) + 0.25 + 0.5 * vec2<f32>(wet_unit(wet_hash(h)), wet_unit(wet_hash(h ^ 2654435769u)));
        let d = (q - at) * RIPPLE_CELL;
        let r = length(d);
        if r < 1.0e-3 {
            continue;
        }
        let x = (r - age * RIPPLE_RADIUS) / RIPPLE_WIDTH;
        let fade = (1.0 - age) * (1.0 - age);
        // The ring is a crest exp(-x^2) moving out; its slope along the radius.
        slope += d / r * (-2.0 * x * exp(-x * x) / RIPPLE_WIDTH) * fade;
    }
    return slope * RIPPLE_HEIGHT;
}

@fragment
fn rain_wet(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    if wet.air.w < 0.5 {
        discard;
    }
    let pixel = vec2<i32>(floor(in.position.xy));
    let c = wet_place(pixel);
    // The sky, and the first-person arms and weapon.
    if c.w <= 0.0 || c.w > FIRST_PERSON_FROM {
        discard;
    }
    let dist = length(c.xyz);
    if dist >= wet.origin.w {
        discard;
    }
    let fog = wet_fog_share(dist);
    if fog >= FOG_MOST {
        discard;
    }
    // The surface's normal from the neighbours nearer in depth on each axis; none across a
    // silhouette.
    let tx = wet_axis(c, wet_place(pixel - vec2<i32>(1, 0)), wet_place(pixel + vec2<i32>(1, 0)));
    let ty = wet_axis(c, wet_place(pixel - vec2<i32>(0, 1)), wet_place(pixel + vec2<i32>(0, 1)));
    if tx.w > SILHOUETTE || ty.w > SILHOUETTE {
        discard;
    }
    var n = cross(ty.xyz, tx.xyz);
    let len = length(n);
    if len < 1.0e-12 {
        discard;
    }
    n = n / len;
    if dot(n, -c.xyz) < 0.0 {
        n = -n;
    }
    let world = wet.origin.xyz + c.xyz;
    let film = clamp(wet.wet.x, 0.0, 1.0);
    let water = clamp(wet.wet.y, 0.0, 1.0);
    let exposure = wet_exposure(world, n);
    let w_film = clamp(film * exposure * wet_face(n), 0.0, 1.0);
    // Puddles: nearly flat ground, the topmost surface, near enough, as the water stands.
    var puddle = vec2<f32>(0.0);
    let ground = smoothstep(FLAT_FROM, FLAT_TO, n.y) * (1.0 - smoothstep(PUDDLE_FADE, PUDDLE_FAR, dist));
    if water > 0.0 && ground > 0.0 {
        puddle = wet_puddle(world.xz, water) * ground * wet_receiver(world);
    }
    if w_film < 1.0e-3 && puddle.y < 1.0e-3 {
        discard;
    }
    // The surface under the fog: the fog the world shaders drew is taken off and put back.
    let colour = textureLoad(scene, pixel, 0).rgb;
    let fog_w = wet_to_space(wet.fog_colour.rgb);
    let surf_w = max((wet_to_space(colour) - fog_w * fog) / (1.0 - fog), vec3<f32>(0.0));
    let rel = wet_luma(wet_from_space(surf_w)) / max(wet_luma(wet.fog_colour.rgb), 1.0e-4);
    // Bright or glowing pixels left alone; the effect fades out into the fog.
    let keep = (1.0 - smoothstep(BRIGHT_FROM, BRIGHT_TO, rel)) * (1.0 - smoothstep(FOG_FADE, FOG_MOST, fog));
    if keep <= 0.0 {
        discard;
    }
    // Darker by the film (and soaked about a puddle), less on already dark pixels.
    let soak = clamp(max(w_film, puddle.y * film), 0.0, 1.0) * keep;
    let porous = mix(DARK_KEEP, 1.0, smoothstep(DARK_FROM, DARK_TO, rel));
    let k = wet_factor_in_space(1.0 - DARKEN * soak * porous);
    // The sky it reflects: the fog colour, darker in a storm, lit by a flash.
    let sky = wet.fog_colour.rgb * (1.0 - STORM_SKY * clamp(wet.wet.w, 0.0, 1.0)) + max(wet.flash.rgb, vec3<f32>(0.0));
    let sky_w = wet_to_space(sky);
    let to_eye = -c.xyz / max(dist, 1.0e-3);
    let rough = mix(ROUGH_STEEP, ROUGH_FLAT, smoothstep(0.3, 0.9, n.y));
    let sheen = min(wet_fresnel(dot(n, to_eye), rough), SHEEN_MOST) * w_film * keep;
    var out_w = mix(surf_w * k, sky_w, wet_weight_in_space(sheen));
    if puddle.x > 0.0 {
        var slope = vec2<f32>(0.0);
        let near = 1.0 - smoothstep(RIPPLE_FAR * 0.5, RIPPLE_FAR, dist);
        if near > 0.0 && wet.wet.z > 0.0 {
            slope = wet_ripples(world.xz, wet.wet.z) * near;
        }
        let np = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
        let reflect_share = min(wet_fresnel(dot(np, to_eye), 0.0), PUDDLE_REFLECT_MOST);
        let floor_w = surf_w * wet_factor_in_space(PUDDLE_FLOOR);
        // The plain weight: still water is its reflection, not a veil over the ground.
        let pool_w = mix(floor_w, sky_w, clamp(reflect_share, 0.0, 1.0));
        out_w = mix(out_w, pool_w, clamp(puddle.x * keep, 0.0, 1.0));
    }
    // The fog back over it.
    let result = wet_from_space(mix(out_w, fog_w, fog));
    return vec4<f32>(mix(colour, result, wet_share(pixel, c.w)), 1.0);
}
