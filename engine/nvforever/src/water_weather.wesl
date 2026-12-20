// Open water in the weather (water_weather.rs; docs/design/weather-wind.md): what the shared wind,
// its gusts and the rain do to a lake, a river or a pool. Imported as `nvforever::water_weather` by
// the water surface (water.wesl), which binds the noise texture and calls these with its own
// values; water_weather.rs holds the same functions for the CPU, line for line, and its tests
// compare the two. No bindings and no second weather state: the wind comes from the frame's
// globals (wind_field.rs NvfWind), the rain from the water material's `weather.x`.
//
// - A sea state: the wind's strength as a continuous Beaufort number (`nvf_water_beaufort`), from
//   which the authored layers' slope gain, the fine layer's chop, a wind wave layer carried by the
//   gusts' displacement, the surf on the shore and the whitecaps follow [design; after Weick and
//   Zhou, "Simulating Tropical Weather in Far Cry 6", GDC 2022, slide 123 / guide section 50: a
//   Beaufort state plus the wind's direction drives the water; no code or numbers taken].
// - Cat's-paws: the gust field every plant reads (nvforever::wind_field `nvf_wind_gust`, at the
//   same carried displacement as tree.wesl) roughens the surface in its gusts and calms it in its
//   lulls, so a gust front crossing a lake shows as a dimmer, rougher band moving with the wind
//   [NVForever adaptation].
// - Roughness the normals cannot show (too fine for the pixel, or rain): it lowers the reflected
//   share and widens the sun's highlight, so detail fades into roughness with distance instead of
//   sparkling [NVForever adaptation].
// - Surf: the shoreline wash (water.wesl `shoreline_foam`, laid out by the bed's depth under the
//   surface, guide section 53's shore-distance idea) reaches further and foams more with the sea
//   state, more where the wind blows onto the shore [design; after guide section 53, slide 135; no
//   code or numbers taken].
//
// Units: game units (about 70 a metre); places in game (x, y) where named `g`, Bevy (x, z)
// otherwise. An engineering choice of NVForever's own, not the original game's [design].

import nvforever::wind_field::nvf_wind_gust;

// The wind: the gusts' speed at strength 1 (wind_field.rs GUST_SPEED, units a second), the units a
// metre, the empirical Beaufort relation v = 0.836 B^(3/2) m/s [documented: the WMO's Beaufort
// scale relation] and the highest number used.
const NVF_WATER_GUST_SPEED: f32 = 1700.0;
const NVF_WATER_UNITS_PER_METRE: f32 = 70.0;
const NVF_WATER_BEAUFORT_K: f32 = 0.836;
const NVF_WATER_BEAUFORT_MOST: f32 = 12.0;
// The authored layers' slope gain: NVF_WATER_CALM_GAIN in a calm, 1 at NVF_WATER_NEUTRAL (a
// gentle breeze: the usual weather's wind is about 3.2), then NVF_WATER_GAIN_PER a level up to
// NVF_WATER_GAIN_MOST [design].
const NVF_WATER_CALM_GAIN: f32 = 0.45;
const NVF_WATER_NEUTRAL: f32 = 3.0;
const NVF_WATER_GAIN_PER: f32 = 0.25;
const NVF_WATER_GAIN_MOST: f32 = 2.6;
// The fine layer's extra share at full chop, and the levels over which the chop comes in [design].
const NVF_WATER_CHOP_FINE: f32 = 0.6;
const NVF_WATER_CHOP_FROM: f32 = 3.0;
const NVF_WATER_CHOP_TO: f32 = 8.0;
// The wind wave layer: its repeat (units), the share of the gusts' carried displacement it travels
// by (the gusts' period times it is a whole number of repeats, so the wrap does not show), its
// amplitude at most and the levels over which it comes in [design].
const NVF_WATER_WAVE_SCALE: f32 = 512.0;
const NVF_WATER_WAVE_CARRY: f32 = 0.0625;
const NVF_WATER_WAVE_AMP: f32 = 0.5;
const NVF_WATER_WAVE_FROM: f32 = 1.5;
const NVF_WATER_WAVE_TO: f32 = 9.0;
// What a river (its current kept) and placed water (a pool, a trough) take of the wind [design].
const NVF_WATER_RIVER_SHARE: f32 = 0.35;
const NVF_WATER_PLACED_SHARE: f32 = 0.4;
// Wave detail (units) whose gain is drawn whole only while a pixel resolves it (the puddles'
// rule, rain_optics `nvf_optics_resolve`: whole from 4 pixels across, none below 2) [design].
const NVF_WATER_DETAIL: f32 = 48.0;
const NVF_WATER_RESOLVE_FROM: f32 = 2.0;
const NVF_WATER_RESOLVE_TO: f32 = 4.0;
// Cat's-paws: shown from NVF_WATER_PAW_FROM to NVF_WATER_PAW_TO levels, to NVF_WATER_PAW_STORM of
// that in a storm (from NVF_WATER_PAW_FADE_FROM to NVF_WATER_PAW_FADE_TO, where all is rough);
// their roughness and their slope gain at a gust's crest [design].
const NVF_WATER_PAW_FROM: f32 = 0.5;
const NVF_WATER_PAW_TO: f32 = 2.0;
const NVF_WATER_PAW_FADE_FROM: f32 = 5.0;
const NVF_WATER_PAW_FADE_TO: f32 = 8.0;
const NVF_WATER_PAW_STORM: f32 = 0.5;
const NVF_WATER_PAW_ROUGH: f32 = 0.45;
const NVF_WATER_PAW_GAIN: f32 = 0.3;
// Roughness: the sea state's at most and its levels, the rain's at most; how much roughness 1
// takes off the reflected share, and the highlight's exponent it leaves [design].
const NVF_WATER_SEA_ROUGH: f32 = 0.5;
const NVF_WATER_SEA_ROUGH_FROM: f32 = 2.0;
const NVF_WATER_SEA_ROUGH_TO: f32 = 9.0;
const NVF_WATER_RAIN_ROUGH: f32 = 0.45;
const NVF_WATER_ROUGH_DIM: f32 = 0.4;
const NVF_WATER_ROUGH_SPEC: f32 = 0.25;
// Surf: the levels over which it comes in, its share with the wind blowing off the shore, how much
// further up the shallows the wash reaches (units of depth), how much wider and how much more foam
// at full surf [design].
const NVF_WATER_SURF_FROM: f32 = 1.0;
const NVF_WATER_SURF_TO: f32 = 6.0;
const NVF_WATER_SURF_OFFSHORE: f32 = 0.35;
const NVF_WATER_SURF_REACH: f32 = 14.0;
const NVF_WATER_SURF_WIDTH: f32 = 3.0;
const NVF_WATER_SURF_FOAM: f32 = 1.2;
// Whitecaps on open cell water: the levels over which they come in ("scattered" to "frequent"
// white horses at force 3 to 4 [documented: the Beaufort scale's sea descriptions]), the noise's
// repeat (units; a whole number of repeats in the carried wrap), the noise level a cap starts at
// with few and with many caps, the soft edge and the most a cap covers [design].
const NVF_WATER_CAPS_FROM: f32 = 3.0;
const NVF_WATER_CAPS_TO: f32 = 6.0;
const NVF_WATER_CAPS_SCALE: f32 = 128.0;
const NVF_WATER_CAP_HIGH: f32 = 0.97;
const NVF_WATER_CAP_LOW: f32 = 0.78;
const NVF_WATER_CAP_SOFT: f32 = 0.08;
const NVF_WATER_CAPS_MOST: f32 = 0.5;
const NVF_WATER_CAPS_MEAN: f32 = 0.25;

// The wind's strength (0-1, globals.nvf_wind.w) as a continuous Beaufort number, 0 to
// NVF_WATER_BEAUFORT_MOST.
fn nvf_water_beaufort(strength: f32) -> f32 {
    let v = max(strength, 0.0) * NVF_WATER_GUST_SPEED / NVF_WATER_UNITS_PER_METRE;
    return min(pow(max(v / NVF_WATER_BEAUFORT_K, 1.0e-6), 2.0 / 3.0), NVF_WATER_BEAUFORT_MOST);
}

// The gain on the authored layers' slopes at sea state `b`.
fn nvf_water_sea_gain(b: f32) -> f32 {
    if b <= NVF_WATER_NEUTRAL {
        return mix(NVF_WATER_CALM_GAIN, 1.0, max(b, 0.0) / NVF_WATER_NEUTRAL);
    }
    return min(1.0 + NVF_WATER_GAIN_PER * (b - NVF_WATER_NEUTRAL), NVF_WATER_GAIN_MOST);
}

// The fine layer's extra share at sea state `b`, 0 to NVF_WATER_CHOP_FINE.
fn nvf_water_chop(b: f32) -> f32 {
    return NVF_WATER_CHOP_FINE * smoothstep(NVF_WATER_CHOP_FROM, NVF_WATER_CHOP_TO, b);
}

// The wind wave layer's amplitude at sea state `b`, 0 to NVF_WATER_WAVE_AMP.
fn nvf_water_wave_amp(b: f32) -> f32 {
    return NVF_WATER_WAVE_AMP * smoothstep(NVF_WATER_WAVE_FROM, NVF_WATER_WAVE_TO, b);
}

// The share of the wind a surface takes: `river` 1 on a river's current, `placed` 1 on placed
// water; 1 on a lake.
fn nvf_water_share(river: f32, placed: f32) -> f32 {
    if river > 0.5 {
        return NVF_WATER_RIVER_SHARE;
    }
    if placed > 0.5 {
        return NVF_WATER_PLACED_SHARE;
    }
    return 1.0;
}

// The gusts' carried displacement (Bevy x, z, within the gusts' period) as game (x, y), times
// NVF_WATER_WAVE_CARRY.
fn nvf_water_carried(carried: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(carried.x, -carried.y) * NVF_WATER_WAVE_CARRY;
}

// The wind wave layer as water.wesl `layer_slope` takes a layer with time 1: xy the texture
// offset, z the texture repeats a unit, w `amplitude`. The pattern travels with the gusts.
fn nvf_water_wave_layer(carried: vec2<f32>, amplitude: f32) -> vec4<f32> {
    let z = 1.0 / NVF_WATER_WAVE_SCALE;
    return vec4<f32>(-nvf_water_carried(carried) * z, z, amplitude);
}

// Where the whitecaps' noise is read for game place `g`: it travels with the wind waves.
fn nvf_water_caps_uv(g: vec2<f32>, carried: vec2<f32>) -> vec2<f32> {
    return (g - nvf_water_carried(carried)) / NVF_WATER_CAPS_SCALE;
}

// The world units a pixel covers at game place `g`. Derivatives: call in uniform control flow.
fn nvf_water_footprint(g: vec2<f32>) -> f32 {
    return max(length(dpdx(g)), length(dpdy(g)));
}

// How much of a detail `feature` units across is drawn where a pixel covers `footprint` units.
fn nvf_water_resolve(feature: f32, footprint: f32) -> f32 {
    if footprint <= 0.0 {
        return 1.0;
    }
    return smoothstep(NVF_WATER_RESOLVE_FROM, NVF_WATER_RESOLVE_TO, feature / footprint);
}

// A gust's say on the surface at sea state `b`: -1 a lull to 1 a gust's crest (`gust` 0..1, the
// gust field's), scaled by how much cat's-paws show at that state.
fn nvf_water_paw(gust: f32, b: f32) -> f32 {
    let shows = smoothstep(NVF_WATER_PAW_FROM, NVF_WATER_PAW_TO, b)
        * mix(1.0, NVF_WATER_PAW_STORM, smoothstep(NVF_WATER_PAW_FADE_FROM, NVF_WATER_PAW_FADE_TO, b));
    return (2.0 * clamp(gust, 0.0, 1.0) - 1.0) * shows;
}

// The slope gain the waves take within the gust pattern (`paw`, `share` the surface's).
fn nvf_water_paw_gain(paw: f32, share: f32) -> f32 {
    return 1.0 + NVF_WATER_PAW_GAIN * clamp(paw, -1.0, 1.0) * share;
}

// The roughness beyond what the normals show, 0..1: the sea state's and the gust's (times the
// surface's `share` of the wind) and the rain's (`rain` 0..1 on the water).
fn nvf_water_rough(b: f32, paw: f32, rain: f32, share: f32) -> f32 {
    let sea = NVF_WATER_SEA_ROUGH * smoothstep(NVF_WATER_SEA_ROUGH_FROM, NVF_WATER_SEA_ROUGH_TO, b);
    let wind = (sea + NVF_WATER_PAW_ROUGH * clamp(paw, -1.0, 1.0)) * share;
    return clamp(wind + NVF_WATER_RAIN_ROUGH * clamp(rain, 0.0, 1.0), 0.0, 1.0);
}

// The reflected share `fr` on a surface of roughness `rough`.
fn nvf_water_dim(fr: f32, rough: f32) -> f32 {
    return fr * (1.0 - NVF_WATER_ROUGH_DIM * clamp(rough, 0.0, 1.0));
}

// The sun's highlight on a surface of roughness `rough` for the type's `shininess`: x the exponent,
// y the scale that keeps the lobe's energy (normalized Blinn-Phong's (n + 2) / 2pi, as a ratio),
// at most 1.
fn nvf_water_highlight(shininess: f32, rough: f32) -> vec2<f32> {
    let n = max(shininess, 1.0);
    let wide = max(n * mix(1.0, NVF_WATER_ROUGH_SPEC, clamp(rough, 0.0, 1.0)), 1.0);
    return vec2<f32>(wide, (wide + 2.0) / (n + 2.0));
}

// The surf on the shore 0..1 at sea state `b`; `onshore` the cosine between the wind's way and the
// way up the shore.
fn nvf_water_surf(b: f32, onshore: f32) -> f32 {
    let toward = mix(NVF_WATER_SURF_OFFSHORE, 1.0, clamp(onshore, 0.0, 1.0));
    return clamp(smoothstep(NVF_WATER_SURF_FROM, NVF_WATER_SURF_TO, b) * toward, 0.0, 1.0);
}

// A whitecap's cover 0..NVF_WATER_CAPS_MOST: `h` the caps' noise 0..1 at the place, `b` the sea
// state, `gust` the gust field's 0..1, `resolve` how much of a cap the pixel holds. Where the pixel
// holds none, the caps' mean cover (NVF_WATER_CAPS_MEAN of the amount) stands for them: a stormy
// lake whitens evenly in the distance instead of sparkling.
fn nvf_water_whitecap(h: f32, b: f32, gust: f32, resolve: f32) -> f32 {
    let amount = min(smoothstep(NVF_WATER_CAPS_FROM, NVF_WATER_CAPS_TO, b) * (0.6 + 0.8 * clamp(gust, 0.0, 1.0)), 1.0);
    if amount <= 0.0 {
        return 0.0;
    }
    let start = mix(NVF_WATER_CAP_HIGH, NVF_WATER_CAP_LOW, amount);
    let sharp = smoothstep(start, start + NVF_WATER_CAP_SOFT, clamp(h, 0.0, 1.0));
    return NVF_WATER_CAPS_MOST * amount * mix(NVF_WATER_CAPS_MEAN * amount, sharp, clamp(resolve, 0.0, 1.0));
}

// The gust at Bevy place `xz` for a viewer `distance` away: the plants' own field
// (nvforever::wind_field `nvf_wind_gust`) at the carried displacement `carried` (globals.nvf_drift.xy)
// and the wind's `strength`, as tree.wesl reads it.
fn nvf_water_gust(xz: vec2<f32>, carried: vec2<f32>, strength: f32, distance: f32) -> f32 {
    return nvf_wind_gust(xz, carried, strength, distance);
}
