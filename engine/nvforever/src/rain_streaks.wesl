// Driving rain close by (rain_streaks.rs; docs/design/weather-wind.md §4 "Close by"): thin
// falling streaks pulled by vertex index, six vertices a drop, no vertex buffer and no storage
// buffer. Drop i has a hashed place fixed in the world and wrapped into a box about the camera
// (the layer's shift comes summed from the CPU, so a change of wind never makes it jump), is
// kept or not by the gust at its column (curtains of rain sweeping by with the gusts), is not
// drawn under a known roof (the cover grid's texture), and lies along its velocity relative to
// the world, as long as it falls in the exposure. Its colour is the weather's fog colour lifted
// in the fog's blend space, going to the fog colour with the fog's share at its distance; a
// lightning flash lights it. Entries `rain_streaks_vertex`, `rain_streaks_fragment`. An
// engineering choice of NVForever's own, not the original game's [design].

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
}

@group(0) @binding(0) var<uniform> streaks: Streaks;
@group(0) @binding(1) var cover_image: texture_2d<f32>;

// The cover grid (rain_cover.rs SIDE, SQUARE): a slot's texel is its square's (x, y) modulo
// the side, game space (x, y across: Bevy x, -z).
const COVER_SIDE: i32 = 24;
const COVER_SQUARE: f32 = 128.0;
// The gust where the curtains start and are full, and what a lull keeps (rain_streaks.rs).
const CURTAIN_FROM: f32 = 0.3;
const CURTAIN_TO: f32 = 0.7;
const CURTAIN_FLOOR: f32 = 0.35;
// The streaks' lift over the fog colour in its blend space [design].
const TINT: f32 = 1.9;
// The tail's brightness against the drop's end [design].
const TAIL: f32 = 0.25;
// How much a streak's length and opacity vary between drops [design].
const LENGTH_SPREAD: f32 = 0.4;
const OPACITY_SPREAD: f32 = 0.5;
// A distance past the gust field's ripples: the curtains take its bands alone.
const NO_RIPPLES: f32 = 1.0e9;
const DISPLAY_GAMMA: f32 = 2.2;
// The power of the opacity that stands in for a mix in display values (rain_haze.wesl).
const DISPLAY_OPACITY: f32 = 1.5;

struct StreakOut {
    @builtin(position) position: vec4<f32>,
    // rgb: the colour times the opacity (premultiplied); a: the opacity.
    @location(0) colour: vec4<f32>,
    // x: across the streak (-1..1); y: along it (0 the drop, 1 the tail).
    // At the covered samples: under MSAA a pixel's centre can lie outside the streak.
    @location(1) @interpolate(perspective, centroid) at: vec2<f32>,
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

// Whether a drop at `world` is under the known surface of its square: the slot must hold that
// very square (rain_streaks.rs `covered`, the same arithmetic). Squares not known draw.
fn streak_covered(world: vec3<f32>) -> bool {
    if streaks.near.w < 0.5 {
        return false;
    }
    let square = vec2<i32>(floor(vec2<f32>(world.x, -world.z) / COVER_SQUARE));
    let side = vec2<i32>(COVER_SIDE);
    let texel = ((square % side) + side) % side;
    let t = textureLoad(cover_image, texel, 0);
    return t.w > 0.5 && i32(t.y) == square.x && i32(t.z) == square.y && world.y < t.x;
}

// The game's fog share at distance `d` (rain_haze.wesl `rain_fog_share`).
fn streak_fog_share(d: f32) -> f32 {
    let t = clamp((d - streaks.fog.x) / max(streaks.fog.y - streaks.fog.x, 1.0), 0.0, 1.0);
    let power = select(1.0, streaks.fog.z, streaks.fog.z > 0.0);
    return select(0.0, pow(t, power), t > 0.0) * clamp(streaks.fog.w, 0.0, 1.0);
}

// The fog's blend space: display values where the fog blends in them, else linear.
fn streak_to_space(c: vec3<f32>) -> vec3<f32> {
    if streaks.colour.w > 0.5 {
        return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / DISPLAY_GAMMA));
    }
    return max(c, vec3<f32>(0.0));
}

fn streak_from_space(c: vec3<f32>) -> vec3<f32> {
    if streaks.colour.w > 0.5 {
        return pow(max(c, vec3<f32>(0.0)), vec3<f32>(DISPLAY_GAMMA));
    }
    return max(c, vec3<f32>(0.0));
}

@vertex
fn rain_streaks_vertex(@builtin(vertex_index) vertex: u32) -> StreakOut {
    var out: StreakOut;
    // A drop not drawn: every corner at one point outside the clip volume.
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    out.colour = vec4<f32>(0.0);
    out.at = vec2<f32>(0.0);
    let i = vertex / 6u;
    let corner = vertex % 6u;
    if f32(i) >= streaks.origin.w {
        return out;
    }
    let seed = i * 8u;
    // The drop's place: hashed, carried by its layer's shift, wrapped into the box.
    let r = vec3<f32>(streak_unit(seed), streak_unit(seed + 1u), streak_unit(seed + 2u));
    let which = i % 3u;
    var layer = streaks.layer0;
    if which == 1u {
        layer = streaks.layer1;
    } else if which == 2u {
        layer = streaks.layer2;
    }
    let size = streaks.size.xyz;
    let local = fract(r + layer.xyz / size) * size;
    let head = local - 0.5 * size;
    let world = streaks.origin.xyz + head;
    // Curtains: kept by the gust at its column, deeper the more of a storm it is.
    let gust = nvf_wind_gust(world.xz, streaks.gust.xy, streaks.gust.z, NO_RIPPLES);
    let crest = smoothstep(CURTAIN_FROM, CURTAIN_TO, gust);
    let keep = 1.0 - (1.0 - CURTAIN_FLOOR) * (1.0 - crest) * clamp(streaks.gust.w, 0.0, 1.0);
    if streak_unit(seed + 3u) >= keep {
        return out;
    }
    if streak_covered(world) {
        return out;
    }
    // Faded at the box's faces (where drops wrap), near the camera and into the fog.
    let faces = min(local, size - local) / max(streaks.size.w * size, vec3<f32>(1.0));
    let edge = clamp(min(min(faces.x, faces.y), faces.z), 0.0, 1.0);
    let dist = length(head);
    let near = smoothstep(streaks.near.x, streaks.near.y, dist);
    let fog = streak_fog_share(dist);
    var alpha = streaks.look.x * edge * near * (1.0 - fog) * (1.0 + OPACITY_SPREAD * (streak_unit(seed + 4u) - 0.5));
    if alpha <= 1.0e-4 {
        return out;
    }
    // Along its velocity relative to the world, as far as it falls in the exposure.
    let v = streaks.velocity.xyz * layer.w;
    let stretch = 1.0 + LENGTH_SPREAD * (streak_unit(seed + 5u) - 0.5);
    let tail = head - v * (streaks.velocity.w * stretch);
    let mid = 0.5 * (head + tail);
    // Facing the camera: across the streak and the way to it.
    var across = cross(tail - head, mid);
    if dot(across, across) < 1.0e-8 {
        across = cross(vec3<f32>(0.0, 1.0, 0.0), mid);
    }
    across = across * inverseSqrt(max(dot(across, across), 1.0e-12));
    // Never under the fewest pixels wide: a farther streak is widened and made fainter alike.
    let pixel = 2.0 * max(dist, 1.0) / (max(streaks.near.z, 1.0e-4) * max(streaks.viewport.w, 1.0));
    let width = max(streaks.look.y, streaks.look.z * pixel);
    alpha *= streaks.look.y / width;
    // Two triangles: corners 0, 1, 2 and 3, 4, 5 of the quad (t along, s across).
    let t = select(0.0, 1.0, corner == 2u || corner == 3u || corner == 5u);
    let s = select(-1.0, 1.0, corner == 1u || corner == 4u || corner == 5u);
    let p = mix(head, tail, t) + across * (s * 0.5 * width);
    out.position = streaks.clip_from_local * vec4<f32>(p, 1.0);
    // The colour: the fog's, lifted, back to the fog's with distance; the flash on top.
    let fog_c = streak_to_space(streaks.colour.rgb);
    let c = streak_from_space(mix(fog_c * TINT, fog_c, fog));
    let over = select(alpha, pow(alpha, DISPLAY_OPACITY), streaks.colour.w > 0.5);
    out.colour = vec4<f32>((c + streaks.flash.rgb) * over, over);
    out.at = vec2<f32>(s, t);
    return out;
}

@fragment
fn rain_streaks_fragment(in: StreakOut) -> @location(0) vec4<f32> {
    // Soft across, the drop's end brightest, the tail fading.
    // Never below 0: past the edge the share would turn negative and draw black.
    let across = clamp(1.0 - in.at.x * in.at.x, 0.0, 1.0);
    let along = mix(1.0, TAIL, clamp(in.at.y, 0.0, 1.0));
    return in.colour * (across * along);
}
