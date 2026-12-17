//! Grass by distance (docs/design/weather-wind.md §3): reduced versions of a grass shape as
//! index lists over its own vertices ([`levels`]), the version a chunk is drawn with at a
//! distance ([`level_for`]), and the share of plants kept farther out ([`keep_share`],
//! [`thin`], [`bucket_at`]). Plain arithmetic on the CPU, no ECS and no GPU: the instanced
//! path in grass.rs calls it, and grass.wesl repeats [`keep_share`] and [`thin`].

use bevy::math::Vec3;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

/// A reduced version of a shape: triangles over the shape's original vertices.
#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    /// Triangles, three indices each, into the original vertices.
    pub indices: Vec<u32>,
    /// The vertices `indices` uses, ascending.
    pub vertices: Vec<u32>,
    /// How far the surface, its outline or its texture mapping moved at most, in model units
    /// (vertex colour and sway weight counted as distances, [`COLOUR_UNITS`], [`SWAY_UNITS`]).
    pub error: f32,
}

/// Shapes of fewer triangles get no reduced version: they are sparse already [design].
const FEWEST: usize = 64;
/// The triangle shares the versions aim at, in turn [design].
const SHARES: [f32; 3] = [0.5, 0.25, 0.12];
/// Shapes of at least this many triangles also get the last share [design].
const LARGE: usize = 2048;
/// A version must save at least this share of the triangles of the one before [design].
const LEAST_SAVING: f32 = 0.25;
/// No version moves anything farther than this share of the shape's height [design].
const MOST_ERROR: f32 = 0.15;
/// Each piece keeps at least this share of its area: a card's area is what it covers [design].
const LEAST_AREA: f32 = 0.9;
/// A colour difference of 1 counts as this share of the shape's height [design].
const COLOUR_UNITS: f32 = 0.1;
/// A sway weight difference of 1 counts as this share of the shape's height: the weight moves
/// the vertex in the wind [design].
const SWAY_UNITS: f32 = 0.25;
/// Moving the outline costs this much more than its distance, in the order of collapses: the
/// outline of an alpha-cut card is its silhouette [design].
const OUTLINE_WEIGHT: f32 = 0.5;
/// A collapse may turn no remaining triangle further than this (cosine, about 75 degrees).
const LEAST_TURN_COS: f32 = 0.25;
/// A version is drawn where its error projects to less than this many pixels [design].
const PIXELS: f32 = 0.75;
/// A chunk keeps a version until the camera is this share nearer than where it took it
/// [design].
const HYSTERESIS: f32 = 0.1;
/// The width in rank over which a plant goes: at share s, ranks up to s are whole and ranks
/// from s + THIN_BAND are gone [design].
pub const THIN_BAND: f32 = 0.1;

/// Reduced versions of one grass shape, coarser in turn; full detail is not among them.
///
/// Half-edge collapse onto existing vertices, cheapest first (a priority queue), so a version
/// is only another index list over the original vertices. Vertices at the same position are
/// one node; a collapse moves every vertex of the node onto a vertex of the target node that
/// it shares an edge with and that has one look (position, UV, colour), so a UV seam moves
/// along itself and no crack opens; a vertex with no such neighbour (another piece, the other
/// side of a seam) stops the collapse, so separate pieces are never joined. The cost of a
/// collapse is how far it moves things: the surface (the distance of the moved vertex from
/// the new triangles' planes and back), the outline (the distance of the moved vertex from
/// the outline that remains; outline vertices move only along the outline, corners where it
/// turns only at a cost) and the texture mapping, colour and sway weight (their values at the
/// moved vertex's place against its own; UV turned into units by the local UV-to-position
/// scale). A node's error is the most any collapse onto it moved, the collapsed node's own
/// error added. Refused: collapses that turn or flatten a triangle, that change the mesh's
/// topology (the link condition), that leave a piece less than [`LEAST_AREA`] of its area,
/// and any moving the lowest (foot) or highest (tip) vertex of a piece.
///
/// Aims at [`SHARES`] of the triangles; a version that saves less than [`LEAST_SAVING`] of
/// the one before, or moves more than [`MOST_ERROR`] of the shape's height, is left out. No
/// version for fewer than [`FEWEST`] triangles. Degenerate, out of range and non-finite
/// triangles are left out of every version; two-sided cards (each triangle twice) keep both
/// sides alike. Deterministic; O(n log n).
pub fn levels(positions: &[Vec3], uvs: &[[f32; 2]], colors: &[[f32; 4]], indices: &[u32]) -> Vec<Level> {
    let Some(mut m) = Reducer::new(positions, uvs, colors, indices) else { return Vec::new() };
    let total = m.live;
    let mut heap = BinaryHeap::new();
    for u in 0..m.at.len() as u32 {
        for v in m.neighbours(u) {
            m.offer(&mut heap, u, v);
        }
    }
    let shares = if total >= LARGE { &SHARES[..] } else { &SHARES[..2] };
    let (mut found, mut error) = (Vec::new(), 0.0f32);
    for &share in shares {
        let goal = (total as f32 * share) as usize;
        let mut dry = false;
        while m.live > goal {
            let Some(e) = heap.pop() else {
                dry = true;
                break;
            };
            if m.version[e.a as usize] != e.va || m.version[e.b as usize] != e.vb {
                continue;
            }
            let Some(p) = m.plan(e.a, e.b) else { continue };
            if p.err > m.limit {
                continue;
            }
            m.apply(e.a, e.b, &p);
            error = error.max(p.err);
            m.requeue(&mut heap, e.b);
            if heap.len() > 16 * m.at.len() + 1024 {
                let version = &m.version;
                heap.retain(|e| version[e.a as usize] == e.va && version[e.b as usize] == e.vb);
            }
        }
        found.push(m.snapshot(error));
        if dry {
            break;
        }
    }
    let mut last = total;
    found
        .into_iter()
        .filter(|l| {
            let n = l.indices.len() / 3;
            let keep = n as f32 <= last as f32 * (1.0 - LEAST_SAVING) && l.error <= m.limit;
            if keep {
                last = n;
            }
            keep
        })
        .collect()
}

/// The version to draw at `distance`: 0 is full detail, k is `levels[k - 1]` (`errors` holds
/// the versions' errors in order). The coarsest whose error projects under [`PIXELS`]
/// (`error * pixels_per_unit_at_1 / distance`), where a version no coarser than `current`
/// is judged [`HYSTERESIS`] farther away, so a camera at the edge does not flicker between
/// two. Full detail for a distance that is zero, negative or not a number, and a version
/// whose error is not a number is never taken.
pub fn level_for(errors: &[f32], distance: f32, pixels_per_unit_at_1: f32, current: usize) -> usize {
    if distance.is_nan() || distance <= 0.0 || pixels_per_unit_at_1.is_nan() || pixels_per_unit_at_1 < 0.0 {
        return 0;
    }
    let mut pick = 0;
    for (k, &e) in (1..).zip(errors) {
        let at = if k <= current { distance * (1.0 + HYSTERESIS) } else { distance };
        if e >= 0.0 && e * pixels_per_unit_at_1 < PIXELS * at {
            pick = k;
        }
    }
    pick
}

/// The share of plants kept at `distance`: 1 up to `start`, falling smoothly to `least` at
/// `end` and staying there; never rising with distance. `zoom` is the focal length over the
/// reference one, so a zoomed-in view thins as at `distance / zoom` (not positive or not a
/// number: 1). As grass.wesl has it:
///
/// `d = distance / zoom; t = smoothstep(start, end, d); share = 1 - (1 - least) * t`
///
/// (`t = 3x² - 2x³` with `x = clamp((d - start) / (end - start), 0, 1)`; `t = 1` past `start`
/// when `end <= start`). `least` is held to 0..1.
pub fn keep_share(distance: f32, zoom: f32, start: f32, end: f32, least: f32) -> f32 {
    let zoom = if zoom > 0.0 { zoom } else { 1.0 };
    let d = distance / zoom;
    if d.is_nan() || d <= start || start.is_nan() {
        return 1.0;
    }
    let least = if least.is_nan() { 1.0 } else { least.clamp(0.0, 1.0) };
    let x = if end > start { ((d - start) / (end - start)).min(1.0) } else { 1.0 };
    let t = x * x * (3.0 - 2.0 * x);
    1.0 - (1.0 - least) * t
}

/// How far a plant of `rank` has gone at keep share `share`: 0 whole, 1 gone, in between
/// sinking. As grass.wesl has it:
///
/// `thin = clamp((rank - share) / THIN_BAND, 0, 1)`
///
/// Share 1 keeps every rank below 1 whole; as the share falls with distance the value only
/// rises, so a plant gone at one distance stays gone farther out. Not a number: 0.
pub fn thin(rank: f32, share: f32) -> f32 {
    let x = (rank - share) / THIN_BAND;
    if x.is_nan() {
        0.0
    } else {
        x.clamp(0.0, 1.0)
    }
}

/// The bucket a chunk is drawn with at keep share `share`: its records sorted by ascending
/// rank, the smallest bucket whose first plant left out (rank `ranks_past[b]`, the record at
/// the bucket's size; `f32::INFINITY` when the chunk has no more) is wholly gone, so every
/// plant after it is too. `full` (the chunk's own bucket) when none smaller is.
pub fn bucket_at(ranks_past: &[f32; 5], share: f32, full: usize) -> usize {
    let full = full.min(ranks_past.len() - 1);
    ranks_past[..full].iter().position(|&r| thin(r, share) >= 1.0).unwrap_or(full)
}

/// A collapse in the queue: cheapest first, then by its nodes; stale once either node's
/// version moved on.
struct Entry {
    cost: f32,
    a: u32,
    b: u32,
    va: u32,
    vb: u32,
}

impl Ord for Entry {
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost.total_cmp(&self.cost).then(o.a.cmp(&self.a)).then(o.b.cmp(&self.b))
    }
}

impl PartialOrd for Entry {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl PartialEq for Entry {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}

impl Eq for Entry {}

/// One collapse worked out: the error at the target after it, its place in the queue, where
/// each vertex of the collapsed node goes (sorted), and the area each piece gains (negative:
/// loses).
struct Plan {
    err: f32,
    cost: f32,
    map: Vec<(u32, u32)>,
    area: Vec<(u32, f32)>,
}

/// A shape being reduced.
struct Reducer {
    /// The nodes: the distinct positions of the vertices in use.
    at: Vec<Vec3>,
    /// Per vertex: its node.
    node: Vec<u32>,
    /// Per vertex: the first vertex of its piece with the same position, UV and colour.
    rep: Vec<u32>,
    /// Per vertex: uv, colour rgb, sway weight.
    attr: Vec<[f32; 6]>,
    tris: Vec<[u32; 3]>,
    alive: Vec<bool>,
    /// Per triangle: its piece (connected by shared vertices).
    piece: Vec<u32>,
    /// Per node: the triangles using it (dead ones too, until filtered).
    tris_of: Vec<Vec<u32>>,
    locked: Vec<bool>,
    version: Vec<u32>,
    err: Vec<f32>,
    /// Per piece: its area now, and the least it may have.
    area: Vec<f32>,
    least_area: Vec<f32>,
    live: usize,
    /// Twice the least area of a triangle that counts.
    tiny: f32,
    /// The shape's extent (bounding box diagonal).
    size: f32,
    colour_units: f32,
    sway_units: f32,
    limit: f32,
}

/// A float's bits, with -0 as 0.
fn bits(x: f32) -> u32 {
    if x == 0.0 {
        0
    } else {
        x.to_bits()
    }
}

/// The root of `x` in a union-find forest, halving paths on the way.
fn root(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        let up = parent[parent[x as usize] as usize];
        parent[x as usize] = up;
        x = up;
    }
    x
}

fn segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let l = ab.length_squared();
    let t = if l > 0.0 { ((p - a).dot(ab) / l).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + ab * t)).length()
}

/// `p`'s barycentric coordinates in triangle `q` (of `p` projected onto its plane; outside
/// the triangle some are negative). `q` must not be degenerate.
fn barycentric(p: Vec3, q: [Vec3; 3]) -> [f32; 3] {
    let (e0, e1, e2) = (q[1] - q[0], q[2] - q[0], p - q[0]);
    let (d00, d01, d11, d20, d21) = (e0.dot(e0), e0.dot(e1), e1.dot(e1), e2.dot(e0), e2.dot(e1));
    let den = d00 * d11 - d01 * d01;
    let v = (d11 * d20 - d01 * d21) / den;
    let w = (d00 * d21 - d01 * d20) / den;
    [1.0 - v - w, v, w]
}

/// Twice the area of a triangle in UV.
fn uv_area(a: [f32; 6], b: [f32; 6], c: [f32; 6]) -> f32 {
    ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs()
}

fn add_area(area: &mut Vec<(u32, f32)>, piece: u32, d: f32) {
    match area.iter_mut().find(|e| e.0 == piece) {
        Some(e) => e.1 += d,
        None => area.push((piece, d)),
    }
}

impl Reducer {
    fn new(positions: &[Vec3], uvs: &[[f32; 2]], colors: &[[f32; 4]], indices: &[u32]) -> Option<Reducer> {
        let fine = |v: u32| positions.get(v as usize).is_some_and(|p| p.is_finite());
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for &v in indices {
            if fine(v) {
                lo = lo.min(positions[v as usize]);
                hi = hi.max(positions[v as usize]);
            }
        }
        let size = (hi - lo).length();
        if !size.is_finite() || size <= 0.0 {
            return None;
        }
        let tiny = size * size * 1e-10;
        let tris: Vec<[u32; 3]> = indices
            .as_chunks::<3>()
            .0
            .iter()
            .copied()
            .filter(|t| {
                t[0] != t[1] && t[1] != t[2] && t[0] != t[2] && t.iter().all(|&v| fine(v)) && {
                    let p = t.map(|v| positions[v as usize]);
                    (p[1] - p[0]).cross(p[2] - p[0]).length() > tiny
                }
            })
            .collect();
        if tris.len() < FEWEST {
            return None;
        }
        let n = positions.len();
        let attr: Vec<[f32; 6]> = (0..n)
            .map(|v| {
                let uv = uvs.get(v).copied().unwrap_or([0.0; 2]);
                let c = colors.get(v).copied().unwrap_or([1.0; 4]);
                [uv[0], uv[1], c[0], c[1], c[2], c[3]].map(|x| if x.is_finite() { x } else { 0.0 })
            })
            .collect();
        // Pieces: triangles joined by shared vertices.
        let mut parent: Vec<u32> = (0..n as u32).collect();
        for t in &tris {
            for &v in &t[1..] {
                let (x, y) = (root(&mut parent, t[0]), root(&mut parent, v));
                if x != y {
                    parent[x.max(y) as usize] = x.min(y);
                }
            }
        }
        let mut piece_of_root = vec![u32::MAX; n];
        let mut pieces = 0u32;
        let piece: Vec<u32> = tris
            .iter()
            .map(|t| {
                let r = root(&mut parent, t[0]) as usize;
                if piece_of_root[r] == u32::MAX {
                    piece_of_root[r] = pieces;
                    pieces += 1;
                }
                piece_of_root[r]
            })
            .collect();
        // Nodes, and each vertex's look within its piece.
        let mut used = vec![false; n];
        for t in &tris {
            for &v in t {
                used[v as usize] = true;
            }
        }
        let (mut node, mut rep) = (vec![u32::MAX; n], vec![u32::MAX; n]);
        let mut at = Vec::new();
        let mut by_place: HashMap<[u32; 3], u32> = HashMap::new();
        let mut by_look: HashMap<[u32; 10], u32> = HashMap::new();
        for (v, (&u, p)) in used.iter().zip(positions).enumerate() {
            if !u {
                continue;
            }
            let k = p.to_array().map(bits);
            node[v] = *by_place.entry(k).or_insert_with(|| {
                at.push(*p);
                at.len() as u32 - 1
            });
            let a = attr[v].map(bits);
            let key = [k[0], k[1], k[2], a[0], a[1], a[2], a[3], a[4], a[5], root(&mut parent, v as u32)];
            rep[v] = *by_look.entry(key).or_insert(v as u32);
        }
        // Areas, feet and tips.
        let mut area = vec![0.0f32; pieces as usize];
        let (mut foot, mut tip) = (vec![None::<u32>; pieces as usize], vec![None::<u32>; pieces as usize]);
        let z = |v: u32| positions[v as usize].z;
        for (t, &pc) in tris.iter().zip(&piece) {
            let p = t.map(|v| positions[v as usize]);
            area[pc as usize] += 0.5 * (p[1] - p[0]).cross(p[2] - p[0]).length();
            for &v in t {
                let f = &mut foot[pc as usize];
                if f.is_none_or(|f| z(v) < z(f) || (z(v) == z(f) && v < f)) {
                    *f = Some(v);
                }
                let h = &mut tip[pc as usize];
                if h.is_none_or(|h| z(v) > z(h) || (z(v) == z(h) && v < h)) {
                    *h = Some(v);
                }
            }
        }
        let mut locked = vec![false; at.len()];
        for &v in foot.iter().chain(&tip).flatten() {
            locked[node[v as usize] as usize] = true;
        }
        let mut tris_of = vec![Vec::new(); at.len()];
        for (i, t) in tris.iter().enumerate() {
            for &v in t {
                tris_of[node[v as usize] as usize].push(i as u32);
            }
        }
        let height = hi.z - lo.z;
        let scale = if height > size * 1e-3 { height } else { size };
        let live = tris.len();
        Some(Reducer {
            node,
            rep,
            attr,
            alive: vec![true; live],
            piece,
            tris_of,
            locked,
            version: vec![0; at.len()],
            err: vec![0.0; at.len()],
            least_area: area.iter().map(|a| a * LEAST_AREA).collect(),
            area,
            at,
            tris,
            live,
            tiny,
            size,
            colour_units: COLOUR_UNITS * scale,
            sway_units: SWAY_UNITS * scale,
            limit: MOST_ERROR * scale,
        })
    }

    fn nodes(&self, t: u32) -> [u32; 3] {
        self.tris[t as usize].map(|v| self.node[v as usize])
    }

    fn live_tris(&self, u: u32) -> impl Iterator<Item = u32> + '_ {
        self.tris_of[u as usize].iter().copied().filter(|&t| self.alive[t as usize])
    }

    /// The nodes sharing a triangle with `u`, ascending.
    fn neighbours(&self, u: u32) -> Vec<u32> {
        let mut v: Vec<u32> = self.live_tris(u).flat_map(|t| self.nodes(t)).filter(|&n| n != u).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// The nodes `u` shares an outline edge with, ascending: an edge of other than two
    /// distinct faces (a triangle and its other side are one face), so the edge of a card,
    /// or a line where cards meet.
    fn outline(&self, u: u32) -> Vec<u32> {
        let mut faces: Vec<[u32; 3]> = self
            .live_tris(u)
            .map(|t| {
                let mut f = self.nodes(t);
                f.sort_unstable();
                f
            })
            .collect();
        faces.sort_unstable();
        faces.dedup();
        let mut ends: Vec<u32> = faces.iter().flatten().copied().filter(|&n| n != u).collect();
        ends.sort_unstable();
        ends.chunk_by(|x, y| x == y).filter(|g| g.len() != 2).map(|g| g[0]).collect()
    }

    fn attr_error(&self, x: [f32; 6], y: [f32; 6], uv_scale: f32) -> f32 {
        let uv = ((x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2)).sqrt() * uv_scale;
        let rgb = ((x[2] - y[2]).powi(2) + (x[3] - y[3]).powi(2) + (x[4] - y[4]).powi(2)).sqrt() * self.colour_units;
        let sway = (x[5] - y[5]).abs() * self.sway_units;
        uv.max(rgb).max(sway)
    }

    /// Collapsing node `a` onto node `b`, worked out; `None` where refused.
    fn plan(&self, a: u32, b: u32) -> Option<Plan> {
        if a == b || self.locked[a as usize] {
            return None;
        }
        let around: Vec<u32> = self.live_tris(a).collect();
        if around.is_empty() {
            return None;
        }
        let near_a = self.neighbours(a);
        near_a.binary_search(&b).ok()?;
        let near_b = self.neighbours(b);
        // Link condition: the nodes next to both are the corners of the triangles on the edge.
        let mut opposite = Vec::new();
        for &t in &around {
            let f = self.nodes(t);
            if f.contains(&b) {
                opposite.extend(f.into_iter().filter(|&n| n != a && n != b));
            }
        }
        if near_a.iter().any(|n| *n != b && near_b.binary_search(n).is_ok() && !opposite.contains(n)) {
            return None;
        }
        let (pa, pb) = (self.at[a as usize], self.at[b as usize]);
        // An outline node moves only along the outline, as far as the moved corner is from
        // the outline that remains.
        let bound = match self.outline(a).as_slice() {
            [] => 0.0,
            &[x, y] if x == b || y == b => {
                let c = if x == b { y } else { x };
                segment_distance(pa, pb, self.at[c as usize])
            }
            _ => return None,
        };
        // Where each vertex of `a` goes: the one look of `b` it shares an edge with.
        let (mut from, mut map) = (Vec::new(), Vec::new());
        for &t in &around {
            let (tri, f) = (self.tris[t as usize], self.nodes(t));
            for (&v, &n) in tri.iter().zip(&f) {
                if n != a {
                    continue;
                }
                from.push(v);
                map.extend(tri.iter().zip(&f).filter(|&(_, &m)| m == b).map(|(&w, _)| (v, self.rep[w as usize])));
            }
        }
        from.sort_unstable();
        from.dedup();
        map.sort_unstable();
        map.dedup();
        if map.len() != from.len() || map.windows(2).any(|w| w[0].0 == w[1].0) {
            return None;
        }
        let to = |v: u32| map.binary_search_by_key(&v, |m| m.0).map_or(v, |i| map[i].1);
        // The local UV-to-position scale.
        let (mut area3, mut area_uv) = (0.0f32, 0.0f32);
        for &t in &around {
            let p = self.nodes(t).map(|n| self.at[n as usize]);
            area3 += (p[1] - p[0]).cross(p[2] - p[0]).length();
            let [x, y, z] = self.tris[t as usize].map(|v| self.attr[v as usize]);
            area_uv += uv_area(x, y, z);
        }
        let uv_scale = if area_uv > 1e-12 { (area3 / area_uv).sqrt() } else { self.size };
        let (mut plane, mut looks, mut near, mut best) = (0.0f32, 0.0f32, false, (f32::NEG_INFINITY, 0.0f32));
        let mut area = Vec::new();
        for &t in &around {
            let (tri, f) = (self.tris[t as usize], self.nodes(t));
            let p = f.map(|n| self.at[n as usize]);
            let old = (p[1] - p[0]).cross(p[2] - p[0]);
            let pc = self.piece[t as usize];
            if f.contains(&b) {
                add_area(&mut area, pc, -0.5 * old.length());
                continue;
            }
            let moved = tri.map(|v| if self.node[v as usize] == a { to(v) } else { v });
            let q = moved.map(|v| self.at[self.node[v as usize] as usize]);
            let new = (q[1] - q[0]).cross(q[2] - q[0]);
            let (lo, ln) = (old.length(), new.length());
            if ln <= self.tiny || lo <= 0.0 || new.dot(old) <= LEAST_TURN_COS * lo * ln {
                return None;
            }
            add_area(&mut area, pc, 0.5 * (ln - lo));
            plane = plane.max((pa - q[0]).dot(new / ln).abs()).max((pb - p[0]).dot(old / lo).abs());
            // The texture, colour and sway at the moved vertex's place against its own.
            let Some(own) = tri.iter().copied().find(|&v| self.node[v as usize] == a) else { continue };
            let w = barycentric(pa, q);
            let x = moved.map(|v| self.attr[v as usize]);
            let mixed: [f32; 6] = std::array::from_fn(|k| x[0][k] * w[0] + x[1][k] * w[1] + x[2][k] * w[2]);
            let e = self.attr_error(mixed, self.attr[own as usize], uv_scale);
            let inside = w[0].min(w[1]).min(w[2]);
            if inside >= -0.25 {
                looks = looks.max(e);
                near = true;
            }
            if inside > best.0 {
                best = (inside, e);
            }
        }
        if !near && best.0.is_finite() {
            looks = best.1;
        }
        if area.iter().any(|&(pc, d)| self.area[pc as usize] + d < self.least_area[pc as usize]) {
            return None;
        }
        let d = plane.max(bound).max(looks);
        if !d.is_finite() {
            return None;
        }
        let err = self.err[b as usize].max(self.err[a as usize] + d);
        let cost = err + OUTLINE_WEIGHT * bound + 1e-6 * (pa - pb).length();
        Some(Plan { err, cost, map, area })
    }

    fn apply(&mut self, a: u32, b: u32, plan: &Plan) {
        for t in std::mem::take(&mut self.tris_of[a as usize]) {
            let i = t as usize;
            if !self.alive[i] {
                continue;
            }
            if self.tris[i].iter().any(|&v| self.node[v as usize] == b) {
                self.alive[i] = false;
                self.live -= 1;
                continue;
            }
            let node = &self.node;
            for v in self.tris[i].iter_mut() {
                if node[*v as usize] == a {
                    let old = *v;
                    *v = plan.map.binary_search_by_key(&old, |m| m.0).map_or(old, |k| plan.map[k].1);
                }
            }
            self.tris_of[b as usize].push(t);
        }
        for &(pc, d) in &plan.area {
            self.area[pc as usize] += d;
        }
        self.err[b as usize] = plan.err;
        self.version[a as usize] = self.version[a as usize].wrapping_add(1);
        let alive = &self.alive;
        self.tris_of[b as usize].retain(|&t| alive[t as usize]);
    }

    /// Queue the collapse if it is allowed and within the limit.
    fn offer(&self, heap: &mut BinaryHeap<Entry>, a: u32, b: u32) {
        if let Some(p) = self.plan(a, b).filter(|p| p.err <= self.limit) {
            heap.push(Entry { cost: p.cost, a, b, va: self.version[a as usize], vb: self.version[b as usize] });
        }
    }

    /// After a collapse onto `b`: the collapses into and out of `b` and its neighbours anew.
    fn requeue(&mut self, heap: &mut BinaryHeap<Entry>, b: u32) {
        let mut ring = self.neighbours(b);
        ring.push(b);
        ring.sort_unstable();
        for &u in &ring {
            self.version[u as usize] = self.version[u as usize].wrapping_add(1);
        }
        for &u in &ring {
            for v in self.neighbours(u) {
                self.offer(heap, u, v);
                if ring.binary_search(&v).is_err() {
                    self.offer(heap, v, u);
                }
            }
        }
    }

    fn snapshot(&self, error: f32) -> Level {
        let indices: Vec<u32> = self.tris.iter().zip(&self.alive).filter(|(_, alive)| **alive).flat_map(|(t, _)| *t).collect();
        let mut vertices = indices.clone();
        vertices.sort_unstable();
        vertices.dedup();
        Level { indices, vertices, error }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test cards' height.
    const H: f32 = 40.0;

    #[derive(Default, Clone)]
    struct Shape {
        p: Vec<Vec3>,
        uv: Vec<[f32; 2]>,
        c: Vec<[f32; 4]>,
        i: Vec<u32>,
    }

    impl Shape {
        /// A flat card of `cols` × `rows` quads, [`H`] high and `across` wide, its foot centred
        /// on `at`; UV and sway weight run with the position.
        fn card(cols: u32, rows: u32, at: Vec3, across: Vec3) -> Shape {
            let mut s = Shape::default();
            for j in 0..=rows {
                for i in 0..=cols {
                    let (u, v) = (i as f32 / cols as f32, j as f32 / rows as f32);
                    s.p.push(at + across * (u - 0.5) + Vec3::Z * (H * v));
                    s.uv.push([u, 1.0 - v]);
                    s.c.push([0.4, 0.5, 0.2, v]);
                }
            }
            for j in 0..rows {
                for i in 0..cols {
                    let v00 = j * (cols + 1) + i;
                    let (v10, v01) = (v00 + 1, v00 + cols + 1);
                    s.i.extend([v00, v10, v01 + 1, v00, v01 + 1, v01]);
                }
            }
            s
        }

        fn append(&mut self, o: &Shape) {
            let base = self.p.len() as u32;
            self.p.extend(&o.p);
            self.uv.extend(&o.uv);
            self.c.extend(&o.c);
            self.i.extend(o.i.iter().map(|i| i + base));
        }

        fn levels(&self) -> Vec<Level> {
            levels(&self.p, &self.uv, &self.c, &self.i)
        }

        /// The area of the triangles of `idx` whose first vertex `keep` takes.
        fn area(&self, idx: &[u32], keep: impl Fn(u32) -> bool) -> f32 {
            let p = |v: u32| self.p[v as usize];
            idx.as_chunks::<3>().0.iter().filter(|t| keep(t[0])).map(|t| 0.5 * (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).length()).sum()
        }
    }

    /// Indices only into the original vertices, `vertices` the ones used.
    fn well_formed(s: &Shape, l: &Level) {
        assert_eq!(l.indices.len() % 3, 0);
        assert!(l.indices.iter().all(|&v| (v as usize) < s.p.len()));
        let mut v = l.indices.clone();
        v.sort_unstable();
        v.dedup();
        assert_eq!(v, l.vertices);
        assert!(l.error >= 0.0 && l.error <= MOST_ERROR * H, "{}", l.error);
    }

    #[test]
    fn a_flat_card_keeps_its_outline_area_foot_and_tip() {
        let s = Shape::card(8, 16, Vec3::ZERO, Vec3::X * 20.0);
        let full = s.area(&s.i, |_| true);
        let ls = s.levels();
        assert!(!ls.is_empty());
        assert!(ls[0].indices.len() / 3 <= 128, "{}", ls[0].indices.len() / 3);
        // Flat, with UV and colours running with the position: the first version is exact.
        assert!(ls[0].error < 1e-3, "{}", ls[0].error);
        let mut last = 256;
        for l in &ls {
            well_formed(&s, l);
            let n = l.indices.len() / 3;
            assert!(n as f32 <= 0.75 * last as f32);
            last = n;
            assert!(s.area(&l.indices, |_| true) >= LEAST_AREA * full - 1e-3);
            // The foot and the tip (the lowest and highest vertex, the first of each).
            assert!(l.vertices.contains(&0) && l.vertices.contains(&(16 * 9)));
            let (lo, hi) = l.vertices.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), &v| (lo.min(s.p[v as usize]), hi.max(s.p[v as usize])));
            assert!(lo.abs_diff_eq(Vec3::new(-10.0, 0.0, 0.0), 1e-4) && hi.abs_diff_eq(Vec3::new(10.0, 0.0, H), 1e-4), "{lo} {hi}");
        }
    }

    #[test]
    fn crossed_cards_stay_apart() {
        let mut s = Shape::card(8, 16, Vec3::ZERO, Vec3::X * 20.0);
        let first = s.p.len() as u32;
        // Their middle columns stand at the same places.
        s.append(&Shape::card(8, 16, Vec3::ZERO, Vec3::Y * 20.0));
        let ls = s.levels();
        assert!(!ls.is_empty());
        let full = s.area(&s.i, |v| v < first);
        for l in &ls {
            well_formed(&s, l);
            assert!(l.indices.as_chunks::<3>().0.iter().all(|t| t.iter().all(|&v| v < first) || t.iter().all(|&v| v >= first)));
            assert!(s.area(&l.indices, |v| v < first) >= LEAST_AREA * full - 1e-3);
            assert!(s.area(&l.indices, |v| v >= first) >= LEAST_AREA * full - 1e-3);
        }
    }

    #[test]
    fn two_sided_cards_keep_both_sides() {
        // Each triangle and its other side over the same vertices.
        let mut s = Shape::card(8, 16, Vec3::ZERO, Vec3::X * 20.0);
        let back: Vec<u32> = s.i.as_chunks::<3>().0.iter().flat_map(|t| [t[0], t[2], t[1]]).collect();
        s.i.extend(back);
        let ls = s.levels();
        assert!(!ls.is_empty());
        let turn = |t: [u32; 3]| {
            let k = (0..3).min_by_key(|&k| t[k]).unwrap_or(0);
            [t[k], t[(k + 1) % 3], t[(k + 2) % 3]]
        };
        for l in &ls {
            well_formed(&s, l);
            let mut faces: Vec<[u32; 3]> = l.indices.as_chunks::<3>().0.iter().map(|t| turn(*t)).collect();
            faces.sort_unstable();
            assert!(faces.iter().all(|t| faces.binary_search(&turn([t[0], t[2], t[1]])).is_ok()));
        }
        // The other side on vertices of its own, as some models have it.
        let front = Shape::card(8, 16, Vec3::ZERO, Vec3::X * 20.0);
        let mut s = front.clone();
        let mut other = front.clone();
        other.i = front.i.as_chunks::<3>().0.iter().flat_map(|t| [t[0], t[2], t[1]]).collect();
        s.append(&other);
        let first = front.p.len() as u32;
        let full = front.area(&front.i, |_| true);
        let ls = s.levels();
        assert!(!ls.is_empty());
        for l in &ls {
            well_formed(&s, l);
            let (a, b) = (s.area(&l.indices, |v| v < first), s.area(&l.indices, |v| v >= first));
            assert!(a >= LEAST_AREA * full - 1e-3 && b >= LEAST_AREA * full - 1e-3);
            assert!(l.indices.as_chunks::<3>().0.iter().all(|t| t.iter().all(|&v| v < first) || t.iter().all(|&v| v >= first)));
        }
    }

    #[test]
    fn a_uv_seam_opens_no_crack() {
        // Two halves meeting at x = 0 on vertices of their own, with different UVs there.
        let mut s = Shape::card(4, 16, Vec3::new(-5.0, 0.0, 0.0), Vec3::X * 10.0);
        let mut east = Shape::card(4, 16, Vec3::new(5.0, 0.0, 0.0), Vec3::X * 10.0);
        for uv in &mut s.uv {
            uv[0] *= 0.25;
        }
        for uv in &mut east.uv {
            uv[0] = 0.5 + uv[0] * 0.25;
        }
        let first = s.p.len() as u32;
        s.append(&east);
        let ls = s.levels();
        assert!(!ls.is_empty());
        let key = |v: u32| s.p[v as usize].to_array().map(bits);
        for l in &ls {
            well_formed(&s, l);
            assert!(l.indices.as_chunks::<3>().0.iter().all(|t| t.iter().all(|&v| v < first) || t.iter().all(|&v| v >= first)));
            // Edges by position: one used once lies on the card's outline, never inside.
            let mut edges: Vec<([u32; 3], [u32; 3], u32, u32)> = Vec::new();
            for t in l.indices.as_chunks::<3>().0 {
                for (x, y) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    let (kx, ky) = (key(x), key(y));
                    edges.push(if kx < ky { (kx, ky, x, y) } else { (ky, kx, y, x) });
                }
            }
            edges.sort_unstable();
            let on_outline = |v: u32| {
                let p = s.p[v as usize];
                (p.x.abs() - 10.0).abs() < 1e-4 || p.z.abs() < 1e-4 || (p.z - H).abs() < 1e-4
            };
            for g in edges.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
                if g.len() == 1 {
                    assert!(on_outline(g[0].2) && on_outline(g[0].3), "a crack at {} {}", s.p[g[0].2 as usize], s.p[g[0].3 as usize]);
                }
            }
        }
    }

    #[test]
    fn sparse_shapes_get_no_version() {
        assert!(Shape::card(2, 2, Vec3::ZERO, Vec3::X * 20.0).levels().is_empty());
        assert!(Shape::card(4, 7, Vec3::ZERO, Vec3::X * 20.0).levels().is_empty());
    }

    #[test]
    fn junk_is_left_out() {
        let clean = Shape::card(8, 16, Vec3::ZERO, Vec3::X * 20.0);
        let want = clean.levels();
        assert!(!want.is_empty());
        let mut s = clean.clone();
        let n = s.p.len() as u32;
        s.p.push(Vec3::NAN);
        s.p.push(Vec3::new(f32::INFINITY, 0.0, 0.0));
        // Not-a-number corners, a repeated index, a straight line (no area), out of range,
        // and two indices of a triangle never finished.
        s.i.extend([n, 0, 1, 0, 1, n + 1, 0, 0, 1, 0, 1, 2, 3, 99_999, 4, u32::MAX, 0, 1, 5, 6]);
        // Vertex 0's UV is (0, 1): its first coordinate not a number counts as 0.
        s.uv[0] = [f32::NAN, 1.0];
        assert_eq!(s.levels(), want);
        assert!(levels(&[], &[], &[], &[]).is_empty());
        let (zero, nan) = (vec![Vec3::ZERO; clean.p.len()], vec![Vec3::NAN; clean.p.len()]);
        assert!(levels(&zero, &clean.uv, &clean.c, &clean.i).is_empty());
        assert!(levels(&nan, &clean.uv, &clean.c, &clean.i).is_empty());
        assert!(levels(&clean.p, &clean.uv, &clean.c, &[7; 300]).is_empty());
        // Short attribute lists: the rest have UV 0 and white.
        for l in levels(&clean.p, &[], &clean.c[..5], &clean.i) {
            well_formed(&clean, &l);
        }
    }

    #[test]
    fn a_curved_sheet_reduces_the_same_every_time() {
        let mut s = Shape::card(40, 40, Vec3::ZERO, Vec3::X * 40.0);
        for p in &mut s.p {
            p.y = (p.x * 0.3).sin() * 2.0 + (p.z * 0.2).cos();
        }
        for (c, p) in s.c.iter_mut().zip(&s.p) {
            c[0] = (p.x * 0.1).sin() * 0.5 + 0.5;
        }
        let full = s.area(&s.i, |_| true);
        let ls = s.levels();
        assert_eq!(ls, s.levels());
        assert!(!ls.is_empty());
        let mut last = s.i.len() / 3;
        for l in &ls {
            well_formed(&s, l);
            let n = l.indices.len() / 3;
            assert!(n as f32 <= 0.75 * last as f32);
            last = n;
            assert!(s.area(&l.indices, |_| true) >= LEAST_AREA * full - 1e-2);
        }
        assert!(ls.windows(2).all(|w| w[0].error <= w[1].error));
    }

    #[test]
    fn the_level_follows_the_pixel_error_with_hysteresis() {
        // Versions of 1 and 4 units at 1000 pixels a unit at distance 1: taken from 1,333 and
        // 5,333 units.
        let e = [1.0, 4.0];
        assert_eq!(level_for(&e, 1000.0, 1000.0, 0), 0);
        assert_eq!(level_for(&e, 1400.0, 1000.0, 0), 1);
        assert_eq!(level_for(&e, 6000.0, 1000.0, 0), 2);
        // Back a little nearer: kept; back a tenth and more: given up.
        assert_eq!(level_for(&e, 1300.0, 1000.0, 1), 1);
        assert_eq!(level_for(&e, 1300.0, 1000.0, 0), 0);
        assert_eq!(level_for(&e, 1200.0, 1000.0, 1), 0);
        assert_eq!(level_for(&e, 5000.0, 1000.0, 2), 2);
        assert_eq!(level_for(&e, 4700.0, 1000.0, 2), 1);
        // Junk.
        assert_eq!(level_for(&e, f32::NAN, 1000.0, 1), 0);
        assert_eq!(level_for(&e, 0.0, 1000.0, 1), 0);
        assert_eq!(level_for(&e, 1e6, f32::NAN, 1), 0);
        assert_eq!(level_for(&[f32::NAN, 4.0], 2000.0, 1000.0, 0), 0);
        assert_eq!(level_for(&[0.0, f32::INFINITY], 2000.0, 1000.0, 0), 1);
        assert_eq!(level_for(&[], 2000.0, 1000.0, 3), 0);
        assert_eq!(level_for(&e, f32::INFINITY, 1000.0, 0), 2);
    }

    #[test]
    fn the_share_falls_and_what_went_stays_gone() {
        let (start, end, least) = (1000.0, 8000.0, 0.1);
        assert_eq!(keep_share(500.0, 1.0, start, end, least), 1.0);
        assert!((keep_share(9000.0, 1.0, start, end, least) - least).abs() < 1e-6);
        assert!((keep_share(4500.0, 1.0, start, end, least) - 0.55).abs() < 1e-5);
        // Zoomed in twice: as at half the distance.
        assert_eq!(keep_share(9000.0, 2.0, start, end, least), keep_share(4500.0, 1.0, start, end, least));
        assert_eq!(keep_share(f32::NAN, 1.0, start, end, least), 1.0);
        assert_eq!(keep_share(9000.0, 0.0, start, end, least), keep_share(9000.0, 1.0, start, end, least));
        assert!((keep_share(1500.0, 1.0, start, start, least) - least).abs() < 1e-6);
        // Every rank whole at share 1.
        assert!((0..1000).all(|r| thin(r as f32 / 1000.0, 1.0) == 0.0));
        assert_eq!(thin(f32::NAN, 0.5), 0.0);
        assert_eq!(thin(f32::INFINITY, 0.5), 1.0);
        // Farther out, the plants left are a part of those nearer.
        let ranks: Vec<f32> = (0..1000).map(|r| r as f32 / 1000.0).collect();
        let mut last = vec![0.0f32; ranks.len()];
        let mut share = 1.0;
        for step in 0..200 {
            let s = keep_share(step as f32 * 50.0, 1.0, start, end, least);
            assert!(s <= share);
            share = s;
            for (r, l) in ranks.iter().zip(&mut last) {
                let t = thin(*r, s);
                assert!(t >= *l);
                *l = t;
            }
        }
        // About the share is kept whole.
        let whole = ranks.iter().filter(|&&r| thin(r, 0.5) == 0.0).count();
        assert!((495..=505).contains(&whole), "{whole}");
    }

    #[test]
    fn a_bucket_never_leaves_out_a_plant_still_seen() {
        const BUCKETS: [usize; 5] = [16, 32, 64, 128, 256];
        for n in 1..=256usize {
            let mut ranks: Vec<f32> = (0..n).map(|i| ((i * 7919 + n * 104_729) % 1000) as f32 / 1000.0).collect();
            ranks.sort_by(f32::total_cmp);
            let full = BUCKETS.iter().position(|&b| n <= b).unwrap_or(4);
            let past: [f32; 5] = std::array::from_fn(|b| ranks.get(BUCKETS[b]).copied().unwrap_or(f32::INFINITY));
            for s in 0..=130 {
                let share = s as f32 / 100.0 - 0.2;
                let b = bucket_at(&past, share, full);
                assert!(b <= full);
                // Every plant left out is wholly gone...
                assert!(ranks.iter().skip(BUCKETS[b]).all(|&r| thin(r, share) >= 1.0), "{n} plants, share {share}: bucket {b}");
                // ...and the bucket below would leave out one still seen.
                if b > 0 {
                    assert!(ranks.get(BUCKETS[b - 1]).is_some_and(|&r| thin(r, share) < 1.0));
                }
            }
        }
    }
}
