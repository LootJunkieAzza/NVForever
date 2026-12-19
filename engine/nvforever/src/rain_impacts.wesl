// Rain striking the ground and the water near the camera (rain_impacts.rs; docs/design/weather-wind.md
// §4 "Impacts"): short splashes on exposed ground and thin expanding rings on exposed water, pulled
// by vertex index, 54 vertices a slot, no vertex buffer and no storage buffer. No drop is
// followed to the ground: each slot has a home on a lattice fixed in the world and wrapped about
// the camera, and a life cycle from a hashed phase and the clock, so an impact has a stable place,
// birth and seed, and a turn of the camera never reseeds it. Where it lands comes from the scene's
// depth where the place shows on the screen (the cover's known top as the first guess, one step
// along the surface's plane, then checked), so it sits on what is seen; the cover grid rejects
// places under a roof (along the drop's slanted path) and places whose visible surface is not the
// known top, and a splash whose spray would hang past a rim. A place over water whose surface
// stands above the known bottom rings on the water's own height, never splashes. On the ground the
// splash follows what the cover's ray hit there (soil, hard, metal, not told) or the puddle the wet
// pass draws there (no ring: the wet pass rings its puddles). Lit as the streaks are, the lamps
// near by too (nvforever::rain_light), every part of a splash by one call at its foot with the
// surface's side. Phase 4: a moving receiver standing over the column (an actor's shoulders, a
// shrub, anything the depth shows well above the cover grid's static top) takes the drop first:
// found by a short search of the column against the depth (`imp_dynamic`), told by the thin
// surface buffer's material where bound, a small neutral splash otherwise, never a ring, dust or
// droplets; a steep face there rejects the strike (slope rejection). Hard and metal strikes throw
// up to four small secondary droplets (parts 5-8), closed-form arcs from the slot's seed and age,
// which spawn nothing. Phase 5: two coarser lattices share the draw (the far tiers, spacing x2 out
// to twice the reach, x4 out to four times, each only where the finer one ends, cross-faded): a
// far slot stands for the several impacts of its larger cell (a larger, flatter splash or ring, a
// higher share striking), draws two quads (VERTS_FAR: crown and foot, or two rings), takes the
// cover's static top where the grid reaches and else finds the ground in the depth
// (`imp_far_ground`, sheltered by the depth's column alone: `imp_far_open`); no moving receivers,
// no droplets. The foot on soil darkens what it covers (alpha without light) under a lighter rim,
// so the dimple reads under any exposure. After the second play test (`imp_kind_tone`): what a
// strike looks like follows what it hits in colour and light too, not only in its parts: soil (and
// a far place past the cover grid, whose class is not known) a low, dull spray toward the ground's
// tone; metal a little brighter, smaller and tighter; every kind under Physical lighting takes the
// drops' own scene share (`flash.w`). Entries `rain_impacts_vertex`, `rain_impacts_fragment`.
// An engineering choice of NVForever's own, not the original game's [design].

import nvforever::wind_field::nvf_wind_gust;
import nvforever::rain_cover::nvf_rain_open;
import nvforever::rain_cover::nvf_rain_open_coarse;
import nvforever::rain_cover::nvf_rain_known;
import nvforever::rain_cover::nvf_rain_top;
import nvforever::rain_cover::nvf_rain_surface;
import nvforever::rain_cover::nvf_rain_receiver;
import nvforever::rain_light::nvf_rain_light_facing;
import nvforever::rain_puddle::wet_puddle;
import nvforever::rain_puddle::wet_ground_map;
import nvf_assets::surface_buffer::nvf_surface_mark;
import nvf_assets::surface_buffer::nvf_surface_metallic;

struct Impacts {
    // Clip space from world offsets about the camera (the view's jittered projection and its
    // rotation; no translation), and back.
    clip_from_local: mat4x4<f32>,
    local_from_clip: mat4x4<f32>,
    // xyz: the camera's place in the world; w: the slots drawn.
    origin: vec4<f32>,
    // xy: the lattice cell (Bevy x, z) at the low corner of the region about the camera; z: the
    // lattice's spacing (units); w: cells along its side.
    lattice: vec4<f32>,
    // x: the clock (seconds, wrapped on a whole number of periods); y: the period; z: the share
    // of slots that strike in a period; w: the share of those over water that ring.
    clock: vec4<f32>,
    // xy: the drops' slant (Bevy x, z across per unit of fall); zw: the wind's push on the spray
    // (Bevy x, z, units a second).
    air: vec4<f32>,
    // x: the opacity; y: a splash's size (units); z: a ring's largest radius (units); w: the
    // fewest pixels a part is drawn wide.
    look: vec4<f32>,
    // x: the reach (units across from the camera); y: where impacts start to show from the camera;
    // z: the projection's y scale; w: 1 while the view has the thin surface buffer (bindings 6, 7
    // hold its targets; else a texel of 0, never read).
    near: vec4<f32>,
    // xy: the main pass's origin in the target (pixels); zw: its size.
    viewport: vec4<f32>,
    // rgb: the fog colour (linear, as DistanceFog has it); w: 1 to blend in display values.
    colour: vec4<f32>,
    // rgb: the lightning flash times its gain (linear); w: the scene's share of the fog colour in
    // the spray's light (rain_streaks.rs `scene_light`: less under Physical lighting, as the drops).
    flash: vec4<f32>,
    // The game's fog: near, far, power, strength.
    fog: vec4<f32>,
    // xy: the gusts' carried displacement; z: the wind's strength; w: how much the gust moves the
    // share that strikes (0..1).
    gust: vec4<f32>,
    // xy: the game cell (x, y) at the low corner of the water table; z: a cell's side (units); w:
    // unused.
    water_cells: vec4<f32>,
    // x: the standing water 0..1 (rain_wet.rs `RainWetness::water`, the puddles'); yzw: unused.
    wet: vec4<f32>,
    // The ground's map (rain_ground.rs `RainGround::uniform`): xy the middle of its ring (world
    // x, z); z 1 when it holds anything; w unused.
    ground: vec4<f32>,
    // The far tiers' lattice cells at the low corners of their regions (rain_impacts.rs
    // `tier_base`): xy the second tier's (spacing x2), zw the third's (x4).
    tiers: vec4<f32>,
    // The water surface's height (Bevy y) of the table's 3 x 3 cells, x fastest, or below
    // NO_WATER where a cell has none.
    water: array<vec4<f32>, 3>,
}

@group(0) @binding(0) var<uniform> imp: Impacts;
@if(MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var cover_image: texture_2d<f32>;
// The lights near the camera (rain_light.rs `RainLightGpu`), read only through nvforever::rain_light.
@group(0) @binding(3) var light_table: texture_2d<f32>;
// The ground's map (rain_ground.rs `GroundGpu`), filtered, repeating, read only through
// nvforever::rain_puddle `wet_ground_map` (an explicit level: no derivatives in the vertex stage).
@group(0) @binding(4) var ground_map: texture_2d<f32>;
@group(0) @binding(5) var ground_sampler: sampler;
// The thin surface buffer's two targets (nvf_assets surface_buffer.wesl; resolved, single-sample),
// or a texel of 0 (no data) where the view has none: read only where `imp.near.w` says bound, and
// only at a moving receiver's pixel.
@group(0) @binding(6) var surface_0: texture_2d<f32>;
@group(0) @binding(7) var surface_1: texture_2d<f32>;

// Vertices a slot: nine quads (rain_impacts.rs VERTS_PER_SLOT): the crown, the foot, three
// droplets and four secondary droplets.
const VERTS: u32 = 54u;
// The tiers (rain_impacts.rs TIERS, TIER_SLOTS: one lattice of SIDE x SIDE slots each), the near
// tier's vertices (TIER_SLOTS x VERTS, drawn first) and a far slot's (two quads); the seeds' salt
// a tier apart, so no far cell strikes in step with the near one at the same coordinates.
const TIERS: u32 = 3u;
const TIER_SLOTS: u32 = 2916u;
const NEAR_VERTS: u32 = 157464u;
const VERTS_FAR: u32 = 12u;
const TIER_SALT: u32 = 8u;
// The far tiers [design; an NVForever adaptation: a coarser lattice standing for the impacts of its
// larger cells, the near lattice's world anchoring kept]: a tier fades in over the last TIER_BLEND
// share of the finer tier's reach as that one fades out; a far splash's size against a near one's
// (FAR_SIZE_1, FAR_SIZE_2), its crown's height share (flatter); the depth's search of a far column
// where the cover grid does not reach, from FAR_UP over the camera to FAR_DOWN under it (units) in
// FAR_STEPS halvings, a neighbour across a silhouette past FAR_SILHOUETTE of the distance (wider than
// the near one: far ground is seen at a graze); its shelter by the column over the place showing at
// FAR_OPEN_STEPS heights from FAR_OPEN_FIRST, each twice the last (units).
const TIER_BLEND: f32 = 0.8;
const FAR_SIZE_1: f32 = 1.7;
const FAR_SIZE_2: f32 = 2.6;
const FAR_FLAT: f32 = 0.55;
const FAR_UP: f32 = 600.0;
const FAR_DOWN: f32 = 1600.0;
const FAR_STEPS: i32 = 8;
const FAR_SILHOUETTE: f32 = 0.12;
const FAR_OPEN_FIRST: f32 = 32.0;
const FAR_OPEN_STEPS: i32 = 5;
// The first secondary droplet's part, and the most a strike throws (rain_impacts.rs).
const FIRST_SECONDARY: u32 = 5u;
const MAX_SECONDARY: u32 = 4u;
// Secondary droplets [design; after the secondary splash particles spawned by collision events in
// Weick and Zhou, "Simulating Tropical Weather in Far Cry 6", GDC 2022, slide 119 / guide section
// 43; no code or numbers taken; an NVForever adaptation with no event buffer]: all a strike's within
// SECONDARY_MID across from the camera, at most two out to SECONDARY_FAR, fading between, none
// beyond (units); their life (seconds, varied as the splash's), the delay after the strike, launch
// speed (units/s), the launch's rise over the surface (radians, from LOW over SPAN), radius (units)
// and share of the opacity.
const SECONDARY_MID: f32 = 300.0;
const SECONDARY_FAR: f32 = 450.0;
const SECONDARY_LIFE: f32 = 0.36;
const SECONDARY_DELAY: f32 = 0.03;
const SECONDARY_SPEED: f32 = 120.0;
const SECONDARY_RISE_LOW: f32 = 0.35;
const SECONDARY_RISE_SPAN: f32 = 0.5;
const SECONDARY_SIZE: f32 = 0.35;
const SECONDARY_SHARE: f32 = 0.55;
// Moving receivers (rain_impacts.rs `dynamic_rule`, `column_transition`) [design; after the
// depth-snapped near-camera splashes and the slope filter of Weick and Zhou, GDC 2022, slide 119 /
// guide section 43; no code or numbers taken]: the column above the static top is searched from
// DYN_MARGIN to DYN_HIGH (units) in DYN_STEPS halvings; what shows at the change must lie within
// DYN_ACROSS (units, and a pixel) of the column, half the margin above the top, and not on a
// surface the cover grid knows within DYN_STATIC_TOL. A moving receiver's splash: DYN_SIZE of the
// size, DYN_LIFE of the life (a receiver walks on under it), its crown DYN_TIGHT as wide on a
// smooth one. Its material from the surface buffer: smooth to DYN_SMOOTH_ROUGH or metal from
// DYN_METAL, rough from DYN_ROUGH_FROM.
const DYN_MARGIN: f32 = 48.0;
const DYN_HIGH: f32 = 192.0;
const DYN_STEPS: i32 = 4;
const DYN_ACROSS: f32 = 12.0;
const DYN_STATIC_TOL: f32 = 32.0;
const DYN_SIZE: f32 = 0.5;
const DYN_LIFE: f32 = 0.6;
const DYN_TIGHT: f32 = 0.7;
const DYN_SMOOTH_ROUGH: f32 = 0.3;
const DYN_ROUGH_FROM: f32 = 0.75;
const DYN_METAL: f32 = 0.5;
// What the column search found (rain_impacts.rs `RECEIVER_*`): nothing over the static top (the
// static path decides), a moving receiver, or a strike rejected (a steep face of a receiver).
const RECEIVER_STATIC: u32 = 0u;
const RECEIVER_DYNAMIC: u32 = 1u;
const RECEIVER_REJECTED: u32 = 2u;
// A splash's life and a ring's, seconds, each varied by a fifth either way (rain_impacts.rs).
const LIFE_SPLASH: f32 = 0.32;
const LIFE_RING: f32 = 0.62;
// The second ring starts this long after the first (seconds) [design].
const RING_DELAY: f32 = 0.12;
// The clock wraps on this many periods, and the cycles with it (rain_impacts.rs WRAP_PERIODS).
const WRAP_PERIODS: i32 = 4096;
// A water surface below this is none (rain_impacts.rs NO_WATER).
const NO_WATER: f32 = -1.0e8;
// The known top may stand this far above the water and still be its bottom (units) [design].
const WATER_TOL: f32 = 0.5;
// The visible surface may lie this far from the known top (units) [design: a slope across half a
// square, a step].
const TOP_TOL: f32 = 48.0;
// A surface steeper than this (its normal's height) takes no splash; one less steep than the
// second takes it whole [design].
const STEEP_FROM: f32 = 0.45;
const STEEP_TO: f32 = 0.75;
// A neighbouring pixel farther than this share of the distance is across a silhouette [design].
const SILHOUETTE: f32 = 0.05;
// The spray: the pull down (units/s², 9.8 m/s² at 70 units a metre), a droplet's launch speed
// (units/s), its radius (units), the share of the wind it takes (little: it
// is in the air for a quarter of a second, near the ground), and its streak's exposure (s).
const GRAVITY: f32 = 686.0;
const DROPLET_SPEED: f32 = 95.0;
const DROPLET_SIZE: f32 = 0.6;
const DROPLET_WIND: f32 = 0.06;
const DROPLET_EXPOSURE: f32 = 0.012;
// Each part's share of the splash's opacity [design: never a hard white blob; phase 5: the foot
// carries the burst's area, the droplets less, so a small splash reads as a pale burst and not a
// white speck].
const CROWN_SHARE: f32 = 0.9;
const FOOT_SHARE: f32 = 0.7;
const DROPLET_SHARE: f32 = 0.55;
const RING_SHARE: f32 = 0.7;
const INNER_SHARE: f32 = 0.4;
// The foot's filled disc under its rim, and on soil the share of the opacity its core darkens with
// (alpha without light: darker than the ground under any exposure) [design].
const FOOT_FILL: f32 = 0.3;
const DIMPLE_DARK: f32 = 0.45;
// A ring's line (units) [design].
const RING_LINE: f32 = 0.45;
// The splashes' lift over the fog colour in its blend space, the rings' and the droplets'
// [design; phase 5: lower, as Physical lighting leaves the scene well under the fog colour, so a
// lift of 2.3 read as white specks; was 2.3, 2.6, the splash's].
const TINT: f32 = 1.45;
const TINT_RING: f32 = 1.6;
const DROPLET_TINT: f32 = 1.3;
// A distance past the gust field's ripples: the rate takes its bands alone.
const NO_RIPPLES: f32 = 1.0e9;
const DISPLAY_GAMMA: f32 = 2.2;
const DISPLAY_OPACITY: f32 = 1.5;
const TAU: f32 = 6.2831853;
// The receiver's kinds (rain_impacts.rs `KIND_*`): rain_cover.wesl `nvf_rain_surface`'s classes (0
// not told, the look before kinds; 1 absorbent; 2 hard; its 3, metal, is KIND_METAL), a puddle, open
// water, and a moving receiver: neutral (not told), smooth (metal, glass-like) or rough (cloth).
const KIND_ABSORBENT: u32 = 1u;
const KIND_HARD: u32 = 2u;
const KIND_PUDDLE: u32 = 3u;
const KIND_WATER: u32 = 4u;
const KIND_METAL: u32 = 5u;
const KIND_DYN: u32 = 6u;
const KIND_DYN_SMOOTH: u32 = 7u;
const KIND_DYN_ROUGH: u32 = 8u;
// Soil's puff: its rim's colour against the fog colour in the blend space (the core darkens by
// DIMPLE_DARK), and its size's [design: a dimple, darker in, lighter at its rim; was 0.75, a
// "dark" puff that Physical lighting's darker scene showed lighter than the ground].
const DUST_TINT: f32 = 1.1;
const DUST_SIZE: f32 = 0.7;
// Soil's moisture (the larger of film and water) from which the dark puff thins, and at which it is
// gone: wet soil raises no dust (dust_wet.rs `DAMP_FROM`, `DAMP_FULL`) [design].
const DUST_DAMP_FROM: f32 = 0.02;
const DUST_DAMP_FULL: f32 = 0.3;
// A hard face throws its droplets this much faster [design].
const HARD_SPEED: f32 = 1.15;
// A lamp's light on the spray against its light on a white surface (rain_streaks.wesl LAMP_GAIN).
const LAMP_GAIN: f32 = 0.35;
// Where the wet pass lets puddles stand (rain_wet.wesl; rain_impacts.rs ties them): the flatness
// and the reach. Their noise is nvforever::rain_puddle's own.
const FLAT_FROM: f32 = 0.95;
const FLAT_TO: f32 = 0.985;
const PUDDLE_FADE: f32 = 900.0;
const PUDDLE_FAR: f32 = 1300.0;
// Each kind's splash: x the crown's share, y its height, z the foot's share, w the droplets thrown
// [design: soil swallows a drop with a small dark puff, a low dull spray (0.6 of a hard face's crown,
// lower; after the second play test, was a weak crown of 0.45 at a hard face's light) and a
// droplet; a hard face
// throws a clear crown and droplets; metal a brighter, lower crown; a puddle a small crown and a
// droplet, its rings the wet pass's own (rain_optics.wesl); a moving receiver a small crown and
// nothing thrown, brighter and tighter on a smooth one, on a rough one no crown, only a faint dark
// fleck (the foot, darkened); not told: as before kinds]. rain_impacts.rs `kind_look` holds the
// same values.
fn imp_kind_look(kind: u32) -> vec4<f32> {
    if kind == KIND_ABSORBENT {
        return vec4<f32>(0.72, 0.45, 0.8, 1.0);
    }
    if kind == KIND_HARD {
        return vec4<f32>(1.2, 1.15, 0.7, 3.0);
    }
    if kind == KIND_PUDDLE {
        return vec4<f32>(0.5, 0.5, 0.0, 1.0);
    }
    if kind == KIND_METAL {
        return vec4<f32>(1.3, 1.0, 0.6, 3.0);
    }
    if kind == KIND_DYN {
        return vec4<f32>(0.6, 0.6, 0.0, 0.0);
    }
    if kind == KIND_DYN_SMOOTH {
        return vec4<f32>(0.9, 0.75, 0.0, 0.0);
    }
    if kind == KIND_DYN_ROUGH {
        return vec4<f32>(0.0, 0.0, 0.5, 0.0);
    }
    return vec4<f32>(1.0, 1.0, 1.0, 3.0);
}

// The ground's tone a soil splash takes, times the fog colour's luminance (linear; its own
// luminance 1) [design: the hue of nvforever rtgi_collect/land.rs `ALBEDO`, a plain dusty ground,
// scaled to luminance 1; no texture is read for it: the impacts' draw has no copy of the scene's
// colour, and the ground's colour is kept nowhere per place]. Rec. 709 luminance weights.
const EARTH: vec3<f32> = vec3<f32>(1.13, 0.98, 0.79);
const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// Each kind's colour and size (rain_impacts.rs `kind_tone`) [design: the fork owner's second play
// test, 2026-12-18: crowns and feet on dirt read bright white beside the road's]: x the light the
// spray takes against a hard face's (linear, times the fog colour before the lift), y how far its
// colour goes from the fog's toward the ground's tone (EARTH), z its size. Soil: a dull spray in
// the ground's tone at 0.35 of a hard face's light, three quarters the size; metal sharper: a
// little brighter, smaller (its crown tighter too); everything else as before.
fn imp_kind_tone(kind: u32) -> vec4<f32> {
    if kind == KIND_ABSORBENT {
        return vec4<f32>(0.35, 0.75, 0.75, 0.0);
    }
    if kind == KIND_METAL {
        return vec4<f32>(1.15, 0.0, 0.8, 0.0);
    }
    return vec4<f32>(1.0, 0.0, 1.0, 0.0);
}

// The receiver's kind (rain_impacts.rs `kind_of`): a moving receiver's `material` first (it takes
// the drop before anything under it), then water's ring, a puddle, the cover's class (metal apart).
fn imp_kind(state: u32, ring: bool, material: u32, cover_class: u32, in_puddle: bool) -> u32 {
    if state == RECEIVER_DYNAMIC {
        return material;
    }
    if ring {
        return KIND_WATER;
    }
    if in_puddle {
        return KIND_PUDDLE;
    }
    if cover_class == 3u {
        return KIND_METAL;
    }
    return min(cover_class, KIND_HARD);
}

// A moving receiver's kind by its material (rain_impacts.rs `material_kind`): `rough` the
// perceptual roughness and `metal` the metallic the forward shading lit it with.
fn imp_material_kind(rough: f32, metal: f32) -> u32 {
    if metal >= DYN_METAL || rough <= DYN_SMOOTH_ROUGH {
        return KIND_DYN_SMOOTH;
    }
    if rough >= DYN_ROUGH_FROM {
        return KIND_DYN_ROUGH;
    }
    return KIND_DYN;
}

// How many secondary droplets a hard or metal strike throws (rain_impacts.rs `secondary_count`):
// two to four by `u` (the seed's draw 30), at most two past SECONDARY_MID, none past SECONDARY_FAR
// (`across`: units from the camera, across).
fn imp_secondary_count(u: f32, across: f32) -> u32 {
    if across > SECONDARY_FAR {
        return 0u;
    }
    let n = 2u + min(u32(max(u, 0.0) * 3.0), 2u);
    if across > SECONDARY_MID {
        return min(n, 2u);
    }
    return n;
}

// The share of a tier's slots that strike in a period (rain_impacts.rs `tier_rate`): the near
// tier's `rate`; a far slot stands for the 4^tier near cells of its larger cell, so it strikes
// when any of them would.
fn imp_tier_rate(rate: f32, tier: u32) -> f32 {
    if tier == 0u {
        return rate;
    }
    let r = clamp(rate, 0.0, 0.999);
    return 1.0 - pow(1.0 - r, f32(1u << (2u * tier)));
}

// A tier's splash and ring size against the near tier's (rain_impacts.rs `FAR_SIZE`).
fn imp_tier_size(tier: u32) -> f32 {
    if tier == 1u {
        return FAR_SIZE_1;
    }
    if tier >= 2u {
        return FAR_SIZE_2;
    }
    return 1.0;
}

// The column search's verdict on what shows at the change (rain_impacts.rs `dynamic_rule`): `rise`
// its height over the static top, `across` its distance from the column (both units), `reach` how
// far it may lie, `dist` from the camera, `near` where impacts start, `on_static` on a surface the
// cover grid knows, `ok` and `up` its normal's (from the depth) and that normal's height.
fn imp_dynamic_rule(rise: f32, across: f32, reach: f32, dist: f32, near: f32, on_static: bool, ok: bool, up: f32) -> u32 {
    if dist < near || across > reach || rise < 0.5 * DYN_MARGIN || on_static {
        return RECEIVER_STATIC;
    }
    if !ok || up < STEEP_FROM {
        return RECEIVER_REJECTED;
    }
    return RECEIVER_DYNAMIC;
}

struct ImpactOut {
    @builtin(position) position: vec4<f32>,
    // rgb: the colour times the opacity (premultiplied); a: the opacity.
    @location(0) colour: vec4<f32>,
    // The place on the part's quad, -1..1 each way (the crown's y 0..1).
    // At the covered samples: under MSAA a pixel's centre can lie outside the quad.
    @location(1) @interpolate(perspective, centroid) at: vec2<f32>,
    // x: the part (0 crown, 1 foot, 2 droplet, 3 ring); y: a ring's line over its radius; z: the
    // foot's dimple (the share of the opacity its core darkens with, no light).
    @location(2) @interpolate(flat) shape: vec4<f32>,
}

struct Surface {
    // The place (offset from the camera) and the normal, facing the camera.
    p: vec3<f32>,
    n: vec3<f32>,
    ok: bool,
}

// An integer hash: PCG [documented: Jarzynski and Olano 2020, "Hash Functions for GPU
// Rendering", JCGT 9(3)].
fn imp_hash(n: u32) -> u32 {
    let state = n * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// The seed of lattice cell `cell` in cycle `n`, for purpose `salt` (rain_impacts.rs `seed`).
fn imp_seed(cell: vec2<i32>, n: i32, salt: u32) -> u32 {
    return imp_hash(bitcast<u32>(cell.x) ^ imp_hash(bitcast<u32>(cell.y) ^ imp_hash(bitcast<u32>(n) ^ (salt * 2654435769u))));
}

// A value in [0, 1) for draw `k` of `seed` (rain_impacts.rs `unit`).
fn imp_unit(seed: u32, k: u32) -> f32 {
    return f32(imp_hash(seed + k * 1663821227u) >> 8u) / 16777216.0;
}

// The water surface's height over Bevy (x, z) `at`, or below NO_WATER.
fn imp_water(at: vec2<f32>) -> f32 {
    let cell = floor(vec2<f32>(at.x, -at.y) / max(imp.water_cells.z, 1.0)) - imp.water_cells.xy;
    if any(cell < vec2<f32>(0.0)) || any(cell > vec2<f32>(2.0)) {
        return NO_WATER * 2.0;
    }
    let k = u32(cell.y) * 3u + u32(cell.x);
    return imp.water[k / 4u][k % 4u];
}

// Where local place `p` shows on the target: xy the pixel, z 1; z 0 off the screen.
fn imp_pixel(p: vec3<f32>) -> vec3<f32> {
    let clip = imp.clip_from_local * vec4<f32>(p, 1.0);
    if clip.w <= 1.0e-3 {
        return vec3<f32>(0.0);
    }
    let ndc = clip.xy / clip.w;
    if any(abs(ndc) >= vec2<f32>(1.0)) {
        return vec3<f32>(0.0);
    }
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    return vec3<f32>(imp.viewport.xy + uv * imp.viewport.zw, 1.0);
}

// The local place the scene's depth shows at pixel `px` (reverse z, the view's jittered
// projection): xyz, w 1; w 0 for the sky.
fn imp_unproject(px: vec2<i32>) -> vec4<f32> {
    let dims = vec2<i32>(textureDimensions(depth));
    let d = textureLoad(depth, clamp(px, vec2<i32>(0), dims - vec2<i32>(1)), 0);
    if d <= 0.0 {
        return vec4<f32>(0.0);
    }
    let uv = (vec2<f32>(px) + 0.5 - imp.viewport.xy) / imp.viewport.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let h = imp.local_from_clip * vec4<f32>(ndc, d, 1.0);
    if abs(h.w) < 1.0e-12 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(h.xyz / h.w, 1.0);
}

// The surface the scene shows at pixel `px` with its normal from the depth's differences (the
// nearer neighbour each way, so one side of a silhouette does not tilt it); not ok for the sky
// or across a silhouette.
fn imp_surface(px: vec2<i32>) -> Surface {
    return imp_surface_within(px, SILHOUETTE);
}

// As `imp_surface`, a neighbour across a silhouette past `share` of the distance.
fn imp_surface_within(px: vec2<i32>, share: f32) -> Surface {
    var s: Surface;
    s.p = vec3<f32>(0.0);
    s.n = vec3<f32>(0.0, 1.0, 0.0);
    s.ok = false;
    let c = imp_unproject(px);
    if c.w < 0.5 {
        return s;
    }
    let r = imp_unproject(px + vec2<i32>(1, 0));
    let l = imp_unproject(px - vec2<i32>(1, 0));
    let d = imp_unproject(px + vec2<i32>(0, 1));
    let u = imp_unproject(px - vec2<i32>(0, 1));
    let far = vec3<f32>(1.0e9);
    let dr = select(far, r.xyz - c.xyz, r.w > 0.5);
    let dl = select(far, c.xyz - l.xyz, l.w > 0.5);
    let dd = select(far, d.xyz - c.xyz, d.w > 0.5);
    let du = select(far, c.xyz - u.xyz, u.w > 0.5);
    let dx = select(dl, dr, dot(dr, dr) <= dot(dl, dl));
    let dy = select(du, dd, dot(dd, dd) <= dot(du, du));
    let limit = share * length(c.xyz);
    if dot(dx, dx) > limit * limit || dot(dy, dy) > limit * limit {
        return s;
    }
    var n = cross(dy, dx);
    let len = length(n);
    if len < 1.0e-8 {
        return s;
    }
    n = n / len;
    if dot(n, c.xyz) > 0.0 {
        n = -n;
    }
    s.p = c.xyz;
    s.n = n;
    s.ok = true;
    return s;
}

// A pixel's width at distance `d` (units).
fn imp_pixel_size(d: f32) -> f32 {
    return 2.0 * max(d, 1.0) / (max(imp.near.z, 1.0e-4) * max(imp.viewport.w, 1.0));
}

// How far the depth at a place may lie from it along the view (units): a few units and two
// pixels' worth on a surface seen at `facing` (the cosine between the view and its normal).
fn imp_tolerance(d: f32, facing: f32) -> f32 {
    return 3.0 + 2.0 * imp_pixel_size(d) / max(facing, 0.08);
}

// Whether local place `q`, on a surface of normal `n`, lies off it: what shows there is the sky or
// lies behind it (the ground below a rim). Off the screen or hidden in front: not told, so no.
fn imp_off_edge(q: vec3<f32>, n: vec3<f32>) -> bool {
    let pix = imp_pixel(q);
    if pix.z < 0.5 {
        return false;
    }
    let seen = imp_unproject(vec2<i32>(floor(pix.xy)));
    if seen.w < 0.5 {
        return true;
    }
    let d = length(q);
    let facing = abs(dot(q, n)) / max(d, 1.0);
    return length(seen.xyz) > d + imp_tolerance(d, facing);
}

// Whether a splash of `reach` at `p` (normal `n`, basis `tu`, `tv`) would hang past a rim: any of
// four places that far along the surface lies off it.
fn imp_at_rim(p: vec3<f32>, n: vec3<f32>, tu: vec3<f32>, tv: vec3<f32>, reach: f32) -> bool {
    return imp_off_edge(p + tu * reach, n) || imp_off_edge(p - tu * reach, n) || imp_off_edge(p + tv * reach, n) || imp_off_edge(p - tv * reach, n);
}

// A basis on a surface of normal `n`.
fn imp_tangent(n: vec3<f32>) -> vec3<f32> {
    let tu = cross(n, vec3<f32>(0.0, 0.0, 1.0));
    if dot(tu, tu) < 1.0e-6 {
        return vec3<f32>(1.0, 0.0, 0.0);
    }
    return normalize(tu);
}

struct Receiver {
    // What shows at the column search's change (offset from the camera), its normal facing the
    // camera (from the depth) and its pixel.
    p: vec3<f32>,
    n: vec3<f32>,
    px: vec2<i32>,
    // RECEIVER_STATIC, RECEIVER_DYNAMIC or RECEIVER_REJECTED.
    state: u32,
}

// Whether local place `q` on a strike's column shows: 1 nothing nearer along its ray (the sky, or
// what shows lies beyond it), 0 something nearer or at it, -1 off the screen.
fn imp_column(q: vec3<f32>) -> i32 {
    let pix = imp_pixel(q);
    if pix.z < 0.5 {
        return -1;
    }
    let seen = imp_unproject(vec2<i32>(floor(pix.xy)));
    if seen.w < 0.5 {
        return 1;
    }
    let d = length(q);
    return select(0, 1, length(seen.xyz) > d + imp_tolerance(d, 1.0));
}

// What takes the drop above the static top before it reaches it (rain_impacts.rs
// `column_transition`, `dynamic_rule`): the column over (`offset`, local x, z) is searched from
// DYN_HIGH down to DYN_MARGIN above `floor_y` (the static top or the water, local y). Nothing is
// looked for unless the column shows at the top of the search and does not at its foot (something
// stands in it, or in front of it). The change from showing to hidden is halved DYN_STEPS times;
// what shows just below it is the receiver if it lies at the column (else it stands in front: a
// wall, a passer-by) and is not a surface the cover grid knows. The depth only knows what is seen:
// a receiver whose top is hidden from the camera (seen from below) shows its side away from the
// column and is not found. Cost: two depth reads a strike with nothing over its column, else 6 more,
// the normal's five and two cover reads.
fn imp_dynamic(offset: vec2<f32>, floor_y: f32) -> Receiver {
    var r: Receiver;
    r.p = vec3<f32>(0.0);
    r.n = vec3<f32>(0.0, 1.0, 0.0);
    r.px = vec2<i32>(0);
    r.state = RECEIVER_STATIC;
    if imp_column(vec3<f32>(offset.x, floor_y + DYN_HIGH, offset.y)) != 1 || imp_column(vec3<f32>(offset.x, floor_y + DYN_MARGIN, offset.y)) != 0 {
        return r;
    }
    var hi = DYN_HIGH;
    var lo = DYN_MARGIN;
    for (var k = 0; k < DYN_STEPS; k += 1) {
        let mid = 0.5 * (hi + lo);
        if imp_column(vec3<f32>(offset.x, floor_y + mid, offset.y)) == 1 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let pix = imp_pixel(vec3<f32>(offset.x, floor_y + lo, offset.y));
    if pix.z < 0.5 {
        return r;
    }
    let px = vec2<i32>(floor(pix.xy));
    let c = imp_unproject(px);
    if c.w < 0.5 {
        return r;
    }
    let dist = length(c.xyz);
    let world = c.xyz + imp.origin.xyz;
    // A static surface the cover knows: its top, or the lower floor under a measured second level
    // (a step under a balcony is not a moving receiver); the same two texel reads.
    let static_under = nvf_rain_receiver(cover_image, world);
    let on_static = static_under.z > 0.5 && abs(world.y - static_under.x) <= DYN_STATIC_TOL;
    let s = imp_surface(px);
    r.state = imp_dynamic_rule(c.y - floor_y, length(c.xz - offset), DYN_ACROSS + imp_pixel_size(dist), dist, imp.near.y, on_static, s.ok, s.n.y);
    r.p = c.xyz;
    r.n = s.n;
    r.px = px;
    return r;
}

// No receiver over the column: the static path decides (the far tiers never search for one).
fn imp_no_receiver() -> Receiver {
    var r: Receiver;
    r.p = vec3<f32>(0.0);
    r.n = vec3<f32>(0.0, 1.0, 0.0);
    r.px = vec2<i32>(0);
    r.state = RECEIVER_STATIC;
    return r;
}

// Whether local place `q` on a far column shows (rain_impacts.rs `far_ground`'s `shows`): 1
// nothing nearer along its ray (the sky, or what shows lies beyond it), or above the screen's top;
// 0 something nearer or at it, or below the screen's bottom (the ground may lie there); -1 behind
// the camera or off the screen to a side.
fn imp_far_shows(q: vec3<f32>) -> i32 {
    let clip = imp.clip_from_local * vec4<f32>(q, 1.0);
    if clip.w <= 1.0e-3 {
        return -1;
    }
    let ndc = clip.xy / clip.w;
    if abs(ndc.x) >= 1.0 {
        return -1;
    }
    if ndc.y >= 1.0 {
        return 1;
    }
    if ndc.y <= -1.0 {
        return 0;
    }
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let seen = imp_unproject(vec2<i32>(floor(imp.viewport.xy + uv * imp.viewport.zw)));
    if seen.w < 0.5 {
        return 1;
    }
    let d = length(q);
    return select(0, 1, length(seen.xyz) > d + imp_tolerance(d, 1.0));
}

// Where a far column over (`offset`, local x, z) meets what the depth shows, past the cover grid's
// reach (rain_impacts.rs `far_ground`): its local height, or below NO_WATER for none. Searched by
// halving from FAR_UP over the camera (the column must show there) down to FAR_DOWN under it (it
// must not), FAR_STEPS times; the static path then checks the depth at the column agrees, so a
// change made by something standing in front (a wall, a rise) is rejected there. Cost: two to ten
// depth reads.
fn imp_far_ground(offset: vec2<f32>) -> f32 {
    var hi = FAR_UP;
    var lo = -FAR_DOWN;
    if imp_far_shows(vec3<f32>(offset.x, hi, offset.y)) != 1 || imp_far_shows(vec3<f32>(offset.x, lo, offset.y)) != 0 {
        return NO_WATER * 2.0;
    }
    for (var k = 0; k < FAR_STEPS; k += 1) {
        let mid = 0.5 * (hi + lo);
        let s = imp_far_shows(vec3<f32>(offset.x, mid, offset.y));
        if s < 0 {
            return NO_WATER * 2.0;
        }
        if s == 1 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    return 0.5 * (hi + lo);
}

// Whether rain reaches local place `p` by the depth alone, where the cover grid does not reach
// (rain_impacts.rs `far_open`): the column over it shows at FAR_OPEN_STEPS heights from
// FAR_OPEN_FIRST, each twice the last; a roof seen from above hides the lower ones, one seen from
// under it the higher ones [hypothesis: a roof between two heights seen edge on is missed, so a far
// splash may land under it]. 1 or 0.
fn imp_far_open(p: vec3<f32>) -> f32 {
    var h = FAR_OPEN_FIRST;
    for (var k = 0; k < FAR_OPEN_STEPS; k += 1) {
        if imp_far_shows(p + vec3<f32>(0.0, h, 0.0)) == 0 {
            return 0.0;
        }
        h = h * 2.0;
    }
    return 1.0;
}

// A moving receiver's kind at pixel `px`: by the thin surface buffer's material where the view has
// it and it holds data there, else neutral (KIND_DYN).
fn imp_dynamic_material(px: vec2<i32>) -> u32 {
    if imp.near.w < 0.5 {
        return KIND_DYN;
    }
    let t0 = textureLoad(surface_0, clamp(px, vec2<i32>(0), vec2<i32>(textureDimensions(surface_0)) - vec2<i32>(1)), 0);
    if nvf_surface_mark(t0) == 0u {
        return KIND_DYN;
    }
    let t1 = textureLoad(surface_1, clamp(px, vec2<i32>(0), vec2<i32>(textureDimensions(surface_1)) - vec2<i32>(1)), 0);
    return imp_material_kind(clamp(t0.b, 0.0, 1.0), nvf_surface_metallic(t1));
}

// A droplet's quad corner: a short streak from its `head` back along its velocity `vel` over the
// exposure, `wide` across and turned to the camera (`n`: the way it points when still); `q` 0 at
// the front, 1 at the back; `s` -1 or 1 across.
fn imp_droplet_corner(head: vec3<f32>, vel: vec3<f32>, n: vec3<f32>, wide: f32, q: f32, s: f32) -> vec3<f32> {
    let speed_now = length(vel);
    let way = select(n, vel / max(speed_now, 1.0e-4), speed_now > 1.0e-3);
    let front = head + way * (0.5 * wide);
    let back = head - vel * DROPLET_EXPOSURE - way * (0.5 * wide);
    let mid = 0.5 * (front + back);
    var side_way = cross(front - back, mid);
    if dot(side_way, side_way) < 1.0e-8 {
        side_way = cross(vec3<f32>(0.0, 1.0, 0.0), mid);
    }
    side_way = side_way * inverseSqrt(max(dot(side_way, side_way), 1.0e-12));
    return mix(front, back, q) + side_way * (s * 0.5 * wide);
}

// The game's fog share at distance `d` (rain_streaks.wesl `streak_fog_share`).
fn imp_fog_share(d: f32) -> f32 {
    let t = clamp((d - imp.fog.x) / max(imp.fog.y - imp.fog.x, 1.0), 0.0, 1.0);
    let power = select(1.0, imp.fog.z, imp.fog.z > 0.0);
    return select(0.0, pow(t, power), t > 0.0) * clamp(imp.fog.w, 0.0, 1.0);
}

fn imp_to_space(c: vec3<f32>) -> vec3<f32> {
    if imp.colour.w > 0.5 {
        return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / DISPLAY_GAMMA));
    }
    return max(c, vec3<f32>(0.0));
}

fn imp_from_space(c: vec3<f32>) -> vec3<f32> {
    if imp.colour.w > 0.5 {
        return pow(max(c, vec3<f32>(0.0)), vec3<f32>(DISPLAY_GAMMA));
    }
    return max(c, vec3<f32>(0.0));
}

@vertex
fn rain_impacts_vertex(@builtin(vertex_index) vertex: u32) -> ImpactOut {
    var out: ImpactOut;
    // A part not drawn: every corner at one point outside the clip volume.
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    out.colour = vec4<f32>(0.0);
    out.at = vec2<f32>(0.0);
    out.shape = vec4<f32>(0.0);
    // The near tier's slots first, VERTS vertices each (nine quads), then the far tiers' slots,
    // VERTS_FAR each (two quads: crown and foot, or a ring's two) (rain_impacts.rs `vertex_slot`).
    // NEAR_VERTS is a whole number of quads, so the corner is the vertex's own modulo 6 either way.
    var tier = 0u;
    var i = vertex / VERTS;
    var part = (vertex % VERTS) / 6u;
    if vertex >= NEAR_VERTS {
        let v = vertex - NEAR_VERTS;
        let j = v / VERTS_FAR;
        tier = 1u + j / TIER_SLOTS;
        i = j % TIER_SLOTS;
        part = (v % VERTS_FAR) / 6u;
    }
    let corner = vertex % 6u;
    if tier >= TIERS || f32(tier * TIER_SLOTS + i) >= imp.origin.w {
        return out;
    }
    let far = tier > 0u;
    // The tier's spacing against the near one's, and its seeds' salt.
    let scale = f32(1u << tier);
    let salt = TIER_SALT * tier;
    // The slot's home: the tier's lattice cell congruent to its index within the tier's region
    // about the camera (rain_impacts.rs `slot_cell`, `tier_base`): every tier fixed in the world.
    let side = max(i32(imp.lattice.w), 1);
    let sides = vec2<i32>(side);
    let k = vec2<i32>(i32(i % u32(side)), i32(i / u32(side)));
    var base = vec2<i32>(imp.lattice.xy);
    if tier == 1u {
        base = vec2<i32>(imp.tiers.xy);
    } else if far {
        base = vec2<i32>(imp.tiers.zw);
    }
    let cell = base + (((k - base) % sides) + sides) % sides;
    // Its cycle: a hashed phase, the clock (rain_impacts.rs `cycle_in`).
    let period = max(imp.clock.y, 1.0e-3);
    let t = imp.clock.x + imp_unit(imp_seed(cell, 0, 1u + salt), 0u) * period;
    let cycle = floor(t / period);
    let age = t - cycle * period;
    let seed = imp_seed(cell, i32(cycle) % WRAP_PERIODS, 2u + salt);
    if age >= LIFE_RING * 1.2 {
        return out;
    }
    // Whether it strikes this cycle: by the rain's share (a far slot's for its larger cell),
    // moved by the gust at its place.
    let rate = imp_tier_rate(imp.clock.z, tier);
    let strike = imp_unit(seed, 1u);
    if strike >= rate * (1.0 + imp.gust.w) {
        return out;
    }
    let home = (vec2<f32>(cell) + vec2<f32>(imp_unit(seed, 2u), imp_unit(seed, 3u))) * (imp.lattice.z * scale);
    let offset = home - imp.origin.xz;
    let across = length(offset);
    // The tier's ring (rain_impacts.rs `tier_band`): out to the reach times its scale, a far tier
    // only from where the finer one starts to fade.
    let outer = imp.near.x * scale;
    let inner = 0.5 * outer;
    if across > outer || (far && across < TIER_BLEND * inner) {
        return out;
    }
    let gust = nvf_wind_gust(home, imp.gust.xy, imp.gust.z, NO_RIPPLES);
    if strike >= rate * (1.0 + imp.gust.w * (2.0 * gust - 1.0)) {
        return out;
    }
    let vary = 0.8 + 0.4 * imp_unit(seed, 4u);
    let water = imp_water(home);
    // The cover's known top where the grid holds the place's own square (outside the grid's ring
    // `nvf_rain_known` is 0 and `nvf_rain_top` NO_TOP: the texel's place check). Not known: the
    // near tier guesses no splash (the falling rain draws there as before); a far tier finds the
    // ground in the depth, once it is sure the strike could still be drawn.
    let probe = vec3<f32>(home.x, 0.0, home.y);
    let known = nvf_rain_known(cover_image, probe) >= 0.5;
    var top = 0.0;
    if known {
        top = nvf_rain_top(cover_image, probe);
    } else {
        if !far || (water <= NO_WATER && age >= LIFE_SPLASH * vary) {
            return out;
        }
        let ground = imp_far_ground(offset);
        if ground <= NO_WATER {
            return out;
        }
        top = ground + imp.origin.y;
    }
    // Water whose surface stands above the known bottom rings; never a splash too.
    let on_water = water > NO_WATER && top < water + WATER_TOL;
    // Only a ring on water outlives a splash; the secondary droplets outlive the splash they leave.
    let life = select(LIFE_SPLASH, LIFE_RING, on_water) * (0.8 + 0.4 * imp_unit(seed, 4u));
    let secondary = part >= FIRST_SECONDARY;
    if secondary {
        // The cheap refusals before any depth read: none on water, past their life, past their
        // count at this distance, or where the cover's class there is neither hard nor metal.
        if on_water || age >= SECONDARY_LIFE * vary || part - FIRST_SECONDARY >= imp_secondary_count(imp_unit(seed, 30u), across) {
            return out;
        }
        if u32(clamp(round(nvf_rain_surface(cover_image, probe)), 0.0, 3.0)) < KIND_HARD {
            return out;
        }
    } else if age >= life {
        return out;
    }
    if on_water && part > 1u {
        return out;
    }

    // A moving receiver standing over the column takes the drop first (never a ring under it); a
    // steep face of one rejects the strike. The far tiers take the static top only.
    var receiver = imp_no_receiver();
    if !far {
        receiver = imp_dynamic(offset, select(top, water, on_water) - imp.origin.y);
    }
    if receiver.state == RECEIVER_REJECTED {
        return out;
    }
    let moving = receiver.state == RECEIVER_DYNAMIC;
    let dyn_life = LIFE_SPLASH * DYN_LIFE * vary;
    if moving && (part > 1u || age >= dyn_life) {
        return out;
    }
    let ring = on_water && !moving;
    if ring && imp_unit(seed, 6u) >= imp.clock.w {
        return out;
    }
    let a = age / select(life, dyn_life, moving);
    // A far splash stands for the impacts of its larger cell: larger, and its spray hangs farther.
    let tier_size = imp_tier_size(tier);

    // The receiver: what the scene shows there.
    var p = vec3<f32>(0.0);
    var n = vec3<f32>(0.0, 1.0, 0.0);
    if moving {
        // What the search found, seen; no spray hanging past its silhouette.
        p = receiver.p;
        n = receiver.n;
        let tu0 = imp_tangent(n);
        if imp_at_rim(p, n, tu0, cross(tu0, n), imp.look.y * DYN_SIZE * 0.5) {
            return out;
        }
    } else if ring {
        p = vec3<f32>(offset.x, water - imp.origin.y, offset.y);
        let pix = imp_pixel(p);
        if pix.z < 0.5 {
            return out;
        }
        // The water is not in the depth: what shows there must lie behind its surface.
        let seen = imp_unproject(vec2<i32>(floor(pix.xy)));
        let d = length(p);
        let facing = abs(p.y) / max(d, 1.0);
        if seen.w > 0.5 && length(seen.xyz) < d - imp_tolerance(d, facing) {
            return out;
        }
    } else {
        // The known top as the first guess; one step along the surface's plane to the home's
        // column; then the depth there must agree.
        let guess = vec3<f32>(offset.x, top - imp.origin.y, offset.y);
        let pix = imp_pixel(guess);
        if pix.z < 0.5 {
            return out;
        }
        let first = imp_surface_within(vec2<i32>(floor(pix.xy)), select(SILHOUETTE, FAR_SILHOUETTE, far));
        if !first.ok || first.n.y < STEEP_FROM {
            return out;
        }
        let y = first.p.y - (first.n.x * (offset.x - first.p.x) + first.n.z * (offset.y - first.p.z)) / first.n.y;
        if abs(y - guess.y) > TOP_TOL {
            return out;
        }
        p = vec3<f32>(offset.x, y, offset.y);
        let pix2 = imp_pixel(p);
        if pix2.z < 0.5 {
            return out;
        }
        let seen = imp_unproject(vec2<i32>(floor(pix2.xy)));
        let d = length(p);
        let facing = abs(dot(p, first.n)) / max(d, 1.0);
        if seen.w < 0.5 || abs(length(seen.xyz) - d) > imp_tolerance(d, facing) {
            return out;
        }
        n = first.n;
        // Spray hanging past a roof's or a ledge's rim would float: none there.
        let tu0 = imp_tangent(n);
        if imp_at_rim(p, n, tu0, cross(tu0, n), imp.look.y * tier_size) {
            return out;
        }
    }
    let dist = length(p);
    if dist < 1.0 {
        return out;
    }
    // Lifted off the surface against the depth test, more with distance.
    let lift = 0.6 + dist * 0.0015;
    let at = p + n * lift;
    // Out of the rain: no impact; soft across a roof's rim. A far tier where the grid knows the
    // place: its coarse path (a quarter of the reads); past the grid: the depth's column alone.
    var open = 1.0;
    if !far {
        open = nvf_rain_open(cover_image, at + imp.origin.xyz, imp.air.xy);
    } else if known {
        open = nvf_rain_open_coarse(cover_image, at + imp.origin.xyz, imp.air.xy);
    } else {
        open = imp_far_open(p);
    }
    if open <= 0.02 {
        return out;
    }
    // The receiver's kind: a moving receiver by its material (the surface buffer where bound,
    // else neutral); water rings; a puddle where the wet pass draws one (nvforever::rain_puddle,
    // its flatness and reach, the standing water there as the wet pass mixes it: the ground's map
    // where it stands for the place, off its own surface only as far as the strike is open, else
    // the weather-wide stores), as likely as the puddle covers the place; else what the cover's
    // ray hit there (metal apart).
    var cover_class = 0u;
    var in_puddle = false;
    var material = KIND_DYN;
    var held = vec3<f32>(0.0);
    if moving {
        material = imp_dynamic_material(receiver.px);
    } else if !ring {
        // Past the cover grid (a far tier's ground found in the depth) no class is known: the dull
        // look, soil's [design: most open ground about the camera is soil].
        cover_class = KIND_ABSORBENT;
        if known {
            cover_class = u32(clamp(round(nvf_rain_surface(cover_image, probe)), 0.0, 3.0));
        }
        held = wet_ground_map(ground_map, ground_sampler, imp.ground, p + imp.origin.xyz, n, top, open);
        let w = clamp(mix(clamp(imp.wet.x, 0.0, 1.0), held.y, held.z), 0.0, 1.0);
        if w > 0.0 {
            let pool = wet_puddle(home, w).x * smoothstep(FLAT_FROM, FLAT_TO, n.y) * (1.0 - smoothstep(PUDDLE_FADE, PUDDLE_FAR, dist));
            in_puddle = imp_unit(seed, 7u) < pool;
        }
    }
    let kind = imp_kind(receiver.state, ring, material, cover_class, in_puddle);
    let kind_look = imp_kind_look(kind);
    let tone = imp_kind_tone(kind);
    // Parts a kind does not draw: a crown it has none of, droplets past its count, a puddle's or a
    // moving receiver's foot (the puddle's rings are the wet pass's), secondary droplets but from a
    // hard or metal strike.
    let hard = kind == KIND_HARD || kind == KIND_METAL;
    if !ring && ((part == 0u && kind_look.x <= 0.0) || (part == 1u && kind_look.z <= 0.0) || (part >= 2u && part < FIRST_SECONDARY && f32(part - 2u) >= kind_look.w) || (secondary && !hard)) {
        return out;
    }
    // The tier's ring cross-faded with its neighbours' (their shares sum to 1 in each band).
    let band = (1.0 - smoothstep(TIER_BLEND * outer, outer, across)) * select(1.0, smoothstep(TIER_BLEND * inner, inner, across), far);
    let fade = open * smoothstep(0.0, imp.near.y, dist) * band * smoothstep(STEEP_FROM, STEEP_TO, n.y);
    var alpha = clamp(imp.look.x, 0.0, 1.0) * fade * (1.0 - imp_fog_share(dist));
    if alpha <= 1.0e-4 {
        return out;
    }
    let pixel = imp_pixel_size(dist);
    let fewest = imp.look.w * pixel;
    let size = imp.look.y * (0.7 + 0.6 * imp_unit(seed, 5u)) * select(1.0, DYN_SIZE, moving) * tier_size * tone.z;
    // A basis on the surface.
    let tu = imp_tangent(n);
    let tv = cross(tu, n);
    // The quad's corners: s across, q along (0 or 1).
    let q = select(0.0, 1.0, corner == 2u || corner == 3u || corner == 5u);
    let s = select(-1.0, 1.0, corner == 1u || corner == 4u || corner == 5u);
    var pos = at;
    var tint = TINT;
    if ring {
        // Thin rings growing out from the place, the second smaller and later.
        var r = imp.look.z * (0.7 + 0.6 * imp_unit(seed, 5u)) * tier_size;
        var grow = a;
        var share = RING_SHARE;
        if part == 0u {
            grow = (age - RING_DELAY) / max(life - RING_DELAY, 1.0e-3);
            if grow <= 0.0 {
                return out;
            }
            r *= 0.6;
            share = INNER_SHARE;
        }
        let radius = max(r * (0.12 + 0.88 * sqrt(grow)), 0.5);
        // Seen at a slant the ring's near and far sides are thinner on the screen.
        let line_px = fewest / max(abs(dot(normalize(p), n)), 0.15);
        let line = max(RING_LINE, line_px);
        alpha *= share * pow(1.0 - grow, 1.5) * (RING_LINE / line);
        pos = at + tu * (s * radius) + tv * ((2.0 * q - 1.0) * radius);
        out.at = vec2<f32>(s, 2.0 * q - 1.0);
        out.shape = vec4<f32>(3.0, clamp(line / radius, 0.02, 0.5), 0.0, 0.0);
        tint = TINT_RING;
    } else if part == 0u {
        // The crown: a sheet of spray rising along the normal, turned to the camera about it.
        var side_way = cross(n, p);
        let facing = length(side_way) / max(dist, 1.0);
        if dot(side_way, side_way) < 1.0e-6 {
            side_way = tu;
        }
        side_way = normalize(side_way);
        // A far one flatter: it stands for several low crowns, not one tall one.
        let height = size * kind_look.y * (0.35 + 0.65 * sqrt(a)) * select(1.0, FAR_FLAT, far);
        let width = size * (0.5 + 0.7 * sqrt(a)) * select(1.0, DYN_TIGHT, kind == KIND_DYN_SMOOTH || kind == KIND_METAL);
        let h = max(height, fewest);
        let w = max(width, fewest);
        alpha *= CROWN_SHARE * kind_look.x * pow(1.0 - a, 1.5) * smoothstep(0.0, 0.08, a) * smoothstep(0.1, 0.4, facing) * (height / h) * (width / w);
        pos = at + side_way * (s * 0.5 * w) + n * (q * h);
        out.at = vec2<f32>(s, q);
        out.shape = vec4<f32>(0.0);
    } else if part == 1u {
        // The foot: spray spreading flat over the surface; on soil a small dark puff, on a rough
        // moving receiver (cloth) a faint dark fleck.
        let dust = kind == KIND_ABSORBENT || kind == KIND_DYN_ROUGH;
        // Soil already wet lays its dust: the foot is plain spray there.
        let moist = max(clamp(mix(imp.wet.y, held.x, held.z), 0.0, 1.0), clamp(mix(imp.wet.x, held.y, held.z), 0.0, 1.0));
        let laid = select(0.0, smoothstep(DUST_DAMP_FROM, DUST_DAMP_FULL, moist), kind == KIND_ABSORBENT);
        let radius = max(size * mix(select(1.0, DUST_SIZE, dust), 1.0, laid) * (0.3 + 0.8 * a), fewest);
        alpha *= FOOT_SHARE * kind_look.z * pow(1.0 - a, 1.5);
        tint = select(TINT, mix(DUST_TINT, TINT, laid), dust);
        pos = at + tu * (s * radius) + tv * ((2.0 * q - 1.0) * radius);
        out.at = vec2<f32>(s, 2.0 * q - 1.0);
        // z: the dimple's darkening in its core, on soil and a rough receiver.
        out.shape = vec4<f32>(1.0, 0.0, select(0.0, DIMPLE_DARK, dust), 0.0);
    } else if !secondary {
        // A droplet thrown up and out, pulled down and pushed by the wind.
        let j = part - 2u;
        let turn = TAU * imp_unit(seed, 10u + j);
        let rise = 0.9 + 0.5 * imp_unit(seed, 13u + j);
        let speed = DROPLET_SPEED * select(1.0, HARD_SPEED, hard) * (0.6 + 0.8 * imp_unit(seed, 16u + j));
        let out_way = tu * cos(turn) + tv * sin(turn);
        let wind = vec3<f32>(imp.air.z, 0.0, imp.air.w) * DROPLET_WIND;
        let v0 = speed * (cos(rise) * out_way + sin(rise) * n) + wind;
        let g = vec3<f32>(0.0, -GRAVITY, 0.0);
        let head = at + v0 * age + 0.5 * g * age * age;
        // Back below the surface: gone.
        if dot(head - at, n) < -1.0 {
            return out;
        }
        let radius = DROPLET_SIZE * (0.6 + 0.8 * imp_unit(seed, 19u + j));
        let wide = max(2.0 * radius, fewest);
        alpha *= DROPLET_SHARE * (1.0 - a) * (2.0 * radius / wide);
        tint = DROPLET_TINT;
        pos = imp_droplet_corner(head, v0 + g * age, n, wide, q, s);
        out.at = vec2<f32>(s, 2.0 * q - 1.0);
        out.shape = vec4<f32>(2.0, 0.0, 0.0, 0.0);
    } else {
        // A secondary droplet: later, lower, smaller, off the crown's rim, spread round it; a
        // closed-form arc from the seed and the age (no state), gone back at the surface, and it
        // spawns nothing. Faded out between SECONDARY_MID and SECONDARY_FAR.
        let j = part - FIRST_SECONDARY;
        let flight = age - SECONDARY_DELAY;
        if flight <= 0.0 {
            return out;
        }
        let span = max(SECONDARY_LIFE * vary - SECONDARY_DELAY, 1.0e-3);
        let turn = TAU * (f32(j) + 0.8 * imp_unit(seed, 31u + j)) / f32(MAX_SECONDARY);
        let rise = SECONDARY_RISE_LOW + SECONDARY_RISE_SPAN * imp_unit(seed, 35u + j);
        let speed = SECONDARY_SPEED * (0.7 + 0.6 * imp_unit(seed, 39u + j));
        let out_way = tu * cos(turn) + tv * sin(turn);
        let wind = vec3<f32>(imp.air.z, 0.0, imp.air.w) * DROPLET_WIND;
        let v0 = speed * (cos(rise) * out_way + sin(rise) * n) + wind;
        let g = vec3<f32>(0.0, -GRAVITY, 0.0);
        let head = at + out_way * (0.4 * size) + v0 * flight + 0.5 * g * flight * flight;
        if dot(head - at, n) < -1.0 {
            return out;
        }
        let radius = SECONDARY_SIZE * (0.7 + 0.6 * imp_unit(seed, 43u + j));
        let wide = max(2.0 * radius, fewest);
        let tier_fade = 1.0 - smoothstep(SECONDARY_MID, SECONDARY_FAR, across);
        alpha *= SECONDARY_SHARE * tier_fade * clamp(1.0 - flight / span, 0.0, 1.0) * (2.0 * radius / wide);
        tint = DROPLET_TINT;
        pos = imp_droplet_corner(head, v0 + g * flight, n, wide, q, s);
        out.at = vec2<f32>(s, 2.0 * q - 1.0);
        out.shape = vec4<f32>(2.0, 0.0, 0.0, 0.0);
    }
    alpha = clamp(alpha, 0.0, 1.0);
    if alpha <= 1.0e-4 {
        return out;
    }
    out.position = imp.clip_from_local * vec4<f32>(pos, 1.0);
    // The colour: the fog's, lifted, back to the fog's with distance; the flash and the lamps near
    // by on top (linear, as the streaks take them). The lamps once for the whole splash, at its
    // foot with its surface's side, so the crown, the foot and every droplet thrown agree.
    // The spray's own light before its lift (linear): the fog colour (the light all about), toward
    // the ground's tone by the kind, times the kind's light and the scene's share (`flash.w`); back
    // to the fog colour itself with distance. A hard face without Physical lighting: the fog colour,
    // as before.
    let fog = imp_fog_share(dist);
    let fog_c = imp_to_space(imp.colour.rgb);
    let own = mix(imp.colour.rgb, dot(imp.colour.rgb, LUMA) * EARTH, tone.y) * (tone.x * max(imp.flash.w, 0.0));
    let c = imp_from_space(mix(imp_to_space(own) * tint, fog_c, fog));
    let over = select(alpha, pow(alpha, DISPLAY_OPACITY), imp.colour.w > 0.5);
    let local_light = nvf_rain_light_facing(light_table, at + imp.origin.xyz, -at / max(length(at), 1.0e-3), n).colour * LAMP_GAIN;
    out.colour = vec4<f32>((c + max(imp.flash.rgb, vec3<f32>(0.0)) + max(local_light, vec3<f32>(0.0))) * over, over);
    return out;
}

@fragment
fn rain_impacts_fragment(in: ImpactOut) -> @location(0) vec4<f32> {
    // Every share clamped at 0: past a quad's edge under MSAA it would turn negative and draw black.
    let x = in.at.x;
    let y = in.at.y;
    var v = 0.0;
    if in.shape.x < 0.5 {
        // The crown: two thin walls of spray opening upwards, a low glow at the foot.
        let wall = 0.3 + 0.55 * clamp(y, 0.0, 1.0);
        let e = (abs(x) - wall) / 0.22;
        let rim = clamp(1.0 - e * e, 0.0, 1.0) * clamp(1.0 - y, 0.0, 1.0);
        let foot = clamp(1.0 - x * x, 0.0, 1.0) * clamp(1.0 - y * 4.0, 0.0, 1.0);
        v = max(rim, 0.5 * foot);
    } else if in.shape.x < 1.5 {
        // The foot: a soft disc of spray under a brighter rim. On soil (and a rough receiver) its
        // core also covers what lies under it without adding light (`shape.z`): a dimple darker
        // than the ground whatever the exposure, lighter at its rim.
        let r = sqrt(x * x + y * y);
        let e = (r - 0.7) / 0.3;
        let lit = clamp(clamp(1.0 - e * e, 0.0, 1.0) + FOOT_FILL * clamp(1.0 - r * r, 0.0, 1.0), 0.0, 1.0);
        let core = clamp(in.shape.z, 0.0, 1.0) * (1.0 - smoothstep(0.0, 0.75, r));
        return vec4<f32>(in.colour.rgb * lit, in.colour.a * clamp(lit + core, 0.0, 1.0));
    } else if in.shape.x < 2.5 {
        // A droplet: soft across, soft at its ends.
        v = clamp(1.0 - x * x, 0.0, 1.0) * clamp(1.0 - y * y, 0.0, 1.0);
    } else {
        // A ring: a thin line at its radius.
        let line = max(in.shape.y, 0.02);
        let r = sqrt(x * x + y * y);
        let e = (r - (1.0 - line)) / line;
        v = clamp(1.0 - e * e, 0.0, 1.0);
    }
    return in.colour * clamp(v, 0.0, 1.0);
}
