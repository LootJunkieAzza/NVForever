// Rain striking the ground and the water near the camera (rain_impacts.rs; docs/design/weather-wind.md
// §4 "Impacts"): short splashes on exposed ground and thin expanding rings on exposed water, pulled
// by vertex index, thirty vertices a slot, no vertex buffer and no storage buffer. No drop is
// followed to the ground: each slot has a home on a lattice fixed in the world and wrapped about
// the camera, and a life cycle from a hashed phase and the clock, so an impact has a stable place,
// birth and seed, and a turn of the camera never reseeds it. Where it lands comes from the scene's
// depth where the place shows on the screen (the cover's known top as the first guess, one step
// along the surface's plane, then checked), so it sits on what is seen; the cover grid rejects
// places under a roof (along the drop's slanted path) and places whose visible surface is not the
// known top, and a splash whose spray would hang past a rim. A place over water whose surface
// stands above the known bottom rings on the water's own height, never splashes. On the ground the
// splash follows what the cover's ray hit there (soil, hard, not told) or the puddle the wet pass
// draws there. Lit as the streaks are. Entries `rain_impacts_vertex`, `rain_impacts_fragment`. An
// engineering choice of NVForever's own, not the original game's [design].

import nvforever::wind_field::nvf_wind_gust;
import nvforever::rain_cover::nvf_rain_open;
import nvforever::rain_cover::nvf_rain_known;
import nvforever::rain_cover::nvf_rain_top;
import nvforever::rain_cover::nvf_rain_surface;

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
    // z: the projection's y scale; w: unused.
    near: vec4<f32>,
    // xy: the main pass's origin in the target (pixels); zw: its size.
    viewport: vec4<f32>,
    // rgb: the fog colour (linear, as DistanceFog has it); w: 1 to blend in display values.
    colour: vec4<f32>,
    // rgb: the lightning flash times its gain (linear); w: unused.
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
    // The water surface's height (Bevy y) of the table's 3 x 3 cells, x fastest, or below
    // NO_WATER where a cell has none.
    water: array<vec4<f32>, 3>,
}

@group(0) @binding(0) var<uniform> imp: Impacts;
@if(MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var cover_image: texture_2d<f32>;

// Vertices a slot: five quads (rain_impacts.rs VERTS_PER_SLOT).
const VERTS: u32 = 30u;
// A splash's life and a ring's, seconds, each varied by a fifth either way (rain_impacts.rs).
const LIFE_SPLASH: f32 = 0.28;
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
// Each part's share of the splash's opacity [design: never a hard white blob].
const CROWN_SHARE: f32 = 0.9;
const FOOT_SHARE: f32 = 0.45;
const DROPLET_SHARE: f32 = 0.8;
const RING_SHARE: f32 = 0.7;
const INNER_SHARE: f32 = 0.4;
// A ring's line (units) [design].
const RING_LINE: f32 = 0.45;
// The splashes' lift over the fog colour in its blend space, and the rings' [design: the streaks'
// TINT is 1.9].
const TINT: f32 = 2.3;
const TINT_RING: f32 = 2.6;
// A distance past the gust field's ripples: the rate takes its bands alone.
const NO_RIPPLES: f32 = 1.0e9;
const DISPLAY_GAMMA: f32 = 2.2;
const DISPLAY_OPACITY: f32 = 1.5;
const TAU: f32 = 6.2831853;
// The receiver's kinds: rain_cover.wesl `nvf_rain_surface`'s classes (0 not told, the look before
// kinds; 1 absorbent; 2 hard), a puddle and open water.
const KIND_ABSORBENT: u32 = 1u;
const KIND_HARD: u32 = 2u;
const KIND_PUDDLE: u32 = 3u;
const KIND_WATER: u32 = 4u;
// Soil's puff: its colour's share of the fog colour's in the blend space, and its size's [design:
// darker than the spray, a small cloud].
const DUST_TINT: f32 = 0.75;
const DUST_SIZE: f32 = 0.7;
// A hard face throws its droplets this much faster [design].
const HARD_SPEED: f32 = 1.15;
// A puddle's ring's size against the water's [design: a shallow pool, a smaller ring].
const PUDDLE_RING: f32 = 0.7;
// The puddles as the wet pass has them (rain_wet.wesl; rain_impacts.rs ties them): the flatness,
// the reach, the noise and its levels; the wet pass's own rings reach RIPPLE_FAR, fading from half
// of it, and the impacts' rings on a puddle take over across that band.
const FLAT_FROM: f32 = 0.95;
const FLAT_TO: f32 = 0.985;
const PUDDLE_FADE: f32 = 900.0;
const PUDDLE_FAR: f32 = 1300.0;
const PUDDLE_LARGE: f32 = 700.0;
const PUDDLE_SMALL: f32 = 170.0;
const PUDDLE_LARGE_SHARE: f32 = 0.7;
const PUDDLE_EMPTY: f32 = 1.02;
const PUDDLE_FULL: f32 = 0.56;
const PUDDLE_SHORE: f32 = 0.03;
const PUDDLE_DAMP: f32 = 0.08;
const RIPPLE_FAR: f32 = 600.0;

// The wet pass's puddle noise (rain_wet.wesl `wet_hash` to `wet_puddle`, the same lines).
fn pool_hash(n: u32) -> u32 {
    let state = n * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn pool_cell_hash(c: vec2<i32>, seed: u32) -> u32 {
    return pool_hash(bitcast<u32>(c.x) ^ pool_hash(bitcast<u32>(c.y) ^ pool_hash(seed)));
}

fn pool_unit(h: u32) -> f32 {
    return f32(h >> 8u) / 16777216.0;
}

fn pool_noise(p: vec2<f32>, seed: u32) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let c = vec2<i32>(i);
    let a = pool_unit(pool_cell_hash(c, seed));
    let b = pool_unit(pool_cell_hash(c + vec2<i32>(1, 0), seed));
    let d = pool_unit(pool_cell_hash(c + vec2<i32>(0, 1), seed));
    let e = pool_unit(pool_cell_hash(c + vec2<i32>(1, 1), seed));
    return mix(mix(a, b, u.x), mix(d, e, u.x), u.y);
}

fn pool_puddle_level(w: f32) -> f32 {
    return mix(PUDDLE_EMPTY, PUDDLE_FULL, clamp(w, 0.0, 1.0));
}

fn pool_puddle(xz: vec2<f32>, w: f32) -> vec2<f32> {
    let n = PUDDLE_LARGE_SHARE * pool_noise(xz / PUDDLE_LARGE, 61u) + (1.0 - PUDDLE_LARGE_SHARE) * pool_noise(xz / PUDDLE_SMALL, 62u);
    let level = pool_puddle_level(w);
    return vec2<f32>(smoothstep(level, level + PUDDLE_SHORE, n), smoothstep(level - PUDDLE_DAMP, level, n));
}

// Each kind's splash: x the crown's share, y its height, z the foot's share, w the droplets thrown
// [design: soil swallows a drop with a small dark puff, a weak crown and a droplet; a hard face
// throws a clear crown and droplets; a puddle a small crown, a ring and a droplet; not told: as
// before kinds].
fn imp_kind_look(kind: u32) -> vec4<f32> {
    if kind == KIND_ABSORBENT {
        return vec4<f32>(0.35, 0.55, 1.0, 1.0);
    }
    if kind == KIND_HARD {
        return vec4<f32>(1.2, 1.15, 0.7, 3.0);
    }
    if kind == KIND_PUDDLE {
        return vec4<f32>(0.5, 0.5, 1.0, 1.0);
    }
    return vec4<f32>(1.0, 1.0, 1.0, 3.0);
}

struct ImpactOut {
    @builtin(position) position: vec4<f32>,
    // rgb: the colour times the opacity (premultiplied); a: the opacity.
    @location(0) colour: vec4<f32>,
    // The place on the part's quad, -1..1 each way (the crown's y 0..1).
    // At the covered samples: under MSAA a pixel's centre can lie outside the quad.
    @location(1) @interpolate(perspective, centroid) at: vec2<f32>,
    // x: the part (0 crown, 1 foot, 2 droplet, 3 ring); y: a ring's line over its radius.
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
    let limit = SILHOUETTE * length(c.xyz);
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
    let i = vertex / VERTS;
    let part = (vertex % VERTS) / 6u;
    let corner = vertex % 6u;
    if f32(i) >= imp.origin.w {
        return out;
    }
    // The slot's home: the lattice cell congruent to its index within the region about the camera
    // (rain_impacts.rs `slot_cell`).
    let side = max(i32(imp.lattice.w), 1);
    let sides = vec2<i32>(side);
    let k = vec2<i32>(i32(i % u32(side)), i32(i / u32(side)));
    let base = vec2<i32>(imp.lattice.xy);
    let cell = base + (((k - base) % sides) + sides) % sides;
    // Its cycle: a hashed phase, the clock (rain_impacts.rs `cycle`).
    let period = max(imp.clock.y, 1.0e-3);
    let t = imp.clock.x + imp_unit(imp_seed(cell, 0, 1u), 0u) * period;
    let cycle = floor(t / period);
    let age = t - cycle * period;
    let seed = imp_seed(cell, i32(cycle) % WRAP_PERIODS, 2u);
    if age >= LIFE_RING * 1.2 {
        return out;
    }
    // Whether it strikes this cycle: by the rain's share, moved by the gust at its place.
    let strike = imp_unit(seed, 1u);
    if strike >= imp.clock.z * (1.0 + imp.gust.w) {
        return out;
    }
    let home = (vec2<f32>(cell) + vec2<f32>(imp_unit(seed, 2u), imp_unit(seed, 3u))) * imp.lattice.z;
    let offset = home - imp.origin.xz;
    let across = length(offset);
    if across > imp.near.x {
        return out;
    }
    let gust = nvf_wind_gust(home, imp.gust.xy, imp.gust.z, NO_RIPPLES);
    if strike >= imp.clock.z * (1.0 + imp.gust.w * (2.0 * gust - 1.0)) {
        return out;
    }
    // Not known: no splash guessed (the falling rain draws there as before).
    let probe = vec3<f32>(home.x, 0.0, home.y);
    if nvf_rain_known(cover_image, probe) < 0.5 {
        return out;
    }
    let top = nvf_rain_top(cover_image, probe);
    // Water whose surface stands above the known bottom rings; never a splash too.
    let water = imp_water(home);
    let on_water = water > NO_WATER && top < water + WATER_TOL;
    // Only a ring outlives a splash: on water, or a puddle's (its part 1, the kind told below).
    let vary = 0.8 + 0.4 * imp_unit(seed, 4u);
    let may_ring = on_water || (part == 1u && imp.wet.x > 0.0);
    if age >= select(LIFE_SPLASH, LIFE_RING, may_ring) * vary {
        return out;
    }
    if on_water && (part > 1u || imp_unit(seed, 6u) >= imp.clock.w) {
        return out;
    }

    // The receiver: what the scene shows there.
    var p = vec3<f32>(0.0);
    var n = vec3<f32>(0.0, 1.0, 0.0);
    if on_water {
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
        let first = imp_surface(vec2<i32>(floor(pix.xy)));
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
        if imp_at_rim(p, n, tu0, cross(tu0, n), imp.look.y) {
            return out;
        }
    }
    let dist = length(p);
    if dist < 1.0 {
        return out;
    }
    // The receiver's kind: water rings; a puddle where the wet pass draws one (its noise, its
    // flatness and reach, the standing water), as likely as the puddle covers the place; else what
    // the cover's ray hit there.
    var kind = KIND_WATER;
    if !on_water {
        kind = u32(clamp(round(nvf_rain_surface(cover_image, probe)), 0.0, 2.0));
        let w = clamp(imp.wet.x, 0.0, 1.0);
        if w > 0.0 {
            let pool = pool_puddle(home, w).x * smoothstep(FLAT_FROM, FLAT_TO, n.y) * (1.0 - smoothstep(PUDDLE_FADE, PUDDLE_FAR, dist));
            if imp_unit(seed, 7u) < pool {
                kind = KIND_PUDDLE;
            }
        }
    }
    let kind_look = imp_kind_look(kind);
    let ringed = on_water || (kind == KIND_PUDDLE && part == 1u);
    if !on_water && part >= 2u && f32(part - 2u) >= kind_look.w {
        return out;
    }
    let life = select(LIFE_SPLASH, LIFE_RING, ringed) * vary;
    if age >= life {
        return out;
    }
    let a = age / life;
    // Lifted off the surface against the depth test, more with distance.
    let lift = 0.6 + dist * 0.0015;
    let at = p + n * lift;
    // Out of the rain: no impact; soft across a roof's rim.
    let open = nvf_rain_open(cover_image, at + imp.origin.xyz, imp.air.xy);
    if open <= 0.02 {
        return out;
    }
    let fade = open * smoothstep(0.0, imp.near.y, dist) * (1.0 - smoothstep(imp.near.x * 0.8, imp.near.x, across)) * smoothstep(STEEP_FROM, STEEP_TO, n.y);
    var alpha = clamp(imp.look.x, 0.0, 1.0) * fade * (1.0 - imp_fog_share(dist));
    if alpha <= 1.0e-4 {
        return out;
    }
    let pixel = imp_pixel_size(dist);
    let fewest = imp.look.w * pixel;
    let size = imp.look.y * (0.7 + 0.6 * imp_unit(seed, 5u));
    // A basis on the surface.
    let tu = imp_tangent(n);
    let tv = cross(tu, n);
    // The quad's corners: s across, q along (0 or 1).
    let q = select(0.0, 1.0, corner == 2u || corner == 3u || corner == 5u);
    let s = select(-1.0, 1.0, corner == 1u || corner == 4u || corner == 5u);
    var pos = at;
    var tint = TINT;
    if ringed {
        // Thin rings growing out from the place, the second smaller and later; on a puddle one,
        // smaller, and only where the wet pass's own rings fade (none doubled near the camera).
        var r = imp.look.z * (0.7 + 0.6 * imp_unit(seed, 5u));
        var grow = a;
        var share = RING_SHARE;
        if !on_water {
            r *= PUDDLE_RING;
            share *= smoothstep(RIPPLE_FAR * 0.5, RIPPLE_FAR, dist);
            if share <= 0.0 {
                return out;
            }
        } else if part == 0u {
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
        let height = size * kind_look.y * (0.35 + 0.65 * sqrt(a));
        let width = size * (0.5 + 0.7 * sqrt(a));
        let h = max(height, fewest);
        let w = max(width, fewest);
        alpha *= CROWN_SHARE * kind_look.x * (1.0 - a) * (1.0 - a) * smoothstep(0.0, 0.08, a) * smoothstep(0.1, 0.4, facing) * (height / h) * (width / w);
        pos = at + side_way * (s * 0.5 * w) + n * (q * h);
        out.at = vec2<f32>(s, q);
        out.shape = vec4<f32>(0.0);
    } else if part == 1u {
        // The foot: spray spreading flat over the surface; on soil a small dark puff.
        let dust = kind == KIND_ABSORBENT;
        let radius = max(size * select(1.0, DUST_SIZE, dust) * (0.3 + 0.8 * a), fewest);
        alpha *= FOOT_SHARE * kind_look.z * pow(1.0 - a, 1.5);
        tint = select(TINT, DUST_TINT, dust);
        pos = at + tu * (s * radius) + tv * ((2.0 * q - 1.0) * radius);
        out.at = vec2<f32>(s, 2.0 * q - 1.0);
        out.shape = vec4<f32>(1.0, 0.0, 0.0, 0.0);
    } else {
        // A droplet thrown up and out, pulled down and pushed by the wind.
        let j = part - 2u;
        let turn = TAU * imp_unit(seed, 10u + j);
        let rise = 0.9 + 0.5 * imp_unit(seed, 13u + j);
        let speed = DROPLET_SPEED * select(1.0, HARD_SPEED, kind == KIND_HARD) * (0.6 + 0.8 * imp_unit(seed, 16u + j));
        let out_way = tu * cos(turn) + tv * sin(turn);
        let wind = vec3<f32>(imp.air.z, 0.0, imp.air.w) * DROPLET_WIND;
        let v0 = speed * (cos(rise) * out_way + sin(rise) * n) + wind;
        let g = vec3<f32>(0.0, -GRAVITY, 0.0);
        let head = at + v0 * age + 0.5 * g * age * age;
        let vel = v0 + g * age;
        // Back below the surface: gone.
        if dot(head - at, n) < -1.0 {
            return out;
        }
        let radius = DROPLET_SIZE * (0.6 + 0.8 * imp_unit(seed, 19u + j));
        let wide = max(2.0 * radius, fewest);
        alpha *= DROPLET_SHARE * (1.0 - a) * (2.0 * radius / wide);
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
        pos = mix(front, back, q) + side_way * (s * 0.5 * wide);
        out.at = vec2<f32>(s, 2.0 * q - 1.0);
        out.shape = vec4<f32>(2.0, 0.0, 0.0, 0.0);
    }
    alpha = clamp(alpha, 0.0, 1.0);
    if alpha <= 1.0e-4 {
        return out;
    }
    out.position = imp.clip_from_local * vec4<f32>(pos, 1.0);
    // The colour: the fog's, lifted, back to the fog's with distance; the flash on top.
    let fog = imp_fog_share(dist);
    let fog_c = imp_to_space(imp.colour.rgb);
    let c = imp_from_space(mix(fog_c * tint, fog_c, fog));
    let over = select(alpha, pow(alpha, DISPLAY_OPACITY), imp.colour.w > 0.5);
    // LOCAL LIGHT: the one place nvforever::rain_light's `nvf_rain_light` adds its light on the
    // spray (at `at + imp.origin.xyz`, linear, as the flash); none until it is bound here.
    let local_light = vec3<f32>(0.0);
    out.colour = vec4<f32>((c + max(imp.flash.rgb, vec3<f32>(0.0)) + local_light) * over, over);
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
        // The foot: a faint ring of spray.
        let r = sqrt(x * x + y * y);
        let e = (r - 0.7) / 0.3;
        v = clamp(1.0 - e * e, 0.0, 1.0) + 0.15 * clamp(1.0 - r * r, 0.0, 1.0);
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
