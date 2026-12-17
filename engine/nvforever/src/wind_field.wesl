// The shared gust field (wind_field.rs, docs/design/weather-wind.md): how hard the wind blows
// at a place now, against the weather's mean. Imported as `nvforever::wind_field` by every
// shader that moves something in the wind, so a gust that crosses a field of grass reaches the
// trees and the next grass type at the same moment. wind_field.rs holds the same functions for
// the CPU, line for line; its tests compare the two.
//
// The pattern is fixed in the world and carried by the wind's accumulated displacement: a place
// reads the noise at (position - displacement). A change of wind speed or heading changes how
// fast and which way the pattern moves from then on and never where it is.
//
// The bands' spacings are fixed powers of two. Weather and distance change how the bands are
// mixed, never their spacing, so a change of either leaves the crests where they are.
//
// No imports, conditions or bindings here: the file is also compiled alone by the tests.

// Every band repeats after this many units (2^18), and the displacement is kept within it.
const NVF_WIND_PERIOD: f32 = 262144.0;
// The bands' lattice spacings (game units): the gust fronts, their inner structure, ripples.
const NVF_WIND_LARGE: f32 = 4096.0;
const NVF_WIND_MID: f32 = 1024.0;
const NVF_WIND_FINE: f32 = 256.0;
// The distance over which the ripples go, before they are too small on the screen to hold still.
const NVF_WIND_FINE_NEAR: f32 = 1500.0;
const NVF_WIND_FINE_FAR: f32 = 4000.0;

// A lattice point's value, -1 to 1.
fn nvf_wind_hash(x: i32, y: i32, seed: u32) -> f32 {
    var h = (bitcast<u32>(x) * 0x27d4eb2du) ^ (bitcast<u32>(y) * 0x165667b1u) ^ (seed * 0x9e3779b9u);
    h = (h ^ (h >> 15u)) * 0x85ebca6bu;
    h = (h ^ (h >> 13u)) * 0xc2b2ae35u;
    h = h ^ (h >> 16u);
    return f32(h >> 8u) / 8388608.0 - 1.0;
}

// One band of smooth value noise, -1 to 1, repeating every NVF_WIND_PERIOD.
fn nvf_wind_band(p: vec2<f32>, spacing: f32, seed: u32) -> f32 {
    let q = p / spacing;
    let c = floor(q);
    let f = q - c;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let period = i32(NVF_WIND_PERIOD / spacing);
    let x0 = ((i32(c.x) % period) + period) % period;
    let y0 = ((i32(c.y) % period) + period) % period;
    let x1 = (x0 + 1) % period;
    let y1 = (y0 + 1) % period;
    let low = mix(nvf_wind_hash(x0, y0, seed), nvf_wind_hash(x1, y0, seed), u.x);
    let high = mix(nvf_wind_hash(x0, y1, seed), nvf_wind_hash(x1, y1, seed), u.x);
    return mix(low, high, u.y);
}

// How far the wind has carried the pattern at `time` (the globals' seconds, which wrap after an
// hour). `drift`: xy the displacement at `anchor`, zw the velocity since (Bevy world x, z).
fn nvf_wind_drift(drift: vec4<f32>, anchor: f32, time: f32) -> vec2<f32> {
    var dt = time - anchor;
    if dt < -1800.0 {
        dt += 3600.0;
    } else if dt > 1800.0 {
        dt -= 3600.0;
    }
    return drift.xy + drift.zw * dt;
}

// How hard a plant is pushed, 0 to about 1: what trees, shrubs and placed plants lean by, so all
// of them answer one gust alike. Stronger in the middle of the range than the strength itself, so
// a usual breeze shows; a lull lets a plant nearly stand up, a gust's crest lays it over.
fn nvf_wind_push(strength: f32, gust: f32) -> f32 {
    return pow(max(strength, 0.0), 0.75) * (0.08 + 0.92 * gust);
}

// A tree's own slow sway within its lean, -1 to 1: x along the wind, y across it. Every tree with
// wood (SpeedTrees, placed Joshua trees and yuccas) takes it, and no grass or shrub does: the
// gust that crosses a field is one for all, the beat a trunk swings on is the tree's. `place`: the
// tree's origin (Bevy world x, z), its phase, one for the whole tree: never a vertex's place, or the
// wood would ripple. `height` (game units): the taller the slower [design: about 2.6 s a swing at
// 240 units, 4.7 s at 800; a real tree's falls with its size alike].
fn nvf_tree_sway(place: vec2<f32>, height: f32, time: f32) -> vec2<f32> {
    let phase = 6.2831853 * fract(dot(place, vec2<f32>(0.00213, 0.00347)));
    let rate = 6.2831853 * 6.0 / sqrt(clamp(height, 100.0, 2500.0));
    let along = 0.7 * sin(rate * time + phase) + 0.3 * sin(1.618 * rate * time + 2.3 * phase);
    let across = 0.6 * sin(0.83 * rate * time + 1.7 * phase) + 0.4 * sin(1.37 * rate * time + 0.6 * phase);
    return vec2<f32>(along, across);
}

// The gust at `world` (Bevy world x, z): 0 a lull, 1 a gust's crest, 0.5 the mean. `strength` is
// the weather's (0-1), `distance` how far the viewer is (the ripples go with it).
fn nvf_wind_gust(world: vec2<f32>, carried: vec2<f32>, strength: f32, distance: f32) -> f32 {
    let p = world - carried;
    let rough = clamp(strength * 1.5, 0.0, 1.0);
    let fine = 1.0 - clamp((distance - NVF_WIND_FINE_NEAR) / (NVF_WIND_FINE_FAR - NVF_WIND_FINE_NEAR), 0.0, 1.0);
    var n = nvf_wind_band(p, NVF_WIND_LARGE, 1u) * mix(0.80, 0.62, rough);
    n += nvf_wind_band(p, NVF_WIND_MID, 2u) * mix(0.20, 0.38, rough);
    if fine > 0.0 {
        n += nvf_wind_band(p, NVF_WIND_FINE, 3u) * mix(0.10, 0.22, rough) * fine;
    }
    return clamp(0.5 + 0.8 * n, 0.0, 1.0);
}
