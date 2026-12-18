// Actors wet by the rain (actor_wet.rs; docs/design/weather-wind.md): the third-person player's
// body, NPCs, companions and creatures take a film and, on what can hold them, a few static beads
// of water, each actor by its own amounts and each shape by its kind of surface. Imported by
// nvf_assets nif_material.wesl under NVF_ACTOR_WET (every lit NIF main pass but first-person,
// landscape, plant and eye shapes; nif_material.rs `actor_wet_applies`) and applied there to the
// colour, roughness and normal the lighting takes, before it, as the gear's wetness is [design;
// the darkening by porosity and the gloss held apart from it, after Weick and Zhou, "Simulating
// Tropical Weather in Far Cry 6", GDC 2022, slides 36 and 40 / guide sections 08 and 11; clothing
// and hair tuned through porosity with a cap on wet cloth's smoothness, slide 46 / guide 13; skin
// with one static droplet pattern and no scrolling sheets, slide 47 / guide 14; no code or numbers
// taken. The per-kind constants below are NVForever's own].
//
// No bindings: the caller hands in what it has. Which actor a shape belongs to and what kind of
// surface it is ride on its mesh tag (actor_wet.rs `Kind::tag`): the high half NVF_ACTOR_TAG_BASE,
// bits 8-15 the kind, bits 0-7 the actor's slot + 1 (0: not tracked, dry). The slot's film and
// drops are in the frame's globals (globals.wesl `nvf_actor`, two slots a vector). Two actors that
// share a material differ by their tags alone, so no material holds an actor's water.

// actor_wet.rs TAG_BASE, Kind and SLOTS.
const NVF_ACTOR_TAG_BASE: u32 = 0x41570000u;
const NVF_ACTOR_NEUTRAL: u32 = 1u;
const NVF_ACTOR_CLOTH: u32 = 2u;
const NVF_ACTOR_LEATHER: u32 = 3u;
const NVF_ACTOR_SKIN: u32 = 4u;
const NVF_ACTOR_HAIR: u32 = 5u;
const NVF_ACTOR_METAL: u32 = 6u;
const NVF_ACTOR_HIDE: u32 = 7u;
const NVF_ACTOR_SLOTS: u32 = 32u;

// The responses [design, NVForever adaptation]. Porous surfaces (rough, not metal) darken; sealed
// ones gloss; nothing gets rougher than it was dry.
// - Unknown (a modded shape nothing names): the gear's film, milder: porosity from roughness.
const NVF_ACTOR_NEUTRAL_DARKEN: f32 = 0.3;
const NVF_ACTOR_POROUS_FROM: f32 = 0.35;
const NVF_ACTOR_POROUS_TO: f32 = 0.85;
const NVF_ACTOR_SEALED_ROUGH: f32 = 0.25;
const NVF_ACTOR_POROUS_KEEP: f32 = 0.75;
// - Cloth soaks: darkens most, goes no smoother than CLOTH_FLOOR (wet cloth is no polished
//   surface, guide 13), and shows its water longer than it has it (the film to CLOTH_SHOW).
const NVF_ACTOR_CLOTH_DARKEN: f32 = 0.45;
const NVF_ACTOR_CLOTH_FLOOR: f32 = 0.55;
const NVF_ACTOR_CLOTH_SHOW: f32 = 0.6;
// - Leather: darkens a little, glosses toward LEATHER_ROUGH, beads.
const NVF_ACTOR_LEATHER_DARKEN: f32 = 0.2;
const NVF_ACTOR_LEATHER_ROUGH: f32 = 0.35;
// - Skin: no darkening, a sheen (its roughness times SKIN_KEEP); skin and metal show the film to
//   FAST_SHOW, so they look dry well before cloth does.
const NVF_ACTOR_SKIN_KEEP: f32 = 0.75;
const NVF_ACTOR_FAST_SHOW: f32 = 1.6;
// - Hair: darkens and clumps a little (its roughness times HAIR_KEEP), no beads.
const NVF_ACTOR_HAIR_DARKEN: f32 = 0.3;
const NVF_ACTOR_HAIR_KEEP: f32 = 0.7;
// - Metal and power armour: no darkening (metal does not soak, guide 11), gloss, beads.
const NVF_ACTOR_METAL_ROUGH: f32 = 0.15;
// - A creature's hide: the neutral rule, darker.
const NVF_ACTOR_HIDE_DARKEN: f32 = 0.35;
// The share of the drops each kind shows as beads.
const NVF_ACTOR_DROPS_NEUTRAL: f32 = 0.3;
const NVF_ACTOR_DROPS_CLOTH: f32 = 0.2;
const NVF_ACTOR_DROPS_LEATHER: f32 = 0.7;
const NVF_ACTOR_DROPS_SKIN: f32 = 0.6;
const NVF_ACTOR_DROPS_METAL: f32 = 1.0;
const NVF_ACTOR_DROPS_HIDE: f32 = 0.4;
// Standing water's roughness.
const NVF_ACTOR_DROP_ROUGH: f32 = 0.08;
// The beads: one static pattern in texture space (guide 14: no motion that reads as artificial),
// UV_CELLS cells a texture unit, a texture unit taken as about UV_WORLD world units on an actor
// [hypothesis: body and outfit textures span about a metre], a bead's radius a share of its cell,
// the normal's lean at its rim, the share of cells that ever hold one.
const NVF_ACTOR_UV_CELLS: f32 = 64.0;
const NVF_ACTOR_UV_WORLD: f32 = 60.0;
const NVF_ACTOR_DROP_SMALL: f32 = 0.12;
const NVF_ACTOR_DROP_LARGE: f32 = 0.3;
const NVF_ACTOR_DROP_TILT: f32 = 0.6;
const NVF_ACTOR_DROP_SHARE: f32 = 0.6;
// A bead narrower than PX_FROM view pixels is not drawn, wider than PX_TO in full (no sparkle).
const NVF_ACTOR_PX_FROM: f32 = 0.75;
const NVF_ACTOR_PX_TO: f32 = 2.0;
// Glowing texels stay dry, fading in from GLOW_FROM (the brightest emitted channel).
const NVF_ACTOR_GLOW_FROM: f32 = 0.02;
const NVF_ACTOR_GLOW_TO: f32 = 0.15;

// Where the fragment is: its face's normal (world), its tangent (xyz world, w the bitangent's
// sign; 0 without tangents), its texture coordinates (z 1 when it has them) and the world units a
// view pixel covers there.
struct NvfActorPlace {
    normal: vec3<f32>,
    tangent: vec4<f32>,
    uv: vec3<f32>,
    footprint: f32,
}

// What the lighting takes: base colour (linear), perceptual roughness, metallic, the normal, and
// the emitted light (read only).
struct NvfActorLit {
    base: vec3<f32>,
    rough: f32,
    metallic: f32,
    n: vec3<f32>,
    glow: vec3<f32>,
}

// The actor slot a mesh tag names, 1..SLOTS; 0 for none (not an actor's, or not tracked).
fn nvf_actor_slot(tag: u32) -> u32 {
    let slot = tag & 0xffu;
    let ours = (tag & 0xffff0000u) == NVF_ACTOR_TAG_BASE;
    return select(0u, slot, ours && slot >= 1u && slot <= NVF_ACTOR_SLOTS);
}

// The kind of surface a mesh tag marks; 0 for none.
fn nvf_actor_kind(tag: u32) -> u32 {
    let kind = (tag >> 8u) & 0xffu;
    return select(0u, kind, nvf_actor_slot(tag) != 0u && kind >= NVF_ACTOR_NEUTRAL && kind <= NVF_ACTOR_HIDE);
}

// The globals' vector holding the tag's slot (0 for a tag of none: always in range).
fn nvf_actor_pair(tag: u32) -> u32 {
    return (max(nvf_actor_slot(tag), 1u) - 1u) / 2u;
}

// The film and drops of the tag's slot from its vector `pair`, each 0..1.
fn nvf_actor_amounts(tag: u32, pair: vec4<f32>) -> vec2<f32> {
    let odd = ((max(nvf_actor_slot(tag), 1u) - 1u) & 1u) == 1u;
    return clamp(select(pair.xy, pair.zw, odd), vec2<f32>(0.0), vec2<f32>(1.0));
}

// `film` to the power `e`, 0 at 0.
fn nvf_actor_show(film: f32, e: f32) -> f32 {
    return select(0.0, pow(max(film, 1.0e-6), e), film > 0.0);
}

// What `kind` makes of the film `film` on a surface of roughness `rough` and metallic `metallic`:
// x the film as shown, y the colour lost at full film (before the metallic share), z the roughness
// the film goes to, w the share of the drops shown as beads.
fn nvf_actor_response(kind: u32, film: f32, rough: f32, metallic: f32) -> vec4<f32> {
    let m = clamp(metallic, 0.0, 1.0);
    let p = smoothstep(NVF_ACTOR_POROUS_FROM, NVF_ACTOR_POROUS_TO, rough) * (1.0 - 0.5 * m);
    let porous_goal = mix(NVF_ACTOR_SEALED_ROUGH, rough * NVF_ACTOR_POROUS_KEEP, p);
    var r = vec4<f32>(film, NVF_ACTOR_NEUTRAL_DARKEN * p, porous_goal, NVF_ACTOR_DROPS_NEUTRAL);
    if kind == NVF_ACTOR_CLOTH {
        r = vec4<f32>(nvf_actor_show(film, NVF_ACTOR_CLOTH_SHOW), NVF_ACTOR_CLOTH_DARKEN, max(rough * NVF_ACTOR_POROUS_KEEP, NVF_ACTOR_CLOTH_FLOOR), NVF_ACTOR_DROPS_CLOTH);
    } else if kind == NVF_ACTOR_LEATHER {
        r = vec4<f32>(film, NVF_ACTOR_LEATHER_DARKEN, NVF_ACTOR_LEATHER_ROUGH, NVF_ACTOR_DROPS_LEATHER);
    } else if kind == NVF_ACTOR_SKIN {
        r = vec4<f32>(nvf_actor_show(film, NVF_ACTOR_FAST_SHOW), 0.0, rough * NVF_ACTOR_SKIN_KEEP, NVF_ACTOR_DROPS_SKIN);
    } else if kind == NVF_ACTOR_HAIR {
        r = vec4<f32>(film, NVF_ACTOR_HAIR_DARKEN, rough * NVF_ACTOR_HAIR_KEEP, 0.0);
    } else if kind == NVF_ACTOR_METAL {
        r = vec4<f32>(nvf_actor_show(film, NVF_ACTOR_FAST_SHOW), 0.0, NVF_ACTOR_METAL_ROUGH, NVF_ACTOR_DROPS_METAL);
    } else if kind == NVF_ACTOR_HIDE {
        r = vec4<f32>(film, NVF_ACTOR_HIDE_DARKEN * p, porous_goal, NVF_ACTOR_DROPS_HIDE);
    }
    return r;
}

fn nvf_actor_mix(v: u32) -> u32 {
    var h = v ^ (v >> 16u);
    h = h * 0x7feb352du;
    h = h ^ (h >> 15u);
    h = h * 0x846ca68bu;
    return h ^ (h >> 16u);
}

// Four values in 0..1 for cell `c` of the pattern `seed`.
fn nvf_actor_hash(c: vec2<i32>, seed: u32) -> vec4<f32> {
    let a = nvf_actor_mix((bitcast<u32>(c.x) * 1597334677u) ^ nvf_actor_mix(bitcast<u32>(c.y) ^ (seed * 2654435761u)));
    let b = nvf_actor_mix(a ^ 0x9e3779b9u);
    let d = nvf_actor_mix(b ^ 0x85ebca6bu);
    let e = nvf_actor_mix(d ^ 0xc2b2ae35u);
    return vec4<f32>(vec4<u32>(a, b, d, e) >> vec4<u32>(8u)) * (1.0 / 16777216.0);
}

// The static beads at texture coordinates `uv`: xy the normal's lean (along u and v), z how much
// water stands there. A cell may hold a bead of its own size and place; more cells hold one as
// `amount` rises. Nothing here reads the time: the pattern never moves (guide 14).
fn nvf_actor_beads(uv: vec2<f32>, amount: f32, footprint: f32) -> vec3<f32> {
    let g = uv * NVF_ACTOR_UV_CELLS;
    let c = vec2<i32>(floor(g));
    let f = g - floor(g);
    let h = nvf_actor_hash(c, 5u);
    let k = nvf_actor_hash(c, 9u);
    let radius = mix(NVF_ACTOR_DROP_SMALL, NVF_ACTOR_DROP_LARGE, h.x);
    let centre = vec2<f32>(radius) + (1.0 - 2.0 * radius) * h.yz;
    let d = (f - centre) / radius;
    let r2 = dot(d, d);
    let here = select(0.0, smoothstep(k.y * 0.9, k.y * 0.9 + 0.1, amount), k.z < NVF_ACTOR_DROP_SHARE);
    let px = radius * (NVF_ACTOR_UV_WORLD / NVF_ACTOR_UV_CELLS) / max(footprint, 1.0e-6);
    let fade = smoothstep(NVF_ACTOR_PX_FROM, NVF_ACTOR_PX_TO, px);
    let edge = 1.0 - smoothstep(0.75, 1.0, sqrt(min(r2, 1.0)));
    let w = select(0.0, here * fade * edge, r2 < 1.0);
    return vec3<f32>(d * (NVF_ACTOR_DROP_TILT * w), w);
}

// An actor's wetness on what the lighting takes: the film by the kind's response (darker if it
// soaks, glossier if sealed, never rougher), then where the kind holds beads and the mesh has
// texture coordinates, the static beads, smoothing the surface where water stands and, with
// tangents, leaning the normal at their rims. Glowing texels keep their look. No derivatives.
fn nvf_actor_apply(kind: u32, amounts: vec2<f32>, lit: NvfActorLit, place: NvfActorPlace) -> NvfActorLit {
    var wet = lit;
    let glow = max(max(lit.glow.r, lit.glow.g), lit.glow.b);
    let keep = 1.0 - smoothstep(NVF_ACTOR_GLOW_FROM, NVF_ACTOR_GLOW_TO, glow);
    let m = clamp(lit.metallic, 0.0, 1.0);
    let r = nvf_actor_response(kind, amounts.x * keep, lit.rough, lit.metallic);
    let w = clamp(r.x, 0.0, 1.0);
    wet.base = lit.base * (1.0 - r.y * w * (1.0 - m));
    wet.rough = min(lit.rough, mix(lit.rough, r.z, w));
    let drops = amounts.y * keep * r.w;
    if !(drops > 0.0) || place.uv.z < 0.5 {
        return wet;
    }
    let n_len = length(place.normal);
    let up = select(0.0, place.normal.y / n_len, n_len > 1.0e-6);
    // Beads sit mostly on what faces up; a few cling to the sides.
    let sit = max(smoothstep(0.0, 0.6, up), 0.3);
    let b = nvf_actor_beads(place.uv.xy, drops, place.footprint);
    let water = clamp(b.z * sit, 0.0, 1.0);
    wet.rough = min(wet.rough, mix(wet.rough, NVF_ACTOR_DROP_ROUGH, water));
    let t = place.tangent.xyz - lit.n * dot(lit.n, place.tangent.xyz);
    let t_len = length(t);
    if t_len > 1.0e-6 {
        let tu = t / t_len;
        let tv = cross(lit.n, tu) * select(-1.0, 1.0, place.tangent.w >= 0.0);
        let n = lit.n + (tu * b.x + tv * b.y) * sit;
        wet.n = select(lit.n, normalize(n), dot(n, n) > 1.0e-8);
    }
    return wet;
}
