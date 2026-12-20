// Wet vegetation (veg_wet.rs; imported as `nvforever::veg_wet`): how wet a plant is and how its
// surfaces answer, one lookup and one response for grass, leaf cards, bark, distant billboards and
// (through the NIF material's hook) placed plants, so every level of detail of a plant takes the
// same value and the same look. Bindingless: the caller passes the vegetation map (veg_wet.rs
// `VegWetImage`, bound in its own material) [design; after Weick and Zhou, "Simulating Tropical
// Weather in Far Cry 6", GDC 2022, slide 53 / guide section 20: vegetation on the dynamic wetness
// path with its own matte and specular tailoring instead of the static shadow-gated path; no code
// or numbers taken. The map, the per-instance root lookup and the constants are NVForever
// adaptations].
//
// The map (Rg32Float, VEG_SIDE wide, VEG_SIDE + 1 rows, read with textureLoad only: no filtering,
// no sampler): row z, column x holds the cell of the ground map's lattice whose slot that is
// (rain_ground.rs, CELL units, the same ring about the camera): r the film a plant rooted on the
// cell's topmost surface holds (rain_ground.rs `wetness_at` there), or VEG_UNFILLED where the cell
// was not filled for this ring yet; g the cover grid's top there (Bevy y), or far below anything
// where it is not known. The last row holds the head: texel 0 (1 while the map is on, the
// weather-wide film times the exposure taken where nothing is known), texel 1 (the ring's middle,
// world x and z).
//
// Read at the plant's ROOT (its instance's origin; a grass plant's foot), never at the pixel: a
// leaf card swaying across a cell's edge keeps its value, so no highlight flickers [design].

const VEG_CELL: f32 = 48.0;
const VEG_SIDE: i32 = 64;
const VEG_RIM_FROM: f32 = 22.0;
const VEG_RIM_TO: f32 = 30.0;
// A plant is under something (a roof, an awning, a bridge) only when the cover grid's top stands
// this far above the plant's own top: its own trunk's collision never shelters it (veg_wet.rs
// `ROOF_CLEAR`) [design].
const VEG_ROOF_CLEAR: f32 = 48.0;
const VEG_UNFILLED: f32 = -1.0;
// The height (units) a grass plant counts as for the roof test (veg_wet.rs `GRASS_HEIGHT`).
const VEG_GRASS_HEIGHT: f32 = 64.0;

// The response [design, chosen by eye against the wet ground's; veg_wet.rs mirrors them]: how
// much a fully wet surface's colour darkens (leaves and needles a little, grass a little more,
// porous bark most), how much of the restrained sheen each takes (bark none: no gloss), the sheen's
// roughness (a wide lobe: no sparkle on alpha-tested cards) and reflectance (about water's), and
// the distances over which the sheen fades out, so a far level of detail never shimmers.
const VEG_LEAF_DARKEN: f32 = 0.18;
const VEG_GRASS_DARKEN: f32 = 0.22;
const VEG_BARK_DARKEN: f32 = 0.4;
const VEG_LEAF_SHEEN: f32 = 1.0;
const VEG_GRASS_SHEEN: f32 = 0.6;
const VEG_WET_ROUGHNESS: f32 = 0.55;
const VEG_WET_REFLECTANCE: f32 = 0.35;
const VEG_SHEEN_NEAR: f32 = 1500.0;
const VEG_SHEEN_FAR: f32 = 4000.0;

// The film (0..1) a plant rooted at `root` (Bevy world) and `height` units tall holds, from the
// map `map`: 0 while the map is off; the weather-wide value off the ring, past its rim or where the
// cell is not filled yet, blended to the cell's across the rim; 0 under something well above the
// plant (veg_wet.rs `VegWet::film_at`).
fn veg_wet_film(map: texture_2d<f32>, root: vec3<f32>, height: f32) -> f32 {
    let head = textureLoad(map, vec2<i32>(0, VEG_SIDE), 0);
    if head.x < 0.5 {
        return 0.0;
    }
    let far_film = clamp(head.y, 0.0, 1.0);
    let middle = textureLoad(map, vec2<i32>(1, VEG_SIDE), 0).xy;
    let reach = max(abs(root.x - middle.x), abs(root.z - middle.y)) / VEG_CELL;
    let rim = 1.0 - smoothstep(VEG_RIM_FROM, VEG_RIM_TO, reach);
    if rim <= 0.0 {
        return far_film;
    }
    let cell = vec2<i32>(floor(root.xz / VEG_CELL));
    let slot = ((cell % VEG_SIDE) + VEG_SIDE) % VEG_SIDE;
    let t = textureLoad(map, slot, 0);
    if t.x < 0.0 {
        return far_film;
    }
    let under = t.y > root.y + max(height, 0.0) + VEG_ROOF_CLEAR;
    let near = select(clamp(t.x, 0.0, 1.0), 0.0, under);
    return mix(far_film, near, rim);
}

// Leaves, needles, grass and shrubs hold a thin film that drains and dries faster than the ground
// they stand on: the film's square (dries twice as fast under the same law) [design].
fn veg_wet_foliage(film: f32) -> f32 {
    let f = clamp(film, 0.0, 1.0);
    return f * f;
}

// Bark soaks like the ground and dries with it.
fn veg_wet_bark(film: f32) -> f32 {
    return clamp(film, 0.0, 1.0);
}

// The look of wetness `w` (0..1) on a surface that darkens by `darken` and takes `sheen` of the
// sheen, `far` units from the viewer: x the factor on the base colour, y the share of the wet
// roughness and reflectance (0 beyond VEG_SHEEN_FAR). Dry: (1, 0), the surface as it was.
fn veg_wet_look(w: f32, darken: f32, sheen: f32, far: f32) -> vec2<f32> {
    let wet = clamp(w, 0.0, 1.0);
    let fade = 1.0 - smoothstep(VEG_SHEEN_NEAR, VEG_SHEEN_FAR, far);
    return vec2<f32>(1.0 - darken * wet, sheen * wet * fade);
}

// One owner a pixel [design: an NVForever adaptation]. A vegetation fragment that takes this
// module's look OWNS its pixel and writes VEG_WET_MARK as its alpha in the main pass; the
// full-screen wet composite (rain_wet.wesl `wet_owned`, `OWNER_MARK`) then leaves the pixel alone,
// so nothing is wet twice. A fragment that does not own its pixel writes the alpha it wrote before
// this module (1, or its coverage) and takes no look here: the composite wets it, so nothing is
// left dry. A fragment owns its pixel only while Advanced weather is on (the frame's globals,
// `globals.nvf_weather.x`, the flag the wind's shared field reads: off, the caller reads no texel
// and rebuilds no transform) and the map's head says on (`veg_wet_on`); with alpha to coverage
// (SOFT_EDGES, GRASS_COVERAGE) only where it covers its pixel whole, a coverage from
// VEG_WET_SOLID: a partial edge's alpha is its coverage, which no mark survives, so the composite
// owns those pixels. The mark is 253/255, the one code every owner writes (an actor's too,
// nif_material.wesl `NVF_WET_ACTOR_MARK`): exact in 8-bit targets, 0.9921875 in half-float ones,
// nearly 1 in a saved picture. While the map's head says on (the composite may draw), a
// non-owning coverage from VEG_WET_SOLID is written whole (tree.wesl, grass.wesl `veg_wetting`);
// with the head off the edges are exactly as authored.
const VEG_WET_MARK: f32 = 0.99215686;
// The coverage from which an alpha-to-coverage fragment owns its pixel (writes the mark, whose
// own coverage is then whole: rain_wet.rs `twin::coverage`) [design: below it the resolved alpha
// of a mix of one edge with the ground lies outside the composite's band at 2 and 4 samples,
// rain_wet.wesl `MARK_LOWEST`; at 8 one narrow range does, rain_wet.rs tests].
const VEG_WET_SOLID: f32 = 0.96;
// The colour alpha grass's vertex stage hands its fragment where the plant does not own its
// pixel (grass.wesl; a wetness is 0..1).
const VEG_WET_UNOWNED: f32 = -1.0;

// Whether the map's head says on: one texel. Ask only with Advanced weather on.
fn veg_wet_on(map: texture_2d<f32>) -> bool {
    return textureLoad(map, vec2<i32>(0, VEG_SIDE), 0).x > 0.5;
}

// A perceptual roughness `r` taken towards the wet sheen's by `share` (never made rougher).
fn veg_wet_roughness(r: f32, share: f32) -> f32 {
    return mix(r, min(r, VEG_WET_ROUGHNESS), clamp(share, 0.0, 1.0));
}

// A reflectance `f` taken towards the wet sheen's by `share` (never made lower).
fn veg_wet_reflectance(f: vec3<f32>, share: f32) -> vec3<f32> {
    return mix(f, max(f, vec3<f32>(VEG_WET_REFLECTANCE)), clamp(share, 0.0, 1.0));
}
