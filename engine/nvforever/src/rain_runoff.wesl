// Water dripping from roof rims, awnings and decks (rain_runoff.rs; docs/design/weather-wind.md §4):
// drops pulled by vertex index, twelve vertices a lane (a drop's quad, then its splash's), no
// vertex buffer and no storage buffer. Each dripping site near the camera holds a few lanes along
// its rim; a lane's drops come from its hash and the clock alone: in each cycle a bead swells at the
// rim and lets go at a time drawn anew each cycle (irregular drips), falls from rest under gravity up
// to the rain's own fall speed and no faster, leaning as the rain does (the drift packed is the
// rain's slant times the fall), and splashes where it lands. The share of cycles that drip is the
// site's (its rim's store); in a heavy band the drops are the larger. A drip looks like the rain's
// own drop (rain_streaks.wesl): its shades against the fog's colour times the scene's share, the
// lamps near by (rain_light.wesl) and the flash; its width never under the fewest pixels, the
// opacity by the root of the widening share; a streak as long as it falls in the rain's exposure at
// its own speed, so never longer than the rain's. Entries `rain_runoff_vertex`,
// `rain_runoff_fragment`. An NVForever adaptation, not the original game's [design].

import nvforever::rain_light::nvf_rain_light;

struct Runoff {
    // Clip space from world offsets about the camera (the view's jittered projection and its
    // rotation; no translation).
    clip_from_local: mat4x4<f32>,
    // xyz: the camera's place in the world; w: the lanes drawn.
    origin: vec4<f32>,
    // x: the clock (seconds, wrapped); y: gravity (units/s²); z: a splash's life (s); w: the rain's
    // fall speed (units/s), the fastest a drip falls.
    clock: vec4<f32>,
    // x: the rain's opacity; y: the widest drip (units); z: the fewest main-pass pixels wide; w: a
    // splash's size.
    look: vec4<f32>,
    // x: the farthest drawn; y: where drops are full from the camera; z: the projection's y scale;
    // w: the fog colour's share in a drop's light (rain_streaks.rs `scene_light`).
    near: vec4<f32>,
    // xy: the main pass's origin in the target (pixels); zw: its size.
    viewport: vec4<f32>,
    // rgb: the fog colour (linear); w: 1 to blend in display values.
    colour: vec4<f32>,
    // rgb: the lightning flash times its gain (linear); w: the rain's exposure (seconds).
    flash: vec4<f32>,
    // The game's fog: near, far, power, strength.
    fog: vec4<f32>,
    // SITE_VEC4 a site (rain_runoff.rs `Runoff::pack`): xyz where its drops leave (world), w their
    // fall; xy their drift at the landing (world x, z), zw half its rim (world x, z); x the share of
    // cycles that drip, y the stream, z its lanes, w its seed; x its roof's kind.
    sites: array<vec4<f32>, 384>,
}

@group(0) @binding(0) var<uniform> runoff: Runoff;
@group(0) @binding(1) var light_table: texture_2d<f32>;

// rain_runoff.rs LANES, VERTS_PER_LANE, SITE_VEC4, KIND_METAL, KIND_SOFT (KIND_HARD is 0).
const LANES: u32 = 2u;
const VERTS_PER_LANE: u32 = 12u;
const SITE_VEC4: u32 = 4u;
const KIND_METAL: f32 = 1.0;
const KIND_SOFT: f32 = 2.0;
// When in its cycle a drop lets go: the least and the spread, drawn anew each cycle, so an eave
// drips at irregular intervals (s); its bead shows for the last BEAD_SECS before it goes [design:
// 0.15 and 0.6 a lane at first, evenly spaced drops that read as a curtain].
const HANG_MIN: f32 = 0.2;
const HANG_SPREAD: f32 = 1.4;
const BEAD_SECS: f32 = 0.4;
// How far a lane's place along the rim wanders from its share of it [design].
const LANE_JITTER: f32 = 0.6;
// The narrowest drip against the widest (`look.y`, rain_runoff.rs DRIP_WIDEN times the rain's
// middling drop): from the rain's middling drop to half again as wide [design].
const DRIP_SMALL: f32 = 0.67;
// rain_streaks.wesl's shades of a drop against the light it stands in (display values), the same
// values (rain_runoff.rs tests them against that file's).
const DROP_DARK: f32 = 0.8;
const DROP_BODY: f32 = 1.45;
const DROP_SHINE: f32 = 0.6;
const DROP_MOST: f32 = 2.0;
// A thin rain drop's middling glint and brightness along its streak (rain_streaks.wesl `glint`,
// `drop_along`) [design: the middles of their spreads].
const DRIP_GLINT: f32 = 0.7;
const DRIP_ALONG: f32 = 0.75;
// A splash's shade against a drop's: on metal, on soil [design].
const METAL_SHADE: f32 = 1.1;
const SOFT_SHADE: f32 = 0.85;
const DISPLAY_GAMMA: f32 = 2.2;
// The power of the opacity that stands in for a mix in display values (rain_haze.wesl).
const DISPLAY_OPACITY: f32 = 1.5;
// A lamp's light on a drop against its light on a white surface (rain_streaks.wesl LAMP_GAIN).
const LAMP_GAIN: f32 = 0.35;

struct RunoffOut {
    @builtin(position) position: vec4<f32>,
    // A drop: x across (-1..1), y along in half widths from its head; a splash: x across, y up
    // (0..1). At the covered samples: under MSAA a pixel's centre can lie outside the quad.
    @location(0) @interpolate(perspective, centroid) at: vec2<f32>,
    // x: 0 a drop, 1 a splash; y: a drop's length in half widths; z: a splash's progress.
    @location(1) @interpolate(flat) shape: vec4<f32>,
    // Premultiplied colour and opacity.
    @location(2) @interpolate(flat) colour: vec4<f32>,
}

// An integer hash: PCG [documented: Jarzynski and Olano 2020, "Hash Functions for GPU Rendering",
// JCGT 9(3)] (rain_runoff.rs `hash`).
fn ro_hash(n: u32) -> u32 {
    let state = n * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// A value in [0, 1) for `seed` and `k`.
fn ro_unit(seed: u32, k: u32) -> f32 {
    return f32(ro_hash(seed + k * 1663821227u) >> 8u) / 16777216.0;
}

// The game's fog share at distance `d` (rain_streaks.wesl `streak_fog_share`).
fn ro_fog_share(d: f32) -> f32 {
    let t = clamp((d - runoff.fog.x) / max(runoff.fog.y - runoff.fog.x, 1.0), 0.0, 1.0);
    let power = select(1.0, runoff.fog.z, runoff.fog.z > 0.0);
    return select(0.0, pow(t, power), t > 0.0) * clamp(runoff.fog.w, 0.0, 1.0);
}

// How far a drop let go from rest has fallen `tau` seconds on, under gravity `g` up to the speed
// `top` and no faster (rain_runoff.rs `drip_fallen`).
fn ro_fallen(tau: f32, g: f32, top: f32) -> f32 {
    let reach = top / g;
    if tau <= reach {
        return 0.5 * g * tau * tau;
    }
    return 0.5 * top * reach + top * (tau - reach);
}

// The seconds such a drop takes to fall `fall` units (rain_runoff.rs `drip_fall_time`).
fn ro_fall_time(fall: f32, g: f32, top: f32) -> f32 {
    let reach = 0.5 * top * top / g;
    if fall <= reach {
        return sqrt(2.0 * fall / g);
    }
    return top / g + (fall - reach) / top;
}

// Faded in near the camera and out towards the farthest drawn.
fn ro_fade(dist: f32) -> f32 {
    let far = max(runoff.near.x, 1.0);
    return smoothstep(0.5 * runoff.near.y, runoff.near.y, dist) * (1.0 - smoothstep(0.8 * far, far, dist));
}

// One pixel's width in world units at distance `dist`.
fn ro_pixel(dist: f32) -> f32 {
    return 2.0 * max(dist, 1.0) / (max(runoff.near.z, 1.0e-4) * max(runoff.viewport.w, 1.0));
}

// A drip's shade times `gain`: rain_streaks.wesl's for a drop too thin on the screen to show its
// sides (`far_k`: the mean of its dark and light sides and a little of its highlight), at most
// DROP_MOST.
fn ro_shade(gain: f32) -> f32 {
    let k = mix(DROP_DARK, DROP_BODY, 0.6) + DROP_SHINE * 0.4 * DRIP_GLINT * DRIP_ALONG * DRIP_ALONG;
    return min(k * gain, DROP_MOST);
}

// The colour of a drop or a splash at `world`, seen along `view` (from the eye) `dist` away, as
// rain_streaks.wesl lights a thin drop: the light it stands in (the fog's colour times the scene's
// share, and the lamps near by) at its shade, going to the fog's own shade with the fog's share, the
// flash on top; premultiplied by `alpha`.
fn ro_colour(world: vec3<f32>, view: vec3<f32>, dist: f32, gain: f32, alpha: f32) -> vec4<f32> {
    let fog = ro_fog_share(dist);
    let fog_light = max(runoff.colour.rgb, vec3<f32>(0.0)) * max(runoff.near.w, 0.0);
    let lamp = nvf_rain_light(light_table, world, -view).colour * LAMP_GAIN;
    let k = mix(ro_shade(gain), 1.0, fog);
    let a = clamp(alpha * (1.0 - fog) * mix(0.35, 1.0, DRIP_ALONG), 0.0, 1.0);
    let over = select(a, pow(a, DISPLAY_OPACITY), runoff.colour.w > 0.5);
    let light = (fog_light + max(lamp, vec3<f32>(0.0))) * pow(max(k, 0.0), DISPLAY_GAMMA) + max(runoff.flash.rgb, vec3<f32>(0.0)) * (0.4 + 0.6 * DRIP_ALONG);
    return vec4<f32>(light * over, over);
}

@vertex
fn rain_runoff_vertex(@builtin(vertex_index) vertex: u32) -> RunoffOut {
    var out: RunoffOut;
    // Not drawn: every corner at one point outside the clip volume.
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    out.at = vec2<f32>(0.0);
    out.shape = vec4<f32>(0.0);
    out.colour = vec4<f32>(0.0);
    let i = vertex / VERTS_PER_LANE;
    let corner = vertex % VERTS_PER_LANE;
    if f32(i) >= runoff.origin.w {
        return out;
    }
    let site = i / LANES;
    let lane = i % LANES;
    let a = runoff.sites[site * SITE_VEC4];
    let b = runoff.sites[site * SITE_VEC4 + 1u];
    let c = runoff.sites[site * SITE_VEC4 + 2u];
    let d = runoff.sites[site * SITE_VEC4 + 3u];
    if f32(lane) >= c.z {
        return out;
    }
    let lanes = max(c.z, 1.0);
    let seed = u32(max(c.w, 0.0)) * LANES + lane;
    // Its place along the rim: its share of it, wandering a little.
    let u = 2.0 * (f32(lane) + 0.5 + LANE_JITTER * (ro_unit(seed, 0u) - 0.5)) / lanes - 1.0;
    let top = a.xyz + vec3<f32>(b.z, 0.0, b.w) * u;
    let fall = max(a.w, 1.0);
    let g = max(runoff.clock.y, 1.0);
    let speed_most = max(runoff.clock.w, 1.0);
    let fall_time = ro_fall_time(fall, g, speed_most);
    let splash_life = max(runoff.clock.z, 1.0e-3);
    // A fixed period a lane, so a change of the drip share never moves a drop; within it the drop
    // lets go at a time drawn anew each cycle.
    let period = HANG_MIN + HANG_SPREAD + fall_time + splash_life;
    let t = max(runoff.clock.x, 0.0) + period * ro_unit(seed, 2u);
    let n = floor(t / period);
    let age = t - n * period;
    let cycle = ro_hash(seed ^ (u32(n) * 2654435769u));
    // This cycle drips or not: the site's share of cycles do.
    if ro_unit(cycle, 3u) >= c.x {
        return out;
    }
    let hang = HANG_MIN + HANG_SPREAD * ro_unit(cycle, 1u);
    let drift = vec3<f32>(b.x, 0.0, b.y);
    let k = corner % 6u;
    let tq = select(0.0, 1.0, k == 2u || k == 3u || k == 5u);
    let sq = select(-1.0, 1.0, k == 1u || k == 4u || k == 5u);
    var alpha = runoff.look.x;
    if corner < 6u {
        // The drop: a bead swelling at the rim, then let go from rest. From the rain's middling
        // drop to half again as wide, the larger in a heavy band (the stream).
        var r = 0.5 * runoff.look.y * mix(DRIP_SMALL, 1.0, max(ro_unit(cycle, 4u), clamp(c.y, 0.0, 1.0)));
        var head = top;
        var tail = top;
        if age < hang {
            let swell = (age - (hang - BEAD_SECS)) / BEAD_SECS;
            if swell <= 0.0 {
                return out;
            }
            r *= 0.4 + 0.6 * swell;
            head = top - vec3<f32>(0.0, r, 0.0);
            alpha *= 0.6;
        } else if age < hang + fall_time {
            let tau = age - hang;
            let fallen = min(ro_fallen(tau, g, speed_most), fall);
            // Leaning as the rain does: the rain's slant times the height fallen.
            head = top + drift * (fallen / fall) - vec3<f32>(0.0, fallen, 0.0);
            // As long as it falls in the rain's exposure at its own speed: a round drop by the rim, a
            // short streak lower down, never longer than the rain's.
            let len = min(min(g * tau, speed_most) * max(runoff.flash.w, 0.0), fallen);
            tail = head + vec3<f32>(0.0, len, 0.0) - drift * (len / fall);
        } else {
            return out;
        }
        let h = head - runoff.origin.xyz;
        let tl = tail - runoff.origin.xyz;
        let dist = length(h);
        alpha *= ro_fade(dist);
        if alpha <= 1.0e-3 {
            return out;
        }
        // Facing the camera, along the streak as it is seen (rain_streaks.wesl).
        let view = h / max(dist, 1.0e-3);
        let seen = (tl - h) - view * dot(tl - h, view);
        let seen_length = length(seen);
        var axis = seen / max(seen_length, 1.0e-4);
        if seen_length < 1.0e-3 {
            axis = normalize(cross(view, vec3<f32>(0.577, 0.211, 0.789)));
        }
        let across = cross(axis, view);
        // Never under the fewest pixels wide, the opacity by the root of the share, as the rain's
        // drops (rain_streaks.wesl).
        let width = max(2.0 * r, runoff.look.z * ro_pixel(dist));
        alpha *= sqrt(2.0 * r / width);
        let radius = 0.5 * width;
        let p = mix(h, tl, tq) + (across * sq + axis * (2.0 * tq - 1.0)) * radius;
        out.position = runoff.clip_from_local * vec4<f32>(p, 1.0);
        let half_widths = seen_length / radius;
        out.at = vec2<f32>(sq, tq * half_widths + (2.0 * tq - 1.0));
        out.shape = vec4<f32>(0.0, half_widths, 0.0, 0.0);
        out.colour = ro_colour(head, view, dist, 1.0, alpha);
        return out;
    }
    // The splash where it lands: a small crown, larger and a little brighter on metal, a faint puff
    // on soil.
    let landed = age - hang - fall_time;
    if landed < 0.0 {
        return out;
    }
    let progress = clamp(landed / splash_life, 0.0, 1.0);
    let foot = top + drift - vec3<f32>(0.0, fall, 0.0);
    var size = runoff.look.w * (0.5 + 0.8 * progress);
    var shade = 1.0;
    alpha *= (1.0 - progress) * (1.0 - progress);
    if d.x > KIND_SOFT - 0.5 {
        size *= 0.6;
        alpha *= 0.5;
        shade = SOFT_SHADE;
    } else if d.x > KIND_METAL - 0.5 {
        size *= 1.15;
        shade = METAL_SHADE;
    }
    let h = foot - runoff.origin.xyz;
    let dist = length(h);
    alpha *= ro_fade(dist);
    if alpha <= 1.0e-3 {
        return out;
    }
    let view = h / max(dist, 1.0e-3);
    var side = cross(vec3<f32>(0.0, 1.0, 0.0), view);
    if length(side) < 1.0e-3 {
        side = vec3<f32>(1.0, 0.0, 0.0);
    }
    side = normalize(side);
    let wide = max(size, runoff.look.z * ro_pixel(dist));
    alpha *= sqrt(size / wide);
    let p = h + side * (sq * wide) + vec3<f32>(0.0, tq * wide * 0.8, 0.0);
    out.position = runoff.clip_from_local * vec4<f32>(p, 1.0);
    out.at = vec2<f32>(sq, tq);
    out.shape = vec4<f32>(1.0, 0.0, progress, 0.0);
    out.colour = ro_colour(foot, view, dist, shade, alpha);
    return out;
}

@fragment
fn rain_runoff_fragment(in: RunoffOut) -> @location(0) vec4<f32> {
    // Every share clamped at 0: past a quad's edge under MSAA it would turn negative and draw black.
    let x = in.at.x;
    let y = in.at.y;
    var v = 0.0;
    if in.shape.x < 0.5 {
        // A drop: round at both ends, soft across.
        let reach = max(in.shape.y, 1.0e-3);
        let past = max(max(-y, y - reach), 0.0);
        v = clamp(1.0 - x * x - past * past, 0.0, 1.0);
    } else {
        // A splash: two thin walls of spray opening upwards, a low glow at the foot
        // (rain_impacts.wesl's crown).
        let wall = 0.3 + 0.55 * clamp(y, 0.0, 1.0);
        let e = (abs(x) - wall) / 0.22;
        let rim = clamp(1.0 - e * e, 0.0, 1.0) * clamp(1.0 - y, 0.0, 1.0);
        let foot = clamp(1.0 - x * x, 0.0, 1.0) * clamp(1.0 - y * 4.0, 0.0, 1.0);
        v = max(rim, 0.5 * foot);
    }
    return in.colour * clamp(v, 0.0, 1.0);
}
