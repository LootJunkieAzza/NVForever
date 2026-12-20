// A lightning bolt (bolt.rs; Advanced weather): the segments of one strike, a main channel and
// its branches, worked out once on the CPU when the weather's own flash begins and drawn as
// camera-facing ribbons in one instanced draw, six vertices a segment, no vertex buffer and no
// storage buffer. Additive (premultiplied blending with alpha 0), depth tested against the scene
// (reverse z, never written), so hills and buildings hide it; faded by the game's fog at its
// distance. A bright core across each ribbon and a soft glow about it. Entries `bolt_vertex`,
// `bolt_fragment`. An engineering choice of NVForever's own [design; the ribbons between linked
// points after Weick and Zhou, "Simulating Tropical Weather in Far Cry 6", GDC 2022, slide 121 /
// guide section 45; no code or numbers taken].

struct Bolt {
    // Clip space from world offsets about the camera (the view's jittered projection and its
    // rotation; no translation).
    clip_from_local: mat4x4<f32>,
    // xyz: the bolt's anchor (its top) from the camera; w: the segments drawn.
    origin: vec4<f32>,
    // x: the projection's y scale; y: the fewest pixels a core is wide; z: the fog's share kept
    // against the bolt; w: a branch's width at its fork (units).
    look: vec4<f32>,
    // xy: the main pass's origin in the target (pixels); zw: its size.
    viewport: vec4<f32>,
    // rgb: the main channel's light (linear); w: the channel's segments (the first ones).
    channel: vec4<f32>,
    // rgb: the branches' light at their forks (linear); w: unused.
    branch: vec4<f32>,
    // The game's fog: near, far, power, strength.
    fog: vec4<f32>,
    // Two a segment: xyz its ends from the anchor, w the width there (units).
    segs: array<vec4<f32>, 192>,
}

@group(0) @binding(0) var<uniform> bolt: Bolt;

// bolt.rs SEG_SLOTS, GLOW_SCALE, GLOW_SHARE (a test compares them).
const BOLT_SEG_SLOTS: u32 = 192u;
// The ribbon's width against its core's, and the glow's light at the middle against the core's,
// falling to none at the ribbon's edges [design].
const BOLT_GLOW_SCALE: f32 = 6.0;
const BOLT_GLOW_SHARE: f32 = 0.3;

struct BoltOut {
    @builtin(position) position: vec4<f32>,
    // Across the ribbon, -1..1 at its edges. At the covered samples: under MSAA a pixel's centre
    // can lie outside the ribbon.
    @location(0) @interpolate(perspective, centroid) across: f32,
    // The light it carries (linear), faded by the fog and by any widening.
    @location(1) @interpolate(perspective, centroid) light: vec3<f32>,
}

// The game's fog share at distance `d` (rain_streaks.wesl `streak_fog_share`).
fn bolt_fog_share(d: f32) -> f32 {
    let t = clamp((d - bolt.fog.x) / max(bolt.fog.y - bolt.fog.x, 1.0), 0.0, 1.0);
    let power = select(1.0, bolt.fog.z, bolt.fog.z > 0.0);
    return select(0.0, pow(t, power), t > 0.0) * clamp(bolt.fog.w, 0.0, 1.0);
}

@vertex
fn bolt_vertex(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> BoltOut {
    var out: BoltOut;
    // A segment not drawn: every corner at one point outside the clip volume.
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    out.across = 0.0;
    out.light = vec3<f32>(0.0);
    if f32(instance) >= bolt.origin.w || 2u * instance + 1u >= BOLT_SEG_SLOTS {
        return out;
    }
    let a = bolt.segs[2u * instance];
    let b = bolt.segs[2u * instance + 1u];
    let corner = vertex % 6u;
    // Two triangles: corners 0, 1, 2 and 3, 4, 5 of the quad (t along, s across).
    let t = select(0.0, 1.0, corner == 2u || corner == 3u || corner == 5u);
    let s = select(-1.0, 1.0, corner == 1u || corner == 4u || corner == 5u);
    let pa = bolt.origin.xyz + a.xyz;
    let pb = bolt.origin.xyz + b.xyz;
    let here = mix(pa, pb, t);
    let width = mix(a.w, b.w, t);
    let dist = max(length(here), 1.0);
    let view = here / dist;
    // Facing the camera: across the segment as it is seen.
    var side = cross(pb - pa, view);
    let side_length = length(side);
    if side_length < 1.0e-4 {
        side = normalize(cross(view, vec3<f32>(0.577, 0.211, 0.789)));
    } else {
        side = side / side_length;
    }
    // Never under the fewest pixels wide: a farther core is widened and made fainter alike.
    let pixel = 2.0 * dist / (max(bolt.look.x, 1.0e-4) * max(bolt.viewport.w, 1.0));
    let core_width = max(width, bolt.look.y * pixel);
    let thin = width / max(core_width, 1.0e-3);
    let p = here + side * (s * 0.5 * core_width * BOLT_GLOW_SCALE);
    out.position = bolt.clip_from_local * vec4<f32>(p, 1.0);
    out.across = s;
    // The channel's light; a branch's falls with its width towards its tip.
    var light = bolt.channel.rgb;
    if f32(instance) >= bolt.channel.w {
        light = bolt.branch.rgb * clamp(width / max(bolt.look.w, 1.0e-3), 0.0, 1.0);
    }
    let fog = bolt_fog_share(dist) * clamp(bolt.look.z, 0.0, 1.0);
    out.light = max(light, vec3<f32>(0.0)) * thin * (1.0 - fog);
    return out;
}

@fragment
fn bolt_fragment(in: BoltOut) -> @location(0) vec4<f32> {
    // In core half widths from the middle: 1 at the core's edge, BOLT_GLOW_SCALE at the ribbon's.
    let x = clamp(abs(in.across), 0.0, 1.0);
    let q = x * BOLT_GLOW_SCALE;
    let body = clamp(1.0 - q * q, 0.0, 1.0);
    let edge = 1.0 - x;
    let k = body + BOLT_GLOW_SHARE * edge * edge;
    // Added to what is there: alpha 0 under premultiplied blending.
    return vec4<f32>(max(in.light, vec3<f32>(0.0)) * k, 0.0);
}
