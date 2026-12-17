// The gear in hand wet by the rain (gear_wet.rs; docs/design/weather-wind.md): the weapon held in
// first person and the Pip-Boy take a film, drops on what faces up and streaks running down their
// sides; the arms' skin and sleeves a light film. Imported by nvf_assets nif_material.wesl under
// NVF_GEAR_WET, which only the main pass of first-person shapes has, and applied there to the
// colour, roughness and normal the lighting takes [design; the split into a film, drops on top and
// streaks on the sides, drops that come and go on clocks of their own, and gravity choosing which
// way the water runs follow Weick and Zhou, "Simulating Tropical Weather in Far Cry 6", GDC 2022,
// slides 44 and 48-50; no code or numbers taken].
//
// No bindings: the caller hands in what it has. Places are Bevy world (y up), lengths world units.
// The patterns are laid on the gear itself (its model's axes, or a skinned part's texture
// coordinates scaled to world units), never on the screen or the world, so they stay on the gun
// as the player turns; gravity, in the world, picks where drops sit and which way streaks run.

// gear_wet.rs TAG_BASE and Kind: the mesh tag a wet part carries.
const NVF_GEAR_TAG_BASE: u32 = 0x47570000u;
const NVF_GEAR_WEAPON: u32 = 1u;
const NVF_GEAR_PIPBOY: u32 = 2u;
const NVF_GEAR_SKIN: u32 = 3u;

// The film [design]: a porous surface (rough, not metal) loses up to DARKEN of its colour at full
// film; a sealed one goes to SEALED_ROUGH, a porous one keeps POROUS_KEEP of its roughness; no
// surface gets rougher than it was dry. Porosity runs from POROUS_FROM to POROUS_TO in roughness.
const NVF_GEAR_DARKEN: f32 = 0.4;
const NVF_GEAR_POROUS_FROM: f32 = 0.35;
const NVF_GEAR_POROUS_TO: f32 = 0.85;
const NVF_GEAR_SEALED_ROUGH: f32 = 0.2;
const NVF_GEAR_POROUS_KEEP: f32 = 0.7;
// Standing water (a drop, a streak) [design].
const NVF_GEAR_DROP_ROUGH: f32 = 0.08;
// Drops: two layers of cells this wide, a drop's radius a share of its cell, the normal's lean at
// its rim, the share of cells that ever hold one [design: drops of about 3 to 8 mm].
const NVF_GEAR_DROP_CELL: f32 = 0.9;
const NVF_GEAR_DROP_CELL_FINE: f32 = 0.55;
const NVF_GEAR_DROP_SMALL: f32 = 0.12;
const NVF_GEAR_DROP_LARGE: f32 = 0.32;
const NVF_GEAR_DROP_TILT: f32 = 0.7;
const NVF_GEAR_DROP_SHARE: f32 = 0.75;
// A drop or a streak narrower than PX_FROM view pixels is not drawn, wider than PX_TO in full:
// faded by its size on the screen instead of filtered, so nothing sparkles [design].
const NVF_GEAR_PX_FROM: f32 = 0.75;
const NVF_GEAR_PX_TO: f32 = 2.0;
// A drop's life turns a whole number of times, TURNS to TURNS + TURNS_SPAN - 1, while the clock
// runs once round DROP_WRAP (gear_wet.rs), so the clock's wrap shows nothing.
const NVF_GEAR_DROP_WRAP: f32 = 256.0;
const NVF_GEAR_DROP_TURNS: u32 = 16u;
const NVF_GEAR_DROP_TURNS_SPAN: u32 = 32u;
// Streaks: columns this wide down a side, a share of them holding one; a run comes down every
// PERIOD units, its trail LENGTH of that long; the normal's lean at its edge [design].
const NVF_GEAR_STREAK_COLUMN: f32 = 0.6;
const NVF_GEAR_STREAK_SHARE: f32 = 0.4;
const NVF_GEAR_STREAK_PERIOD: f32 = 14.0;
const NVF_GEAR_STREAK_LENGTH: f32 = 0.3;
const NVF_GEAR_STREAK_TILT: f32 = 0.45;
const NVF_GEAR_STREAK_WRAP: f32 = 64.0;
const NVF_GEAR_STREAK_TURNS: u32 = 8u;
const NVF_GEAR_STREAK_TURNS_SPAN: u32 = 16u;
// Texels glowing this much (the brightest channel of the emitted light) are left dry, fading in
// from GLOW_FROM [design].
const NVF_GEAR_GLOW_FROM: f32 = 0.02;
const NVF_GEAR_GLOW_TO: f32 = 0.15;

// A skinned part's texture coordinates and their change across a view pixel (taken by the caller
// in uniform control flow).
struct NvfGearUv {
    uv: vec2<f32>,
    dp_dx: vec3<f32>,
    dp_dy: vec3<f32>,
    duv_dx: vec2<f32>,
    duv_dy: vec2<f32>,
}

// Where the fragment is: its place, its face's normal (world, toward the viewer's side), the
// mesh's transforms, the texture frame, and the world units a view pixel covers there.
struct NvfGearPlace {
    world: vec3<f32>,
    normal: vec3<f32>,
    world_from_local: mat4x4<f32>,
    local_from_world: mat4x4<f32>,
    uv: NvfGearUv,
    footprint: f32,
}

// What the lighting takes: base colour (linear), perceptual roughness, metallic, the normal, and
// the emitted light (read only, to leave glowing texels alone).
struct NvfGearLit {
    base: vec3<f32>,
    rough: f32,
    metallic: f32,
    n: vec3<f32>,
    glow: vec3<f32>,
}

// The plane a pattern is laid in: q the place in world units, fixed on the gear; t1, t2 the world
// directions q.x and q.y grow along; ok 0 where there is none.
struct NvfGearFrame {
    q: vec2<f32>,
    t1: vec3<f32>,
    t2: vec3<f32>,
    ok: f32,
}

// The kind of gear a mesh tag marks, 0 for none.
fn nvf_gear_kind(tag: u32) -> u32 {
    let kind = tag & 0xffffu;
    let ours = (tag & 0xffff0000u) == NVF_GEAR_TAG_BASE;
    return select(0u, kind, ours && kind >= NVF_GEAR_WEAPON && kind <= NVF_GEAR_SKIN);
}

// The film and the drops of `kind` (globals.wesl nvf_gear, nvf_gear_clock), each 0..1.
fn nvf_gear_amounts(kind: u32, gear: vec4<f32>, clock: vec4<f32>) -> vec2<f32> {
    var a = vec2<f32>(0.0, 0.0);
    if kind == NVF_GEAR_WEAPON {
        a = gear.xy;
    } else if kind == NVF_GEAR_PIPBOY {
        a = gear.zw;
    } else if kind == NVF_GEAR_SKIN {
        a = vec2<f32>(clock.z, 0.0);
    }
    return clamp(a, vec2<f32>(0.0), vec2<f32>(1.0));
}

fn nvf_gear_mix(v: u32) -> u32 {
    var h = v ^ (v >> 16u);
    h = h * 0x7feb352du;
    h = h ^ (h >> 15u);
    h = h * 0x846ca68bu;
    return h ^ (h >> 16u);
}

// Four values in 0..1 for cell `c` of the pattern `seed`.
fn nvf_gear_hash(c: vec2<i32>, seed: u32) -> vec4<f32> {
    let a = nvf_gear_mix((bitcast<u32>(c.x) * 1597334677u) ^ nvf_gear_mix(bitcast<u32>(c.y) ^ (seed * 2654435761u)));
    let b = nvf_gear_mix(a ^ 0x9e3779b9u);
    let d = nvf_gear_mix(b ^ 0x85ebca6bu);
    let e = nvf_gear_mix(d ^ 0xc2b2ae35u);
    return vec4<f32>(vec4<u32>(a, b, d, e) >> vec4<u32>(8u)) * (1.0 / 16777216.0);
}

// A porous share 0..1: rough surfaces soak water up, metals less so.
fn nvf_gear_porosity(rough: f32, metallic: f32) -> f32 {
    return smoothstep(NVF_GEAR_POROUS_FROM, NVF_GEAR_POROUS_TO, rough) * (1.0 - 0.5 * clamp(metallic, 0.0, 1.0));
}

// The film `w` on a surface: rgb the colour, a the roughness.
fn nvf_gear_film(base: vec3<f32>, rough: f32, metallic: f32, w: f32) -> vec4<f32> {
    let p = nvf_gear_porosity(rough, metallic);
    let dark = 1.0 - NVF_GEAR_DARKEN * w * p * (1.0 - clamp(metallic, 0.0, 1.0));
    let goal = mix(NVF_GEAR_SEALED_ROUGH, rough * NVF_GEAR_POROUS_KEEP, p);
    return vec4<f32>(base * dark, min(rough, mix(rough, goal, w)));
}

// A rigid part's frame: the plane of the model axis nearest its face's normal, in the model's own
// space, scaled to world units.
fn nvf_gear_model_frame(place: NvfGearPlace) -> NvfGearFrame {
    let m = mat3x3<f32>(place.world_from_local[0].xyz, place.world_from_local[1].xyz, place.world_from_local[2].xyz);
    let lp = (place.local_from_world * vec4<f32>(place.world, 1.0)).xyz;
    let n = abs(transpose(m) * place.normal);
    var q = lp.xy;
    var e1 = vec3<f32>(1.0, 0.0, 0.0);
    var e2 = vec3<f32>(0.0, 1.0, 0.0);
    if n.x >= n.y && n.x >= n.z {
        q = lp.yz;
        e1 = vec3<f32>(0.0, 1.0, 0.0);
        e2 = vec3<f32>(0.0, 0.0, 1.0);
    } else if n.y >= n.z {
        q = lp.zx;
        e1 = vec3<f32>(0.0, 0.0, 1.0);
        e2 = vec3<f32>(1.0, 0.0, 0.0);
    }
    let w1 = m * e1;
    let w2 = m * e2;
    let s1 = length(w1);
    let s2 = length(w2);
    let ok = s1 > 1.0e-6 && s2 > 1.0e-6;
    return NvfGearFrame(q * vec2<f32>(s1, s2), w1 / max(s1, 1.0e-6), w2 / max(s2, 1.0e-6), select(0.0, 1.0, ok));
}

// A skinned part's frame (the Pip-Boy, posed by the arm's bones every frame, so its model space is
// not the drawn one): its texture coordinates, scaled to world units by how far the surface runs
// per unit of each, that scale rounded to a power of two so it holds still over a face.
fn nvf_gear_uv_frame(t: NvfGearUv) -> NvfGearFrame {
    let empty = NvfGearFrame(vec2<f32>(0.0), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), 0.0);
    let det = t.duv_dx.x * t.duv_dy.y - t.duv_dx.y * t.duv_dy.x;
    if !(abs(det) > 1.0e-14) {
        return empty;
    }
    let dp_du = (t.dp_dx * t.duv_dy.y - t.dp_dy * t.duv_dx.y) / det;
    let dp_dv = (t.dp_dy * t.duv_dx.x - t.dp_dx * t.duv_dy.x) / det;
    let su = length(dp_du);
    let sv = length(dp_dv);
    if !(su > 1.0e-6 && sv > 1.0e-6 && su < 1.0e6 && sv < 1.0e6) {
        return empty;
    }
    let steps = exp2(round(log2(vec2<f32>(su, sv))));
    return NvfGearFrame(t.uv * steps, dp_du / su, dp_dv / sv, 1.0);
}

// One layer of drops at `q`: xy the normal's lean (in q's axes), z how much water stands there.
// Each cell may hold a drop of its own size and place; it comes, stays and goes on its own turn of
// `clock`, and fewer cells hold one as `amount` falls.
fn nvf_gear_drops(q: vec2<f32>, cell: f32, seed: u32, amount: f32, clock: f32, footprint: f32) -> vec3<f32> {
    let g = q / cell;
    let c = vec2<i32>(floor(g));
    let f = g - floor(g);
    let h = nvf_gear_hash(c, seed);
    let k = nvf_gear_hash(c, seed + 7u);
    let radius = mix(NVF_GEAR_DROP_SMALL, NVF_GEAR_DROP_LARGE, h.x);
    let centre = vec2<f32>(radius) + (1.0 - 2.0 * radius) * h.yz;
    let d = (f - centre) / radius;
    let r2 = dot(d, d);
    let turns = f32(NVF_GEAR_DROP_TURNS + u32(h.w * f32(NVF_GEAR_DROP_TURNS_SPAN)));
    let life = fract(clock * turns / NVF_GEAR_DROP_WRAP + k.x);
    let shown = smoothstep(0.0, 0.06, life) * (1.0 - smoothstep(0.7, 1.0, life));
    let here = select(0.0, smoothstep(k.y * 0.9, k.y * 0.9 + 0.1, amount), k.z < NVF_GEAR_DROP_SHARE);
    let px = radius * cell / max(footprint, 1.0e-6);
    let fade = smoothstep(NVF_GEAR_PX_FROM, NVF_GEAR_PX_TO, px);
    let edge = 1.0 - smoothstep(0.75, 1.0, sqrt(min(r2, 1.0)));
    let w = select(0.0, shown * here * fade * edge, r2 < 1.0);
    return vec3<f32>(d * (NVF_GEAR_DROP_TILT * w), w);
}

// Streaks running down a side at `q`, `down` gravity in q's axes: xy the normal's lean, z the
// water. They run along whichever of the plane's two fixed axes is nearer the fall, so they do not
// slide across the gun as it sways, and the other way up when the gun is turned over.
fn nvf_gear_streaks(q: vec2<f32>, down: vec2<f32>, amount: f32, clock: f32, footprint: f32) -> vec3<f32> {
    let steep = max(abs(down.x), abs(down.y));
    if steep < 0.3 {
        return vec3<f32>(0.0);
    }
    let along_x = abs(down.x) >= abs(down.y);
    let fall = select(q.y * sign(down.y), q.x * sign(down.x), along_x);
    let across = select(q.x, q.y, along_x) / NVF_GEAR_STREAK_COLUMN;
    let column = i32(floor(across));
    let h = nvf_gear_hash(vec2<i32>(column, select(1, 2, along_x)), 11u);
    let k = nvf_gear_hash(vec2<i32>(column, select(3, 4, along_x)), 13u);
    let width = mix(0.06, 0.16, h.x);
    let centre = mix(width, 1.0 - width, h.y);
    let x = (across - floor(across) - centre) / width;
    let turns = f32(NVF_GEAR_STREAK_TURNS + u32(h.z * f32(NVF_GEAR_STREAK_TURNS_SPAN)));
    // 0 at a run's head, growing back up its trail; the head moves down as the clock runs.
    let u = fract(clock * turns / NVF_GEAR_STREAK_WRAP - fall / NVF_GEAR_STREAK_PERIOD + h.w);
    let trail = smoothstep(0.0, 0.012, u) * (1.0 - smoothstep(0.0, NVF_GEAR_STREAK_LENGTH, u));
    let here = select(0.0, smoothstep(k.y * 0.9, k.y * 0.9 + 0.1, amount), k.x < NVF_GEAR_STREAK_SHARE);
    let px = width * NVF_GEAR_STREAK_COLUMN / max(footprint, 1.0e-6);
    let fade = smoothstep(NVF_GEAR_PX_FROM, NVF_GEAR_PX_TO, px);
    let w = select(0.0, trail * here * fade * smoothstep(0.3, 0.6, steep) * (1.0 - x * x), abs(x) < 1.0);
    let lean = x * NVF_GEAR_STREAK_TILT * w;
    return vec3<f32>(select(vec2<f32>(lean, 0.0), vec2<f32>(0.0, lean), along_x), w);
}

// The gear's wetness on what the lighting takes: the film (darker if porous, glossier if sealed,
// never rougher), then on the weapon and the Pip-Boy drops on faces turned up and streaks down
// the sides, leaning the normal and smoothing the surface where water stands. Glowing texels keep
// their look; the emitted light itself is never changed.
fn nvf_gear_apply(kind: u32, amounts: vec2<f32>, clocks: vec2<f32>, lit: NvfGearLit, place: NvfGearPlace) -> NvfGearLit {
    var wet = lit;
    let glow = max(max(lit.glow.r, lit.glow.g), lit.glow.b);
    let keep = 1.0 - smoothstep(NVF_GEAR_GLOW_FROM, NVF_GEAR_GLOW_TO, glow);
    let film = amounts.x * keep;
    let drops = amounts.y * keep;
    let filmed = nvf_gear_film(lit.base, lit.rough, lit.metallic, film);
    wet.base = filmed.rgb;
    wet.rough = filmed.a;
    if kind == NVF_GEAR_SKIN || !(drops > 0.0) {
        return wet;
    }
    var frame = nvf_gear_model_frame(place);
    if kind == NVF_GEAR_PIPBOY {
        frame = nvf_gear_uv_frame(place.uv);
    }
    let n_len = length(place.normal);
    if frame.ok <= 0.0 || !(n_len > 1.0e-6) {
        return wet;
    }
    let up = place.normal.y / n_len;
    // Drops sit on faces turned up, a few beads on the sides; streaks run down steep faces.
    let top = smoothstep(0.2, 0.7, up);
    let side = 1.0 - smoothstep(0.55, 0.9, abs(up));
    let beads = max(top, 0.2 * side);
    let a = nvf_gear_drops(frame.q, NVF_GEAR_DROP_CELL, 1u, drops, clocks.x, place.footprint);
    let b = nvf_gear_drops(frame.q + vec2<f32>(0.37, 0.61), NVF_GEAR_DROP_CELL_FINE, 2u, drops, clocks.x, place.footprint);
    let s = nvf_gear_streaks(frame.q, vec2<f32>(-frame.t1.y, -frame.t2.y), drops, clocks.y, place.footprint);
    let lean = (a.xy + b.xy) * beads + s.xy * side;
    let water = clamp(max(max(a.z, b.z) * beads, s.z * side), 0.0, 1.0);
    let n = lit.n + frame.t1 * lean.x + frame.t2 * lean.y;
    wet.n = select(lit.n, normalize(n), dot(n, n) > 1.0e-8);
    wet.rough = min(wet.rough, mix(wet.rough, NVF_GEAR_DROP_ROUGH, water));
    let p = nvf_gear_porosity(lit.rough, lit.metallic);
    wet.base = wet.base * (1.0 - 0.5 * NVF_GEAR_DARKEN * water * p * (1.0 - clamp(lit.metallic, 0.0, 1.0)));
    return wet;
}
