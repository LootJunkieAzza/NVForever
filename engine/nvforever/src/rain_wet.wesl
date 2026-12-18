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
//   (nvforever::rain_puddle); their water moves with the rain falling there and the wind, and
//   reflects what a short trace of the picture finds, else the view's cube, else the sky's
//   colour (nvforever::rain_optics).
// Left alone: the sky (no depth), the first-person arms and weapon (their squeezed depth),
// vegetation that wets itself (trees, leaf cards, billboards and grass mark their pixels in the
// colour target's alpha while the vegetation map is on: `wet_plant`), silhouettes, emissive or
// very bright pixels, what lies under the water (the water is drawn after and replaces it) and
// what the fog hides. Entry `rain_wet`. An engineering choice of NVForever's own, not the
// original game's [design].
//
// Second surfaces (rain_cover/deep.rs): a place well under the cover's known top (LEVEL_UNDER;
// the road under a deck, a floor under a balcony) takes the level-aware coarse paths for its
// exposure, and a lower floor the cover measured is a receiver of puddles where the slant carries
// the rain in under the rim; every other place asks as before.
//
// Texture reads a pixel, worst case [counted from this code and nvforever rain_cover.wesl /
// rain_optics.wesl, not measured]. One cover path (`nvf_rain_measure`) reads up to 6 texels of the
// slanted layer (its head, the grid's summary, four lines across an edge), then, unless the layer
// holds whole, the grid's walk (the summary, four for the soft first sample, one a further step)
// and one for its trust: the coarse path with a slant up to 20, the fine path up to 46, either
// straight down (no slant: the walk stops after its first sample) up to 12.
// - the sky, the first person, the far fog: 1 depth read; a dry pixel: 5 depth, then the reads
//   below that the early tests reach;
// - cover grid: the map's layer 1; off the map (its share below 1, or in its layer's fade band)
//   the exposure 1 + 4 coarse paths = 81 (beyond the grid instead 1 + the layer's line, up to
//   6), and on flat ground within PUDDLE_FAR the receiver 2 + 2 straight-down fine paths = 26;
//   on the map in full instead one coarse path for the water's rain, 21; the material's class 2
//   where the surface buffer has no mark. Worst 110. A place LEVEL_UNDER under its known top: one
//   more read (the top), its four coarse paths level-aware (one second-surface read more a step:
//   up to 36 each, 145 for the four), and on a measured lower floor the receiver 3 + one level-aware
//   fine path along the slant (up to 82) instead of the two straight ones. Worst 230 there;
// - the vegetation mark: the copy's read moved before the exposure (no read more); a plant's
//   pixel stops there, after 5 depth reads and the copy's;
// - ground map: 1 filtered read; surface buffer: 1 or 2; scene colour: 1;
// - multisampled: up to 8 more depth reads for the samples' share;
// - a puddle worth tracing: up to 16 march steps, each that turns behind with 5 more (4
//   halvings and the end), so at most 56, and 5 more depth and 5 scene reads at a hit; one
//   cube read where the trace does not hold. Worst about 75 depth reads, 6 scene, 1 cube.
// The reflection test view traces a second time.
// - the player's footsteps' rings (puddle_step.rs): on puddle pixels only, with a live step, up to
//   8 steps of two crests each (a length, two exponentials a step); no texture read.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import nvf_assets::first_person_depth::FIRST_PERSON_DEPTH_SHARE;
import nvf_assets::surface_buffer::{nvf_surface_mark, nvf_surface_metallic, nvf_surface_weight};
import nvforever::rain_cover::{nvf_rain_known, nvf_rain_open, nvf_rain_open_coarse, nvf_rain_slanted, nvf_rain_surface, nvf_rain_top};
import nvforever::rain_cover::{nvf_rain_open_level, nvf_rain_shelter_level_coarse, nvf_rain_receiver};
import nvforever::rain_puddle::{wet_noise, wet_puddle};
import nvforever::rain_puddle::{wet_step_rings, STEP_RING_WIDTH};
import nvforever::rain_optics::{NvfPuddleView, nvf_puddle_footprint, nvf_puddle_slope, nvf_puddle_reflect, NVF_PUDDLE_REFLECT_WORTH, NVF_PUDDLE_ROUGH};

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
    // xy: the rain's slant (world x, z units across per unit of fall); z: seconds within
    // rain_wet.rs CLOCK_WRAP; w: 1 to draw.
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
    // x: the test view (0 none, 1 material class, 2 film, 3 water, 4 reflection); y: 1 when the
    // thin surface buffer is bound; z: how many of `steps` are live (packed first); w: unused.
    look: vec4<f32>,
    // The wind for the water's ripples (rain_optics.rs `puddle_wind`).
    wind: vec4<f32>,
    // The view's reflection cube (nvforever::rain_optics `NvfPuddleView`): x what a texel is in
    // the picture (0 without a valid cube), y its smallest mip, z the trust in it; and its
    // rotation.
    env: vec4<f32>,
    env_rotation: vec4<f32>,
    // The player's recent footsteps in puddles (puddle_step.rs `PuddleSteps::uniform`): xy the
    // foot (world x, z), z seconds since it landed, w its strength 0..1; the live ones first.
    steps: array<vec4<f32>, 8>,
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
// The view's reflection cube with the sampler the forward shading reads it with, or a fallback
// cube; read only while `env.x` says it is valid.
@group(0) @binding(8) var cube: texture_cube<f32>;
@group(0) @binding(9) var cube_sampler: sampler;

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
// In the ground map's fade band the exposure is read this share of the lift off the surface: low
// enough to lie under a deck a little way above [design].
const COVER_LIFT_BAND: f32 = 0.25;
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
// The player's footsteps (puddle_step.rs): the uniform's slots (rain_wet.rs `RainWet::steps`), a
// ring drawn whole from STEP_RESOLVE_TO pixels across and none below STEP_RESOLVE_FROM (as the
// rain's rings), and the water's slope never past STEP_SLOPE_MOST with them (rain_optics.wesl's
// own bound) [design].
const STEP_SLOTS: u32 = 8u;
const STEP_RESOLVE_FROM: f32 = 2.0;
const STEP_RESOLVE_TO: f32 = 4.0;
const STEP_SLOPE_MOST: f32 = 0.6;
// The ground's map (rain_ground.rs): a cell's side (units) and the ring's side (cells); the rim,
// in cells from the ring's middle, over which it gives way to the weather-wide stores (the last
// cell a bilinear read may touch lies inside it); how far a receiver may lie from the cover
// grid's top and still be on the map's layer (in full within LAYER_NEAR, none past LAYER_FAR:
// tight, so ground under a wet platform never takes the platform's water; between them the map
// takes only its share and the rest keeps the pixel's own exposure and receiver tests); the
// least confidence read as any [design].
const GROUND_CELL: f32 = 48.0;
const GROUND_SIDE: f32 = 64.0;
const GROUND_RIM_FROM: f32 = 22.0;
const GROUND_RIM_TO: f32 = 30.0;
const LAYER_NEAR: f32 = 16.0;
const LAYER_FAR: f32 = 48.0;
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
// Surface classes the cover grid may hold for its top surface (from what its paths hit). Where
// the surface buffer has no material, a class stands for it [design]: soil fully porous, a hard
// surface (stone, concrete, asphalt) CLASS_HARD_POROSITY, metal none.
const WET_CLASS_UNKNOWN: u32 = 0u;
const WET_CLASS_SOIL: u32 = 1u;
const WET_CLASS_HARD: u32 = 2u;
const WET_CLASS_METAL: u32 = 3u;
const CLASS_HARD_POROSITY: f32 = 0.6;
// A class is read only for a face this far up (the normal's y), and from a place moved by up to
// this much either way (units, about one of the grid's fine texels) [design].
const CLASS_UP: f32 = 0.7;
const CLASS_DITHER: f32 = 32.0;
// A place this far (units) under the cover's known top asks the level-aware paths (rain_cover/deep.rs
// `GAP`: a second level's least clear height) [design].
const LEVEL_UNDER: f32 = 72.0;
// Vegetation's mark (nvforever veg_wet.wesl `VEG_WET_MARK`, rain_wet.rs `plant_share`): the alpha
// tree.wesl and grass.wesl write into the colour target in the main pass while the vegetation map is
// on (every other opaque surface writes 1). The copy's alpha gives the pixel's share of plant:
// (1 - a) / (1 - PLANT_MARK), whole from PLANT_WHOLE (16-bit float storage rounds the mark to
// 0.9921875; a multisampled pixel's resolve averages its samples, so an edge between a plant
// and the ground reads as its share) [design: an NVForever adaptation; 253/255 so 8-bit targets
// hold it exactly and a saved picture's alpha stays all but opaque; an alpha-to-coverage pipeline,
// whose alpha is its coverage, writes no mark, and the composite treats its plants as before].
const PLANT_MARK: f32 = 0.99215686;
const PLANT_WHOLE: f32 = 0.95;

// What the pass knows of a surface's material.
struct WetMaterial {
    // 0..1: how far a wet surface darkens (water in its pores).
    porosity: f32,
    // The dry perceptual roughness where known, else -1.
    rough: f32,
    // 0..1: metal.
    metal: f32,
    // 1 from the surface buffer, 0.5 from the cover grid's class, 0 a guess from the picture.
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

// The share of a pixel that is vegetation wetting itself, 0..1, from the copy's alpha `a`
// (PLANT_MARK; rain_wet.rs `plant_share`): 0 for every other opaque surface (alpha 1).
fn wet_plant(a: f32) -> f32 {
    return clamp((1.0 - a) / ((1.0 - PLANT_MARK) * PLANT_WHOLE), 0.0, 1.0);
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
// ground, one off a steep face); where the grid does not know, the wind-aligned layer's measured
// line as far as it holds and UNKNOWN_OPEN for the rest, the part not known counted once
// (rain_cover.rs `Exposure::share`, rain_ground.rs `open_share`).
fn wet_exposure(world: vec3<f32>, n: vec3<f32>, lift: f32) -> f32 {
    let level = smoothstep(0.5, 0.9, n.y);
    let at = world + (n * COVER_LIFT_NORMAL + vec3<f32>(0.0, COVER_LIFT_UP * level, 0.0)) * lift;
    // Most of the picture lies beyond the grid: no path to follow there, only a line the layer
    // may hold.
    if nvf_rain_known(cover, at) < 0.5 {
        let line = nvf_rain_slanted(cover, at, wet.air.xy);
        return mix(UNKNOWN_OPEN, clamp(line.x, 0.0, 1.0), clamp(line.y, 0.0, 1.0));
    }
    let s = COVER_TAP * level;
    // Well under the known top (the road under a deck, a floor under a balcony): each place's slab
    // from its measured underside (rain_cover/deep.rs), so the rain blown in under a rim wets the
    // floor there and the deck's body shelters what lies farther in. Elsewhere the plain paths.
    if at.y < nvf_rain_top(cover, at) - LEVEL_UNDER {
        var under = 0.0;
        under += nvf_rain_shelter_level_coarse(cover, at + vec3<f32>(s, 0.0, s), wet.air.xy).x;
        under += nvf_rain_shelter_level_coarse(cover, at + vec3<f32>(-s, 0.0, s), wet.air.xy).x;
        under += nvf_rain_shelter_level_coarse(cover, at + vec3<f32>(s, 0.0, -s), wet.air.xy).x;
        under += nvf_rain_shelter_level_coarse(cover, at + vec3<f32>(-s, 0.0, -s), wet.air.xy).x;
        return clamp(under * 0.25, 0.0, 1.0);
    }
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

// Whether `world` receives the rain (1) or not (0): on the topmost surface under open sky, open
// just above it and covered a little below; on a lower floor the cover measured under a second
// level (rain_cover.wesl `nvf_rain_receiver`; within LAYER_NEAR of it, LEVEL_UNDER under the
// top), as open as the level-aware path along the rain's slant finds it (straight down nothing
// reaches it: only what the wind carries in under the rim). Unknown anywhere is 0 (no puddle on a
// guess).
fn wet_receiver(world: vec3<f32>) -> f32 {
    let above = world + vec3<f32>(0.0, COVER_LIFT_UP, 0.0);
    let lower = nvf_rain_receiver(cover, world);
    if lower.z > 0.5 && abs(world.y - lower.x) <= LAYER_NEAR && world.y < nvf_rain_top(cover, world) - LEVEL_UNDER {
        return clamp(nvf_rain_open_level(cover, above, wet.air.xy), 0.0, 1.0);
    }
    let known = clamp(nvf_rain_known(cover, above), 0.0, 1.0) * clamp(nvf_rain_known(cover, world), 0.0, 1.0);
    let open = clamp(nvf_rain_open(cover, above, vec2<f32>(0.0)), 0.0, 1.0);
    let below = clamp(nvf_rain_open(cover, world - vec3<f32>(0.0, RECEIVER_SINK, 0.0), vec2<f32>(0.0)), 0.0, 1.0);
    return known * open * (1.0 - below);
}

// The ground's own history at `world` for an upward face of normal `n` (rain_ground.rs): x the
// film, y the standing water, z the share it stands for (0 off the map, off its layer, facing
// sideways or nothing known there; towards the map's rim it gives way to the weather-wide
// stores); w 1 on the map's own surface (within LAYER_NEAR of the top), where the share stands
// whole, else 0: there the caller scales it by the place's own exposure and receiver test
// (rain_ground.rs `yielded`). Its film and water already hold the place's shelter: the caller
// does not multiply the exposure in again.
fn wet_ground(world: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    if wet.ground.z < 0.5 {
        return vec4<f32>(0.0);
    }
    let up = smoothstep(0.5, 0.8, n.y);
    let reach = max(abs(world.x - wet.ground.x), abs(world.z - wet.ground.y)) / GROUND_CELL;
    let rim = 1.0 - smoothstep(GROUND_RIM_FROM, GROUND_RIM_TO, reach);
    if up <= 0.0 || rim <= 0.0 {
        return vec4<f32>(0.0);
    }
    // One layer: the cover grid's top there (a balcony's floor, not the road under it).
    let dy = abs(world.y - nvf_rain_top(cover, world));
    let layer = 1.0 - smoothstep(LAYER_NEAR, LAYER_FAR, dy);
    if layer <= 0.0 {
        return vec4<f32>(0.0);
    }
    let s = textureSampleLevel(ground, ground_sampler, world.xz / (GROUND_CELL * GROUND_SIDE), 0.0);
    let known = clamp(s.b, 0.0, 1.0);
    if known < GROUND_LEAST {
        return vec4<f32>(0.0);
    }
    let held = clamp(s.rg / known, vec2<f32>(0.0), vec2<f32>(1.0));
    return vec4<f32>(held, up * rim * layer * known, select(0.0, 1.0, dy <= LAYER_NEAR));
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

// The surface class the cover grid holds at `world` (rain_cover.wesl `nvf_rain_surface`, what
// the cover's ray hit: rain_cover.rs `Surface::code`), for a place facing up on the grid's top
// surface there (within LAYER_NEAR of `nvf_rain_top`); WET_CLASS_UNKNOWN elsewhere. The place
// read is moved by up to CLASS_DITHER with the world noise, so a class's edge wanders instead of
// showing the grid's squares [design]. Two texel loads.
fn wet_cover_class(world: vec3<f32>, n: vec3<f32>) -> u32 {
    if n.y < CLASS_UP || abs(world.y - nvf_rain_top(cover, world)) > LAYER_NEAR {
        return WET_CLASS_UNKNOWN;
    }
    let jitter = vec2<f32>(wet_noise(world.xz / SPOT_SMALL, 91u), wet_noise(world.xz / SPOT_SMALL, 92u)) - 0.5;
    let at = world + vec3<f32>(jitter.x, 0.0, jitter.y) * (2.0 * CLASS_DITHER);
    return u32(clamp(round(nvf_rain_surface(cover, at)), 0.0, f32(WET_CLASS_METAL)));
}

// The material the surface class `surface_class` stands for; `otherwise` for an unknown class.
fn wet_class_material(surface_class: u32, otherwise: WetMaterial) -> WetMaterial {
    if surface_class == WET_CLASS_SOIL {
        return WetMaterial(1.0, -1.0, 0.0, 0.5);
    }
    if surface_class == WET_CLASS_HARD {
        return WetMaterial(CLASS_HARD_POROSITY, -1.0, 0.0, 0.5);
    }
    if surface_class == WET_CLASS_METAL {
        return WetMaterial(0.0, -1.0, 1.0, 0.5);
    }
    return otherwise;
}

// The surface's material at `pixel` (`world`): the thin surface buffer's roughness and specular
// weight where it holds data there (an authored material, while the view has the buffer), else
// the cover grid's class, else the guess. `n`: the face's normal; `cos_v`: its cosine to the eye.
fn wet_material(pixel: vec2<i32>, world: vec3<f32>, n: vec3<f32>, surf: vec3<f32>, rel: f32, cos_v: f32) -> WetMaterial {
    if wet.look.y > 0.5 {
        let t0 = textureLoad(surface_0, pixel, 0);
        if nvf_surface_mark(t0) != 0u {
            let rough = clamp(t0.b, 0.0, 1.0);
            let t1 = textureLoad(surface_1, pixel, 0);
            let w = wet_luma(nvf_surface_weight(t1));
            // A dielectric's weight at this angle, which occlusion and fog only lower.
            let dielectric = wet_schlick(F0_DIELECTRIC, cos_v, rough);
            // The metallic the forward shading lit with (surface_buffer.wesl, target 1's a), which
            // occlusion and fog do not touch; the weight's guess only adds to it (a material lit
            // as a dielectric whose reflection still passes a dielectric's), never takes away.
            let metal = max(nvf_surface_metallic(t1), smoothstep(METAL_FROM, METAL_TO, (w - dielectric) / max(1.0 - dielectric, 0.05)));
            let porosity = mix(SEALED_POROSITY, 1.0, smoothstep(SEALED_ROUGH, POROUS_ROUGH, rough)) * (1.0 - metal);
            return WetMaterial(porosity, rough, metal, 1.0);
        }
    }
    return wet_class_material(wet_cover_class(world, n), wet_guess(surf, rel));
}

// The pass's camera and reflection cube as nvforever::rain_optics takes them.
fn wet_puddle_view() -> NvfPuddleView {
    return NvfPuddleView(wet.view_x, wet.view_y, wet.view_z, wet.viewport, wet.shift, wet.env, wet.env_rotation);
}

// The rain reaching standing water at `world` 0..1: the falling rain times the exposure already
// read where the weather-wide stores stand for the place; where the ground's map stands for it
// (no exposure read), one path up the rain's slant, none where the grid does not know. So the
// water never rings under a roof.
fn wet_rain_here(world: vec3<f32>, exposure: f32, mapped: f32) -> f32 {
    let rain = clamp(wet.wet.z, 0.0, 1.0);
    if rain <= 0.0 {
        return 0.0;
    }
    var open = exposure;
    if mapped >= 0.999 {
        let at = world + vec3<f32>(0.0, COVER_LIFT_UP, 0.0);
        open = 0.0;
        if nvf_rain_known(cover, at) >= 0.5 {
            open = nvf_rain_open_coarse(cover, at, wet.air.xy);
        }
    }
    return rain * clamp(open, 0.0, 1.0);
}

// The player's footsteps' rings at world `xz` (nvforever::rain_puddle `wet_step_rings`, the live
// ones of `wet.steps`, at most STEP_SLOTS), fading where a pixel covers too much of a ring (as the
// rain's rings fade: whole from STEP_RESOLVE_TO pixels across a ring, none below
// STEP_RESOLVE_FROM). Only puddle pixels ask (the caller's `pool`), so a ring shows only where a
// puddle stands. 0 with no live step: one uniform test.
fn wet_steps_slope(xz: vec2<f32>, footprint: f32) -> vec2<f32> {
    let live = u32(clamp(wet.look.z, 0.0, f32(STEP_SLOTS)));
    if live == 0u {
        return vec2<f32>(0.0);
    }
    let fade = smoothstep(STEP_RESOLVE_FROM, STEP_RESOLVE_TO, 2.0 * STEP_RING_WIDTH / max(footprint, 1.0e-6));
    if fade <= 0.0 {
        return vec2<f32>(0.0);
    }
    var slope = vec2<f32>(0.0);
    for (var i = 0u; i < live; i++) {
        let s = wet.steps[i];
        slope += wet_step_rings(xz - s.xy, s.z, s.w);
    }
    return slope * fade;
}

// The puddle water's slope along world x and z at `world`, `dist` from the camera seen at cosine
// `cos_v`, `rain` falling there (`wet_rain_here`): the rain's rings, the wind's ripples and the
// player's footsteps' rings, each fading where a pixel covers too much of it, the sum's length
// held to STEP_SLOPE_MOST. The one place the water's pattern is chosen.
fn wet_water_slope(world: vec3<f32>, dist: f32, cos_v: f32, rain: f32) -> vec2<f32> {
    let footprint = nvf_puddle_footprint(dist, cos_v, wet.view_y.w, wet.viewport.w);
    let slope = nvf_puddle_slope(world.xz, footprint, rain, wet.air.z, wet.wind) + wet_steps_slope(world.xz, footprint);
    let len = length(slope);
    return select(slope, slope * (STEP_SLOPE_MOST / max(len, 1.0e-6)), len > STEP_SLOPE_MOST);
}

// The water's normal (its ground nearly level).
fn wet_water_normal(world: vec3<f32>, dist: f32, cos_v: f32, rain: f32) -> vec3<f32> {
    let slope = wet_water_slope(world, dist, cos_v, rain);
    return normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
}

// The trace of the water's reflection (nvforever::rain_optics `nvf_puddle_reflect`) at `at` (an
// offset from the camera), the water's normal `np`, the ground's `n`, as `view` has the cube:
// rgb linear, in the picture's units; a the confidence.
fn wet_trace(at: vec3<f32>, np: vec3<f32>, n: vec3<f32>, view: NvfPuddleView) -> vec4<f32> {
    return nvf_puddle_reflect(depth, scene, cube, cube_sampler, view, at, np, n, NVF_PUDDLE_ROUGH);
}

// What a puddle's water reflects (linear, the picture's units, as `sky` is): what the trace finds,
// else the view's cube, by their confidence over `sky`, the sky's colour. Traced only where
// `worth` (the puddle's weight times its reflect share) reaches NVF_PUDDLE_REFLECT_WORTH. The
// lightning flash is in `sky`, so it shows by 1 - a; the traced picture holds it as lit; the cube
// lacks it. Mixed in linear light, before the caller turns it into the fog's blend space.
fn wet_water_reflection(at: vec3<f32>, np: vec3<f32>, n: vec3<f32>, sky: vec3<f32>, worth: f32) -> vec3<f32> {
    if worth < NVF_PUDDLE_REFLECT_WORTH {
        return sky;
    }
    let r = wet_trace(at, np, n, wet_puddle_view());
    return mix(sky, r.rgb, clamp(r.a, 0.0, 1.0));
}

// The reflection view: r the sky colour's share, g the trace's, b the cube's (as
// `wet_water_reflection` mixes them).
fn wet_reflect_view(at: vec3<f32>, np: vec3<f32>, n: vec3<f32>, worth: f32) -> vec3<f32> {
    if worth < NVF_PUDDLE_REFLECT_WORTH {
        return vec3<f32>(1.0, 0.0, 0.0);
    }
    // The trace alone (no cube), then the cube's share of what it leaves.
    var bare = wet_puddle_view();
    bare.env.x = 0.0;
    let traced = clamp(wet_trace(at, np, n, bare).a, 0.0, 1.0);
    let env = select(0.0, clamp(wet.env.z, 0.0, 1.0), wet.env.x > 0.0) * (1.0 - traced);
    return vec3<f32>(1.0 - traced - env, traced, env);
}

// The test views' colours (rain_wet.rs `NVF_RAIN_WET`), over a grey of the picture. `reflected`:
// the reflection view's colour, w 1 where a puddle stands.
fn wet_view(colour: vec3<f32>, kind: WetMaterial, keep: f32, film: vec3<f32>, water: vec3<f32>, reflected: vec4<f32>) -> vec3<f32> {
    let grey = vec3<f32>(wet_luma(colour));
    var v = grey;
    if wet.look.x < 1.5 {
        // Material class: known metal magenta, known sealed cyan, known porous orange; the cover
        // grid's class metal violet, hard grey-blue to soil brown; a guess from grey-green
        // (sealed) to yellow (porous); left alone (bright) white.
        if kind.known > 0.75 {
            if kind.metal > 0.5 {
                v = vec3<f32>(1.0, 0.1, 0.9);
            } else {
                v = mix(vec3<f32>(0.1, 0.7, 1.0), vec3<f32>(1.0, 0.45, 0.1), kind.porosity);
            }
        } else if kind.known > 0.25 {
            if kind.metal > 0.5 {
                v = vec3<f32>(0.6, 0.2, 1.0);
            } else {
                v = mix(vec3<f32>(0.5, 0.55, 0.7), vec3<f32>(0.6, 0.35, 0.15), kind.porosity);
            }
        } else {
            v = mix(vec3<f32>(0.35, 0.6, 0.35), vec3<f32>(1.0, 0.85, 0.2), kind.porosity);
        }
        v = mix(vec3<f32>(1.0), v, keep);
    } else if wet.look.x < 2.5 {
        v = film;
    } else if wet.look.x < 3.5 {
        v = water;
    } else if reflected.w > 0.5 {
        v = reflected.rgb;
    }
    return mix(grey, v, 0.85);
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
    // Vegetation that wets itself (its mark in the copy's alpha): left alone, before any cover
    // path is walked; an edge pixel shared with the ground takes the ground's share only.
    let shown = textureLoad(scene, pixel, 0);
    let plant = wet_plant(shown.a);
    if plant >= 1.0 && !viewing {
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
    // Off the map's own surface (the layer's fade band) the map's share yields to the place's
    // own exposure: a sheltered floor under a wet top takes none of its film.
    let held = wet_ground(world, n);
    let whole = held.w > 0.5;
    var exposure = 1.0;
    if held.z < 0.999 || !whole {
        exposure = wet_exposure(world, n, select(COVER_LIFT_BAND, 1.0, whole));
    }
    let mapped = select(held.z * exposure, held.z, whole);
    let film_here = mix(film * exposure, held.x, mapped);
    let w_film = clamp(wet_spots(film_here, world.xz, dist) * wet_face(n), 0.0, 1.0);
    // Puddles: nearly flat ground, the topmost surface, near enough, as the water stands. Where
    // the map does not stand in whole the place's own receiver test counts; in the fade band
    // the map's share yields to it too (no puddle of the top's water on a covered floor).
    var water_here = mix(water, held.y, mapped);
    var pooled_share = mapped;
    var puddle = vec2<f32>(0.0);
    let ground_flat = smoothstep(FLAT_FROM, FLAT_TO, n.y) * (1.0 - smoothstep(PUDDLE_FADE, PUDDLE_FAR, dist));
    if max(water, held.y) > 0.0 && ground_flat > 0.0 {
        var receiver = 1.0;
        if !whole || mapped < 0.999 {
            let own = wet_receiver(world);
            let pooled = select(mapped * own, mapped, whole);
            water_here = mix(water, held.y, pooled);
            pooled_share = pooled;
            receiver = mix(own, 1.0, pooled);
        }
        if water_here > 0.0 {
            puddle = wet_puddle(world.xz, water_here) * ground_flat * receiver;
        }
    }
    if w_film < 1.0e-3 && puddle.y < 1.0e-3 && !viewing {
        discard;
    }
    // The surface under the fog: the fog the world shaders drew is taken off and put back.
    let colour = shown.rgb;
    let fog_w = wet_to_space(wet.fog_colour.rgb);
    let surf_w = max((wet_to_space(colour) - fog_w * fog) / (1.0 - fog), vec3<f32>(0.0));
    let surf = wet_from_space(surf_w);
    let rel = wet_luma(surf) / max(wet_luma(wet.fog_colour.rgb), 1.0e-4);
    // Bright or glowing pixels left alone; the effect fades out into the fog; a plant's share of
    // the pixel is its own.
    let keep = (1.0 - smoothstep(BRIGHT_FROM, BRIGHT_TO, rel)) * (1.0 - smoothstep(FOG_FADE, FOG_MOST, fog)) * (1.0 - plant);
    if keep <= 0.0 && !viewing {
        discard;
    }
    let to_eye = -c.xyz / max(dist, 1.0e-3);
    let cos_v = dot(n, to_eye);
    let kind = wet_material(pixel, world, n, surf, rel, cos_v);
    // The puddle's weight on the picture.
    let pool = clamp(puddle.x * keep, 0.0, 1.0);
    if viewing {
        // Film: r the film shown, g the map's share, b the weather-wide stores' share times their
        // exposure. Water: r the level, g the puddle, b the map's share. Reflection: where a
        // puddle stands, the shares of the sky colour, the trace and the cube.
        let film_view = vec3<f32>(w_film, mapped, (1.0 - mapped) * exposure);
        let water_view = vec3<f32>(water_here, puddle.x, pooled_share);
        var reflect_view = vec4<f32>(0.0);
        if wet.look.x > 3.5 && puddle.x > 0.0 {
            let np = wet_water_normal(world, dist, cos_v, wet_rain_here(world, exposure, mapped));
            let reflect_share = min(wet_fresnel(dot(np, to_eye), 0.0), PUDDLE_REFLECT_MOST);
            reflect_view = vec4<f32>(wet_reflect_view(c.xyz, np, n, pool * reflect_share), 1.0);
        }
        return vec4<f32>(wet_view(colour, kind, keep, film_view, water_view, reflect_view), 1.0);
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
    if pool > 0.0 {
        let np = wet_water_normal(world, dist, cos_v, wet_rain_here(world, exposure, mapped));
        let reflect_share = min(wet_fresnel(dot(np, to_eye), 0.0), PUDDLE_REFLECT_MOST);
        let floor_w = surf_w * wet_factor_in_space(PUDDLE_FLOOR);
        // Mixed in linear light, then into the fog's blend space.
        let mirror_w = wet_to_space(wet_water_reflection(c.xyz, np, n, sky, pool * reflect_share));
        // The plain weight: still water is its reflection, not a veil over the ground.
        let pool_w = mix(floor_w, mirror_w, clamp(reflect_share, 0.0, 1.0));
        out_w = mix(out_w, pool_w, pool);
    }
    // The fog back over it.
    let result = wet_from_space(mix(out_w, fog_w, fog));
    return vec4<f32>(mix(colour, result, wet_share(pixel, c.w)), 1.0);
}
