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
//   reflects what a short trace of the picture finds (nvforever::rain_optics), else `wet_fallback`;
// - what is reflected where no trace stands (`wet_fallback`, phase 4): the picture's far field
//   along the reflected way where it shows something far, else the view's cube at the
//   roughness's mip, else the weather's sky colour; the sky part of the cube and of the far field
//   drawn toward the weather's sky by how overcast it is, the flash added to what lacks it, the
//   brightness the far field shows carried onto the cube and the sky colour (no bright seam where
//   the trace or the far field ends), less sky where the cover grid finds shelter; and on strong
//   film and puddles the glints of the lamp table's nearest lights (`wet_lamps`);
// - on non-porous faces within BEAD_FAR (`wet_beads`: a known sealed or metal material, the
//   cover grid's metal class, or a guessed pixel under a metal top), resting drops on faces turned
//   up and beads running down steep ones (nvforever::rain_beads), each a small lens over the
//   film's result: darker at its rim, reflecting the film's own reflection by its tilted normal,
//   a highlight towards the zenith on a drop many pixels across (`wet_bead_look`).
// Left alone: the sky (no depth), the first-person arms and weapon (their squeezed depth),
// pixels owned by what wets itself (trees, leaf cards, billboards and grass while the vegetation
// map is on, tracked actors' shapes while Advanced weather is on: each writes its mark into the
// colour target's alpha, `wet_owned`), silhouettes, emissive or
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
// - the owners' marks: the copy's read moved before the exposure (no read more); an owned pixel
//   stops there, after 1 depth read and the copy's;
// - ground map: 1 filtered read; surface buffer: 1 or 2; scene colour: 1;
// - multisampled: up to 8 more depth reads for the samples' share;
// - a puddle worth tracing: up to 16 march steps, each that turns behind with 5 more (4
//   halvings and the end), so at most 56, and 5 more depth and 5 scene reads at a hit; one
//   cube read where the trace does not hold. Worst about 75 depth reads, 6 scene, 1 cube.
// The reflection test view traces a second time.
// - the fallback (phase 4), on puddle pixels and on film whose sheen passes 1e-4: 1 depth read and
//   1 of the copy for the far field (none where the way turns behind the camera or lies past
//   FAR_OUTSIDE of the picture), 1 cube read where the cube is valid;
// - the lamps, only while the table holds lights, on puddle pixels from LAMP_POOL_FROM and film
//   from LAMP_FILM_FROM: ONE traversal of the table for both (`wet_lamp_pair`): 1 + one a light
//   looked at (at most NVF_RAIN_LIGHT_MAX, 16) + 2 for each of at most LAMP_EVAL in range on
//   either side: at most 25 texel reads of the table a pixel (before phase 4's fix, two scans,
//   50); the film's response is skipped where a whole pool replaces it.
// - the player's footsteps' rings (puddle_step.rs): on puddle pixels only, with a live step, up to
//   8 steps of two crests each (a length, two exponentials a step); no texture read.
// - the drops and beads (`wet_beads`): none where the material is known from the surface buffer
//   or the cover grid's class says sealed or metal; up to 11 (`wet_bead_body`: a face turned up's
//   own texel, eight grid texels about the face, the column's texel and deep row) on a pixel
//   within BEAD_FAR, while the weather's film is at least BEAD_WET_FROM (also where the face's own
//   film is none: such pixels are no longer discarded there), whose
//   material is a guess or a buffer's porous reading; then up to 4 hashes (20 integer mixes of 5
//   operations), one atan2, a sine and a cosine on steep faces, a normalize for the cap, about 200
//   further float operations [counted, not measured]. The lamps' traversal above also runs
//   where a drop covers half a pixel or more on film weaker than LAMP_FILM_FROM (with the drop's
//   normal, in place of the film's).

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import nvf_assets::first_person_depth::FIRST_PERSON_DEPTH_SHARE;
import nvf_assets::surface_buffer::{nvf_surface_mark, nvf_surface_metallic, nvf_surface_weight};
import nvforever::rain_cover::{nvf_rain_known, nvf_rain_open, nvf_rain_open_coarse, nvf_rain_slanted, nvf_rain_surface, nvf_rain_top};
import nvforever::rain_cover::{nvf_rain_open_level, nvf_rain_shelter_level_coarse, nvf_rain_receiver};
import nvforever::rain_puddle::{wet_noise, wet_puddle};
import nvforever::rain_puddle::{wet_step_rings, STEP_RING_WIDTH};
import nvforever::rain_optics::{NvfPuddleView, nvf_puddle_footprint, nvf_puddle_slope, nvf_puddle_reflect, NVF_PUDDLE_REFLECT_WORTH, NVF_PUDDLE_ROUGH};
import nvforever::rain_optics::nvf_puddle_env;
import nvforever::rain_light::{nvf_rain_light_falloff, NVF_RAIN_LIGHT_MAX};
import nvforever::rain_cover::{nvf_rain_texel, nvf_rain_mark};
import nvforever::rain_beads::{NvfBead, nvf_bead_frame, nvf_bead_resting, nvf_bead_running, NVF_BEAD_TOP_UP, NVF_BEAD_FOOTPRINT_MOST};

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
    // x: the surface film 0..1; y: the standing water 0..1; z: the rain falling now at the camera
    // 0..1 (the regional rain times the local, front-aware share there, rain_wet.rs `local_rate`:
    // none ahead of a storm front); w: the storm 0..1.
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
    // x: the test view (0 none, 1 material class, 2 film, 3 water, 4 reflection, 5 beads); y: 1 when the
    // thin surface buffer is bound; z: how many of `steps` are live (packed first); w: unused.
    look: vec4<f32>,
    // The wind for the water's ripples (rain_optics.rs `puddle_wind`).
    wind: vec4<f32>,
    // The view's reflection cube (nvforever::rain_optics `NvfPuddleView`): x what a texel is in
    // the picture (0 without a valid cube), y its smallest mip, z the trust in it; and its
    // rotation.
    env: vec4<f32>,
    env_rotation: vec4<f32>,
    // The weather the reflections follow (rain_wet.rs `RainWet::weather`): x how overcast the sky
    // is 0..1, y the lights in the lamp table (0: none, the lamps not read); zw unused.
    weather: vec4<f32>,
    // The player's recent footsteps in puddles (puddle_step.rs `PuddleSteps::uniform`): xy the
    // foot (world x, z), z seconds since it landed, w its strength 0..1; the live ones first.
    steps: array<vec4<f32>, 8>,
}

@group(0) @binding(0) var<uniform> wet: Wet;
@if(MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_2d;
// Bevy's copy of the opaque picture (one sample a pixel), read at the pixel itself, at a trace's
// hit and at the far field (`wet_far`).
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
// The lamps near the camera (rain_light.rs `RainLightGpu`), or a texel of 0 (no light) where there
// is no table; read only through `wet_lamps`, only while `weather.y` says it holds lights.
@group(0) @binding(10) var light_table: texture_2d<f32>;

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
// The owners' mark [design: an NVForever adaptation; rain_wet.rs `twin::owned_share`]: what wets
// itself writes one code, OWNER_MARK (253/255), into the colour target's alpha in the main pass
// (nvforever veg_wet.wesl `VEG_WET_MARK`: trees, leaf cards, billboards, grass; nvf_assets
// nif_material.wesl `NVF_WET_ACTOR_MARK`, the same value: a tracked actor's shapes), and the
// composite leaves the pixel alone, so nothing is wet twice. Every other opaque surface writes 1.
// Exact in 8-bit targets; a half-float target holds 0.9921875. Decoded as a narrow band about the
// mark, MARK_LOWEST to MARK_HIGHEST (252.75/255 to 253.5/255: the lower bound clear of the
// half-float step 2028/2048 a 4x edge just under MARK_SOLID can round to), whole or not at all: a multisampled
// pixel resolves to the mean of its samples, so a pixel with more than three quarters of its
// samples owned (a plant with an actor too: one code) reads as owned (exactly three quarters:
// either way, by the target's rounding), one with half or less as not, and
// falls to the composite (an owner's part wet twice on an edge pixel: the safe side). An alpha
// outside the band (1, an alpha-to-coverage edge, the Pip-Boy screen's 0.25, the skin split's -1)
// is no mark. An alpha-to-coverage fragment owns its pixel only from MARK_SOLID of coverage
// (veg_wet.wesl `VEG_WET_SOLID`, nif_material.wesl `NVF_WET_SOLID`), and every other coverage from
// there is written as 1 while this composite may draw, so no resolved mix of a coverage edge with
// the ground lands in the band at 2 or 4 samples; at 8, one surviving sample of an edge between
// about 0.92 and 0.95 with seven of the ground does, and that edge pixel skips the composite
// (rain_wet.rs tests `a_coverage_edge_never_reads_as_a_mark`).
const OWNER_MARK: f32 = 0.99215686;
const MARK_LOWEST: f32 = 0.99117647;
const MARK_HIGHEST: f32 = 0.99411765;
const MARK_SOLID: f32 = 0.96;
// Weather-aware reflections (phase 4) [design; after Weick and Zhou, "Simulating Tropical Weather
// in Far Cry 6", GDC 2022, slides 69, 110 and 112 / guide sections 26, 47, 48 and 49; no code or
// numbers taken; an NVForever adaptation: no relightable captures, the fallback relit in the
// composite itself (rain_wet.rs module notes)]:
// - the sky part of a reflected way: none below SKY_PART_FROM (the sine of its elevation), whole
//   from SKY_PART_TO; that part of the cube is drawn toward the weather's sky by how overcast it is;
// - the picture's far field: what the view shows along the reflected way, used where it lies at
//   least FAR_FROM (whole from FAR_TO) times the surface's own distance away (its parallax small);
//   used as the reflection itself only on smooth water (none from FAR_ROUGH_TO perceptual
//   roughness) and faded at the picture's edge over FAR_EDGE of it, as the trace is; its brightness
//   carried onto the cube and the sky colour up to FAR_OUTSIDE of the picture past its edge, the
//   gain held within GAIN_LEAST..GAIN_MOST;
// - shelter: a place the cover grid finds sheltered keeps SHELTER_SKY_KEEP of its sky reflection
//   at none open, the rest taken by its surroundings (the surface's own lit colour);
// - lamps (rain_light.rs table): at most LAMP_EVAL lights in range a pixel, as rough as
//   LAMP_ROUGH_LEAST at least, a channel at most LAMP_GLINT_MOST (scene units), on puddle pixels of
//   weight LAMP_POOL_FROM and film of weight LAMP_FILM_FROM; the way reflected rises at least
//   REFLECT_RISE_LEAST off the ground (rain_optics.wesl NVF_OPTICS_GRAZE).
const SKY_PART_FROM: f32 = -0.05;
const SKY_PART_TO: f32 = 0.25;
const FAR_FROM: f32 = 8.0;
const FAR_TO: f32 = 16.0;
const FAR_ROUGH_FROM: f32 = 0.15;
const FAR_ROUGH_TO: f32 = 0.35;
const FAR_EDGE: f32 = 0.06;
const FAR_OUTSIDE: f32 = 0.5;
const GAIN_LEAST: f32 = 0.25;
const GAIN_MOST: f32 = 4.0;
const SHELTER_SKY_KEEP: f32 = 0.35;
const LAMP_EVAL: i32 = 4;
const LAMP_ROUGH_LEAST: f32 = 0.18;
const LAMP_GLINT_MOST: f32 = 8.0;
const LAMP_POOL_FROM: f32 = 0.02;
const LAMP_FILM_FROM: f32 = 0.5;
const REFLECT_RISE_LEAST: f32 = 0.03;
const WET_PI: f32 = 3.14159265;
// Drops and beads (nvforever::rain_beads) [design; after Weick and Zhou, "Simulating Tropical
// Weather in Far Cry 6", GDC 2022, slides 48 to 50 / guide sections 15 to 17, no code or numbers
// taken; an NVForever adaptation, the module's notes; that a wet look must keep a porous road and
// a smooth or metal one apart: NVForever-rain-research.md, "Every wet wall turns glossy" and its
// §D]:
// - where: from BEAD_NEAR units of the camera fading to none at BEAD_FAR (25 to 30 m), on a wet
//   surface (a film of at least BEAD_WET_FROM: the weather's where the surface stands under open
//   sky, else the place's own, before the spots and the face's share; never the face's exposure to
//   the rain now, which only drives the running), on faces turned no further down than
//   BEAD_DOWN_TO (in full from BEAD_DOWN_FULL);
// - on what: a material known from the surface buffer or the cover grid's class, sealed by its
//   porosity (in full to BEAD_SEALED_FROM, none from BEAD_SEALED_TO: metal is 0); else a metal
//   body the cover grid saw from above (`wet_bead_body`: the four BEAD_SQUARE sub-squares nearest
//   the place pushed BEAD_INWARD into the body, any metal top that fits, a face turned up only on
//   a metal top in its own column; the ground about it, the lowest top of those and four
//   BEAD_RING off diagonally, excluded, and a metal top more than BEAD_BODY_TALL over it a roof);
// - resting drops in full on faces from BEAD_LEVEL_TO up (from BEAD_LEVEL_FROM), BEAD_SIDE_REST
//   of them on steep faces (there the film shown is a side's share, so they are fewer and
//   smaller, between the lanes); beads running below NVF_BEAD_TOP_UP (in full from BEAD_RUN_UP_FROM),
//   by the rain falling on the face, after it BEAD_AFTER of them while the film is above
//   BEAD_AFTER_FROM (so they thin out over about a minute of drying: rain_wet.rs FILM_DRY_SECS),
//   never more than the film allows (none to BEAD_RUN_FILM_FROM, all from BEAD_RUN_FILM_TO);
// - the look: water's Fresnel at the lens's normal (roughness BEAD_ROUGH), times the film's
//   sealed share, at most BEAD_SHEEN_MOST; what it reflects is the film's own reflection where its
//   way looks up (from BEAD_SKY_FROM, in full from BEAD_SKY_TO), the surface's own colour where it
//   looks down, up to 1 + BEAD_SPOT_GAIN of it towards the zenith (from BEAD_SPOT_FROM); what shows
//   through it is the surface BEAD_BODY_DARK darker; its own contrast [design; the first-person
//   gear showed the same need: a reflection alone shows nothing on a dark rusty body under
//   Physical lighting]: its rim (from rain_beads.wesl's RIM_FROM of its radius) goes to
//   BEAD_RIM_KEEP of the wet surface, and a cap BEAD_CAP_SIZE of its radius, BEAD_CAP_AT from its
//   middle towards where the half-way of the zenith and the eye leans in the face's plane (laid in
//   the lens's own place, not by the depth normal), goes towards the brighter of BEAD_CAP_GAIN
//   times the wet surface's luminance in the weather sky's tint and BEAD_CAP_SKY of the weather
//   sky, never above 1 + BEAD_SPOT_GAIN of the film's own reflection; on a lens under rain_beads'
//   SHARP_TO pixels, rim and cap towards their means over a lens, BEAD_RIM_MEAN and BEAD_CAP_MEAN;
//   a trail is BEAD_TRAIL_DARK darker and
//   BEAD_TRAIL_GLOSS glossier; the lamps' glints at the drop's normal where a drop covers
//   BEAD_LAMP_FROM of the pixel.
const BEAD_NEAR: f32 = 1750.0;
const BEAD_FAR: f32 = 2100.0;
const BEAD_WET_FROM: f32 = 0.05;
const BEAD_DOWN_TO: f32 = -0.2;
const BEAD_DOWN_FULL: f32 = 0.1;
const BEAD_SEALED_FROM: f32 = 0.3;
const BEAD_SEALED_TO: f32 = 0.55;
const BEAD_INWARD: f32 = 24.0;
const BEAD_COLUMN_DEEP: f32 = 140.0;
const BEAD_SQUARE: f32 = 32.0;
const BEAD_RING: f32 = 64.0;
const BEAD_TOP_TOL: f32 = 24.0;
const BEAD_GROUND_BELOW: f32 = 12.0;
const BEAD_GROUND_CLEAR: f32 = 8.0;
const BEAD_NO_GROUND: f32 = 1.0e30;
const BEAD_BODY_TALL: f32 = 240.0;
const BEAD_LEVEL_FROM: f32 = 0.65;
const BEAD_LEVEL_TO: f32 = 0.85;
const BEAD_SIDE_REST: f32 = 1.0;
const BEAD_RUN_UP_FROM: f32 = 0.65;
const BEAD_AFTER: f32 = 0.5;
const BEAD_AFTER_FROM: f32 = 0.6;
const BEAD_RUN_FILM_FROM: f32 = 0.25;
const BEAD_RUN_FILM_TO: f32 = 0.6;
const BEAD_ROUGH: f32 = 0.05;
const BEAD_SHEEN_MOST: f32 = 0.45;
const BEAD_SKY_FROM: f32 = -0.1;
const BEAD_SKY_TO: f32 = 0.4;
const BEAD_SPOT_FROM: f32 = 0.85;
const BEAD_SPOT_GAIN: f32 = 1.5;
const BEAD_BODY_DARK: f32 = 0.15;
const BEAD_RIM_KEEP: f32 = 0.5;
const BEAD_RIM_MEAN: f32 = 0.5;
const BEAD_CAP_AT: f32 = 0.4;
const BEAD_CAP_SIZE: f32 = 0.35;
const BEAD_CAP_MEAN: f32 = 0.07;
const BEAD_CAP_GAIN: f32 = 2.5;
const BEAD_CAP_SKY: f32 = 0.6;
const BEAD_TRAIL_DARK: f32 = 0.2;
const BEAD_TRAIL_GLOSS: f32 = 0.15;
const BEAD_LAMP_FROM: f32 = 0.5;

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

// Whether a pixel is owned by what wets itself, 1 or 0, from the copy's alpha `a` (the mark
// above; rain_wet.rs `twin::owned_share`): 0 for every other opaque surface (alpha 1) and for any
// alpha outside the band (a NaN fails both tests).
fn wet_owned(a: f32) -> f32 {
    return select(0.0, 1.0, a >= MARK_LOWEST && a <= MARK_HIGHEST);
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
// offset from the camera), the water's normal `np`, the ground's `n`, the trace alone (the view's
// cube left out: `wet_fallback` fills what it leaves): rgb linear, in the picture's units; a the
// confidence.
fn wet_trace(at: vec3<f32>, np: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    var bare = wet_puddle_view();
    bare.env.x = 0.0;
    return nvf_puddle_reflect(depth, scene, cube, cube_sampler, bare, at, np, n, NVF_PUDDLE_ROUGH);
}

// The way reflected off a surface of normal `np` (the ground's `ground`) for the unit `incident`
// way from the eye, never under the ground's plane nor along it (rain_optics.wesl
// `nvf_optics_ray`, the same arithmetic).
fn wet_reflect_way(incident: vec3<f32>, np: vec3<f32>, ground: vec3<f32>) -> vec3<f32> {
    var dir = reflect(incident, np);
    let rise = dot(dir, ground);
    if rise < REFLECT_RISE_LEAST {
        dir = normalize(dir + ground * (REFLECT_RISE_LEAST - rise));
    }
    return dir;
}

// The weather's sky as a wet surface reflects it (linear, the picture's units): the fog colour,
// darker in a storm (the colour the composite reflected before phase 4, the flash apart).
fn wet_sky() -> vec3<f32> {
    return wet.fog_colour.rgb * (1.0 - STORM_SKY * clamp(wet.wet.w, 0.0, 1.0));
}

// The picture's far field along `dir` (world, unit) for a surface `dist` from the camera, at
// perceptual roughness `rough`.
struct WetFar {
    // What the view shows that way (linear, the picture's units).
    colour: vec3<f32>,
    // Its weight as the reflection itself (far enough, inside the picture, smooth enough).
    direct: f32,
    // Its weight as the brightness the cube and the sky colour are matched to (far enough, within
    // FAR_OUTSIDE of the picture: past the edge the edge's own pixel).
    carry: f32,
    // 1 where it is the sky dome's.
    sky: f32,
}

// One depth read and one of the copy, where the way lies before the camera. The direction is
// projected as `wet_place` unprojects (its inverse): a point at infinity, so the camera's view
// along it is what a ray along it sees, up to the parallax FAR_FROM bounds.
fn wet_far(dir: vec3<f32>, dist: f32, rough: f32) -> WetFar {
    let nothing = WetFar(vec3<f32>(0.0), 0.0, 0.0, 0.0);
    let ahead = -dot(dir, wet.view_z.xyz);
    if ahead <= 0.05 {
        return nothing;
    }
    let at = vec2<f32>(dot(dir, wet.view_x.xyz), dot(dir, wet.view_y.xyz)) / ahead;
    let ndc = at * vec2<f32>(wet.view_x.w, wet.view_y.w) - wet.shift.xy;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    // How far inside the picture (its share; below 0 outside).
    let inside = min(min(uv.x, uv.y), min(1.0 - uv.x, 1.0 - uv.y));
    let reach = 1.0 - smoothstep(0.0, FAR_OUTSIDE, -inside);
    if reach <= 0.0 {
        return nothing;
    }
    let lo = vec2<i32>(wet.viewport.xy);
    let hi = min(lo + vec2<i32>(wet.viewport.zw), vec2<i32>(textureDimensions(depth))) - vec2<i32>(1);
    let q = clamp(vec2<i32>(floor(wet.viewport.xy + clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * wet.viewport.zw)), lo, max(hi, lo));
    let d = textureLoad(depth, q, 0);
    // The first-person shapes hide what lies that way.
    if d > FIRST_PERSON_FROM {
        return nothing;
    }
    // Its distance (nothing drawn: the sky's).
    let there = select(1.0e9, wet.view_z.w / max(d, 1.0e-9) * sqrt(1.0 + dot(at, at)), d > 0.0);
    let far = smoothstep(FAR_FROM * dist, FAR_TO * dist, there);
    if far <= 0.0 {
        return nothing;
    }
    let colour = min(max(textureLoad(scene, q, 0).rgb, vec3<f32>(0.0)), vec3<f32>(32.0));
    let sharp = 1.0 - smoothstep(FAR_ROUGH_FROM, FAR_ROUGH_TO, rough);
    let edge = smoothstep(0.0, FAR_EDGE, inside);
    return WetFar(colour, far * sharp * edge, far * reach, select(0.0, 1.0, there >= wet.origin.w));
}

// What a wet surface reflects where no trace stands (linear, the picture's units), along `dir`
// (world, unit) at perceptual roughness `rough`, `dist` from the camera, `open` its share of the
// sky (the cover grid's exposure as the composite has it, SHELTER_SKY_KEEP..1), `surround` its own
// lit colour. rain_wet.rs `reflect_twin::fallback` holds the same arithmetic.
struct WetEnv {
    colour: vec3<f32>,
    // x the far field's share as the reflection itself, y the cube's share of the rest, z the far
    // field's weight carried onto the rest, w the sky part of the way.
    shares: vec4<f32>,
}

fn wet_fallback(dir: vec3<f32>, rough: f32, dist: f32, open: f32, surround: vec3<f32>) -> WetEnv {
    let sky = wet_sky();
    let overcast = clamp(wet.weather.x, 0.0, 1.0);
    let sky_part = smoothstep(SKY_PART_FROM, SKY_PART_TO, dir.y);
    // The flash's light on what is reflected: the sky colour and the cube lack it (the picture
    // holds it as lit). Never kept: no history here.
    let flash = max(wet.flash.rgb, vec3<f32>(0.0)) * sky_part;
    // The cube at the roughness's mip (rougher: blurrier), its sky part drawn toward the
    // weather's sky by how overcast it is (guide section 48: the sky composed anew).
    let env_w = select(0.0, clamp(wet.env.z, 0.0, 1.0), wet.env.x > 0.0);
    var base = sky;
    if env_w > 0.0 {
        let cubed = nvf_puddle_env(cube, cube_sampler, wet_puddle_view(), dir, rough);
        base = mix(sky, mix(cubed, sky, overcast * sky_part), env_w);
    }
    base += flash;
    // The picture's far field: its sky dome (no clouds yet in the copy) drawn toward the weather's
    // sky as the cube's is; its brightness carried onto the rest (guide section 47: the complement
    // of the screen-space reflection relit), so a miss meets a hit without a seam.
    let far = wet_far(dir, dist, rough);
    let screen = select(far.colour, mix(far.colour, sky + flash, overcast), far.sky > 0.5);
    let gain = clamp(wet_luma(screen) / max(wet_luma(base), 1.0e-4), GAIN_LEAST, GAIN_MOST);
    let rest = base * mix(1.0, gain, far.carry);
    let env = mix(rest, screen, far.direct);
    return WetEnv(mix(surround, env, clamp(open, 0.0, 1.0)), vec4<f32>(far.direct, env_w, far.carry, sky_part));
}

// GGX's distribution times Smith-Schlick's visibility for the cosines `nh`, `nl`, `nv` and
// `a` (the perceptual roughness squared): the same with `nl` and `nv` swapped [documented: Walter
// et al. 2007, "Microfacet Models for Refraction through Rough Surfaces"; Karis 2013, "Real
// Shading in Unreal Engine 4", the k = a / 2 visibility].
fn wet_glint_brdf(nh: f32, nl: f32, nv: f32, a: f32) -> f32 {
    let a2 = max(a * a, 1.0e-6);
    let q = nh * nh * (a2 - 1.0) + 1.0;
    let k = 0.5 * a;
    return a2 / (WET_PI * q * q) / (4.0 * (nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
}

// The lamps' glints on water of normal `n` at `world`, seen along `to_eye` (unit), at perceptual
// roughness `rough` (at least LAMP_ROUGH_LEAST): the table's lights in range on the water's side,
// at most LAMP_EVAL of them in the table's order (its best first), each by the engine's falloff
// and its cone (rain_light.wesl, as the splashes take them), light on a white surface turned into
// a specular reflection (times pi); a channel at most LAMP_GLINT_MOST. Not weighed by the sky or
// by shelter: local light is its own (guide section 26). rain_wet.rs `reflect_twin::lamps`.
fn wet_lamps(world: vec3<f32>, n: vec3<f32>, to_eye: vec3<f32>, rough: f32) -> vec3<f32> {
    return wet_lamp_pair(world, n, rough, true, n, rough, false, to_eye).film;
}

// The glints of one traversal of the table for two surfaces at the same place: the film's (normal
// `n_film`, roughness `rough_film`) and the puddle's water's (`n_pool`, `rough_pool`), each only
// where asked (`want_film`, `want_pool`; neither: no read at all). A light counts towards
// LAMP_EVAL once, when in range on either side; each sum capped as `wet_lamps`'s. So a pixel
// reads the table once, at most 25 texels (rain_wet.rs `reflect_twin::lamp_pair`).
struct WetGlints {
    film: vec3<f32>,
    pool: vec3<f32>,
}

fn wet_lamp_pair(world: vec3<f32>, n_film: vec3<f32>, rough_film: f32, want_film: bool, n_pool: vec3<f32>, rough_pool: f32, want_pool: bool, to_eye: vec3<f32>) -> WetGlints {
    var g = WetGlints(vec3<f32>(0.0), vec3<f32>(0.0));
    if wet.weather.y < 0.5 || !(want_film || want_pool) {
        return g;
    }
    let head = textureLoad(light_table, vec2<i32>(0, 0), 0);
    let count = clamp(i32(head.x), 0, NVF_RAIN_LIGHT_MAX);
    let physical = head.y > 0.5;
    let r_film = max(rough_film, LAMP_ROUGH_LEAST);
    let a_film = r_film * r_film;
    let r_pool = max(rough_pool, LAMP_ROUGH_LEAST);
    let a_pool = r_pool * r_pool;
    let nv_film = max(dot(n_film, to_eye), 1.0e-3);
    let nv_pool = max(dot(n_pool, to_eye), 1.0e-3);
    var used = 0;
    for (var i = 0; i < count; i += 1) {
        if used >= LAMP_EVAL {
            break;
        }
        let place = textureLoad(light_table, vec2<i32>(1 + 3 * i, 0), 0);
        let offset = place.xyz - world;
        let d2 = dot(offset, offset);
        let r2 = place.w * place.w;
        if d2 >= r2 {
            continue;
        }
        let to_light = offset / sqrt(max(d2, 1.0e-4));
        let nl_film = select(0.0, dot(n_film, to_light), want_film);
        let nl_pool = select(0.0, dot(n_pool, to_light), want_pool);
        if nl_film <= 0.0 && nl_pool <= 0.0 {
            continue;
        }
        used += 1;
        let lamp = textureLoad(light_table, vec2<i32>(2 + 3 * i, 0), 0);
        let cone = textureLoad(light_table, vec2<i32>(3 + 3 * i, 0), 0);
        let s = clamp((dot(cone.xyz, -to_light) - cone.w) / max(lamp.w - cone.w, 1.0e-4), 0.0, 1.0);
        let light = max(lamp.rgb, vec3<f32>(0.0)) * (nvf_rain_light_falloff(d2, r2, physical) * s * s * WET_PI);
        let h = normalize(to_light + to_eye);
        if nl_film > 0.0 {
            g.film += light * (wet_glint_brdf(max(dot(n_film, h), 0.0), nl_film, nv_film, a_film) * nl_film);
        }
        if nl_pool > 0.0 {
            g.pool += light * (wet_glint_brdf(max(dot(n_pool, h), 0.0), nl_pool, nv_pool, a_pool) * nl_pool);
        }
    }
    g.film = min(g.film, vec3<f32>(LAMP_GLINT_MOST));
    g.pool = min(g.pool, vec3<f32>(LAMP_GLINT_MOST));
    return g;
}

// What a puddle's water reflects (linear, the picture's units): what the trace finds, by its
// confidence, over `wet_fallback` (the far field, the cube, the sky colour, the flash, the
// shelter). Traced only where `worth` (the puddle's weight times its reflect share) reaches
// NVF_PUDDLE_REFLECT_WORTH. rgb the reflection, a the trace's confidence. Mixed in linear light,
// before the caller turns it into the fog's blend space.
fn wet_water_reflection(at: vec3<f32>, np: vec3<f32>, n: vec3<f32>, worth: f32, dist: f32, open: f32, surround: vec3<f32>) -> vec4<f32> {
    let dir = wet_reflect_way(at / max(dist, 1.0e-3), np, n);
    let env = wet_fallback(dir, NVF_PUDDLE_ROUGH, dist, open, surround).colour;
    if worth < NVF_PUDDLE_REFLECT_WORTH {
        return vec4<f32>(env, 0.0);
    }
    let r = wet_trace(at, np, n);
    let a = clamp(r.a, 0.0, 1.0);
    return vec4<f32>(mix(env, r.rgb, a), a);
}

// The reflection view (as `wet_water_reflection` mixes them, the shelter left out): red the sky
// colour's share, green the trace's, yellow the picture's far field as the reflection itself, blue
// the cube's (magenta as far as the far field's brightness is carried onto it); a lamp's glint
// whitens it.
fn wet_reflect_view(at: vec3<f32>, np: vec3<f32>, n: vec3<f32>, worth: f32, dist: f32, glint: vec3<f32>) -> vec3<f32> {
    let dir = wet_reflect_way(at / max(dist, 1.0e-3), np, n);
    let env = wet_fallback(dir, NVF_PUDDLE_ROUGH, dist, 1.0, vec3<f32>(0.0));
    var traced = 0.0;
    if worth >= NVF_PUDDLE_REFLECT_WORTH {
        traced = clamp(wet_trace(at, np, n).a, 0.0, 1.0);
    }
    let rest = 1.0 - traced;
    let screen = env.shares.x * rest;
    let cubed = env.shares.y * (rest - screen);
    let sky = rest - screen - cubed;
    let v = vec3<f32>(sky + screen + 0.6 * env.shares.z * cubed, traced + screen, cubed);
    return mix(v, vec3<f32>(1.0), 0.7 * clamp(wet_luma(glint), 0.0, 1.0));
}

// How far the surface at `world` (unit normal `n`, material `kind`) holds water in drops 0..1
// (BEAD_* notes), x: a material known from the surface buffer or the cover grid's class by its
// porosity; where that falls short of whole (a guess, or the buffer's porous reading; never the
// class's own answer again), whether it is a metal body's (`wet_bead_body`: up to ten texel loads,
// only on that last path). y 1 where the answer stands under open sky (the grid's own top: its
// class, or a body it saw from above), so the weather's film wets it whatever the face's own
// exposure says. rain_wet.rs `bead_twin::surface`.
fn wet_bead_surface(kind: WetMaterial, world: vec3<f32>, n: vec3<f32>) -> vec2<f32> {
    var sealed = 0.0;
    if kind.known > 0.25 {
        sealed = 1.0 - smoothstep(BEAD_SEALED_FROM, BEAD_SEALED_TO, kind.porosity);
    }
    let class_said = abs(kind.known - 0.5) < 0.1;
    if sealed >= 1.0 || class_said {
        return vec2<f32>(sealed, select(0.0, 1.0, class_said));
    }
    let body = wet_bead_body(world, n);
    return vec2<f32>(max(sealed, body), body);
}

// 1 where the face at `world` (unit normal `n`) belongs to a metal body the cover grid saw from
// above, else 0 (rain_wet.rs `bead_twin::body`). The place is pushed BEAD_INWARD units into the
// body behind the face; of the four sub-squares nearest that place (the grid's 32-unit texels), any
// one whose top is metal and fits the face makes it the body's: a steep face from LAYER_NEAR over
// that top to BEAD_COLUMN_DEEP under it, a face turned up only within BEAD_TOP_TOL of it (the roof
// or the bonnet itself, not what lies under). So one sub-square whose ray found the ground through
// a gap, or a face whose depth normal pushed it into the next square, no longer cuts a hole. Not
// the ground beside or under it: the lowest top that is not metal among those four and four more
// BEAD_RING units off diagonally, and the lower floor the grid measured under the pixel's own
// column (`nvf_rain_receiver`, where the pixel lies under a measured underside), stand for the
// ground about the body; where that lies at least BEAD_GROUND_BELOW under the metal top, a face
// less than BEAD_GROUND_CLEAR over it is the ground, and a metal top more than BEAD_BODY_TALL over
// it is a roof (the walls and frames under a building's metal roof), not a body. A face turned up
// must lie within BEAD_TOP_TOL of a metal top in its own column, not only a neighbour's (the
// ground beside a car). Eight texel loads, one more for a face turned up, two for the column.
fn wet_bead_body(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let up_face = n.y >= CLASS_UP;
    if up_face {
        let own = nvf_rain_texel(cover, vec2<f32>(world.x, -world.z));
        if own.w < 0.5 || nvf_rain_mark(own).z < 2.5 || abs(world.y - own.x) > BEAD_TOP_TOL {
            return 0.0;
        }
    }
    let p = world.xz - n.xz * BEAD_INWARD;
    let toward = select(vec2<f32>(-BEAD_SQUARE), vec2<f32>(BEAD_SQUARE), fract(p / BEAD_SQUARE) >= vec2<f32>(0.5));
    var ground = BEAD_NO_GROUND;
    var metal_top = -BEAD_NO_GROUND;
    for (var i = 0; i < 8; i++) {
        let bit = vec2<f32>(f32(i & 1), f32((i >> 1u) & 1));
        var at = p + bit * toward;
        if i >= 4 {
            at = p + (bit * 2.0 - 1.0) * BEAD_RING;
        }
        let t = nvf_rain_texel(cover, vec2<f32>(at.x, -at.y));
        if t.w < 0.5 {
            continue;
        }
        let metal = nvf_rain_mark(t).z > 2.5;
        if !metal {
            ground = min(ground, t.x);
        }
        if i < 4 && metal {
            let dy = world.y - t.x;
            let fits = select(dy >= -BEAD_COLUMN_DEEP && dy <= LAYER_NEAR, abs(dy) <= BEAD_TOP_TOL, up_face);
            if fits {
                metal_top = max(metal_top, t.x);
            }
        }
    }
    if metal_top <= -BEAD_NO_GROUND {
        return 0.0;
    }
    let lower = nvf_rain_receiver(cover, world);
    if lower.z > 0.5 && lower.y < 2.5 {
        ground = min(ground, lower.x);
    }
    if ground < metal_top - BEAD_GROUND_BELOW && world.y < ground + BEAD_GROUND_CLEAR {
        return 0.0;
    }
    if metal_top - ground > BEAD_BODY_TALL {
        return 0.0;
    }
    return 1.0;
}

// The drops and beads at a pixel.
struct WetBeads {
    // The water's normal where a drop or a bead stands, else the face's.
    n: vec3<f32>,
    // 0..1: how much of the pixel a drop, a bead or a trail covers.
    cover: f32,
    // 0..1: how far the rim's darkening holds there (its mean on a lens under SHARP pixels; 0 on a
    // trail).
    rim: f32,
    // 0..1: how sharp a highlight it may carry.
    sharp: f32,
    // 0..1: how far the cap's light holds there (its mean on a small lens; 0 on a trail).
    cap: f32,
    // 1 where what covers the pixel is a bead's trail, else 0.
    trail: f32,
    // The test view: r the resting drops' cover, g the running beads', b the surface's share.
    view: vec3<f32>,
}

// The drops and beads on the face at `world` (unit normal `n`, `dist` from the camera seen at
// cosine `cos_v`, the way `to_eye`, material `kind`), its film `film_here` (the place's own) and
// `w_film` (as shown), its `exposure`, and `keep` (what the composite may change). Nothing far,
// dry, porous or facing down; no texture read but `wet_bead_surface`'s. Drops need the surface
// wet, not rain falling on it now: where the surface stands under open sky (`wet_bead_surface` y)
// the weather's film wets it whatever the face's exposure says (a car's lee side, or a face whose
// depth normal lifts its exposure test into the body's own column: the exposure follows the
// mesh's triangles there); the exposure only drives how many beads run.
fn wet_beads(world: vec3<f32>, n: vec3<f32>, dist: f32, cos_v: f32, to_eye: vec3<f32>, kind: WetMaterial, film_here: f32, w_film: f32, exposure: f32, keep: f32) -> WetBeads {
    var b = WetBeads(n, 0.0, 0.0, 0.0, 0.0, 0.0, vec3<f32>(0.0));
    let near = 1.0 - smoothstep(BEAD_NEAR, BEAD_FAR, dist);
    let film = clamp(wet.wet.x, 0.0, 1.0);
    if near <= 0.0 || keep <= 0.0 || max(film_here, film) < BEAD_WET_FROM || n.y <= BEAD_DOWN_TO {
        return b;
    }
    let footprint = nvf_puddle_footprint(dist, cos_v, wet.view_y.w, wet.viewport.w);
    if footprint >= NVF_BEAD_FOOTPRINT_MOST {
        return b;
    }
    let held = wet_bead_surface(kind, world, n);
    let surface = held.x;
    if surface <= 0.0 {
        return b;
    }
    let in_open = held.y > 0.5;
    let soaked = select(film_here, max(film_here, film), in_open);
    if soaked < BEAD_WET_FROM {
        return b;
    }
    let open = select(clamp(exposure, 0.0, 1.0), 1.0, in_open);
    let f = nvf_bead_frame(world, n);
    let facing = smoothstep(BEAD_DOWN_TO, BEAD_DOWN_FULL, n.y);
    let rest_w = mix(BEAD_SIDE_REST, 1.0, smoothstep(BEAD_LEVEL_FROM, BEAD_LEVEL_TO, n.y)) * facing;
    let run_w = (1.0 - smoothstep(BEAD_RUN_UP_FROM, NVF_BEAD_TOP_UP, n.y)) * facing * f.side;
    let rest = nvf_bead_resting(f.q, max(w_film, soaked * held.y), footprint, f.seed);
    var run = NvfBead(vec2<f32>(0.0), 0.0, 0.0, 0.0, 0.0, vec2<f32>(0.0));
    if run_w > 0.0 {
        // Running while rain falls on the face; after it, fewer while the film is still thick.
        let rain_on = clamp(wet.wet.z, 0.0, 1.0) * open;
        let after = BEAD_AFTER * smoothstep(BEAD_AFTER_FROM, 1.0, soaked);
        let running = min(max(rain_on, after), smoothstep(BEAD_RUN_FILM_FROM, BEAD_RUN_FILM_TO, soaked));
        run = nvf_bead_running(f.q, running, wet.air.z, footprint, f.seed + 2u);
    }
    let weight = surface * near * keep;
    let rc = rest.cover * rest_w;
    let uc = run.cover * run_w;
    let lean = rest.lean * rest_w + run.lean * run_w;
    let tilted = n + f.t1 * lean.x + f.t2 * lean.y;
    if dot(tilted, n) > 0.05 {
        b.n = normalize(tilted);
    }
    let resting = rc >= uc;
    b.cover = clamp(max(rc, uc) * weight, 0.0, 1.0);
    b.sharp = clamp(select(run.sharp, rest.sharp, resting), 0.0, 1.0);
    b.trail = select(run.trail, 0.0, resting);
    // The rim and the cap in the lens's own place, so a depth normal nudged across a triangle moves
    // neither: the cap BEAD_CAP_AT of the radius from the middle towards where the half-way of the
    // zenith and the eye leans in the face's plane (up on a steep face), BEAD_CAP_SIZE across; on a
    // lens under SHARP pixels, their means.
    let at = select(run.at, rest.at, resting);
    let half_way = normalize(vec3<f32>(0.0, 1.0, 0.0) + to_eye);
    let toward = vec2<f32>(dot(half_way, f.t1), dot(half_way, f.t2));
    let reach = length(toward);
    let dir = select(vec2<f32>(0.0), toward / max(reach, 1.0e-3), reach > 1.0e-3);
    let spot = 1.0 - smoothstep(0.5 * BEAD_CAP_SIZE, BEAD_CAP_SIZE, length(at - dir * BEAD_CAP_AT));
    let lensed = 1.0 - b.trail;
    b.rim = mix(BEAD_RIM_MEAN, clamp(select(run.rim, rest.rim, resting), 0.0, 1.0), b.sharp) * lensed;
    b.cap = mix(BEAD_CAP_MEAN, spot, b.sharp) * lensed;
    b.view = vec3<f32>(rc * weight, uc * weight, surface);
    return b;
}

// A drop's or a bead's look over `out_w`, the composite's result (in the fog's blend space), from
// the surface `under_w` (the same space, darkened as the film darkens it; linear `under`), its lit
// colour `surf` (linear) and the film's own reflection `film_env` (linear; BEAD_* notes):
// - through the lens the surface a little darker (a trail: BEAD_TRAIL_DARK darker);
// - reflected along the lens's normal: `film_env` where the way looks up, `surf` where it looks
//   down, up to 1 + BEAD_SPOT_GAIN of it towards the zenith; by water's Fresnel times the film's
//   sealed share for `porosity` (a trail BEAD_TRAIL_GLOSS more), at most BEAD_SHEEN_MOST;
// - its own contrast: the rim (`b.rim`) towards BEAD_RIM_KEEP of the wet surface, and the cap
//   (`b.cap`) towards the brighter of BEAD_CAP_GAIN times the wet surface's luminance in the
//   weather sky's tint and BEAD_CAP_SKY of the weather sky itself (so it shows on a near-black
//   surface), never above 1 + BEAD_SPOT_GAIN of `film_env`.
// Never brighter than (1 + BEAD_SPOT_GAIN) of the film's reflection or the surface, dark where
// they are. rain_wet.rs `bead_twin::look`.
fn wet_bead_look(out_w: vec3<f32>, under_w: vec3<f32>, under: vec3<f32>, surf: vec3<f32>, film_env: vec3<f32>, b: WetBeads, to_eye: vec3<f32>, porosity: f32) -> vec3<f32> {
    let way = reflect(-to_eye, b.n);
    let sky_side = smoothstep(BEAD_SKY_FROM, BEAD_SKY_TO, way.y);
    let spot = smoothstep(BEAD_SPOT_FROM, 1.0, way.y) * b.sharp;
    let env = max(film_env, vec3<f32>(0.0));
    let mirrored = mix(max(surf, vec3<f32>(0.0)), env, sky_side) * (1.0 + BEAD_SPOT_GAIN * spot);
    let gloss = wet_fresnel(dot(b.n, to_eye), BEAD_ROUGH) * mix(SEALED_SHEEN, 1.0, clamp(porosity, 0.0, 1.0)) + BEAD_TRAIL_GLOSS * b.trail;
    let share = min(gloss, BEAD_SHEEN_MOST);
    let through = under_w * wet_factor_in_space(1.0 - BEAD_BODY_DARK - BEAD_TRAIL_DARK * b.trail);
    var lens = mix(through, wet_to_space(mirrored), wet_weight_in_space(share));
    // The rim, darker than the wet surface around it.
    lens = mix(lens, under_w * wet_factor_in_space(BEAD_RIM_KEEP), clamp(b.rim, 0.0, 1.0));
    // The cap: the sky's light on the lens's upper side.
    let sky = max(wet_sky(), vec3<f32>(0.0));
    let tint = clamp(sky / max(wet_luma(sky), 1.0e-4), vec3<f32>(0.0), vec3<f32>(2.0));
    let lit = min(max(tint * (BEAD_CAP_GAIN * wet_luma(max(under, vec3<f32>(0.0)))), sky * BEAD_CAP_SKY), env * (1.0 + BEAD_SPOT_GAIN));
    lens = mix(lens, wet_to_space(lit), clamp(b.cap, 0.0, 1.0));
    return mix(out_w, lens, clamp(b.cover, 0.0, 1.0));
}

// The test views' colours (rain_wet.rs `NVF_RAIN_WET`), over a grey of the picture. `reflected`:
// the reflection view's colour, w 1 where a puddle stands. `beads`: the drops' view (`WetBeads`
// view: red the resting drops, green the running beads and their trails, blue where the surface
// holds drops, so a qualifying face shows blue before any drop forms).
fn wet_view(colour: vec3<f32>, kind: WetMaterial, keep: f32, film: vec3<f32>, water: vec3<f32>, reflected: vec4<f32>, beads: vec3<f32>) -> vec3<f32> {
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
    } else if wet.look.x < 4.5 {
        if reflected.w > 0.5 {
            v = reflected.rgb;
        }
    } else {
        v = vec3<f32>(beads.x, beads.y, 0.6 * beads.z);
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
    // What wets itself (vegetation, tracked actors: their marks in the copy's alpha): left alone,
    // before any cover path is walked; an edge pixel shared with the ground takes the ground's
    // share only.
    let shown = textureLoad(scene, pixel, 0);
    let owned = wet_owned(shown.a);
    if owned >= 1.0 && !viewing {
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
    // (Drops may still stand where the face's own film is thin: `wet_beads` takes the weather's
    // film on a surface under open sky.)
    if w_film < 1.0e-3 && puddle.y < 1.0e-3 && !viewing && (film < BEAD_WET_FROM || dist >= BEAD_FAR) {
        discard;
    }
    // The surface under the fog: the fog the world shaders drew is taken off and put back.
    let colour = shown.rgb;
    let fog_w = wet_to_space(wet.fog_colour.rgb);
    let surf_w = max((wet_to_space(colour) - fog_w * fog) / (1.0 - fog), vec3<f32>(0.0));
    let surf = wet_from_space(surf_w);
    let rel = wet_luma(surf) / max(wet_luma(wet.fog_colour.rgb), 1.0e-4);
    // Bright or glowing pixels left alone; the effect fades out into the fog; an owner's share of
    // the pixel is its own.
    let keep = (1.0 - smoothstep(BRIGHT_FROM, BRIGHT_TO, rel)) * (1.0 - smoothstep(FOG_FADE, FOG_MOST, fog)) * (1.0 - owned);
    if keep <= 0.0 && !viewing {
        discard;
    }
    let to_eye = -c.xyz / max(dist, 1.0e-3);
    let cos_v = dot(n, to_eye);
    let kind = wet_material(pixel, world, n, surf, rel, cos_v);
    // The puddle's weight on the picture.
    let pool = clamp(puddle.x * keep, 0.0, 1.0);
    // Drops and beads on a non-porous face near the camera (none under a whole pool, which
    // replaces the film's result).
    var beads = WetBeads(n, 0.0, 0.0, 0.0, 0.0, 0.0, vec3<f32>(0.0));
    if pool < 1.0 {
        beads = wet_beads(world, n, dist, cos_v, to_eye, kind, film_here, w_film, exposure, keep);
    }
    if viewing {
        // Film: r the film shown, g the map's share, b the weather-wide stores' share times their
        // exposure. Water: r the level, g the puddle, b the map's share. Reflection: where a
        // puddle stands, the shares of the sky colour, the trace, the far field and the cube, a
        // lamp's glint in white (`wet_reflect_view`).
        let film_view = vec3<f32>(w_film, mapped, (1.0 - mapped) * exposure);
        let water_view = vec3<f32>(water_here, puddle.x, pooled_share);
        var reflect_view = vec4<f32>(0.0);
        if wet.look.x > 3.5 && puddle.x > 0.0 {
            let np = wet_water_normal(world, dist, cos_v, wet_rain_here(world, exposure, mapped));
            let reflect_share = min(wet_fresnel(dot(np, to_eye), 0.0), PUDDLE_REFLECT_MOST);
            let glint = wet_lamps(world, np, to_eye, NVF_PUDDLE_ROUGH);
            reflect_view = vec4<f32>(wet_reflect_view(c.xyz, np, n, pool * reflect_share, dist, glint), 1.0);
        }
        return vec4<f32>(wet_view(colour, kind, keep, film_view, water_view, reflect_view, beads.view), 1.0);
    }
    // Absorbent darkening: the pores fill by the film (and soaked about a puddle), by the
    // material's porosity; less on already dark pixels.
    let soak = clamp(max(w_film, puddle.y * film_here), 0.0, 1.0) * keep;
    let dark_keep = mix(DARK_KEEP, 1.0, smoothstep(DARK_FROM, DARK_TO, rel));
    let k = wet_factor_in_space(1.0 - DARKEN * soak * kind.porosity * dark_keep);
    // The film on top: what it reflects (`wet_fallback`: the weather's sky, the cube at the
    // film's roughness, the picture's far field, a flash, less sky where sheltered; the lamps'
    // glints where the film is strong) by a Fresnel term of water, rougher on steep faces, sharper
    // on a smooth material; more on a sealed surface, less on metal; capped, so nothing becomes a
    // mirror. The darkening above is the diffuse part's alone: neither the weather's sky nor the
    // shelter touches it.
    let open = mix(SHELTER_SKY_KEEP, 1.0, clamp(exposure, 0.0, 1.0));
    var rough = mix(ROUGH_STEEP, ROUGH_FLAT, smoothstep(0.3, 0.9, n.y));
    if kind.rough >= 0.0 {
        rough = min(rough, max(kind.rough, FILM_SMOOTHEST));
    }
    let film_share = mix(SEALED_SHEEN, 1.0, kind.porosity) * mix(1.0, METAL_SHEEN, kind.metal);
    let sheen = min(wet_fresnel(cos_v, rough) * film_share, SHEEN_MOST) * w_film * keep;
    // A whole pool replaces the film's result (the final mix below): its reflection is not
    // evaluated there.
    let film_seen = sheen > 1.0e-4 && pool < 1.0;
    // A drop shows wherever it stands, also where the face's own film is thin (its exposure test
    // sheltered it): its lens takes the film's reflection all the same.
    let bead_seen = beads.cover > 0.0 && pool < 1.0;
    // The water's normal where a puddle stands, and the lamps of both in one traversal of the
    // table (`wet_lamp_pair`): the film's where it is strong, the puddle's from LAMP_POOL_FROM.
    var np = n;
    if pool > 0.0 {
        np = wet_water_normal(world, dist, cos_v, wet_rain_here(world, exposure, mapped));
    }
    // Where a drop covers half the pixel or more, the film's side of the traversal takes the drop's
    // normal and smoothness (its glint is the drop's), also on film weaker than LAMP_FILM_FROM.
    let bead_lamp = bead_seen && beads.cover >= BEAD_LAMP_FROM;
    let glints = wet_lamp_pair(world, select(n, beads.n, bead_lamp), select(rough, BEAD_ROUGH, bead_lamp), (film_seen && w_film * keep >= LAMP_FILM_FROM) || bead_lamp, np, NVF_PUDDLE_ROUGH, pool >= LAMP_POOL_FROM, to_eye);
    var film_env = vec3<f32>(0.0);
    if film_seen || bead_seen {
        film_env = wet_fallback(wet_reflect_way(-to_eye, n, n), rough, dist, open, surf).colour;
        film_env += glints.film;
    }
    var out_w = mix(surf_w * k, wet_to_space(film_env), wet_weight_in_space(sheen));
    // The drops and beads over the film's result: a lens of the film's own reflection.
    if bead_seen {
        out_w = wet_bead_look(out_w, surf_w * k, wet_from_space(surf_w * k), surf, film_env, beads, to_eye, kind.porosity);
    }
    if pool > 0.0 {
        let reflect_share = min(wet_fresnel(dot(np, to_eye), 0.0), PUDDLE_REFLECT_MOST);
        let floor_w = surf_w * wet_factor_in_space(PUDDLE_FLOOR);
        // Mixed in linear light, then into the fog's blend space; a lamp's glint where the trace
        // finds nothing (a lamp the trace hits shows as the picture has it).
        let mirror = wet_water_reflection(c.xyz, np, n, pool * reflect_share, dist, open, surf);
        let glint = glints.pool * (1.0 - mirror.a);
        let mirror_w = wet_to_space(mirror.rgb + glint);
        // The plain weight: still water is its reflection, not a veil over the ground.
        let pool_w = mix(floor_w, mirror_w, clamp(reflect_share, 0.0, 1.0));
        out_w = mix(out_w, pool_w, pool);
    }
    // The fog back over it.
    let result = wet_from_space(mix(out_w, fog_w, fog));
    return vec4<f32>(mix(colour, result, wet_share(pixel, c.w)), 1.0);
}
