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
//   and the shelter factor is the prop's exposure in its mesh tag, sampled on the CPU from the
//   cover grid (prop_wet.rs) [design: per shape, not per pixel; the talk's static path reads a
//   rain-shadow map per pixel in deferred lighting, slide 40 / guide 11, which the NIF material has
//   no binding for].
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
//   sealed props and fewer, smaller, slower ones on middling props are an NVForever adaptation
//   [design], none on porous ones (water soaks in, slide 36 / guide 08).
//
// No bindings: the caller hands in what it has. Lengths are world units (70 to a metre).

import nvforever::gear_wet::{nvf_gear_drops, nvf_gear_runs, nvf_gear_model_frame, NvfGearPlace, NvfGearUv};

// prop_wet.rs TAG_BASE and the tag's fields: bits 0-3 the exposure 0..15, bit 4 the cover's metal
// class at the prop's top, bit 5 the test view, bits 6-7 the shape's class (prop_wet.rs `Class`).
const NVF_PROP_TAG_BASE: u32 = 0x50570000u;
const NVF_PROP_EXPOSURE_MASK: u32 = 15u;
const NVF_PROP_METAL_BIT: u32 = 16u;
const NVF_PROP_VIEW_BIT: u32 = 32u;
const NVF_PROP_CLASS_SHIFT: u32 = 6u;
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
// Pattern sizes [design, for props seen from 2 to 20 m at a 960-line main pass]: the gear's drop
// functions with cells of DROP_CELL and DROP_CELL_FINE units (a drop 0.24 to 0.64 of its cell
// across: about 2 to 5 units on the large cells), its runs scaled up RUN_SCALE times (lanes about
// 9 units apart, beads about 2 to 4 units wide, trails about 28 units). Middling shapes: drops and
// runs MIDDLING_SIZE as large, MIDDLING_COUNT of the drops' amount (fewer drops, runs only in heavy
// water), runs at MIDDLING_PACE of the speed (a whole number of turns a wrap still).
const NVF_PROP_DROP_CELL: f32 = 8.0;
const NVF_PROP_DROP_CELL_FINE: f32 = 5.0;
const NVF_PROP_RUN_SCALE: f32 = 8.0;
const NVF_PROP_MIDDLING_SIZE: f32 = 0.7;
const NVF_PROP_MIDDLING_COUNT: f32 = 0.6;
const NVF_PROP_MIDDLING_PACE: f32 = 0.5;
// Drops and beads fade out from NEAR to FAR from the camera (25 to 30 m) [design]; under a pixel
// they fade by the gear's own footprint rule (gear_wet.wesl PX_FROM, PX_TO).
const NVF_PROP_NEAR: f32 = 1750.0;
const NVF_PROP_FAR: f32 = 2100.0;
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
    let glow = max(max(lit.glow.r, lit.glow.g), lit.glow.b);
    let keep = 1.0 - smoothstep(NVF_PROP_GLOW_FROM, NVF_PROP_GLOW_TO, glow);
    // The film: the shared signal times the prop's exposure, by the face's slope.
    let film = clamp(amounts.x, 0.0, 1.0) * exposure * keep;
    let w = clamp(film * nvf_prop_face(normal, wind), 0.0, 1.0);
    wet.base = lit.base * (1.0 - NVF_PROP_DARKEN * w * p);
    wet.rough = nvf_prop_wet_rough(lit.rough, p, w);
    let cube_film = w * (1.0 - p) * NVF_PROP_CUBE_FILM;
    wet.water = cube_film;
    // Drops and beads: none on porous shapes, far off, or with no drops.
    let drops = clamp(amounts.y, 0.0, 1.0) * exposure * keep;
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
    let size = select(1.0, NVF_PROP_MIDDLING_SIZE, middling);
    let amount = drops * select(1.0, NVF_PROP_MIDDLING_COUNT, middling);
    let run_clock = amounts.z * select(1.0, NVF_PROP_MIDDLING_PACE, middling);
    // Drops sit on faces turned up, a few on the sides; beads run down steep faces.
    let up = normal.y;
    let top = smoothstep(0.2, 0.7, up);
    let side = 1.0 - smoothstep(0.55, 0.9, abs(up));
    let sit = max(top, 0.2 * side);
    let a = nvf_gear_drops(frame.q, NVF_PROP_DROP_CELL * size, 21u, amount, amounts.z, place.footprint);
    let b = nvf_gear_drops(frame.q + vec2<f32>(3.1, 5.3), NVF_PROP_DROP_CELL_FINE * size, 22u, amount, amounts.z, place.footprint);
    let rs = NVF_PROP_RUN_SCALE * size;
    let s = nvf_gear_runs(frame.q / rs, vec2<f32>(-frame.t1.y, -frame.t2.y), amount, run_clock, place.footprint / rs);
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
