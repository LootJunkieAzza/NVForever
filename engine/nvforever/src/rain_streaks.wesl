// Driving rain close by (rain_streaks.rs; docs/design/weather-wind.md §4 "Close by"):
// falling drops, each a short streak of its own look, pulled by vertex index, six vertices a drop, no vertex buffer and no storage
// buffer. Drop i has a hashed place fixed in the world and wrapped into a box about the camera
// (the layer's shift comes summed from the CPU, so a change of wind never makes it jump), is
// kept or not by the gust at its column (curtains of rain sweeping by with the gusts), is not
// drawn where a known roof is in its way (rain_cover.wesl), and lies along its velocity relative
// to the world, as long as it falls in the exposure. It is lit by the weather's fog colour: dark
// on one side, light on the other, with a highlight, and its own brightness along the streak;
// it goes to the fog colour with the fog's share at its distance; a lightning flash lights it;
// lamps near by add their light (rain_light.wesl). Entries `rain_streaks_vertex`, `rain_streaks_fragment`. An
// engineering choice of NVForever's own, not the original game's [design].

import nvforever::rain_cover::nvf_rain_open;
import nvforever::rain_cover::nvf_rain_open_level;
import nvforever::rain_cover::nvf_rain_top;
import nvforever::rain_light::nvf_rain_light;
import nvforever::wind_field::nvf_wind_gust;

struct Streaks {
    // Clip space from world offsets about the camera (the view's jittered projection and its
    // rotation; no translation).
    clip_from_local: mat4x4<f32>,
    // xyz: the camera's place in the world; w: the streaks drawn.
    origin: vec4<f32>,
    // xyz: the box's size (units); w: the share of each side over which drops fade at its faces.
    size: vec4<f32>,
    // The three layers: xyz the shift (0..size), w the layer's speed.
    layer0: vec4<f32>,
    layer1: vec4<f32>,
    layer2: vec4<f32>,
    // xyz: the velocity at layer speed 1 (units a second, world); w: the exposure (seconds).
    velocity: vec4<f32>,
    // x: the opacity; y: the width (units); z: the fewest pixels wide; w: unused.
    look: vec4<f32>,
    // x: where streaks start to show from the camera, y: where they are full; z: the projection's
    // y scale; w: 1 to read the cover.
    near: vec4<f32>,
    // xy: the main pass's origin in the target (pixels); zw: its size.
    viewport: vec4<f32>,
    // rgb: the fog colour (linear, as DistanceFog has it); w: 1 to blend in display values.
    colour: vec4<f32>,
    // rgb: the lightning flash times its gain (linear); w: unused.
    flash: vec4<f32>,
    // The game's fog: near, far, power, strength.
    fog: vec4<f32>,
    // xy: the gusts' carried displacement; z: the wind's strength; w: how deep the curtains cut.
    gust: vec4<f32>,
    // How many times each layer has fallen through the box (within 65536); w: unused.
    turns: vec4<f32>,
    // xyz: the way to the sun; w: how much of it comes through (0..1).
    sun: vec4<f32>,
}

@group(0) @binding(0) var<uniform> streaks: Streaks;
@group(0) @binding(1) var cover_image: texture_2d<f32>;
@group(0) @binding(2) var light_table: texture_2d<f32>;

// How far under the cover's known top (units) a drop must be to ask the level-aware path
// (rain_cover/deep.rs `GAP`: a second level's least clear height) [design].
const UNDER_TOP: f32 = 72.0;
// The gust where the curtains start and are full, and what a lull keeps (rain_streaks.rs).
const CURTAIN_FROM: f32 = 0.3;
const CURTAIN_TO: f32 = 0.7;
const CURTAIN_FLOOR: f32 = 0.35;
// How softly a drop goes with the curtain, and the share of the count its last drops fade over
// [design].
const CURTAIN_SOFT: f32 = 0.15;
const COUNT_SOFT: f32 = 0.08;
// A drop's shades against the fog's colour, in display values: its dark side, its light side, the
// highlight on top and the most in all [design: seen against a bright sky by its dark side and
// against dark ground by its light one, never a white line].
const DROP_DARK: f32 = 0.75;
const DROP_BODY: f32 = 1.5;
const DROP_SHINE: f32 = 1.1;
const DROP_MOST: f32 = 2.6;
// The smallest and largest drops, times the width (`look.y`) [design].
const DROP_SMALL: f32 = 0.55;
const DROP_LARGE: f32 = 1.9;
// The share of the drops that fall in the near half of the box each way (an eighth of it), where
// a drop can be seen as one: the far ones are a pixel wide and mostly haze [design].
const NEAR_SHARE: f32 = 0.55;
// The falls are counted within this (rain_streaks.rs TURNS), a half box's within twice it.
const TURNS: f32 = 65536.0;
// How wide the far end of a streak is against the drop's [design].
const TAIL_WIDTH: f32 = 0.4;
// How much a streak's length and opacity vary between drops [design].
const LENGTH_SPREAD: f32 = 0.4;
const OPACITY_SPREAD: f32 = 0.5;
// A distance past the gust field's ripples: the curtains take its bands alone.
const NO_RIPPLES: f32 = 1.0e9;
const DISPLAY_GAMMA: f32 = 2.2;
// The power of the opacity that stands in for a mix in display values (rain_haze.wesl).
const DISPLAY_OPACITY: f32 = 1.5;
// A lamp's light on a drop against its light on a white surface, before the phase [design: a
// drop beside a lamp a little lit, one between the eye and the lamp bright].
const LAMP_GAIN: f32 = 0.35;

struct StreakOut {
    @builtin(position) position: vec4<f32>,
    // x: across the drop's streak (-1..1 at its edges); y: along it in half widths, 0 at the
    // drop's end, `shape.x` at the other, with a round cap past each.
    // At the covered samples: under MSAA a pixel's centre can lie outside the streak.
    @location(0) @interpolate(perspective, centroid) at: vec2<f32>,
    // The drop's own, the same over it. x: its length in half widths; y: the opacity; z: which
    // side its highlight is on (-1..1); w: how much of its shading the pixels can show (0..1).
    @location(1) @interpolate(flat) shape: vec4<f32>,
    // rgb: the light it stands in (linear); w: the highlight's strength.
    @location(2) @interpolate(flat) light: vec4<f32>,
    // x: which brightness it has along the streak (0..3); y: where that starts (0..1); z: the
    // fog's share at its distance.
    @location(3) @interpolate(flat) own: vec4<f32>,
}
// An integer hash: PCG [documented: Jarzynski and Olano 2020, "Hash Functions for GPU
// Rendering", JCGT 9(3)].
fn streak_hash(n: u32) -> u32 {
    let state = n * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// A value in [0, 1) for `n`.
fn streak_unit(n: u32) -> f32 {
    return f32(streak_hash(n) >> 8u) / 16777216.0;
}

// The game's fog share at distance `d` (rain_haze.wesl `rain_fog_share`).
fn streak_fog_share(d: f32) -> f32 {
    let t = clamp((d - streaks.fog.x) / max(streaks.fog.y - streaks.fog.x, 1.0), 0.0, 1.0);
    let power = select(1.0, streaks.fog.z, streaks.fog.z > 0.0);
    return select(0.0, pow(t, power), t > 0.0) * clamp(streaks.fog.w, 0.0, 1.0);
}

// A drop's shade of the light it stands in: `k` in display values, 1 the fog's own colour.
fn drop_shade(light: vec3<f32>, k: f32) -> vec3<f32> {
    return max(light, vec3<f32>(0.0)) * pow(max(k, 0.0), DISPLAY_GAMMA);
}

@vertex
fn rain_streaks_vertex(@builtin(vertex_index) vertex: u32) -> StreakOut {
    var out: StreakOut;
    // A drop not drawn: every corner at one point outside the clip volume.
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    let i = vertex / 6u;
    let corner = vertex % 6u;
    if f32(i) >= streaks.origin.w {
        return out;
    }
    let seed = i * 16u;
    let which = i % 3u;
    var layer = streaks.layer0;
    var turns = streaks.turns.x;
    if which == 1u {
        layer = streaks.layer1;
        turns = streaks.turns.y;
    } else if which == 2u {
        layer = streaks.layer2;
        turns = streaks.turns.z;
    }
    // Half the box: the layers' shifts and turns, whole boxes, are whole halves too.
    let halves = select(1.0, 2.0, streak_unit(seed + 10u) < NEAR_SHARE);
    let size = streaks.size.xyz / halves;
    // The drop's place: hashed, carried by its layer's shift, wrapped into the box. Each time it
    // falls through the box it is another drop: its column is drawn anew, at the face where it is
    // faded out, so no drop is seen to come down the same way again.
    let down = streak_unit(seed) + layer.y / size.y;
    let life = streak_hash(seed + 1u) ^ ((u32(turns * halves + floor(down)) % u32(TURNS * halves)) * 0x9e3779b9u);
    let r = vec2<f32>(streak_unit(life), streak_unit(life + 1u));
    let local = vec3<f32>(fract(r.x + layer.x / size.x), fract(down), fract(r.y + layer.z / size.z)) * size;
    let head = local - 0.5 * size;
    let world = streaks.origin.xyz + head;
    // Curtains: kept by the gust at its column, deeper the more of a storm it is; a drop comes
    // and goes softly as the curtain passes, and the last drops of the count as the rain grows.
    let gust = nvf_wind_gust(world.xz, streaks.gust.xy, streaks.gust.z, NO_RIPPLES);
    let crest = smoothstep(CURTAIN_FROM, CURTAIN_TO, gust);
    let keep = 1.0 - (1.0 - CURTAIN_FLOOR) * (1.0 - crest) * clamp(streaks.gust.w, 0.0, 1.0);
    let kept = clamp((keep - streak_unit(life + 2u)) / CURTAIN_SOFT + 0.5, 0.0, 1.0);
    let counted = clamp((streaks.origin.w - f32(i)) / max(COUNT_SOFT * streaks.origin.w, 1.0), 0.0, 1.0);
    // Faded at the box's faces (where drops wrap), near the camera and into the fog.
    let faces = min(local, size - local) / max(streaks.size.w * size, vec3<f32>(1.0));
    let edge = clamp(min(min(faces.x, faces.y), faces.z), 0.0, 1.0);
    let dist = length(head);
    let near = smoothstep(streaks.near.x, streaks.near.y, dist);
    let fog = streak_fog_share(dist);
    var alpha = streaks.look.x * kept * counted * edge * near * (1.0 - fog) * (1.0 + OPACITY_SPREAD * (streak_unit(life + 3u) - 0.5));
    if alpha <= 1.0e-3 {
        return out;
    }
    // Along its velocity relative to the world, as far as it falls in the exposure.
    let v = streaks.velocity.xyz * layer.w;
    if streaks.near.w > 0.5 {
        // A drop well under the known top (under a deck, a balcony, a lintel) asks the level-aware
        // path, whose slabs run from their measured undersides, so the rain blown in under a rim
        // shows from shelter; any other drop the plain path (one more cover read a drop).
        let slant = v.xz / max(-v.y, 1.0);
        if world.y < nvf_rain_top(cover_image, world) - UNDER_TOP {
            alpha *= nvf_rain_open_level(cover_image, world, slant);
        } else {
            alpha *= nvf_rain_open(cover_image, world, slant);
        }
        if alpha <= 1.0e-3 {
            return out;
        }
    }
    // Many small drops and few large ones; the fast layer's are the larger (a large drop falls
    // faster).
    let small = streak_unit(life + 4u);
    let drop = streaks.look.y * mix(DROP_SMALL, DROP_LARGE, small * small) * (0.4 + 0.6 * layer.w);
    let stretch = 1.0 + LENGTH_SPREAD * (streak_unit(life + 5u) - 0.5);
    let tail = head - v * (streaks.velocity.w * stretch);
    // Facing the camera: along the streak as it is seen, and across it. Seen along its fall a
    // streak has no length left and is the drop itself, a round spot.
    let view = head / max(dist, 1.0e-3);
    let seen = (tail - head) - view * dot(tail - head, view);
    let seen_length = length(seen);
    var axis = seen / max(seen_length, 1.0e-4);
    if seen_length < 1.0e-3 {
        axis = normalize(cross(view, vec3<f32>(0.577, 0.211, 0.789)));
    }
    let across = cross(axis, view);
    // Never under the fewest pixels wide: a farther drop is widened and made fainter alike.
    let pixel = 2.0 * max(dist, 1.0) / (max(streaks.near.z, 1.0e-4) * max(streaks.viewport.w, 1.0));
    let width = max(drop, streaks.look.z * pixel);
    alpha *= drop / width;
    let radius = 0.5 * width;
    // Two triangles: corners 0, 1, 2 and 3, 4, 5 of the quad (t along, s across), a radius longer
    // at both ends for the round caps.
    let t = select(0.0, 1.0, corner == 2u || corner == 3u || corner == 5u);
    let s = select(-1.0, 1.0, corner == 1u || corner == 4u || corner == 5u);
    let p = mix(head, tail, t) + (across * s + axis * (2.0 * t - 1.0)) * radius;
    out.position = streaks.clip_from_local * vec4<f32>(p, 1.0);
    let half_widths = seen_length / radius;
    out.at = vec2<f32>(s, t * half_widths + (2.0 * t - 1.0));
    // The light: the fog's colour, which a drop gathers from all around it, the lamps near by and a
    // flash. Its highlight is on the sun's side, stronger looking towards the sun; with no sun
    // through, by the drop; on the lamps' side as far as their light outweighs the fog's.
    let lamp = nvf_rain_light(light_table, world, -view);
    let lamp_light = lamp.colour * LAMP_GAIN;
    let lamp_luma = dot(lamp_light, vec3<f32>(0.2126, 0.7152, 0.0722));
    let lamp_share = lamp_luma / max(lamp_luma + dot(max(streaks.colour.rgb, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722)), 1.0e-5);
    let sun = clamp(streaks.sun.w, 0.0, 1.0);
    let toward = max(dot(view, streaks.sun.xyz), 0.0);
    let lean = mix(dot(across, streaks.sun.xyz) * sun, dot(across, lamp.toward), lamp_share);
    let side = clamp(4.0 * (lean + 0.6 * (streak_unit(life + 6u) - 0.5)), -1.0, 1.0);
    let glint = mix(0.45, 1.0, streak_unit(life + 7u)) * (1.0 + sun * toward * toward * toward);
    out.shape = vec4<f32>(half_widths, clamp(alpha, 0.0, 1.0), side, clamp((width / pixel - 1.5) / 2.5, 0.0, 1.0));
    out.light = vec4<f32>(streaks.colour.rgb + lamp_light, glint);
    out.own = vec4<f32>(3.0 * streak_unit(life + 8u), streak_unit(life + 9u), fog, 0.0);
    return out;
}

// How bright the drop is along its streak, 0..1, `t` from its end (0) to where the exposure
// began (1), by the drop: an even smear, the beats of a drop wobbling as it falls [documented:
// Garg and Nayar 2006, "Photorealistic Rendering of Rain Streaks", the oscillation's bright
// specks along a streak], or a bright end thinning out.
fn drop_along(t: f32, kind: f32, start: f32) -> f32 {
    if kind < 1.0 {
        return 0.45 + 0.55 * sin(3.1415927 * clamp(0.15 + 0.7 * t, 0.0, 1.0));
    }
    if kind < 2.0 {
        let beat = cos(3.1415927 * (mix(1.2, 2.4, start) * t + start));
        return 0.35 + 0.65 * beat * beat;
    }
    return mix(1.0, 0.2, t * t * (3.0 - 2.0 * t));
}

@fragment
fn rain_streaks_fragment(in: StreakOut) -> @location(0) vec4<f32> {
    let reach = max(in.shape.x, 1.0e-3);
    let t = clamp(in.at.y / reach, 0.0, 1.0);
    // Round at both ends, thinner towards where it came from, soft across.
    // Never below 0: past the edge the share would turn negative and draw black.
    let x = in.at.x / mix(1.0, TAIL_WIDTH, t);
    let past = max(max(-in.at.y, in.at.y - reach), 0.0);
    let body = clamp(1.0 - x * x - past * past, 0.0, 1.0);
    let along = drop_along(t, in.own.x, in.own.y);
    // Across: a drop shows the whole scene small and upside down, so it is dark on one side
    // (the ground), light on the other, with a highlight off its middle. Where it is too thin on
    // the screen to show that, their mean.
    let across = clamp(x, -1.0, 1.0) * in.shape.z;
    let lit = smoothstep(-0.9, 0.35, across);
    let spot = (across - 0.4) / 0.33;
    let shine = in.light.w * along * along * exp(-spot * spot);
    let near_k = mix(DROP_DARK, DROP_BODY, lit) + DROP_SHINE * shine;
    let far_k = mix(DROP_DARK, DROP_BODY, 0.6) + DROP_SHINE * 0.4 * in.light.w * along * along;
    let k = mix(min(mix(far_k, near_k, in.shape.w), DROP_MOST), 1.0, clamp(in.own.z, 0.0, 1.0));
    let alpha = clamp(in.shape.y * body * mix(0.35, 1.0, along), 0.0, 1.0);
    let over = select(alpha, pow(alpha, DISPLAY_OPACITY), streaks.colour.w > 0.5);
    let light = drop_shade(in.light.rgb, k) + max(streaks.flash.rgb, vec3<f32>(0.0)) * (0.4 + 0.6 * along);
    return vec4<f32>(light * over, over);
}
