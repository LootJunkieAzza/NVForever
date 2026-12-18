// Droplets and running beads on the world's non-porous surfaces (rain_wet.wesl draws them; CPU
// twins and tests in rain_wet.rs `bead_twin`): resting drops on faces turned up, that come as the
// film grows, grow with it and here and there merge; and on steep faces beads that run down in
// lanes, each at its own pace with pauses (stick and slip), leaving a thin fading trail above
// them [design; the split into drops on faces turned up and streaks running down the sides, two
// layers of drops of their own sizes and turns, and sparkle avoided at a distance, after Weick and
// Zhou, "Simulating Tropical Weather in Far Cry 6", GDC 2022, slides 48 to 50 / guide sections 15
// to 17; no code or numbers taken. An NVForever adaptation: closed-form patterns laid in the world
// on the face's plane, not authored textures in a mesh's own coordinates, since the static world
// carries no such maps; the first-person gear's own patterns are gear_wet.wesl's].
//
// No bindings, no texture reads: the caller hands in the place, the amounts, the clock and the
// world units one view pixel covers. Places are Bevy world (y up), lengths world units (about 70 a
// metre). Every pattern is a function of the world place alone (and of the clock, for the beads),
// so nothing swims with the camera or its jitter; a drop or a bead narrower than NVF_BEAD_PX_FROM
// pixels is not drawn and its edge is as soft as one pixel, so nothing sparkles [design; and
// NVForever-rain-research.md §D: a feature clamped to a pixel's width loses opacity instead].

// rain_wet.rs CLOCK_WRAP: the seconds the composite's clock (`air.z`) wraps at. A bead's progress
// turns a whole number of times over it, so the wrap shows nothing.
const NVF_BEAD_WRAP: f32 = 1024.0;
// Faces whose normal's up component reaches TOP_UP hold resting drops laid on the level (world x,
// z); below it the face's own plane, about the vertical, with the beads' lanes [design].
const NVF_BEAD_TOP_UP: f32 = 0.75;
// The side plane's directions: the face's horizontal facing rounded to one of SECTORS, so a lane's
// across axis holds still over a face (a per-pixel axis would multiply the depth normal's noise by
// the world coordinate's size) and runs within half a sector (11.25 degrees) of the fall line
// [design].
const NVF_BEAD_SECTORS: f32 = 16.0;
// Resting drops [design: stylised, larger than real drops so they read at play distances; observed:
// an in-game picture of a truck at 5 m showed drops of 1 cm as single pixels]: two
// layers of cells CELL and CELL_FINE units wide, a drop's largest radius a share of its cell from
// SMALL to LARGE (2.1 to 4.9 units across, 3 to 7 cm) on the coarse layer, FINE_SMALL to
// FINE_LARGE (2 to 3 units) on the fine one, its centre kept MARGIN of its radius off the cell's
// sides; SHARE of the cells ever hold one (a soaked level face about 30 % covered: rain_wet.rs
// tests it), each coming when the film passes its own start (APPEAR_FROM to APPEAR_TO) and
// reaching its size GROW of the film later; two layers' drops closer than MERGE (in the lens's
// height) join.
const NVF_BEAD_CELL: f32 = 6.5;
const NVF_BEAD_CELL_FINE: f32 = 4.5;
const NVF_BEAD_SMALL: f32 = 0.16;
const NVF_BEAD_LARGE: f32 = 0.38;
const NVF_BEAD_FINE_SMALL: f32 = 0.22;
const NVF_BEAD_FINE_LARGE: f32 = 0.33;
const NVF_BEAD_MARGIN: f32 = 1.15;
const NVF_BEAD_SHARE: f32 = 0.7;
const NVF_BEAD_APPEAR_FROM: f32 = 0.15;
const NVF_BEAD_APPEAR_TO: f32 = 0.8;
const NVF_BEAD_GROW: f32 = 0.25;
const NVF_BEAD_MERGE: f32 = 0.4;
// The fine layer's cells moved off the coarse ones' by (SHIFT_X, SHIFT_Y) units [design].
const NVF_BEAD_SHIFT_X: f32 = 2.3;
const NVF_BEAD_SHIFT_Y: f32 = 1.7;
// A lens's normal leans this much at its rim (in the plane's units over the face's normal); its
// rim from RIM_FROM of its radius (a ring wide enough to cover a pixel on a drop 3 pixels across)
// [design].
const NVF_BEAD_TILT: f32 = 1.1;
const NVF_BEAD_RIM_FROM: f32 = 0.35;
// A drop or a bead narrower than PX_FROM view pixels is not drawn, wider than PX_TO in full; its
// rim and cap are drawn as such from SHARP_FROM pixels across, in full from SHARP_TO (3 pixels);
// below that the composite shows their mean [design].
const NVF_BEAD_PX_FROM: f32 = 1.2;
const NVF_BEAD_PX_TO: f32 = 2.4;
const NVF_BEAD_SHARP_FROM: f32 = 1.8;
const NVF_BEAD_SHARP_TO: f32 = 3.0;
// Running beads [design, stylised as the drops]: lanes LANE units wide across the face (so beads
// about 8 to 14 units apart where neighbouring lanes run), LANE_SHARE of them ever holding beads
// (in a storm a door about 75 units wide and 70 tall shows some 10 at once); a bead's radius
// RUN_SMALL to RUN_LARGE (2 to 3.5 units across), RUN_LONG times longer down the fall; one bead
// every SPACING_LEAST to SPACING_MOST units down its lane.
const NVF_BEAD_LANE: f32 = 9.0;
const NVF_BEAD_LANE_SHARE: f32 = 0.85;
const NVF_BEAD_RUN_SMALL: f32 = 1.0;
const NVF_BEAD_RUN_LARGE: f32 = 1.75;
const NVF_BEAD_RUN_LONG: f32 = 1.35;
const NVF_BEAD_SPACING_LEAST: f32 = 30.0;
const NVF_BEAD_SPACING_MOST: f32 = 60.0;
// A lane's motion: it moves one spacing PACE times over the clock's wrap (PACE_LEAST to
// PACE_LEAST + PACE_SPAN - 1, the lane's rank: a lane that runs only in heavier rain runs faster;
// about 0.5 to 5.6 units a second), in HOPS hops a spacing (HOPS_LEAST to HOPS_LEAST + HOPS_SPAN -
// 1), each hop stuck for STICK_LEAST to STICK_MOST of its time, then slipping [design].
const NVF_BEAD_PACE_LEAST: u32 = 16u;
const NVF_BEAD_PACE_SPAN: u32 = 80u;
const NVF_BEAD_HOPS_LEAST: u32 = 2u;
const NVF_BEAD_HOPS_SPAN: u32 = 4u;
const NVF_BEAD_STICK_LEAST: f32 = 0.3;
const NVF_BEAD_STICK_MOST: f32 = 0.8;
// A bead's trail: TRAIL_LEAST to TRAIL_MOST units up from its middle (a lane's own), never nearer
// than TRAIL_GAP to the bead above; TRAIL_WIDTH of its radius wide, at TRAIL_WET of the bead's
// water; the bead's lean RUN_TILT [design].
const NVF_BEAD_TRAIL_LEAST: f32 = 15.0;
const NVF_BEAD_TRAIL_MOST: f32 = 40.0;
const NVF_BEAD_TRAIL_GAP: f32 = 4.0;
const NVF_BEAD_TRAIL_WIDTH: f32 = 0.45;
const NVF_BEAD_TRAIL_WET: f32 = 0.6;
const NVF_BEAD_RUN_TILT: f32 = 0.9;
// No drop or bead is drawn where a pixel covers this many units or more: the largest of them
// (2 x max(CELL x LARGE, RUN_LARGE) = 4.94 units) is then under PX_FROM pixels (rain_wet.rs tests
// it). At a 960-line main pass whose pixel covers 0.55 units at 5 m, the smallest drops (2 units)
// hold to about 15 m, the largest (5 units) to the composite's 30 m fade [counted, not measured].
const NVF_BEAD_FOOTPRINT_MOST: f32 = 4.12;
// A layer's height where it holds no drop (well under the merge's reach) [design].
const NVF_BEAD_NONE: f32 = -4.0;

// What the water shows at a place.
struct NvfBead {
    // The normal's lean along the plane's two axes (`NvfBeadFrame` t1, t2), 0 where no water.
    lean: vec2<f32>,
    // 0..1: how much of the pixel the water covers (a drop, a bead, a trail).
    cover: f32,
    // 0..1: where in the lens the place lies, 0 in its middle, 1 at its rim (0 on a trail).
    rim: f32,
    // 0..1: how sharp a highlight the lens may carry (many pixels across).
    sharp: f32,
    // 1 where what covers the pixel is a bead's trail (a thin line, no lens), else 0.
    trail: f32,
    // The place in the lens's own radius from its middle, along t1 and t2 (0 on a trail).
    at: vec2<f32>,
}

// The plane a face's pattern is laid in: q the place in world units, t1 and t2 the world
// directions q.x and q.y grow along, a seed of its own, side 1 for a steep face's plane (lanes:
// q.x across, q.y up), else 0 (the level: world x, z).
struct NvfBeadFrame {
    q: vec2<f32>,
    t1: vec3<f32>,
    t2: vec3<f32>,
    seed: u32,
    side: f32,
}

fn nvf_bead_mix(v: u32) -> u32 {
    var h = v ^ (v >> 16u);
    h = h * 0x7feb352du;
    h = h ^ (h >> 15u);
    h = h * 0x846ca68bu;
    return h ^ (h >> 16u);
}

// Four values in 0..1 for cell `c` of the pattern `seed`.
fn nvf_bead_hash(c: vec2<i32>, seed: u32) -> vec4<f32> {
    let a = nvf_bead_mix((bitcast<u32>(c.x) * 1597334677u) ^ nvf_bead_mix(bitcast<u32>(c.y) ^ (seed * 2654435761u)));
    let b = nvf_bead_mix(a ^ 0x9e3779b9u);
    let d = nvf_bead_mix(b ^ 0x85ebca6bu);
    let e = nvf_bead_mix(d ^ 0xc2b2ae35u);
    return vec4<f32>(vec4<u32>(a, b, d, e) >> vec4<u32>(8u)) * (1.0 / 16777216.0);
}

// The plane of the face at `world` of unit normal `n`: the level for a face turned up, else the
// vertical plane across the face's horizontal facing (its sector), q.y the height.
fn nvf_bead_frame(world: vec3<f32>, n: vec3<f32>) -> NvfBeadFrame {
    if n.y >= NVF_BEAD_TOP_UP {
        return NvfBeadFrame(world.xz, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), 16u, 0.0);
    }
    let turn = 6.28318531 / NVF_BEAD_SECTORS;
    let k = round(atan2(n.z, n.x) / turn);
    let a = k * turn;
    // Across the face: level, square to the sector's facing.
    let across = vec2<f32>(-sin(a), cos(a));
    let slot = u32(i32(k) + i32(NVF_BEAD_SECTORS)) % u32(NVF_BEAD_SECTORS);
    return NvfBeadFrame(vec2<f32>(dot(world.xz, across), world.y), vec3<f32>(across.x, 0.0, across.y), vec3<f32>(0.0, 1.0, 0.0), 32u + 4u * slot, 1.0);
}

// A smooth maximum of two heights: where they lie within `k` of each other the lenses join.
fn nvf_bead_smax(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return max(a, b) + h * h * k * 0.25;
}

// One layer of resting drops at `q` (cells `cell` units wide, a drop's largest radius `small` to
// `large` of it, pattern `seed`) for the film `amount`: xy the place in the drop's own radius from
// its middle, z the lens's height (1 in its middle, 0 at its rim, below outside; NVF_BEAD_NONE
// where the cell holds none now), w its radius in units (0 for none).
fn nvf_bead_drop(q: vec2<f32>, cell: f32, small: f32, large: f32, seed: u32, amount: f32) -> vec4<f32> {
    let g = q / cell;
    let c = floor(g);
    let h = nvf_bead_hash(vec2<i32>(c), seed);
    var grown = 0.0;
    if h.x < NVF_BEAD_SHARE {
        let start = mix(NVF_BEAD_APPEAR_FROM, NVF_BEAD_APPEAR_TO, h.x / NVF_BEAD_SHARE);
        grown = smoothstep(start, start + NVF_BEAD_GROW, amount);
    }
    let size = mix(small, large, h.y);
    let radius = size * sqrt(grown);
    if radius <= 1.0e-4 {
        return vec4<f32>(0.0, 0.0, NVF_BEAD_NONE, 0.0);
    }
    // The middle placed for the drop's full size, so it grows where it stands.
    let m = NVF_BEAD_MARGIN * size;
    let centre = vec2<f32>(m) + (1.0 - 2.0 * m) * h.zw;
    let d = (g - c - centre) / radius;
    return vec4<f32>(d, 1.0 - dot(d, d), radius * cell);
}

// Resting drops at `q` for the film `amount` 0..1 (none when dry), a view pixel covering
// `footprint` units there, pattern `seed`: two layers, joined where they meet.
fn nvf_bead_resting(q: vec2<f32>, amount: f32, footprint: f32, seed: u32) -> NvfBead {
    let none = NvfBead(vec2<f32>(0.0), 0.0, 0.0, 0.0, 0.0, vec2<f32>(0.0));
    let w = clamp(amount, 0.0, 1.0);
    if w <= 0.0 || !(footprint > 0.0) {
        return none;
    }
    let a = nvf_bead_drop(q, NVF_BEAD_CELL, NVF_BEAD_SMALL, NVF_BEAD_LARGE, seed, w);
    let b = nvf_bead_drop(q + vec2<f32>(NVF_BEAD_SHIFT_X, NVF_BEAD_SHIFT_Y), NVF_BEAD_CELL_FINE, NVF_BEAD_FINE_SMALL, NVF_BEAD_FINE_LARGE, seed + 1u, w);
    let dom = select(b, a, a.z >= b.z);
    if dom.w <= 0.0 {
        return none;
    }
    let px = 2.0 * dom.w / footprint;
    let fade = smoothstep(NVF_BEAD_PX_FROM, NVF_BEAD_PX_TO, px);
    if fade <= 0.0 {
        return none;
    }
    let top = nvf_bead_smax(a.z, b.z, NVF_BEAD_MERGE);
    // One pixel's change of the height at the rim (its slope there is 2 over the radius).
    let soft = footprint / dom.w;
    let cover = clamp(smoothstep(-soft, soft, top) * fade, 0.0, 1.0);
    let rim = smoothstep(NVF_BEAD_RIM_FROM, 1.0, sqrt(clamp(1.0 - top, 0.0, 1.0)));
    return NvfBead(dom.xy * (NVF_BEAD_TILT * cover), cover, rim, smoothstep(NVF_BEAD_SHARP_FROM, NVF_BEAD_SHARP_TO, px), 0.0, dom.xy);
}

// How far a lane's beads have come down, in spacings, at `seconds` (within NVF_BEAD_WRAP): `hops`
// hops a spacing, `pace` spacings a wrap, each hop stuck for `stick` of its time then slipping.
// Never goes back; a whole number of spacings over a wrap.
fn nvf_bead_travelled(seconds: f32, hops: u32, pace: u32, stick: f32) -> f32 {
    let beat = max(seconds, 0.0) * f32(hops * pace) / NVF_BEAD_WRAP;
    let slip = smoothstep(stick, 1.0, fract(beat));
    return (floor(beat) + slip) / f32(hops);
}

// Beads running down a steep face at `q` (q.x across, q.y up, the side frame's) with the running
// `run` 0..1 (how much runs: the rain on the face, then the drying film; none: nothing), at
// `seconds` of the composite's clock, a view pixel covering `footprint` units, pattern `seed`.
// Lanes come in by their rank as `run` grows, the faster ones last, so as it falls they thin
// out and the slowest remain.
fn nvf_bead_running(q: vec2<f32>, run: f32, seconds: f32, footprint: f32, seed: u32) -> NvfBead {
    let none = NvfBead(vec2<f32>(0.0), 0.0, 0.0, 0.0, 0.0, vec2<f32>(0.0));
    let r_on = clamp(run, 0.0, 1.0);
    if r_on <= 0.0 || !(footprint > 0.0) {
        return none;
    }
    let across = q.x / NVF_BEAD_LANE;
    let lane = floor(across);
    let h = nvf_bead_hash(vec2<i32>(i32(lane), 0), seed);
    if h.x >= NVF_BEAD_LANE_SHARE {
        return none;
    }
    let rank = h.x / NVF_BEAD_LANE_SHARE;
    let here = smoothstep(rank * 0.9, rank * 0.9 + 0.1, r_on);
    let radius = mix(NVF_BEAD_RUN_SMALL, NVF_BEAD_RUN_LARGE, h.y);
    let px = 2.0 * radius / footprint;
    let fade = smoothstep(NVF_BEAD_PX_FROM, NVF_BEAD_PX_TO, px) * here;
    if fade <= 0.0 {
        return none;
    }
    let edge = NVF_BEAD_MARGIN * radius;
    let centre = mix(edge, NVF_BEAD_LANE - edge, h.z);
    // Across the lane from the bead's middle (units), and in its radius.
    let off = (across - lane) * NVF_BEAD_LANE - centre;
    let soft = footprint / radius;
    let x = off / radius;
    if abs(x) >= 1.0 + soft {
        return none;
    }
    let g = nvf_bead_hash(vec2<i32>(i32(lane), 1), seed);
    let spacing = mix(NVF_BEAD_SPACING_LEAST, NVF_BEAD_SPACING_MOST, g.x);
    let stick = mix(NVF_BEAD_STICK_LEAST, NVF_BEAD_STICK_MOST, g.y);
    let hops = NVF_BEAD_HOPS_LEAST + min(u32(h.w * f32(NVF_BEAD_HOPS_SPAN)), NVF_BEAD_HOPS_SPAN - 1u);
    let pace = NVF_BEAD_PACE_LEAST + min(u32(rank * f32(NVF_BEAD_PACE_SPAN)), NVF_BEAD_PACE_SPAN - 1u);
    let travelled = nvf_bead_travelled(seconds, hops, pace, stick);
    // 0 at a bead's middle, growing up the lane: as `travelled` grows the middle moves down.
    let u = fract(travelled + g.z + q.y / spacing);
    // Units above the bead's middle; below it (negative) only as far as the bead's own lower half
    // reaches (`below`), so the trail may run most of a spacing up.
    let up_u = u * spacing;
    let below = 2.0 * radius * NVF_BEAD_RUN_LONG;
    let along = select(up_u, up_u - spacing, up_u > spacing - below);
    let e = vec2<f32>(x, along / (radius * NVF_BEAD_RUN_LONG));
    let top = 1.0 - dot(e, e);
    let head = smoothstep(-soft, soft, top);
    // The trail above it: the lane's own length, ending TRAIL_GAP short of where the next bead's
    // lower half begins; at least a pixel wide, fainter by as much as it was widened.
    let t_long = min(mix(NVF_BEAD_TRAIL_LEAST, NVF_BEAD_TRAIL_MOST, g.w), spacing - below - NVF_BEAD_TRAIL_GAP);
    let t_width = radius * NVF_BEAD_TRAIL_WIDTH;
    let t_drawn = max(t_width, footprint);
    let t_half = 0.5 * t_drawn;
    let across_trail = 1.0 - smoothstep(t_half - 0.5 * footprint, t_half + 0.5 * footprint, abs(off));
    let up_trail = select(0.0, 1.0 - smoothstep(0.0, t_long, along), along > 0.0);
    let trail = across_trail * up_trail * (t_width / t_drawn) * NVF_BEAD_TRAIL_WET;
    let cover = clamp(max(head, trail) * fade, 0.0, 1.0);
    let lens = head >= trail;
    let rim = select(0.0, smoothstep(NVF_BEAD_RIM_FROM, 1.0, sqrt(clamp(1.0 - top, 0.0, 1.0))), lens);
    return NvfBead(e * (NVF_BEAD_RUN_TILT * head * fade), cover, rim, smoothstep(NVF_BEAD_SHARP_FROM, NVF_BEAD_SHARP_TO, px) * head, select(1.0, 0.0, lens), select(vec2<f32>(0.0), e, lens));
}
