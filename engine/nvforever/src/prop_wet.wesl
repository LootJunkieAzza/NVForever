// Static props wet by the rain in their own material (prop_wet.rs; docs/design/weather-wind.md
// §4 "Props in their material"): every placed static's, furniture's, container's, door's and
// clutter's lit, opaque or alpha-tested shape within about 60 m that prop_wet.rs tagged. Imported by
// nvf_assets nif_material.wesl under NVF_PROP_WET (nif_material.rs `prop_wet_applies`; never in a
// first-person pipeline) and applied there to the colour, roughness and normal the lighting takes,
// after the dry values (legacy or authored) are final, as the gear's and the actors' wetness are.
//
// What the talk describes and what is ours:
// - One wetness signal times a per-object shelter factor [documented: Weick and Zhou, "Simulating
//   Tropical Weather in Far Cry 6", GDC 2022, slide 33 / guide section 07: "wetnessShadowFactor x
//   global WetnessFactor"; slide 28 / guide 05: one shared final wetness signal]. Here the shared
//   signal is the weather-wide film the wet ground's composite uses (rain_wet.rs `RainWetness`),
//   and the shelter factor is read per pixel from the weather's cover grid at the mesh's own
//   place, lifted off the face along its real normal (`nvf_prop_open`; mesh view binding 63,
//   bevy_pbr `NvfRainCoverView`), as the talk's static path reads its rain-shadow map per pixel
//   [design; after Weick and Zhou, slide 40 / guide section 11; no code or numbers taken]. The
//   prop's exposure in its mesh tag (sampled on the CPU over its top, prop_wet.rs) is the early-out
//   (0: no lookup) and the answer where the grid knows nothing.
// - Porosity decides the response: porous surfaces darken, sealed ones keep their colour and turn
//   glossy, metal never darkens [documented: slides 36 and 40 / guide 08 and 11]. Porosity comes
//   from the dry roughness [documented: slide 37 / guide 09, porosity from the existing smoothness;
//   the curve here is the wet composite's own, rain_wet.wesl SEALED_ROUGH .. SEALED_POROSITY,
//   mirrored, so a wall beside the ground reads the same].
// - The darkening's size is the composite's DARKEN, not the talk's 0.25 floor [design: a prop beside
//   wet ground must darken as the ground does; the form albedo x (1 - k w p) with metal exempt is
//   slide 40's / guide "Material arithmetic"].
// - The wet smoothness is slide 40's illustrated formula [documented: guide "Material arithmetic":
//   base lerp(0.90, 0.60, p), adjust lerp(-0.60, 0.40, sqrt(smoothness)), clamped between the dry
//   smoothness and 0.90, mixed in by the wetness]; smoothness taken as 1 - perceptual roughness
//   [hypothesis: the talk's smoothness convention is not shown].
// - Drops on faces turned up and beads running down steep faces along the model's own axes, the run
//   reversed when the object is upside down, drops on their own clocks [documented: slides 48-50 /
//   guide 15, 16, 17, for weapons and vehicles]. The talk gives props the static path only (film,
//   no drops: guide 15 "rather than simply assigning animated maps to every world prop"); drops on
//   sealed props and fewer, slower ones on middling props are an NVForever adaptation [design],
//   none on porous ones (water soaks in, slide 36 / guide 08).
// - Resting drops live (`nvf_prop_drop_layer`): two layers on one cell grid, the second half a life
//   behind the first, so one layer's drops come while the other's go; each drop appears small,
//   grows, sits, then fades or slides off downhill, and comes back elsewhere in its cell at its next
//   life [design; the two out-of-phase layers after Weick and Zhou, slides 48-50 / guide section 16;
//   no code or numbers taken]. Their sizes are world sizes (drops 0.4 to 1.4 units across, beads
//   about 0.7 to 1.2 wide in lanes about 3 apart, trails about 9), whatever the instance's or the
//   NIF node's scale: the model frame (gear_wet.wesl `nvf_gear_model_frame`) is in world units.
//
// One binding: the cover grid (group 0, binding 63; zeros, read as nothing known, until shared).
// Lengths are world units (70 to a metre).

import nvforever::gear_wet::{nvf_gear_hash, nvf_gear_runs, nvf_gear_model_frame, NvfGearPlace, NvfGearUv};
import nvforever::rain_cover::{nvf_rain_shelter_level_coarse, NVF_RAIN_SLANT_SIDE, NVF_RAIN_SLANT_ROW, NVF_RAIN_STALE};

// The weather's cover grid (rain_cover_gpu.rs `CoverGpu`, bevy_pbr mesh_view_bindings.rs
// `NvfRainCoverView`): in every mesh view layout; this module is imported only outside the prepass.
@group(0) @binding(63) var nvf_rain_cover: texture_2d<f32>;

// prop_wet.rs TAG_BASE and the tag's fields: bits 0-3 the exposure 0..15, bit 4 the cover's metal
// class at the prop's top, bit 5 the test view, bits 6-7 the shape's class (prop_wet.rs `Class`).
const NVF_PROP_TAG_BASE: u32 = 0x50570000u;
const NVF_PROP_EXPOSURE_MASK: u32 = 15u;
const NVF_PROP_METAL_BIT: u32 = 16u;
const NVF_PROP_VIEW_BIT: u32 = 32u;
const NVF_PROP_CLASS_SHIFT: u32 = 6u;
// Bit 8: a wide shape (prop_wet.rs WIDE_BIT, WIDE_FROM); a face of it turned up more than
// GROUND_UP (its normal's world y) is left to the composite.
const NVF_PROP_WIDE_BIT: u32 = 256u;
const NVF_PROP_GROUND_UP: f32 = 0.7;
const NVF_PROP_SEALED: u32 = 1u;
const NVF_PROP_MIDDLING: u32 = 2u;
const NVF_PROP_POROUS: u32 = 3u;
// A tagged shape owns its pixel only nearer than this (world units, 60 m; prop_wet.rs TAG_RANGE),
// so a shape still tagged in the CPU's hysteresis band is the composite's [design].
const NVF_PROP_OWN_FAR: f32 = 4200.0;
// The wet composite's porosity and film (rain_wet.wesl SEALED_ROUGH, POROUS_ROUGH, SEALED_POROSITY,
// DARKEN, SIDE_WET, WIND_SIDE; prop_wet.rs tests compare the texts) [design, as there].
const NVF_PROP_SEALED_ROUGH: f32 = 0.25;
const NVF_PROP_POROUS_ROUGH: f32 = 0.7;
const NVF_PROP_SEALED_POROSITY: f32 = 0.15;
const NVF_PROP_DARKEN: f32 = 0.4;
const NVF_PROP_SIDE_WET: f32 = 0.35;
const NVF_PROP_WIND_SIDE: f32 = 0.5;
// Slide 40's wet smoothness [documented: guide "Material arithmetic"].
const NVF_PROP_WET_SMOOTH_SEALED: f32 = 0.9;
const NVF_PROP_WET_SMOOTH_POROUS: f32 = 0.6;
const NVF_PROP_SMOOTH_ADJUST_LOW: f32 = -0.6;
const NVF_PROP_SMOOTH_ADJUST_HIGH: f32 = 0.4;
const NVF_PROP_WET_SMOOTH_MOST: f32 = 0.9;
// Where the cover's ray class at the prop's top says metal, the texel's porosity is cut to this
// share [design: the collision class refines an ambiguous material, never gates the wetting].
const NVF_PROP_METAL_HINT_KEEP: f32 = 0.5;
// The share of the view's cube a sealed face's whole film lets in (reflections on), as the gear
// lets it in where water stands [design].
const NVF_PROP_CUBE_FILM: f32 = 0.6;
// Drops and beads by the texel's porosity: whole up to BEADS_SEALED, none from BEADS_POROUS
// [design].
const NVF_PROP_BEADS_SEALED: f32 = 0.3;
const NVF_PROP_BEADS_POROUS: f32 = 0.75;
// Resting drops, world sizes whatever the instance's scale [design, from the owner's play test: a
// raindrop on a car's bonnet is some 0.5 to 2 cm across]: one drop at most a DROP_CELL-unit cell, its
// radius DROP_SMALL to DROP_LARGE units (0.4 to 1.4 across), DROP_SHARE of the cells used, appearing
// at DROP_BUD of its size and grown whole by DROP_GROW of its life, fading from DROP_FADE; DROP_SLIDE
// of them slide off downhill from SLIDE_FROM of their life on a face steeper than SLIDE_STEEP,
// stretched SLIDE_STRETCH along the fall. Lives: DROP_TURNS to DROP_TURNS + DROP_TURNS_SPAN - 1
// whole turns a DROP_WRAP of the clock (prop_wet.rs CLOCK_WRAP): 2.6 to 6.4 seconds at full rain's
// clock rate of 1 a second (halved from 4 to 12 after a play test: the drops stood too long),
// longer as the rain eases, slow once it has stopped.
const NVF_PROP_DROP_CELL: f32 = 2.4;
const NVF_PROP_DROP_SMALL: f32 = 0.2;
const NVF_PROP_DROP_LARGE: f32 = 0.7;
const NVF_PROP_DROP_SHARE: f32 = 0.7;
const NVF_PROP_DROP_BUD: f32 = 0.3;
const NVF_PROP_DROP_GROW: f32 = 0.25;
const NVF_PROP_DROP_FADE: f32 = 0.7;
const NVF_PROP_DROP_SLIDE: f32 = 0.35;
const NVF_PROP_SLIDE_FROM: f32 = 0.55;
const NVF_PROP_SLIDE_STEEP: f32 = 0.3;
const NVF_PROP_SLIDE_STRETCH: f32 = 0.6;
const NVF_PROP_DROP_TILT: f32 = 0.7;
const NVF_PROP_DROP_SEED: u32 = 21u;
const NVF_PROP_DROP_WRAP: f32 = 256.0;
const NVF_PROP_DROP_TURNS: u32 = 40u;
const NVF_PROP_DROP_TURNS_SPAN: u32 = 60u;
// The gear's runs scaled RUN_SCALE times (beads about 0.7 to 1.2 units wide, lanes about 3 apart,
// trails about 9) [design]. Middling shapes: MIDDLING_COUNT of the drops' amount (fewer drops, runs
// only in heavy water), runs at MIDDLING_PACE of the speed (a whole number of turns a wrap still);
// the same sizes as on a sealed shape.
const NVF_PROP_RUN_SCALE: f32 = 2.5;
const NVF_PROP_MIDDLING_COUNT: f32 = 0.6;
const NVF_PROP_MIDDLING_PACE: f32 = 0.5;
// Drops and beads are close-range detail: whole to NEAR, gone from FAR (6 to 8 m) [design]; under
// a pixel they fade by their radius in pixels, PX_FROM to PX_TO. Beyond, the film's gloss alone.
const NVF_PROP_NEAR: f32 = 420.0;
const NVF_PROP_FAR: f32 = 560.0;
const NVF_PROP_PX_FROM: f32 = 0.5;
const NVF_PROP_PX_TO: f32 = 1.5;
// Shelter per pixel (`nvf_prop_open`): the grid is asked LIFT units off the face along its normal,
// SIDE_LIFT more across for a steep face (out from under the shape's own top, a texel being 32
// units) and UP_LIFT up, the composite's lifts (rain_wet.wesl COVER_LIFT_*) [design]; the mean of
// four asks TAP units apart, so the answer softens over one texel. A face turned down (UNDER_FROM
// to UNDER_TO) is not asked: it takes UNDER_SHARE of the shape's exposure as film, and no drops.
const NVF_PROP_LIFT: f32 = 16.0;
const NVF_PROP_SIDE_LIFT: f32 = 24.0;
const NVF_PROP_UP_LIFT: f32 = 12.0;
const NVF_PROP_TAP: f32 = 16.0;
// Fewer asks far off [design; a Tracy A/B of a storm at 1440p put about 1.3 ms of the opaque pass
// on Advanced weather, most of it these walks]: from TWO_TAPS_FROM units (20 m) two asks on a
// diagonal, from ONE_TAP_FROM (40 m) one at the middle; a texel's softening there is a few pixels.
const NVF_PROP_TWO_TAPS_FROM: f32 = 1400.0;
const NVF_PROP_ONE_TAP_FROM: f32 = 2800.0;
const NVF_PROP_UNDER_FROM: f32 = -0.1;
const NVF_PROP_UNDER_TO: f32 = -0.35;
const NVF_PROP_UNDER_SHARE: f32 = 0.15;
// Standing water: the gear's (gear_wet.wesl DROP_ROUGH, STRONG_*, RIM_DARK, CAP_*; prop_wet.rs
// tests compare them) [design, as there].
const NVF_PROP_DROP_ROUGH: f32 = 0.08;
const NVF_PROP_STRONG_FROM: f32 = 0.08;
const NVF_PROP_STRONG_TO: f32 = 0.3;
const NVF_PROP_STRONG_KEEP: f32 = 0.75;
const NVF_PROP_RIM_DARK: f32 = 0.45;
const NVF_PROP_CAP_GREY: f32 = 0.16;
const NVF_PROP_CAP_SHARE: f32 = 0.6;
// Glowing texels stay dry, fading in from GLOW_FROM (the brightest emitted channel) [design].
const NVF_PROP_GLOW_FROM: f32 = 0.02;
const NVF_PROP_GLOW_TO: f32 = 0.15;
// The test view's darkest shade (a shape with no exposure) [design].
const NVF_PROP_VIEW_DARK: f32 = 0.25;

// Where the fragment is: its place, its face's normal (world), the mesh's transforms, the world
// units a view pixel covers there and its distance from the camera.
struct NvfPropPlace {
    world: vec3<f32>,
    normal: vec3<f32>,
    world_from_local: mat4x4<f32>,
    local_from_world: mat4x4<f32>,
    footprint: f32,
    dist: f32,
}

// What the lighting takes: base colour (linear), perceptual roughness, metallic, the normal, the
// emitted light (read only) and the dry F0's strongest channel (read only); `water` handed back:
// the share of the view's cube to let in (standing water, or a sealed face's film).
struct NvfPropLit {
    base: vec3<f32>,
    rough: f32,
    metallic: f32,
    n: vec3<f32>,
    glow: vec3<f32>,
    f0: f32,
    water: f32,
}

// Whether a mesh tag is a prop's (not the gear's 0x4757, not an actor's 0x4157, not 0).
fn nvf_prop_tagged(tag: u32) -> bool {
    return (tag & 0xffff0000u) == NVF_PROP_TAG_BASE;
}

// The prop's exposure to the rain, 0..1.
fn nvf_prop_exposure(tag: u32) -> f32 {
    return f32(tag & NVF_PROP_EXPOSURE_MASK) / 15.0;
}

// The shape's class (an unset class counts as middling).
fn nvf_prop_class(tag: u32) -> u32 {
    let c = (tag >> NVF_PROP_CLASS_SHIFT) & 3u;
    return select(NVF_PROP_MIDDLING, c, c != 0u);
}

// Whether a tagged shape's pixel with world normal `n` is the material's: every face of a shape,
// but a wide shape's faces turned up (from GROUND_UP) stay the composite's, which lays puddles,
// ripples and runoff on ground (a road piece, a courtyard, a porch's floor) [design].
fn nvf_prop_owns(tag: u32, n: vec3<f32>) -> bool {
    let ground = (tag & NVF_PROP_WIDE_BIT) != 0u && n.y > NVF_PROP_GROUND_UP * length(n);
    return nvf_prop_tagged(tag) && !ground;
}

// Whether the test view is on for this tagged shape.
fn nvf_prop_viewing(tag: u32) -> bool {
    return nvf_prop_tagged(tag) && (tag & NVF_PROP_VIEW_BIT) != 0u;
}

// The texel's porosity 0..1 from its dry roughness and metallic (the composite's rule).
fn nvf_prop_porosity(rough: f32, metallic: f32, metal_hint: bool) -> f32 {
    let p = mix(NVF_PROP_SEALED_POROSITY, 1.0, smoothstep(NVF_PROP_SEALED_ROUGH, NVF_PROP_POROUS_ROUGH, rough)) * (1.0 - clamp(metallic, 0.0, 1.0));
    return select(p, p * NVF_PROP_METAL_HINT_KEEP, metal_hint);
}

// A face's share of the film by its slope and the wind (rain_wet.wesl `wet_face`, with the wind's
// direction and strength from the frame's globals standing in for the rain's slant): level faces
// whole, steep ones SIDE_WET and more into the wind, faces turned down none.
fn nvf_prop_face(n: vec3<f32>, wind: vec4<f32>) -> f32 {
    let up = n.y;
    let dir = wind.xz;
    let lean = length(dir);
    var into_wind = 0.0;
    if lean > 1.0e-4 {
        into_wind = max(dot(n.xz, -dir / lean), 0.0) * clamp(wind.w, 0.0, 1.0);
    }
    let side = min(NVF_PROP_SIDE_WET + NVF_PROP_WIND_SIDE * into_wind, 1.0);
    return mix(side, 1.0, smoothstep(0.0, 0.8, up)) * smoothstep(-0.5, -0.1, up);
}

// Slide 40's wet roughness: `rough` (perceptual) with porosity `p` under the film `w`; never
// rougher than dry.
fn nvf_prop_wet_rough(rough: f32, p: f32, w: f32) -> f32 {
    let s = 1.0 - clamp(rough, 0.0, 1.0);
    let base_s = mix(NVF_PROP_WET_SMOOTH_SEALED, NVF_PROP_WET_SMOOTH_POROUS, clamp(p, 0.0, 1.0));
    let adjust = mix(NVF_PROP_SMOOTH_ADJUST_LOW, NVF_PROP_SMOOTH_ADJUST_HIGH, sqrt(s));
    let wet_s = max(min(clamp(base_s + adjust, 0.0, 1.0), NVF_PROP_WET_SMOOTH_MOST), s);
    return 1.0 - mix(s, wet_s, clamp(w, 0.0, 1.0));
}

// The rain's slant the cover's wind-aligned layer was cast along (Bevy x, z per unit of fall),
// straight down while the layer idles or nothing is shared.
fn nvf_prop_slant() -> vec2<f32> {
    let head = textureLoad(nvf_rain_cover, vec2<i32>(NVF_RAIN_SLANT_SIDE, NVF_RAIN_SLANT_ROW), 0);
    return select(vec2<f32>(0.0), head.xy, head.w > 0.5);
}

// The share of the rain that reaches the face at `world` with normal `n` (unit), 0..1: the cover
// grid asked per pixel off the face (module notes), level-aware (under a deck, inside a bus stop),
// soft over a texel; where the grid knows nothing, `shape` (the tag's exposure, which counts the
// unknown as the composite does). `dist` the fragment's distance from the camera: four asks near,
// two from TWO_TAPS_FROM, one from ONE_TAP_FROM.
fn nvf_prop_open(world: vec3<f32>, n: vec3<f32>, shape: f32, dist: f32) -> f32 {
    let across = vec3<f32>(n.x, 0.0, n.z);
    let at = world + n * NVF_PROP_LIFT + across * NVF_PROP_SIDE_LIFT + vec3<f32>(0.0, NVF_PROP_UP_LIFT, 0.0);
    let slant = nvf_prop_slant();
    let t = NVF_PROP_TAP * 0.5;
    var mean = vec2<f32>(0.0);
    if dist >= NVF_PROP_ONE_TAP_FROM {
        mean = nvf_rain_shelter_level_coarse(nvf_rain_cover, at, slant);
    } else {
        let a = nvf_rain_shelter_level_coarse(nvf_rain_cover, at + vec3<f32>(-t, 0.0, -t), slant);
        let d = nvf_rain_shelter_level_coarse(nvf_rain_cover, at + vec3<f32>(t, 0.0, t), slant);
        if dist >= NVF_PROP_TWO_TAPS_FROM {
            mean = 0.5 * (a + d);
        } else {
            let b = nvf_rain_shelter_level_coarse(nvf_rain_cover, at + vec3<f32>(t, 0.0, -t), slant);
            let c = nvf_rain_shelter_level_coarse(nvf_rain_cover, at + vec3<f32>(-t, 0.0, t), slant);
            mean = 0.25 * (a + b + c + d);
        }
    }
    return clamp(mix(shape, mean.x, smoothstep(0.0, NVF_RAIN_STALE, mean.y)), 0.0, 1.0);
}

// The life of a drop cell's drop in layer `layer` (0 or 1) at `clock`, for `turns` whole turns a
// DROP_WRAP and the cell's own phase `phase`: x 0..1 through its life, y which life (counted modulo
// `turns`, so the count holds across the clock's wrap). The second layer runs half a life behind.
fn nvf_prop_drop_life(clock: f32, turns: f32, phase: f32, layer: u32) -> vec2<f32> {
    let t = clock * turns / NVF_PROP_DROP_WRAP + phase + 0.5 * f32(layer);
    return vec2<f32>(fract(t), f32(u32(floor(t)) % u32(turns)));
}

// One layer of resting drops at `q` (world units on the face's plane), `down` the world's fall in
// q's axes (its length the face's steepness): xy the normal's lean in q's axes, z the water, w how
// far out from the drop's middle (0 middle, 1 rim and beyond). Each cell may hold one drop a life:
// it appears small, grows, sits, then fades or slides off downhill; its next life is elsewhere in
// the cell, of another size.
fn nvf_prop_drop_layer(q: vec2<f32>, down: vec2<f32>, layer: u32, amount: f32, clock: f32, footprint: f32) -> vec4<f32> {
    let g = q / NVF_PROP_DROP_CELL;
    let c = vec2<i32>(floor(g));
    let f = (g - floor(g)) * NVF_PROP_DROP_CELL;
    let h = nvf_gear_hash(c, NVF_PROP_DROP_SEED);
    let turns = f32(NVF_PROP_DROP_TURNS + u32(h.w * f32(NVF_PROP_DROP_TURNS_SPAN)));
    let life = nvf_prop_drop_life(clock, turns, h.x, layer);
    let p = nvf_gear_hash(c, NVF_PROP_DROP_SEED + 1u + layer + 2u * u32(life.y));
    let radius = mix(NVF_PROP_DROP_SMALL, NVF_PROP_DROP_LARGE, p.x);
    let r = radius * mix(NVF_PROP_DROP_BUD, 1.0, smoothstep(0.0, NVF_PROP_DROP_GROW, life.x));
    let room = NVF_PROP_DROP_CELL - 2.0 * radius;
    let steep = length(down);
    let fall = select(vec2<f32>(0.0), down / max(steep, 1.0e-4), steep > 1.0e-4);
    let slides = fract(p.y * 61.0) < NVF_PROP_DROP_SLIDE && steep > NVF_PROP_SLIDE_STEEP;
    let slide = select(0.0, smoothstep(NVF_PROP_SLIDE_FROM, 1.0, life.x), slides);
    let centre = clamp(vec2<f32>(radius) + room * p.yz + fall * (slide * room), vec2<f32>(radius), vec2<f32>(NVF_PROP_DROP_CELL - radius));
    var d = (f - centre) / r;
    // Stretched along the fall while it slides.
    d = d - fall * (dot(d, fall) * (1.0 - 1.0 / (1.0 + NVF_PROP_SLIDE_STRETCH * slide)));
    let r2 = dot(d, d);
    let shown = smoothstep(0.0, 0.02, life.x) * (1.0 - smoothstep(NVF_PROP_DROP_FADE, 1.0, life.x));
    let here = select(0.0, smoothstep(p.w * 0.9, p.w * 0.9 + 0.1, amount), h.y < NVF_PROP_DROP_SHARE);
    let fade = smoothstep(NVF_PROP_PX_FROM, NVF_PROP_PX_TO, r / max(footprint, 1.0e-6));
    let out_r = sqrt(min(r2, 1.0));
    let edge = 1.0 - smoothstep(0.75, 1.0, out_r);
    let w = select(0.0, shown * here * fade * edge, r2 < 1.0);
    return vec4<f32>(d * (NVF_PROP_DROP_TILT * w), w, out_r);
}

// A prop's wetness on what the lighting takes. `amounts`: x the weather's film, y the drops, z the
// drops' and runs' clock (globals.wesl `nvf_actor_info` y, z, w; prop_wet.rs). `wind`: globals.wesl
// `nvf_wind`. The film darkens by porosity and glosses by slide 40's rule on every tagged shape;
// on sealed and middling shapes near the camera, drops on faces turned up and beads running down
// steep ones, laid on the model's own axes (they stay on a moved object), with a darker rim and a
// lit cap. Glowing texels keep their look. No derivatives.
fn nvf_prop_apply(tag: u32, amounts: vec3<f32>, wind: vec4<f32>, lit: NvfPropLit, place: NvfPropPlace) -> NvfPropLit {
    var wet = lit;
    wet.water = 0.0;
    let metal_hint = (tag & NVF_PROP_METAL_BIT) != 0u;
    let p = nvf_prop_porosity(lit.rough, lit.metallic, metal_hint);
    let shape_kind = nvf_prop_class(tag);
    let exposure = nvf_prop_exposure(tag);
    if (tag & NVF_PROP_VIEW_BIT) != 0u {
        // Blue sealed, green middling, orange porous; brighter the more open to the rain; matte.
        var tint = vec3<f32>(0.1, 0.8, 0.2);
        if shape_kind == NVF_PROP_SEALED {
            tint = vec3<f32>(0.1, 0.4, 1.0);
        } else if shape_kind == NVF_PROP_POROUS {
            tint = vec3<f32>(1.0, 0.55, 0.1);
        }
        wet.base = tint * (NVF_PROP_VIEW_DARK + (1.0 - NVF_PROP_VIEW_DARK) * exposure);
        wet.rough = 1.0;
        return wet;
    }
    let n_len = length(place.normal);
    if !(n_len > 1.0e-6) {
        return wet;
    }
    let normal = place.normal / n_len;
    // A shape the CPU found wholly sheltered: dry, no lookup.
    if !(exposure > 0.0) {
        return wet;
    }
    let glow = max(max(lit.glow.r, lit.glow.g), lit.glow.b);
    let keep = 1.0 - smoothstep(NVF_PROP_GLOW_FROM, NVF_PROP_GLOW_TO, glow);
    // A face turned down: a small share of the shape's film, no lookup, no drops; any other face
    // is asked of the cover per pixel.
    let under = 1.0 - smoothstep(NVF_PROP_UNDER_TO, NVF_PROP_UNDER_FROM, normal.y);
    var open = exposure;
    if under < 1.0 {
        open = mix(nvf_prop_open(place.world, normal, exposure, place.dist), open, under);
    }
    // The film: the shared signal times the face's own exposure, by its slope (a face turned down
    // keeps its small share).
    let film = clamp(amounts.x, 0.0, 1.0) * open * keep;
    let w = clamp(film * max(nvf_prop_face(normal, wind), NVF_PROP_UNDER_SHARE * under), 0.0, 1.0);
    wet.base = lit.base * (1.0 - NVF_PROP_DARKEN * w * p);
    wet.rough = nvf_prop_wet_rough(lit.rough, p, w);
    let cube_film = w * (1.0 - p) * NVF_PROP_CUBE_FILM;
    wet.water = cube_film;
    // Drops and beads: none on porous shapes, far off, on faces turned down, or with no drops.
    let drops = clamp(amounts.y, 0.0, 1.0) * open * keep * (1.0 - under);
    let near = 1.0 - smoothstep(NVF_PROP_NEAR, NVF_PROP_FAR, place.dist);
    if shape_kind == NVF_PROP_POROUS || !(drops > 0.0) || near <= 0.0 {
        return wet;
    }
    let bead_share = (1.0 - smoothstep(NVF_PROP_BEADS_SEALED, NVF_PROP_BEADS_POROUS, p)) * near;
    if bead_share <= 0.0 {
        return wet;
    }
    let gear_place = NvfGearPlace(place.world, normal, place.world_from_local, place.local_from_world, NvfGearUv(vec2<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0)), place.footprint);
    let frame = nvf_gear_model_frame(gear_place);
    if frame.ok <= 0.0 {
        return wet;
    }
    let middling = shape_kind == NVF_PROP_MIDDLING;
    let amount = drops * select(1.0, NVF_PROP_MIDDLING_COUNT, middling);
    let run_clock = amounts.z * select(1.0, NVF_PROP_MIDDLING_PACE, middling);
    // Drops sit on faces turned up, a few on the sides; beads run down steep faces. Both drop
    // layers on one grid, half a life apart; world sizes (the frame is in world units).
    let up = normal.y;
    let top = smoothstep(0.2, 0.7, up);
    let side = 1.0 - smoothstep(0.55, 0.9, abs(up));
    let sit = max(top, 0.2 * side);
    let fall = vec2<f32>(-frame.t1.y, -frame.t2.y);
    let a = nvf_prop_drop_layer(frame.q, fall, 0u, amount, amounts.z, place.footprint);
    let b = nvf_prop_drop_layer(frame.q, fall, 1u, amount, amounts.z, place.footprint);
    let rs = NVF_PROP_RUN_SCALE;
    let s = nvf_gear_runs(frame.q / rs, fall, amount, run_clock, place.footprint / rs);
    let lean = ((a.xy + b.xy) * sit + s.xy) * bead_share;
    let wa = a.z * sit;
    let wf = b.z * sit;
    let water = clamp(max(max(wa, wf), s.z), 0.0, 1.0) * bead_share;
    // How far out from its middle the water that stands most here is.
    var out_r = s.w;
    var most = s.z;
    if wa > most {
        out_r = a.w;
        most = wa;
    }
    if wf > most {
        out_r = b.w;
    }
    let n = lit.n + frame.t1 * lean.x + frame.t2 * lean.y;
    wet.n = select(lit.n, normalize(n), dot(n, n) > 1.0e-8);
    let strong = smoothstep(NVF_PROP_STRONG_FROM, NVF_PROP_STRONG_TO, lit.f0);
    let water_rough = mix(NVF_PROP_DROP_ROUGH, max(NVF_PROP_DROP_ROUGH, lit.rough * NVF_PROP_STRONG_KEEP), strong);
    wet.rough = min(wet.rough, mix(wet.rough, water_rough, water));
    let rim = water * smoothstep(0.55, 0.9, out_r);
    let cap = water * (1.0 - smoothstep(0.15, 0.6, out_r));
    wet.base = wet.base * (1.0 - NVF_PROP_RIM_DARK * rim);
    wet.base = mix(wet.base, max(wet.base, vec3<f32>(NVF_PROP_CAP_GREY)), NVF_PROP_CAP_SHARE * cap);
    wet.water = max(cube_film, water);
    return wet;
}
