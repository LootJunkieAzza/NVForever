// Rain in the distance (rain_haze.rs; docs/design/weather-wind.md §4 "In the distance"): the
// view ray from the camera to what the pixel shows (or a far limit for the sky) is walked below
// the cloud base, and haze is gathered where it rains at each step's source, the place in the
// cloud its drops left: upwind by the wind over the fall speed times the height still to fall;
// never along the sun. Where it rains is the rain field (`rain_cell_field`): broad storm cells
// with a sharp leading edge and lighter rain trailing behind, curtains within them and fine
// streaks close by, all carried by the clouds' drift; the Cloud shadows image, where there is
// one, adds its dense parts. Read at the source, the field's pattern hangs from the base and
// leans downwind towards the ground: shafts. Their colour is the weather's fog colour, darker
// in dense rain and going back to the fog colour by the game's own fog share at the step's
// distance, so the fog the world shaders drew is not drawn twice; a lightning flash lights them
// by the local density. In a thunderstorm the curtains are darker, of more contrast, swept by
// the wind too, and thicker towards the horizon; with no storm the arithmetic is the shower's.
// While a rain weather fades in or out a storm front crosses the land (storm_front.wesl): each
// step's density takes the front's share at the step's own place, so the curtain is seen coming.
// Entry `rain_haze`. An engineering choice of NVForever's own, not the original game's [design].

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import nvforever::wind_field::nvf_wind_band;
import nvforever::storm_front::nvf_front_share;

struct Rain {
    // xyz: the camera's right in the world; w: the projection's x scale.
    view_x: vec4<f32>,
    // xyz: the camera's up in the world; w: the projection's y scale.
    view_y: vec4<f32>,
    // xyz: the camera's back (+z) in the world; w: the projection's near plane.
    view_z: vec4<f32>,
    // xyz: the camera's place in the world; w: the distance beyond which the depth is the
    // sky dome's.
    origin: vec4<f32>,
    // xy: the main pass's origin in the target (pixels); zw: its size (the render size under an
    // upscaler, smaller than the depth texture).
    viewport: vec4<f32>,
    // x: intensity 0..1; yz: the slant (world x, z units across per unit of fall); w: the
    // cloud base's height.
    fall: vec4<f32>,
    // x: where the haze starts along the ray, y: where it is full, z: the fade below the base,
    // w: the far limit for the sky.
    shape: vec4<f32>,
    // x: extinction per unit at full density, y: the most of the fog share it may hide, z: the
    // rain's floor, w: how much dense rain darkens the fog colour.
    air: vec4<f32>,
    // The game's fog: near, far, power, strength.
    fog: vec4<f32>,
    // rgb: the fog colour (linear, as DistanceFog has it); w: 1 to blend in display values.
    fog_colour: vec4<f32>,
    // rgb: the lightning flash times its gain (linear); w: the frame's turn of the dither, or
    // below 0 for a fixed one.
    flash: vec4<f32>,
    // The Cloud shadows image's world xz to uv: scale xy, offset zw.
    cloud_uv: vec4<f32>,
    // x: 1 with an image; y: the rain field's share beside it; zw: 1 - T where its cover
    // starts and where it is full.
    cloud: vec4<f32>,
    // xy: the rain field's drift (world x, z, within the noise's period); z: the debug view
    // (0 the picture, 1 cover in false colour, 2 the haze alone); w: the clouds' heading, x.
    cells: vec4<f32>,
    // x: how much of a thunderstorm it is (0 a shower); yz: the wind's carried displacement
    // (world x, z, within the noise's period); w: the clouds' heading, z.
    storm: vec4<f32>,
    // A storm front (storm_front.wesl `nvf_front_share`): its anchor and heading,
    front_at: vec4<f32>,
    // its edges, scale (0: no front) and core band's gain,
    front: vec4<f32>,
    // its bend.
    front_bend: vec4<f32>,
}

@group(0) @binding(0) var<uniform> rain: Rain;
@if(MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var cloud_image: texture_2d<f32>;
@group(0) @binding(3) var cloud_sampler: sampler;

// Steps along the ray (rain_haze.rs STEPS).
const STEPS: u32 = 8u;
// Without a temporal resolve nothing averages the dither and it shows as a crosshatch on the sky:
// more steps then, shifted by only this share of one.
const STEPS_STILL: u32 = 16u;
const DITHER_STILL: f32 = 0.25;
// The fewest steps for a short ray, and the light through at which the walk ends [design].
const STEPS_LEAST: u32 = 4u;
const TRANS_LEAST: f32 = 0.02;
// The fine streaks show from the camera to FINE_NEAR and are gone by FINE_FAR (game units),
// before they are too small on the screen for the steps to hold them still (rain_haze.rs).
const FINE_NEAR: f32 = 6000.0;
const FINE_FAR: f32 = 20000.0;
// The rain's base is ragged: thin rain starts this share of the base's fade lower than dense
// rain, which reaches the cloud (rain_haze.rs).
const RAGGED: f32 = 0.6;
// Where the Cloud shadows image is dense, how much the curtains still shape it (rain_haze.rs).
const IMAGE_CELLS: f32 = 0.75;
// The cap is soft: full contrast up to this share of it, then eased towards it (rain_haze.rs).
const CAP_KNEE: f32 = 0.6;
const DISPLAY_GAMMA: f32 = 2.2;
// The power of the opacity that stands in for a mix in display values [design].
const DISPLAY_OPACITY: f32 = 1.5;
// What a pixel with nothing drawn (depth 0) counts as: the sky.
const NOTHING: f32 = 1.0e9;
// In a thunderstorm (rain_haze.rs, the same values) [design]: the floor's rise, dense rain's
// rise, the cover's contrast (a smoothstep between the two edges), the darkening's rise, the
// thickening of near-horizontal rays (within the band of the direction's height), the cap's
// rise and its most, the curtains' share carried by the wind.
const STORM_FLOOR: f32 = 0.3;
const STORM_DENSE: f32 = 1.4;
const STORM_EDGE_FROM: f32 = 0.25;
const STORM_EDGE_TO: f32 = 0.75;
const STORM_DARKEN: f32 = 0.35;
const STORM_HORIZON: f32 = 0.8;
const HORIZON_BAND: f32 = 0.12;
const STORM_MOST: f32 = 0.07;
const MOST_EVER: f32 = 0.95;
const STORM_REACH: f32 = 16000.0;
const STORM_VEIL: f32 = 0.8;

// cells: begin. The rain field, shared word for word with rain_haze.rs `Cells::field` (its GPU
// test compiles this part alone beside wind_field.wesl): no bindings, no uniform.

// The lattice spacings of the broad cells, the curtains and the fine streaks (game units; all
// divide the gust field's period).
const CELL_LARGE: f32 = 32768.0;
const CELL_SMALL: f32 = 8192.0;
const CELL_FINE: f32 = 2048.0;
// The broad noise (-1..1) where a cell's rain starts and where it is full.
const CELL_FROM: f32 = 0.05;
const CELL_TO: f32 = 0.3;
// How far behind a cell (upwind, along the clouds' heading) its trailing rain reaches, and how
// heavy that is.
const FRONT_LEAD: f32 = 12288.0;
const TRAIL: f32 = 0.4;
// The curtains' noise where they start and are full, and how deep they cut into a cell.
const CURTAIN_FROM: f32 = -0.3;
const CURTAIN_TO: f32 = 0.3;
const CURTAIN_DEPTH: f32 = 0.6;
// How much the fine streaks vary the rain.
const STREAK_DEPTH: f32 = 0.35;
// In a storm, the curtains' share carried by the wind's gusts.
const STORM_SWEEP: f32 = 0.7;

// How much it rains at a source (0..1): `drift` the clouds' carried displacement, `carried` the
// wind's, `heading` the clouds' way (unit, world x, z), `storm` 0..1, `fine` the streaks' share.
// Fixed in the world and moved only by the two displacements, so it is continuous in time.
fn rain_cell_field(src: vec2<f32>, drift: vec2<f32>, carried: vec2<f32>, heading: vec2<f32>, storm: f32, fine: f32) -> f32 {
    let q = src - drift;
    // The broad cells: their leading edge is their own; behind each, where the cell lies
    // downwind, a lighter rain trails.
    let core = smoothstep(CELL_FROM, CELL_TO, nvf_wind_band(q, CELL_LARGE, 21u));
    var broad = core;
    if core < TRAIL {
        let behind = smoothstep(CELL_FROM, CELL_TO, nvf_wind_band(q + heading * FRONT_LEAD, CELL_LARGE, 21u));
        broad = max(core, TRAIL * behind);
    }
    // The curtains within; in a storm also carried by the gusts (a cross-fade of the two
    // places, so a storm coming on never moves them at once).
    var curtain = nvf_wind_band(q, CELL_SMALL, 22u);
    let s = clamp(storm, 0.0, 1.0);
    if s > 0.0 {
        curtain = mix(curtain, nvf_wind_band(q - carried, CELL_SMALL, 22u), s * STORM_SWEEP);
    }
    let inner = mix(1.0, smoothstep(CURTAIN_FROM, CURTAIN_TO, curtain), CURTAIN_DEPTH);
    var streak = 1.0;
    if fine > 0.0 {
        streak = 1.0 + STREAK_DEPTH * fine * nvf_wind_band(q, CELL_FINE, 23u);
    }
    return clamp(broad * inner * streak, 0.0, 1.0);
}

// cells: end.

// A fixed value in [0, 1) per pixel: interleaved gradient noise [documented: Jimenez 2014,
// "Next Generation Post Processing in Call of Duty: Advanced Warfare", SIGGRAPH 2014
// Advances], turned by the golden ratio each frame when a temporal resolve averages it
// (volumetric_clouds_march.wesl `vc_dither` does the same).
fn rain_dither(c: vec2<f32>) -> f32 {
    var d = fract(52.9829189 * fract(dot(c, vec2<f32>(0.06711056, 0.00583715))));
    if rain.flash.w >= 0.0 {
        d = fract(d + 0.61803398875 * rain.flash.w);
    }
    return d;
}

// Distance (game units) along the view ray to what pixel `p` shows: reverse infinite depth,
// view depth = near / depth, times the ray's length per unit of view depth.
fn rain_distance(p: vec2<i32>, ray_len: f32) -> f32 {
    let dims = vec2<i32>(textureDimensions(depth));
    let d = textureLoad(depth, clamp(p, vec2<i32>(0), dims - vec2<i32>(1)), 0);
    if d <= 0.0 {
        return NOTHING;
    }
    return rain.view_z.w / d * ray_len;
}

// The game's fog share at distance `d` (fog.rs `share`, times the fog's strength).
fn rain_fog_share(d: f32) -> f32 {
    let t = clamp((d - rain.fog.x) / max(rain.fog.y - rain.fog.x, 1.0), 0.0, 1.0);
    let power = select(1.0, rain.fog.z, rain.fog.z > 0.0);
    return select(0.0, pow(t, power), t > 0.0) * clamp(rain.fog.w, 0.0, 1.0);
}

// The cover in a storm: its contrast raised (rain_haze.rs `storm_cover`).
fn rain_storm_cover(cover: f32) -> f32 {
    let s = clamp(rain.storm.x, 0.0, 1.0);
    if s <= 0.0 {
        return cover;
    }
    return mix(cover, smoothstep(STORM_EDGE_FROM, STORM_EDGE_TO, cover), s);
}

// The cover above a source: x the Cloud shadows image's (0 without one), y the rain field's.
fn rain_cover(src: vec2<f32>, fine: f32) -> vec2<f32> {
    let heading = vec2<f32>(rain.cells.w, rain.storm.w);
    let cells = rain_cell_field(src, rain.cells.xy, rain.storm.yz, heading, rain.storm.x, fine);
    if rain.cloud.x < 0.5 {
        return vec2<f32>(0.0, cells);
    }
    let t = textureSampleLevel(cloud_image, cloud_sampler, src * rain.cloud_uv.xy + rain.cloud_uv.zw, 0.0).r;
    return vec2<f32>(smoothstep(rain.cloud.z, rain.cloud.w, 1.0 - t), cells);
}

// The cover the density takes (0..1; rain_haze.rs `coverage`): the field alone without an
// image; with one the larger of the image's, still shaped by the curtains so that a flat dense
// image keeps its shafts, and the field's share (relative transmittance is clear under a
// uniform overcast).
fn rain_coverage(c: vec2<f32>) -> f32 {
    if rain.cloud.x < 0.5 {
        return c.y;
    }
    return max(c.x * mix(1.0, c.y, IMAGE_CELLS), rain.cloud.y * c.y);
}

// The density at distance `s` along the ray, height `y`, under `cover` (rain_haze.rs
// `storm_density`: the near fade, the ragged base, and `rain_rate`).
fn rain_density(s: f32, y: f32, cover: f32) -> f32 {
    let base = rain.fall.w;
    let near_fade = smoothstep(rain.shape.x, rain.shape.y, s);
    let c = clamp(cover, 0.0, 1.0);
    let below = 1.0 - smoothstep(base - rain.shape.z, base - rain.shape.z * RAGGED * (1.0 - c), y);
    let storm = clamp(rain.storm.x, 0.0, 1.0);
    let low = mix(rain.air.z, STORM_FLOOR, storm);
    return rain.fall.x * near_fade * below * (low + (1.0 - low) * c) * (1.0 + STORM_DENSE * storm * c);
}

// The opacity held below `cap`: itself up to CAP_KNEE of it, then eased towards it, so dense
// shafts and the thinner rain beside them stay apart (rain_haze.rs `soft_cap`).
fn rain_soft_cap(a: f32, cap: f32) -> f32 {
    if cap <= 0.0 {
        return 0.0;
    }
    let knee = CAP_KNEE * cap;
    if a <= knee {
        return a;
    }
    let room = cap - knee;
    return knee + room * (1.0 - exp(-(a - knee) / room));
}

// The working space of the blend: display values where the fog blends in them, else linear.
fn rain_to_space(c: vec3<f32>) -> vec3<f32> {
    if rain.fog_colour.w > 0.5 {
        return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / DISPLAY_GAMMA));
    }
    return max(c, vec3<f32>(0.0));
}

fn rain_from_space(c: vec3<f32>) -> vec3<f32> {
    if rain.fog_colour.w > 0.5 {
        return pow(max(c, vec3<f32>(0.0)), vec3<f32>(DISPLAY_GAMMA));
    }
    return max(c, vec3<f32>(0.0));
}

@fragment
fn rain_haze(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(floor(in.position.xy));
    let cover_view = rain.cells.z > 0.5 && rain.cells.z < 1.5;
    let only_view = rain.cells.z > 1.5;
    // Premultiplied: clear, or black in the debug views.
    let nothing = vec4<f32>(0.0, 0.0, 0.0, select(0.0, 1.0, cover_view || only_view));
    // The pixel's view ray through the main pass's rectangle, in the world.
    let uv = (in.position.xy - rain.viewport.xy) / rain.viewport.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let view_ray = vec3<f32>(ndc.x / rain.view_x.w, ndc.y / rain.view_y.w, -1.0);
    let ray_len = length(view_ray);
    let dir = (rain.view_x.xyz * view_ray.x + rain.view_y.xyz * view_ray.y + rain.view_z.xyz * view_ray.z) / ray_len;
    // Where the ray ends: what the pixel shows, or the far limit for the sky.
    let dist = rain_distance(pixel, ray_len);
    var end = min(dist, rain.shape.w);
    if dist >= rain.origin.w {
        end = rain.shape.w;
    }
    // The part of the ray below the cloud base, from where the haze starts.
    let cam = rain.origin.xyz;
    let base = rain.fall.w;
    var t0 = rain.shape.x;
    var t1 = end;
    if cam.y >= base {
        if dir.y > -1.0e-5 {
            return nothing;
        }
        t0 = max(t0, (base - cam.y) / dir.y);
    } else if dir.y > 1.0e-5 {
        t1 = min(t1, (base - cam.y) / dir.y);
    }
    if t1 <= t0 * 1.001 {
        return nothing;
    }
    // Steps spaced evenly in log distance, shifted by the dither: each step's length is the
    // span it stands for in expectation over the dither.
    let span = log(t1 / t0);
    let still = rain.flash.w < 0.0;
    // As many steps as the ray is long in those terms: the ground near by needs few.
    let most = select(STEPS, STEPS_STILL, still);
    let steps = clamp(u32(ceil(f32(most) * span / log(max(rain.shape.w / rain.shape.x, 2.0)))), STEPS_LEAST, most);
    let d = rain_dither(in.position.xy);
    let j = select(d, 0.5 + (d - 0.5) * DITHER_STILL, still);
    let fog_d = rain_to_space(rain.fog_colour.rgb);
    // A storm: near-horizontal rays thicker, dense rain darker (1 and DARKEN in a shower).
    let storm = clamp(rain.storm.x, 0.0, 1.0);
    let horizon = 1.0 + STORM_HORIZON * storm * (1.0 - smoothstep(0.0, HORIZON_BAND, abs(dir.y)));
    let darken = min(rain.air.w + STORM_DARKEN * storm, 0.9);
    var trans = 1.0;
    var gathered = vec3<f32>(0.0);
    var flash_weight = 0.0;
    var cover_sum = vec2<f32>(0.0);
    for (var i = 0u; i < steps; i++) {
        let s = t0 * exp((f32(i) + j) / f32(steps) * span);
        let ds = s * span / f32(steps);
        let p = cam + dir * s;
        if p.y >= base {
            continue;
        }
        // The rain at the place this step's drops left the cloud.
        let from_cloud = p.xz - rain.fall.yz * (base - p.y);
        let fine = 1.0 - smoothstep(FINE_NEAR, FINE_FAR, s);
        let c = rain_cover(from_cloud, fine);
        cover_sum += c;
        let cover = rain_storm_cover(rain_coverage(c));
        // A storm front's share at the step's own place (1 without one: one uniform test).
        let rho = rain_density(s, p.y, cover) * nvf_front_share(p.xz, rain.front_at, rain.front, rain.front_bend);
        if rho <= 0.0 {
            continue;
        }
        let a = 1.0 - exp(-rho * rain.air.x * horizon * ds);
        let w = trans * a;
        let dark = fog_d * (1.0 - darken * cover);
        gathered += w * mix(dark, fog_d, rain_fog_share(s));
        flash_weight += w * cover;
        trans *= 1.0 - a;
        // What lies behind shows no more.
        if trans < TRANS_LEAST && !cover_view {
            break;
        }
    }
    var alpha = 1.0 - trans;
    if cover_view {
        return vec4<f32>(cover_sum / f32(steps), alpha, 1.0);
    }
    if alpha <= 1.0e-4 {
        return nothing;
    }
    // Never more hidden than the weather's own fog hides at the ray's end, or a storm's veil;
    // eased below that, never clipped flat.
    let veil = STORM_VEIL * storm * smoothstep(rain.shape.x, STORM_REACH, end);
    let cap = max(min(rain.air.y + STORM_MOST * storm, MOST_EVER) * rain_fog_share(end), veil);
    let held = rain_soft_cap(alpha, cap);
    if held < alpha {
        let k = held / alpha;
        gathered *= k;
        flash_weight *= k;
        alpha = held;
    }
    if alpha <= 1.0e-4 {
        return nothing;
    }
    let lit = rain.flash.rgb * flash_weight;
    // The haze's own colour, then over the picture by its opacity. The blend itself is of linear
    // light. Where the game's fog blends in display values, the same opacity there would whiten
    // dark ground several times too much: over black that mix is `alpha` to the display gamma,
    // over ground near the haze's colour it is `alpha`. The power between the two is closest over
    // the half-fogged land this covers.
    let colour = rain_from_space(gathered / max(alpha, 1.0e-4));
    let over = select(alpha, pow(alpha, DISPLAY_OPACITY), rain.fog_colour.w > 0.5);
    return vec4<f32>(colour * over + lit, select(over, 1.0, only_view));
}
