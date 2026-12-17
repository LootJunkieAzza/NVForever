// Wet ground in the rain (rain_wet.rs; docs/design/weather-wind.md §4 "Wet ground"): one
// full-screen draw after the opaque world and its decals, before the water and every blended
// draw. It reads the depth prepass and Bevy's copy of the opaque picture (the view transmission
// texture), rebuilds each pixel's place and its surface's slope from the depth of its
// neighbours, and writes the pixel again:
// - how wet: on the topmost surface near the camera, the ground's own history (rain_ground.rs,
//   one cell of a scrolling world-anchored map: a passing shower leaves wet patches, sheltered
//   ground stays dry); elsewhere, and towards the map's rim, the weather-wide stores times the
//   cover grid's exposure (nvforever::rain_cover); the film shows first as irregular spots;
// - two separate responses by the surface's material (`wet_material`): absorbent darkening by
//   its porosity (pores fill), and a film of water on top, a restrained Fresnel sheen of the
//   sky's colour, stronger and sharper on sealed smooth surfaces, weaker on metal (which already
//   reflects). The material is the thin surface buffer's roughness and specular weight where the
//   view has it, else a bounded guess from the picture;
// - shallow puddles on nearly flat ground that is the topmost surface under open sky
//   (nvforever::rain_puddle), with rings struck by the falling rain.
// Left alone: the sky (no depth), the first-person arms and weapon (their squeezed depth),
// silhouettes, emissive or very bright pixels, what lies under the water (the water is drawn
// after and replaces it) and what the fog hides. Entry `rain_wet`. An engineering choice of
// NVForever's own, not the original game's [design].

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import nvf_assets::first_person_depth::FIRST_PERSON_DEPTH_SHARE;
import nvf_assets::surface_buffer::{nvf_surface_mark, nvf_surface_weight};
import nvforever::rain_cover::{nvf_rain_known, nvf_rain_open, nvf_rain_open_coarse, nvf_rain_top};
import nvforever::rain_puddle::{wet_hash, wet_cell_hash, wet_unit, wet_noise, wet_puddle};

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
    // The ground's map (rain_ground.rs): xy the middle of its ring (world x, z); z 1 when it
    // holds anything; w unused.
    ground: vec4<f32>,
    // x: the test view (0 none, 1 material class, 2 film, 3 water); y: 1 when the thin surface
    // buffer is bound; zw: unused.
    look: vec4<f32>,
}

@group(0) @binding(0) var<uniform> wet: Wet;
@if(MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_2d;
// Bevy's copy of the opaque picture (one sample a pixel), read at the pixel itself.
@group(0) @binding(2) var scene: texture_2d<f32>;
// The cover grid (rain_cover_gpu.rs `CoverGpu`), read only through nvforever::rain_cover.
@group(0) @binding(3) var cover: texture_2d<f32>;
// The ground's map (rain_ground.rs `GroundGpu`), filtered, repeating: r film and g water, each
// times b, the confidence of its shelter; a 1 where the cell holds a value.
@group(0) @binding(4) var ground: texture_2d<f32>;
@group(0) @binding(5) var ground_sampler: sampler;
// The thin surface buffer's two targets (nvf_assets surface_buffer.wesl), or a texel of 0 (no
// data) where the view has none; read only while `look.y` says it is bound.
@group(0) @binding(6) var surface_0: texture_2d<f32>;
@group(0) @binding(7) var surface_1: texture_2d<f32>;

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
// How much albedo a fully wet, fully porous surface loses (its factor 1 - DARKEN, in linear
// light) [design; that porous surfaces darken when water fills their pores: Lagarde, "Water
// drop 3a", and Weick and Zhou, Far Cry 6, slide 36, concept only, the number ours].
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
// Beyond the cover grid (or a square not sampled yet): the exposure taken for any face
// (rain_wet.rs, rain_ground.rs) [design].
const UNKNOWN_OPEN: f32 = 0.8;
// How far off the surface the exposure is read: along the normal, and up on level ground; the
// four taps' spread on level ground (a quarter of the grid's square either way) [design].
const COVER_LIFT_NORMAL: f32 = 16.0;
const COVER_LIFT_UP: f32 = 12.0;
const COVER_TAP: f32 = 40.0;
// Water's reflectance at normal incidence, and a common dielectric's [documented: about 0.02
// for an index of 1.33 and 0.04 for 1.5, Fresnel equations]. The sheen's cap, and its roughness
// on level and on steep faces [design].
const F0_WATER: f32 = 0.02;
const F0_DIELECTRIC: f32 = 0.04;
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
// The ground's map (rain_ground.rs): a cell's side (units) and the ring's side (cells); the rim,
// in cells from the ring's middle, over which it gives way to the weather-wide stores (the last
// cell a bilinear read may touch lies inside it); how far a receiver may lie from the cover
// grid's top and still be on the map's layer; the least confidence read as any [design].
const GROUND_CELL: f32 = 48.0;
const GROUND_SIDE: f32 = 64.0;
const GROUND_RIM_FROM: f32 = 22.0;
const GROUND_RIM_TO: f32 = 30.0;
const LAYER_NEAR: f32 = 64.0;
const LAYER_FAR: f32 = 128.0;
const GROUND_LEAST: f32 = 0.02;
// Splatter [design; the concept of wet spots before a whole wet surface: Weick and Zhou, Far Cry
// 6, slide 56, concept only]: a film below full shows where world noise lies under it, so the
// ground wets and dries as irregular spots: the noise's share of the threshold, its two scales
// (units), and the distances over which the fine scale and then the spots fade (no shimmer far
// off).
const SPOT: f32 = 0.45;
const SPOT_LARGE: f32 = 90.0;
const SPOT_SMALL: f32 = 26.0;
const SPOT_FINE_FAR: f32 = 4000.0;
const SPOT_NEAR: f32 = 6000.0;
const SPOT_FAR: f32 = 12000.0;
// Materials [design; porosity taken from the existing gloss: Weick and Zhou, Far Cry 6, slide
// 37, concept only, the curve and numbers ours]: a dielectric's perceptual roughness below
// SEALED_ROUGH is sealed (porosity SEALED_POROSITY), from POROUS_ROUGH fully porous. Metal where
// the specular weight passes a dielectric's by METAL_FROM to METAL_TO of what is left above it.
// The film's sheen: times SEALED_SHEEN on a sealed surface (water stands on it), 1 on a porous
// one (as before materials were read), METAL_SHEEN on metal; never smoother than FILM_SMOOTHEST.
const SEALED_ROUGH: f32 = 0.25;
const POROUS_ROUGH: f32 = 0.7;
const SEALED_POROSITY: f32 = 0.15;
const METAL_FROM: f32 = 0.15;
const METAL_TO: f32 = 0.4;
const SEALED_SHEEN: f32 = 1.4;
const METAL_SHEEN: f32 = 0.3;
const FILM_SMOOTHEST: f32 = 0.08;
// The guess where nothing is known [design; a guess, not a measurement]: a neutral pixel's
// porosity GUESS_GREY (concrete, asphalt, but also bare metal), a saturated one's 1 (soil, wood,
// brick, cloth), saturation (over the sky light's own tint) from GUESS_SAT_FROM to GUESS_SAT_TO;
// a neutral pixel brighter than the sky's light (GUESS_SHINE_FROM to GUESS_SHINE_TO) shows a
// highlight, likely smooth or metal: its porosity cut by up to GUESS_SHINE_CUT. Bounded: the
// guess's porosity lies within GUESS_LEAST (rain_wet.rs) and 1.
const GUESS_GREY: f32 = 0.7;
const GUESS_SAT_FROM: f32 = 0.08;
const GUESS_SAT_TO: f32 = 0.35;
const GUESS_SHINE_FROM: f32 = 1.2;
const GUESS_SHINE_TO: f32 = 2.5;
const GUESS_SHINE_CUT: f32 = 0.6;

// What the pass knows of a surface's material.
struct WetMaterial {
    // 0..1: how far a wet surface darkens (water in its pores).
    porosity: f32,
    // The dry perceptual roughness where known, else -1.
    rough: f32,
    // 0..1: metal.
    metal: f32,
    // 1 from the surface buffer, 0 a guess from the picture.
    known: f32,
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

// Fresnel after Schlick for a reflectance `f0` at normal incidence, its grazing rise held down
// by the roughness [documented: Schlick 1994, "An Inexpensive BRDF Model for Physically-based
// Rendering"; the roughness hold, Lagarde's "Water drop 3b" concept, our arithmetic].
fn wet_schlick(f0: f32, cos_v: f32, rough: f32) -> f32 {
    let top = max(1.0 - rough, f0);
    return f0 + (top - f0) * pow(1.0 - clamp(cos_v, 0.0, 1.0), 5.0);
}

// The same for water.
fn wet_fresnel(cos_v: f32, rough: f32) -> f32 {
    return wet_schlick(F0_WATER, cos_v, rough);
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

// The ground's own history at `world` for an upward face of normal `n` (rain_ground.rs): x the
// film, y the standing water, z the share it stands for (0 off the map, off its layer, facing
// sideways or nothing known there; towards the map's rim it gives way to the weather-wide
// stores). Its film and water already hold the place's shelter: the caller does not multiply
// the exposure in again.
fn wet_ground(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    if wet.ground.z < 0.5 {
        return vec3<f32>(0.0);
    }
    let up = smoothstep(0.5, 0.8, n.y);
    let reach = max(abs(world.x - wet.ground.x), abs(world.z - wet.ground.y)) / GROUND_CELL;
    let rim = 1.0 - smoothstep(GROUND_RIM_FROM, GROUND_RIM_TO, reach);
    if up <= 0.0 || rim <= 0.0 {
        return vec3<f32>(0.0);
    }
    // One layer: the cover grid's top there (a balcony's floor, not the road under it).
    let layer = 1.0 - smoothstep(LAYER_NEAR, LAYER_FAR, abs(world.y - nvf_rain_top(cover, world)));
    if layer <= 0.0 {
        return vec3<f32>(0.0);
    }
    let s = textureSampleLevel(ground, ground_sampler, world.xz / (GROUND_CELL * GROUND_SIDE), 0.0);
    let known = clamp(s.b, 0.0, 1.0);
    if known < GROUND_LEAST {
        return vec3<f32>(0.0);
    }
    let held = clamp(s.rg / known, vec2<f32>(0.0), vec2<f32>(1.0));
    return vec3<f32>(held, up * rim * layer * known);
}

// The film `f` as it shows at `xz`, `dist` from the camera: a film below full lies where the world
// noise is low first (rain_wet.rs `spots`), so the ground wets and dries in irregular spots;
// full and none stay as they are.
fn wet_spots(f: f32, xz: vec2<f32>, dist: f32) -> f32 {
    let w = clamp(f, 0.0, 1.0);
    let fade = smoothstep(SPOT_NEAR, SPOT_FAR, dist);
    if w <= 0.0 || w >= 1.0 || fade >= 1.0 {
        return w;
    }
    let fine = 1.0 - smoothstep(SPOT_FINE_FAR * 0.5, SPOT_FINE_FAR, dist);
    let coarse = wet_noise(xz / SPOT_LARGE, 81u);
    var n = coarse;
    if fine > 0.0 {
        n = mix(coarse, 0.65 * coarse + 0.35 * wet_noise(xz / SPOT_SMALL, 82u), fine);
    }
    let spotted = clamp((w - SPOT * n) / (1.0 - SPOT), 0.0, 1.0);
    return mix(spotted, w, fade);
}

// A bounded guess of the material from the picture alone (constants above): `surf` the surface's
// linear colour under the fog, `rel` its brightness over the sky light's.
fn wet_guess(surf: vec3<f32>, rel: f32) -> WetMaterial {
    // Over the sky light's own tint, so a sunset does not make everything look saturated.
    let tint = max(wet.fog_colour.rgb / max(wet_luma(wet.fog_colour.rgb), 1.0e-4), vec3<f32>(0.05));
    let c = max(surf, vec3<f32>(0.0)) / tint;
    let hi = max(c.r, max(c.g, c.b));
    let lo = min(c.r, min(c.g, c.b));
    let chroma = smoothstep(GUESS_SAT_FROM, GUESS_SAT_TO, (hi - lo) / max(hi, 1.0e-5));
    let shine = smoothstep(GUESS_SHINE_FROM, GUESS_SHINE_TO, rel) * (1.0 - chroma);
    let porosity = mix(GUESS_GREY, 1.0, chroma) * (1.0 - GUESS_SHINE_CUT * shine);
    return WetMaterial(porosity, -1.0, 0.0, 0.0);
}

// The surface's material at `pixel`: the thin surface buffer's roughness and specular weight
// where it holds data there (an authored material, while the view has the buffer), else the
// guess. `cos_v`: the face's cosine to the eye.
fn wet_material(pixel: vec2<i32>, surf: vec3<f32>, rel: f32, cos_v: f32) -> WetMaterial {
    if wet.look.y > 0.5 {
        let t0 = textureLoad(surface_0, pixel, 0);
        if nvf_surface_mark(t0) != 0u {
            let rough = clamp(t0.b, 0.0, 1.0);
            let w = wet_luma(nvf_surface_weight(textureLoad(surface_1, pixel, 0)));
            // A dielectric's weight at this angle, which occlusion and fog only lower.
            let dielectric = wet_schlick(F0_DIELECTRIC, cos_v, rough);
            let metal = smoothstep(METAL_FROM, METAL_TO, (w - dielectric) / max(1.0 - dielectric, 0.05));
            let porosity = mix(SEALED_POROSITY, 1.0, smoothstep(SEALED_ROUGH, POROUS_ROUGH, rough)) * (1.0 - metal);
            return WetMaterial(porosity, rough, metal, 1.0);
        }
    }
    return wet_guess(surf, rel);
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

// World units one pixel spans `dist` from the camera (for a filtered water pattern).
fn wet_footprint(dist: f32) -> f32 {
    return 2.0 * dist / max(wet.viewport.w * wet.view_y.w, 1.0);
}

// The puddle water's slope along world x and z at `world`, `dist` from the camera. The one place
// the water's pattern is chosen: nvforever::rain_optics `nvf_puddle_slope(world.xz,
// wet_footprint(dist), rain, wet.air.z, wind)` replaces the rings here.
fn wet_water_slope(world: vec3<f32>, dist: f32) -> vec2<f32> {
    let near = 1.0 - smoothstep(RIPPLE_FAR * 0.5, RIPPLE_FAR, dist);
    if near <= 0.0 || wet.wet.z <= 0.0 {
        return vec2<f32>(0.0);
    }
    return wet_ripples(world.xz, wet.wet.z) * near;
}

// What a puddle's water reflects at `world` with the water's normal `np`, towards the eye
// `to_eye` (linear radiance): `sky`, the sky's colour. The one place the reflection is chosen:
// nvforever::rain_optics `nvf_puddle_reflect(...)` gives a reflection and its confidence a, and
// this returns mix(sky, r.rgb, r.a).
fn wet_water_reflection(world: vec3<f32>, np: vec3<f32>, to_eye: vec3<f32>, sky: vec3<f32>) -> vec3<f32> {
    return sky;
}

// The test views' colours (rain_wet.rs `NVF_RAIN_WET`), over a grey of the picture.
fn wet_view(colour: vec3<f32>, kind: WetMaterial, keep: f32, film: vec3<f32>, water: vec3<f32>) -> vec3<f32> {
    var v = vec3<f32>(0.0);
    if wet.look.x < 1.5 {
        // Material class: known metal magenta, known sealed cyan, known porous orange; a guess
        // from grey-green (sealed) to yellow (porous); left alone (bright) white.
        if kind.known > 0.5 {
            if kind.metal > 0.5 {
                v = vec3<f32>(1.0, 0.1, 0.9);
            } else {
                v = mix(vec3<f32>(0.1, 0.7, 1.0), vec3<f32>(1.0, 0.45, 0.1), kind.porosity);
            }
        } else {
            v = mix(vec3<f32>(0.35, 0.6, 0.35), vec3<f32>(1.0, 0.85, 0.2), kind.porosity);
        }
        v = mix(vec3<f32>(1.0), v, keep);
    } else if wet.look.x < 2.5 {
        v = film;
    } else {
        v = water;
    }
    return mix(vec3<f32>(wet_luma(colour)), v, 0.85);
}

@fragment
fn rain_wet(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    if wet.air.w < 0.5 {
        discard;
    }
    let viewing = wet.look.x > 0.5;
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
    // How wet: the ground's history where the map stands for this place, else the weather-wide
    // stores by the cover grid's exposure (never both multiplied: the map holds its shelter).
    let held = wet_ground(world, n);
    let mapped = held.z;
    var exposure = 1.0;
    if mapped < 0.999 {
        exposure = wet_exposure(world, n);
    }
    let film_here = mix(film * exposure, held.x, mapped);
    let w_film = clamp(wet_spots(film_here, world.xz, dist) * wet_face(n), 0.0, 1.0);
    // Puddles: nearly flat ground, the topmost surface, near enough, as the water stands.
    let water_here = mix(water, held.y, mapped);
    var puddle = vec2<f32>(0.0);
    let ground_flat = smoothstep(FLAT_FROM, FLAT_TO, n.y) * (1.0 - smoothstep(PUDDLE_FADE, PUDDLE_FAR, dist));
    if water_here > 0.0 && ground_flat > 0.0 {
        var receiver = 1.0;
        if mapped < 0.999 {
            receiver = mix(wet_receiver(world), 1.0, mapped);
        }
        puddle = wet_puddle(world.xz, water_here) * ground_flat * receiver;
    }
    if w_film < 1.0e-3 && puddle.y < 1.0e-3 && !viewing {
        discard;
    }
    // The surface under the fog: the fog the world shaders drew is taken off and put back.
    let colour = textureLoad(scene, pixel, 0).rgb;
    let fog_w = wet_to_space(wet.fog_colour.rgb);
    let surf_w = max((wet_to_space(colour) - fog_w * fog) / (1.0 - fog), vec3<f32>(0.0));
    let surf = wet_from_space(surf_w);
    let rel = wet_luma(surf) / max(wet_luma(wet.fog_colour.rgb), 1.0e-4);
    // Bright or glowing pixels left alone; the effect fades out into the fog.
    let keep = (1.0 - smoothstep(BRIGHT_FROM, BRIGHT_TO, rel)) * (1.0 - smoothstep(FOG_FADE, FOG_MOST, fog));
    if keep <= 0.0 && !viewing {
        discard;
    }
    let to_eye = -c.xyz / max(dist, 1.0e-3);
    let cos_v = dot(n, to_eye);
    let kind = wet_material(pixel, surf, rel, cos_v);
    if viewing {
        // Film: r the film shown, g the map's share, b the weather-wide stores' share times their
        // exposure. Water: r the level, g the puddle, b the map's share.
        let film_view = vec3<f32>(w_film, mapped, (1.0 - mapped) * exposure);
        let water_view = vec3<f32>(water_here, puddle.x, mapped);
        return vec4<f32>(wet_view(colour, kind, keep, film_view, water_view), 1.0);
    }
    // Absorbent darkening: the pores fill by the film (and soaked about a puddle), by the
    // material's porosity; less on already dark pixels.
    let soak = clamp(max(w_film, puddle.y * film_here), 0.0, 1.0) * keep;
    let dark_keep = mix(DARK_KEEP, 1.0, smoothstep(DARK_FROM, DARK_TO, rel));
    let k = wet_factor_in_space(1.0 - DARKEN * soak * kind.porosity * dark_keep);
    // The film on top: the sky it reflects (the fog colour, darker in a storm, lit by a flash) by
    // a Fresnel term of water, rougher on steep faces, sharper on a smooth material; more on a
    // sealed surface, less on metal; capped, so nothing becomes a mirror.
    let sky = wet.fog_colour.rgb * (1.0 - STORM_SKY * clamp(wet.wet.w, 0.0, 1.0)) + max(wet.flash.rgb, vec3<f32>(0.0));
    let sky_w = wet_to_space(sky);
    var rough = mix(ROUGH_STEEP, ROUGH_FLAT, smoothstep(0.3, 0.9, n.y));
    if kind.rough >= 0.0 {
        rough = min(rough, max(kind.rough, FILM_SMOOTHEST));
    }
    let film_share = mix(SEALED_SHEEN, 1.0, kind.porosity) * mix(1.0, METAL_SHEEN, kind.metal);
    let sheen = min(wet_fresnel(cos_v, rough) * film_share, SHEEN_MOST) * w_film * keep;
    var out_w = mix(surf_w * k, sky_w, wet_weight_in_space(sheen));
    if puddle.x > 0.0 {
        let slope = wet_water_slope(world, dist);
        let np = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
        let reflect_share = min(wet_fresnel(dot(np, to_eye), 0.0), PUDDLE_REFLECT_MOST);
        let floor_w = surf_w * wet_factor_in_space(PUDDLE_FLOOR);
        let mirror_w = wet_to_space(wet_water_reflection(world, np, to_eye, sky));
        // The plain weight: still water is its reflection, not a veil over the ground.
        let pool_w = mix(floor_w, mirror_w, clamp(reflect_share, 0.0, 1.0));
        out_w = mix(out_w, pool_w, clamp(puddle.x * keep, 0.0, 1.0));
    }
    // The fog back over it.
    let result = wet_from_space(mix(out_w, fog_w, fog));
    return vec4<f32>(mix(colour, result, wet_share(pixel, c.w)), 1.0);
}
