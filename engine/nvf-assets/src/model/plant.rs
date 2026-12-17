//! Placed plants that lean in the wind: creosote bushes, yuccas, Joshua trees and the other
//! static plant models (STAT, ACTI, FLOR). Which models are plants ([`is_plant_path`]), the
//! bend each vertex takes, baked into the mesh's second UV set before upload ([`bake`]),
//! the culling box padded for it ([`padded_bounds`]), and the meshes with fewer triangles
//! nvforever draws them with by distance ([`PlantShape::levels`]).
//!
//! [design] UV_1 of a plant's mesh: x the share of the wind's bend the vertex takes, 0 at the
//! model's foot and up to the model's stiffness at its top, negative on the leaves (alpha
//! tested or blended shapes), which also swing; y its height above the foot in the shape's
//! own units. Two attributes more: [`ATTRIBUTE_PLANT_LEAF`], where a leaf's vertex is from the
//! point its leaf or leafy head is held at and the beat of that head, and
//! [`ATTRIBUTE_PLANT_ROOT`], the model's own origin and, for a tree, its height. nvforever's
//! `plant_wind.wesl` moves the vertices by them in every pass; without that shader
//! ([`PLANT_WIND_SHADER`] unset: the viewer, tests) nothing is baked and the models are as
//! before.
//!
//! **Leaves swing whole, wood stays stiff.** A Joshua tree's leafy head is a few crossed cards
//! of four corners each, a burst of spikes painted on them, their middles on a branch's end
//! [observed: treejosh*nv.nif]. A beat that runs over the vertices' places gives the four corners
//! different beats, so the whole head stretches and squashes. So: a piece of leaves has one
//! held point ([`held_points`]) and bends with the wood there as one; its vertices swing about
//! that point, each direction out of it on its own beat, keeping their distance from it; and a
//! tree's large cards are split into a grid ([`split_cards`]) near the viewer, so a spike can
//! swing apart from the next.

use bevy::camera::primitives::Aabb;
use bevy::math::{Affine3A, Vec3A};
use bevy::mesh::{Indices, MeshVertexAttribute, VertexAttributeValues, VertexFormat};
use bevy::prelude::*;
use std::collections::HashMap;
use std::sync::OnceLock;

/// A plant's vertex: xyz from the point its piece of leaves is held at, in the shape's own
/// space (0 on wood); w the beat of the piece's head, 0 to 1, or -1 on wood.
pub const ATTRIBUTE_PLANT_LEAF: MeshVertexAttribute = MeshVertexAttribute::new("Plant_Leaf", 0x4E56_4650_6C61_6E01, VertexFormat::Float32x4);
/// xyz: the model's own origin in the shape's space, the same for every vertex, so all shapes of
/// a plant share its gust and its sway; w: the model's height in the shape's units for a tree
/// (it sways on its own beat), 0 for a bush.
pub const ATTRIBUTE_PLANT_ROOT: MeshVertexAttribute = MeshVertexAttribute::new("Plant_Root", 0x4E56_4650_6C61_6E02, VertexFormat::Float32x4);
/// Their places in `plant_wind.wesl`, past the ones Bevy's vertex stage takes.
pub const LEAF_LOCATION: u32 = 9;
pub const ROOT_LOCATION: u32 = 10;

/// nvforever's plant vertex stage (`plant_wind.wesl`), set when its plugin is built. The
/// material ([`crate::nif_material::NifSurface::plant_wind`]) draws with it in every pass.
pub static PLANT_WIND_SHADER: OnceLock<Handle<Shader>> = OnceLock::new();

/// Makes a plant mesh's reduced copies, each with its error in the mesh's own units, the
/// fewest triangles last (nvforever `plant_lod`). Unset: no reduced copies.
pub type LevelBuilder = fn(&Mesh) -> Vec<(Mesh, f32)>;

/// The [`LevelBuilder`] nvforever sets.
pub static PLANT_LEVELS: OnceLock<LevelBuilder> = OnceLock::new();

/// [design] A plant this tall (model units) or shorter bends fully; a taller one less, as
/// `STIFF_HEIGHT / height` (a creosote bush about 100-150, a Joshua tree about 500-700).
pub const STIFF_HEIGHT: f32 = 350.0;
/// [design] The least share of the bend a plant takes (a tall trunked tree).
pub const MIN_STIFFNESS: f32 = 0.1;
/// [design] A trunked plant (an opaque shape from its foot up past [`TRUNK_REACH`] of its
/// height) bends this much less again from [`TREE_HEIGHT`] up, [`STEM_FACTOR`] up to
/// [`STEM_HEIGHT`], between them in between: wood gives a little, a yucca's stalk more, a bush a lot.
pub const TRUNK_FACTOR: f32 = 0.2;
pub const TREE_HEIGHT: f32 = 240.0;
pub const STEM_FACTOR: f32 = 0.5;
pub const STEM_HEIGHT: f32 = 150.0;
pub const TRUNK_REACH: f32 = 0.4;
/// [design] The culling box grows by this share of the tallest vertex's height times the
/// stiffness on every side: more than the shader's lean (0.7 of the height at most, a tree's
/// sway within it) moves a vertex (nvforever `plant_wind.wesl`).
pub const BOUND_PAD: f32 = 1.05;
/// [design] And by this share of the leaves' farthest reach from where they are held: more than
/// they swing.
pub const LEAF_PAD: f32 = 0.75;
/// [design] A leaf piece whose middle is nearer the wood than this share of its own reach is
/// held at its middle (a head of spikes on a branch's end); another at its end nearest the wood.
const HELD_AT_MIDDLE: f32 = 0.3;
/// [design] Pieces held nearer each other than this share of their reach are one head: one beat.
const ONE_HEAD: f32 = 0.5;
/// [design] A tree's card is split when its diagonal is this long or longer (model units), into
/// this many cells each way; a shape with more pieces keeps its cards.
pub const SPLIT_DIAGONAL: f32 = 40.0;
pub const SPLIT_CELLS: usize = 4;
pub const SPLIT_PIECES: usize = 400;
/// [design] How far a card drawn unsplit is from the split one, as a share of its diagonal: the
/// spikes' own swing, which is what the distance then loses.
pub const SPLIT_ERROR: f32 = 0.015;
/// [design] A shape with fewer triangles than this keeps its one mesh: reducing it saves
/// too little.
pub const LEVEL_MIN_TRIANGLES: usize = 48;

/// What a plant's drawn shape carries beside its mesh.
#[derive(Debug, Clone)]
pub struct PlantShape {
    /// The culling box in the shape's own space, padded for the bend.
    pub aabb: Aabb,
    /// The mesh with its large cards split ([`split_cards`]), drawn near the viewer, as a level is
    /// given. The shape's own mesh stays the model's, so nothing of it shows without the wind.
    pub near: Option<(Handle<Mesh>, f32, usize)>,
    /// The reduced meshes, fewer triangles each: (mesh, error in the shape's units,
    /// triangles). Empty: the shape draws its one mesh at every distance.
    pub levels: Vec<(Handle<Mesh>, f32, usize)>,
    /// The triangles of the full mesh.
    pub triangles: usize,
}

/// [design] Long names of plants, matched anywhere in a word of the path.
const LONG: &[&str] = &[
    "creosote", "yucca", "joshua", "treejosh", "mesquite", "agave", "juniper", "cypress", "spirea", "tobacco", "sagebrush", "shrub", "maize", "gourd", "ficus", "aspen", "nettle", "jalapeno", "pinyon", "flower", "foliage", "xanderroot",
];
/// [design] Short ones, matched only at the start or end of a word ("street" holds "tree").
const SHORT: &[&str] = &["tree", "plant", "bush", "brush", "sage", "corn", "fern", "reed", "weed", "vine", "ivy", "leaf", "grass"];
/// [design] Words that hold a plant's name but are not plants, or plants that stay rigid
/// (cacti, stumps, logs, potted plants indoors), matched anywhere in a word.
const NOT: &[&str] = &[
    "stump", "trunk", "planter", "flowerpot", "potted", "cactus", "pricklypear", "litter", "powerplant", "plantation", "implant", "ambush", "bushing", "toothbrush", "paintbrush", "hairbrush", "brushed",
    "message", "passage", "sausage", "usage", "dosage", "massage", "corner", "cornice", "unicorn", "popcorn", "acorn", "tweed", "breed", "freed", "greed", "agreed", "ravine", "divine", "bovine", "vinegar",
    "treehouse", "leaflet", "fernando", "entree", "bushulk", "mushroom", "fungus", "branchpile", "bonetree", "seaplant", "tumbleweed",
];
/// [design] Short words that are not plants at the start or end of a word ("logs",
/// "treelog", "pots").
const NOT_EDGE: &[&str] = &["log", "logs", "pot", "pots"];

fn words(path: &str) -> impl Iterator<Item = String> + '_ {
    path.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty()).map(str::to_ascii_lowercase)
}

/// Whether a path (a model's or a texture's) names a plant: a plant word in it and no word
/// that is not one ([`LONG`], [`SHORT`], [`NOT`]).
pub fn is_plant_path(path: &str) -> bool {
    !is_not_plant(path) && words(path).any(|w| LONG.iter().any(|l| w.contains(l)) || SHORT.iter().any(|s| w.starts_with(s) || w.ends_with(s)))
}

/// Whether a path names something that holds a plant's name but stays rigid.
pub fn is_not_plant(path: &str) -> bool {
    words(path).any(|w| NOT.iter().any(|n| w.contains(n)) || NOT_EDGE.iter().any(|n| w.starts_with(n) || w.ends_with(n)))
}

/// The bend a whole model takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bend {
    /// The lowest vertex, model units up (NIF z).
    pub foot: f32,
    /// From the foot to the highest vertex.
    pub height: f32,
    /// The share of the full bend its top takes ([`STIFF_HEIGHT`]).
    pub stiffness: f32,
    /// It has a trunk: it sways on its own beat and its leaves ride on the wood.
    pub tree: bool,
}

/// A shape of a plant before baking: its vertices, from its space to the model's, and
/// whether it is opaque (a trunk, stems) or cut out (leaves).
pub struct Part<'a> {
    pub positions: &'a [[f32; 3]],
    pub to_model: Affine3A,
    pub opaque: bool,
}

/// The model's bend from all its plant shapes; `None` when they have no height.
pub fn bend_of(parts: &[Part<'_>]) -> Option<Bend> {
    let span = |p: &Part<'_>| p.positions.iter().map(|v| p.to_model.transform_point3(Vec3::from_array(*v)).z).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
    let spans: Vec<(f32, f32)> = parts.iter().map(span).collect();
    let foot = spans.iter().map(|s| s.0).fold(f32::INFINITY, f32::min);
    let top = spans.iter().map(|s| s.1).fold(f32::NEG_INFINITY, f32::max);
    let height = top - foot;
    if !height.is_finite() || height <= 1e-3 {
        return None;
    }
    let mut stiffness = (STIFF_HEIGHT / height).clamp(MIN_STIFFNESS, 1.0);
    let trunked = parts.iter().zip(&spans).any(|(p, s)| p.opaque && s.0 - foot <= 0.1 * height && s.1 - foot >= TRUNK_REACH * height);
    if trunked {
        let wood = ((height - STEM_HEIGHT) / (TREE_HEIGHT - STEM_HEIGHT)).clamp(0.0, 1.0);
        stiffness = (stiffness * (STEM_FACTOR + (TRUNK_FACTOR - STEM_FACTOR) * wood)).max(MIN_STIFFNESS);
    }
    Some(Bend { foot, height, stiffness, tree: trunked })
}

/// The UV_1 of one shape's vertices ([module notes](self)), and the tallest height in the
/// shape's units.
pub fn weights(positions: &[[f32; 3]], to_model: Affine3A, bend: Bend, flutter: bool) -> (Vec<[f32; 2]>, f32) {
    // Model units to the shape's: the shader scales back by the drawn transform's.
    let scale = Vec3::from(to_model.matrix3.x_axis).length().max(1e-6);
    let mut tallest = 0.0f32;
    let uv = positions
        .iter()
        .map(|v| {
            let h = (to_model.transform_point3(Vec3::from_array(*v)).z - bend.foot).max(0.0);
            let w = bend.stiffness * (h / bend.height).clamp(0.0, 1.0);
            let local = h / scale;
            tallest = tallest.max(local);
            [if flutter { -w } else { w }, local]
        })
        .collect();
    (uv, tallest)
}

/// Where a piece of leaves is held, and the beat of the head it is in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    /// The shape's own space.
    pub at: Vec3,
    /// 0 to 1.
    pub beat: f32,
}

/// Each vertex's piece: the vertices joined by triangles, those at one place taken as one (a
/// card's front and back are one piece). Pieces are numbered from 0 in the order met.
fn pieces(positions: &[Vec3], indices: &[u32]) -> (Vec<usize>, usize) {
    let key = |p: Vec3| (p * 64.0).round().to_array().map(|v| v as i64);
    let mut first: HashMap<[i64; 3], usize> = HashMap::with_capacity(positions.len());
    let mut up: Vec<usize> = positions.iter().enumerate().map(|(i, p)| *first.entry(key(*p)).or_insert(i)).collect();
    fn root(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    for t in indices.as_chunks::<3>().0 {
        if t.iter().any(|&i| i as usize >= positions.len()) {
            continue;
        }
        let a = root(&mut up, t[0] as usize);
        for &i in &t[1..] {
            let b = root(&mut up, i as usize);
            up[b] = a;
        }
    }
    let mut number: HashMap<usize, usize> = HashMap::new();
    let of: Vec<usize> = (0..positions.len())
        .map(|i| {
            let r = root(&mut up, i);
            let next = number.len();
            *number.entry(r).or_insert(next)
        })
        .collect();
    let n = number.len();
    (of, n)
}

/// Where each piece of a leaf shape is held ([`Held`]), and each vertex's piece: at its middle
/// where that is on the wood (`wood`: the opaque shapes' vertices, the shape's own space), else
/// at its vertices nearest the wood, else (no wood) at its lowest ones, `up` being the model's up
/// in the shape's space. Pieces held close together are one head and share a beat.
pub fn held_points(positions: &[Vec3], indices: &[u32], wood: &[Vec3], up: Vec3) -> (Vec<usize>, Vec<Held>) {
    let (of, n) = pieces(positions, indices);
    let mut members: Vec<Vec<Vec3>> = vec![Vec::new(); n];
    for (p, &k) in positions.iter().zip(&of) {
        members[k].push(*p);
    }
    let to_wood = |p: Vec3| wood.iter().map(|w| w.distance_squared(p)).fold(f32::INFINITY, f32::min).sqrt();
    let mut held: Vec<Held> = Vec::with_capacity(n);
    let mut heads: Vec<(Vec3, f32)> = Vec::new();
    for m in &members {
        // The middle of its box: the same for a card and the grid it is split into.
        let (lo, hi) = m.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let middle = (lo + hi) * 0.5;
        let reach = m.iter().map(|p| p.distance(middle)).fold(0.0f32, f32::max).max(1e-3);
        let at = if !wood.is_empty() && to_wood(middle) <= HELD_AT_MIDDLE * reach {
            middle
        } else {
            let far = |p: &Vec3| if wood.is_empty() { p.dot(up) } else { to_wood(*p) };
            let distances: Vec<f32> = m.iter().map(far).collect();
            let least = distances.iter().copied().fold(f32::INFINITY, f32::min);
            let (sum, count) = m.iter().zip(&distances).filter(|(_, d)| **d <= least + 0.1 * reach).fold((Vec3::ZERO, 0.0f32), |(s, c), (p, _)| (s + *p, c + 1.0));
            sum / count.max(1.0)
        };
        let head = match heads.iter().position(|(h, r)| h.distance(at) <= ONE_HEAD * reach.min(*r)) {
            Some(k) => k,
            None => {
                heads.push((at, reach));
                heads.len() - 1
            }
        };
        // The golden ratio's multiples: neighbouring heads far apart in beat.
        held.push(Held { at, beat: (head as f32 * 0.618_034).fract() });
    }
    (of, held)
}

/// `a` to `d` mixed at (`s`, `t`) of the card a b d c: a at (0, 0), b at (1, 0), c at (0, 1), d at
/// (1, 1).
fn mixed<const N: usize>(v: &[[f32; N]], [a, b, c, d]: [usize; 4], s: f32, t: f32) -> [f32; N] {
    std::array::from_fn(|k| (v[a][k] * (1.0 - s) + v[b][k] * s) * (1.0 - t) + (v[c][k] * (1.0 - s) + v[d][k] * s) * t)
}

/// The mesh with every large flat card (four vertices, two triangles, a parallelogram in place
/// and in its first texture coordinates) split into [`SPLIT_CELLS`]² cells, and the longest
/// diagonal split; the picture is the same while nothing moves. `None` where there is nothing to
/// split or an attribute it does not know. `scale`: model units a unit of the shape.
pub fn split_cards(mesh: &Mesh, scale: f32) -> Option<(Mesh, f32)> {
    let p = positions(mesh)?;
    let indices: Vec<usize> = mesh.indices()?.iter().collect();
    if !indices.len().is_multiple_of(3) || indices.iter().any(|&i| i >= p.len()) {
        return None;
    }
    // The triangles each vertex is in: a card's six corners use only its four vertices.
    let mut uses: Vec<Vec<usize>> = vec![Vec::new(); p.len()];
    for (t, tri) in indices.as_chunks::<3>().0.iter().enumerate() {
        for &i in tri {
            uses[i].push(t);
        }
    }
    let at = |i: usize| Vec3::from_array(p[i]);
    let uv = match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
        Some(VertexAttributeValues::Float32x2(u)) => Some(u),
        _ => None,
    };
    let mut cards: Vec<[usize; 4]> = Vec::new();
    let mut plain: Vec<usize> = Vec::new();
    let mut done = vec![false; indices.len() / 3];
    let mut longest = 0.0f32;
    for (t, tri) in indices.as_chunks::<3>().0.iter().enumerate() {
        if done[t] {
            continue;
        }
        done[t] = true;
        // The other triangle of a card shares two vertices and nothing else touches the four.
        let other = uses[tri[0]].iter().chain(&uses[tri[1]]).chain(&uses[tri[2]]).copied().find(|&o| o != t && !done[o] && indices[3 * o..3 * o + 3].iter().filter(|i| tri.contains(i)).count() == 2);
        let card = other.and_then(|o| {
            let second = &indices[3 * o..3 * o + 3];
            let d = *second.iter().find(|i| !tri.contains(i))?;
            // Turned so the corner the second triangle lacks comes first: a, b, c with d across.
            let turn = tri.iter().position(|i| !second.contains(i))?;
            let quad = [tri[turn], tri[(turn + 1) % 3], tri[(turn + 2) % 3], d];
            if quad.iter().any(|&i| uses[i].iter().any(|&u| u != t && u != o)) {
                return None;
            }
            let [a, b, c, _] = quad;
            let diagonal = at(a).distance(at(d)).max(at(b).distance(at(c)));
            let skew = (at(a) + at(d) - at(b) - at(c)).length();
            let flat = uv.is_none_or(|u| (0..2).all(|k| (u[a][k] + u[d][k] - u[b][k] - u[c][k]).abs() < 1e-2));
            (diagonal * scale >= SPLIT_DIAGONAL && skew <= 0.02 * diagonal && flat).then_some((quad, o, diagonal))
        });
        match card {
            Some((quad, o, diagonal)) => {
                done[o] = true;
                longest = longest.max(diagonal);
                cards.push(quad);
            }
            None => plain.extend_from_slice(tri),
        }
    }
    if cards.is_empty() || cards.len() > SPLIT_PIECES {
        return None;
    }
    let n = SPLIT_CELLS;
    let spots: Vec<([usize; 4], f32, f32)> = cards.iter().flat_map(|&q| (0..=n).flat_map(move |j| (0..=n).map(move |i| (q, i as f32 / n as f32, j as f32 / n as f32)))).collect();
    let mut out = Mesh::new(mesh.primitive_topology(), mesh.asset_usage);
    for (attribute, values) in mesh.attributes() {
        use VertexAttributeValues as V;
        fn grown<const N: usize>(v: &[[f32; N]], spots: &[([usize; 4], f32, f32)]) -> Vec<[f32; N]> {
            v.iter().copied().chain(spots.iter().map(|&(q, s, t)| mixed(v, q, s, t))).collect()
        }
        let values = match values {
            V::Float32x2(v) => V::Float32x2(grown(v, &spots)),
            V::Float32x3(v) => V::Float32x3(grown(v, &spots)),
            V::Float32x4(v) => V::Float32x4(grown(v, &spots)),
            _ => return None,
        };
        out.insert_attribute(*attribute, values);
    }
    let mut kept: Vec<u32> = plain.iter().map(|&i| i as u32).collect();
    for k in 0..cards.len() {
        let first = (p.len() + k * (n + 1) * (n + 1)) as u32;
        let spot = |i: usize, j: usize| first + (j * (n + 1) + i) as u32;
        for j in 0..n {
            for i in 0..n {
                // Wound as the card's own triangle a, b, c.
                kept.extend([spot(i, j), spot(i + 1, j), spot(i, j + 1), spot(i + 1, j), spot(i + 1, j + 1), spot(i, j + 1)]);
            }
        }
    }
    out.insert_indices(Indices::U32(kept));
    Some((out, longest))
}

/// The shape's culling box in its own space, grown on every side by how far the bend can
/// move its tallest vertex ([`BOUND_PAD`]).
pub fn padded_bounds(positions: &[[f32; 3]], tallest: f32, stiffness: f32) -> Option<Aabb> {
    let first = Vec3::from_array(*positions.first()?);
    let (lo, hi) = positions.iter().map(|v| Vec3::from_array(*v)).fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
    let pad = Vec3::splat(tallest * (BOUND_PAD * stiffness).min(1.0));
    Some(Aabb::from_min_max(lo - pad, hi + pad))
}

/// The positions of a mesh, when it has them as plain floats.
pub fn positions(mesh: &Mesh) -> Option<&[[f32; 3]]> {
    match mesh.attribute(Mesh::ATTRIBUTE_POSITION)? {
        VertexAttributeValues::Float32x3(p) => Some(p.as_slice()),
        _ => None,
    }
}

/// Bakes one shape's bend into its mesh (UV_1, [`ATTRIBUTE_PLANT_LEAF`],
/// [`ATTRIBUTE_PLANT_ROOT`]) and returns its padded box; `None` (and the mesh unchanged) for a
/// mesh that already has a second UV set or no plain positions. `wood`: the model's opaque
/// vertices, model space. A tree's leaves take the bend of the wood where they are held, so a
/// head rides on its branch as one; a bush's cards bend along their own height as before.
pub fn bake(mesh: &mut Mesh, to_model: Affine3A, bend: Bend, flutter: bool, wood: &[Vec3]) -> Option<Aabb> {
    if mesh.attribute(Mesh::ATTRIBUTE_UV_1).is_some() {
        return None;
    }
    let from_model = to_model.inverse();
    if !from_model.is_finite() {
        return None;
    }
    let (uv, leaf, mut aabb, reach) = {
        let p = positions(mesh)?;
        let (mut uv, tallest) = weights(p, to_model, bend, flutter);
        let aabb = padded_bounds(p, tallest, bend.stiffness)?;
        let mut leaf = vec![[0.0, 0.0, 0.0, -1.0]; p.len()];
        let mut reach = 0.0f32;
        if flutter {
            let points: Vec<Vec3> = p.iter().map(|v| Vec3::from_array(*v)).collect();
            let indices: Vec<u32> = mesh.indices().map_or_else(|| (0..p.len() as u32).collect(), |i| i.iter().map(|i| i as u32).collect());
            let wood: Vec<Vec3> = wood.iter().map(|w| from_model.transform_point3(*w)).collect();
            let up = from_model.transform_vector3(Vec3::Z).normalize_or(Vec3::Z);
            let (of, held) = held_points(&points, &indices, &wood, up);
            let at: Vec<[f32; 3]> = held.iter().map(|h| h.at.to_array()).collect();
            let (at_uv, _) = weights(&at, to_model, bend, true);
            for (i, &k) in of.iter().enumerate() {
                let d = points[i] - held[k].at;
                reach = reach.max(d.length());
                leaf[i] = d.extend(held[k].beat).to_array();
                if bend.tree {
                    uv[i] = at_uv[k];
                }
            }
        }
        (uv, leaf, aabb, reach)
    };
    aabb.half_extents += Vec3A::splat(LEAF_PAD * reach);
    let scale = Vec3::from(to_model.matrix3.x_axis).length().max(1e-6);
    let root = from_model.transform_point3(Vec3::ZERO).extend(if bend.tree { bend.height / scale } else { 0.0 }).to_array();
    let n = uv.len();
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, uv);
    mesh.insert_attribute(ATTRIBUTE_PLANT_LEAF, leaf);
    mesh.insert_attribute(ATTRIBUTE_PLANT_ROOT, vec![root; n]);
    Some(aabb)
}

/// The triangles of a mesh's index list.
pub fn triangles(mesh: &Mesh) -> usize {
    mesh.indices().map_or(0, |i| i.len() / 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plants_are_told_by_their_paths() {
        for p in [
            r"meshes\clutter\creosotebush\creosotebush01.nif",
            r"meshes\landscape\plants\yucca01.nif",
            r"meshes\landscape\trees\treejoshua02.nif",
            r"meshes\landscape\plants\bananayucca01.nif",
            r"meshes\landscape\plants\honeymesquite01.nif",
            r"meshes\landscape\plants\sagebrush03.nif",
            r"meshes\trees\deadtree01.nif",
            r"meshes\clutter\junk\nv\xanderrootplantdead.nif",
            r"textures\landscape\plants\creosote.dds",
        ] {
            assert!(is_plant_path(p), "{p}");
        }
        for p in [
            r"meshes\architecture\strip\street01.nif",
            r"meshes\clutter\office\message01.nif",
            r"meshes\clutter\food\sausage.nif",
            r"meshes\architecture\corner02.nif",
            r"meshes\landscape\plants\barrelcactus01.nif",
            r"meshes\landscape\plants\pricklypear01.nif",
            r"meshes\landscape\trees\treestump01.nif",
            r"meshes\landscape\trees\treelog01.nif",
            r"meshes\clutter\pottedplant01.nif",
            r"meshes\clutter\planter01.nif",
            r"meshes\architecture\powerplant\turbine01.nif",
            r"meshes\clutter\toothbrush.nif",
            r"meshes\landscape\rocks\rock01.nif",
            r"meshes\landscape\ravine01.nif",
            // The game's own traps [observed].
            r"meshes\vehicles\wreckage\bushulkfrontstatic01.nif",
            r"meshes\landscape\plants\vault22\vault22mushrooms02.nif",
            r"meshes\landscape\trees\treewastelandbranchpile01.nif",
            // Rolls about: it has no foot.
            r"meshes\clutter\tumbleweednv.nif",
            r"meshes\clutter\litter\streetlitter01.nif",
        ] {
            assert!(!is_plant_path(p), "{p}");
        }
    }

    fn column(lo: f32, hi: f32) -> Vec<[f32; 3]> {
        vec![[0.0, 0.0, lo], [10.0, 0.0, lo], [0.0, 10.0, hi], [5.0, 5.0, (lo + hi) / 2.0]]
    }

    #[test]
    fn a_bush_bends_fully_and_a_trunked_tree_little() {
        let leaves = column(0.0, 120.0);
        let bush = bend_of(&[Part { positions: &leaves, to_model: Affine3A::IDENTITY, opaque: false }]).unwrap();
        assert_eq!((bush.foot, bush.height, bush.stiffness), (0.0, 120.0, 1.0));
        let trunk = column(0.0, 400.0);
        let crown = column(250.0, 600.0);
        let tree = bend_of(&[Part { positions: &trunk, to_model: Affine3A::IDENTITY, opaque: true }, Part { positions: &crown, to_model: Affine3A::IDENTITY, opaque: false }]).unwrap();
        assert_eq!(tree.height, 600.0);
        assert!((tree.stiffness - STIFF_HEIGHT / 600.0 * TRUNK_FACTOR).abs() < 1e-6, "350/600, less again for the trunk");
        assert!(tree.tree && !bush.tree, "only a trunk makes a tree");
        let giant = column(0.0, 2000.0);
        let giant = bend_of(&[Part { positions: &giant, to_model: Affine3A::IDENTITY, opaque: true }]).unwrap();
        assert_eq!(giant.stiffness, MIN_STIFFNESS, "held at the least");
        // The same height without a trunk bends more.
        let tall = bend_of(&[Part { positions: &crown, to_model: Affine3A::from_translation(Vec3::new(0.0, 0.0, -250.0)), opaque: false }, Part { positions: &trunk, to_model: Affine3A::from_translation(Vec3::new(0.0, 0.0, 200.0)), opaque: true }]).unwrap();
        assert!(tall.stiffness > tree.stiffness);
        assert!(bend_of(&[Part { positions: &column(5.0, 5.0), to_model: Affine3A::IDENTITY, opaque: false }]).is_none(), "flat: no height");
    }

    #[test]
    fn weights_rise_from_the_foot_and_mark_the_leaves() {
        let p = column(0.0, 100.0);
        let bend = Bend { foot: 0.0, height: 100.0, stiffness: 0.5, tree: false };
        // A shape scaled by 2 into the model: its own heights are half the model's.
        let (uv, tallest) = weights(&p, Affine3A::from_scale(Vec3::splat(2.0)), Bend { height: 200.0, ..bend }, true);
        assert_eq!(uv[0], [0.0, 0.0]);
        assert_eq!(uv[2], [-0.5, 100.0]);
        assert_eq!(tallest, 100.0);
        let (uv, _) = weights(&p, Affine3A::IDENTITY, bend, false);
        assert_eq!(uv[3], [0.25, 50.0], "half way up: half the stiffness");
        assert!(uv.iter().all(|w| w[0] >= 0.0), "stems: no flutter mark");
    }

    #[test]
    fn the_box_grows_by_the_bend() {
        let p = column(0.0, 100.0);
        let b = padded_bounds(&p, 100.0, 0.5).unwrap();
        let pad = 100.0 * BOUND_PAD * 0.5;
        assert!((Vec3::from(b.min()) - Vec3::new(-pad, -pad, -pad)).length() < 1e-3);
        assert!((Vec3::from(b.max()) - Vec3::new(10.0 + pad, 10.0 + pad, 100.0 + pad)).length() < 1e-3);
        assert!(padded_bounds(&[], 1.0, 1.0).is_none());
    }

    #[test]
    fn baking_adds_the_second_uv_set_once() {
        use bevy::asset::RenderAssetUsages;
        use bevy::mesh::PrimitiveTopology;
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::all());
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, column(0.0, 100.0));
        let bend = Bend { foot: 0.0, height: 100.0, stiffness: 1.0, tree: false };
        assert!(bake(&mut mesh, Affine3A::IDENTITY, bend, false, &[]).is_some());
        assert!(matches!(mesh.attribute(ATTRIBUTE_PLANT_LEAF), Some(VertexAttributeValues::Float32x4(l)) if l.iter().all(|l| l[3] == -1.0)), "wood does not swing");
        assert!(matches!(mesh.attribute(Mesh::ATTRIBUTE_UV_1), Some(VertexAttributeValues::Float32x2(uv)) if uv.len() == 4));
        assert!(bake(&mut mesh, Affine3A::IDENTITY, bend, false, &[]).is_none(), "a second UV set is left as it is");
    }

    /// Two crossed cards of 80 by 80 about `at`, as a leafy head is built, with their backs.
    fn head(at: Vec3) -> Mesh {
        use bevy::asset::RenderAssetUsages;
        use bevy::mesh::PrimitiveTopology;
        let (mut p, mut uv, mut indices) = (Vec::new(), Vec::new(), Vec::new());
        for side in [Vec3::X, Vec3::Y] {
            for back in [false, true] {
                let first = p.len() as u32;
                for (a, b) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    p.push((at + side * 40.0 * a + Vec3::Z * 40.0 * b).to_array());
                    uv.push([0.5 + 0.5 * a, 0.5 - 0.5 * b]);
                }
                let tris: [u32; 6] = if back { [0, 2, 1, 1, 2, 3] } else { [0, 1, 2, 1, 3, 2] };
                indices.extend(tris.map(|i| first + i));
            }
        }
        let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::all());
        m.insert_attribute(Mesh::ATTRIBUTE_POSITION, p);
        m.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
        m.insert_indices(Indices::U32(indices));
        m
    }

    fn area(m: &Mesh) -> f32 {
        let p = positions(m).unwrap();
        let i: Vec<usize> = m.indices().unwrap().iter().collect();
        i.as_chunks::<3>().0.iter().map(|t| { let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from_array(p[i])); (b - a).cross(c - a).length() / 2.0 }).sum()
    }

    #[test]
    fn a_head_of_spikes_is_held_at_its_branch_and_rides_on_it_as_one() {
        let at = Vec3::new(30.0, 0.0, 200.0);
        let wood = [Vec3::ZERO, Vec3::new(28.0, 2.0, 198.0)];
        let bend = Bend { foot: 0.0, height: 240.0, stiffness: 0.2, tree: true };
        let whole = head(at);
        let (split, diagonal) = split_cards(&whole, 1.0).unwrap();
        assert!((diagonal - 80.0 * std::f32::consts::SQRT_2).abs() < 1e-2);
        for mut m in [whole, split] {
            assert!(bake(&mut m, Affine3A::IDENTITY, bend, true, &wood).is_some());
            let Some(VertexAttributeValues::Float32x4(leaf)) = m.attribute(ATTRIBUTE_PLANT_LEAF) else { panic!("no leaf") };
            let Some(VertexAttributeValues::Float32x2(uv)) = m.attribute(Mesh::ATTRIBUTE_UV_1) else { panic!("no bend") };
            for (i, p) in positions(&m).unwrap().iter().enumerate() {
                let d = Vec3::from_array(*p) - at;
                assert!((Vec3::new(leaf[i][0], leaf[i][1], leaf[i][2]) - d).length() < 1e-2, "from the branch's end");
                assert_eq!(leaf[i][3], leaf[0][3], "one head, one beat");
                assert_eq!(uv[i], uv[0], "every vertex takes the bend of the wood it is held by");
            }
            assert!(uv[0][0] < 0.0 && (uv[0][1] - 200.0).abs() < 1e-2);
            let Some(VertexAttributeValues::Float32x4(root)) = m.attribute(ATTRIBUTE_PLANT_ROOT) else { panic!("no root") };
            assert_eq!(root[0], [0.0, 0.0, 0.0, 240.0]);
        }
    }

    #[test]
    fn split_cards_show_the_same_picture() {
        let whole = head(Vec3::ZERO);
        let (split, _) = split_cards(&whole, 1.0).unwrap();
        assert_eq!(triangles(&split), triangles(&whole) * SPLIT_CELLS * SPLIT_CELLS);
        assert!((area(&split) - area(&whole)).abs() < 1.0);
        // Every new vertex has the texture of its place: u runs along the card, v down.
        let Some(VertexAttributeValues::Float32x2(uv)) = split.attribute(Mesh::ATTRIBUTE_UV_0) else { panic!("no uv") };
        for (p, uv) in positions(&split).unwrap().iter().zip(uv) {
            assert!((uv[0] - (0.5 + (p[0] + p[1]) / 80.0)).abs() < 1e-4 && (uv[1] - (0.5 - p[2] / 80.0)).abs() < 1e-4);
        }
        assert!(split_cards(&whole, 0.1).is_none(), "small cards are left");
    }

    #[test]
    fn leaves_away_from_the_wood_are_held_at_their_near_end_and_heads_differ() {
        let mut p: Vec<Vec3> = Vec::new();
        // A leaf out along x from a trunk at 0, another far up.
        for z in [100.0, 300.0] {
            p.extend([Vec3::new(5.0, 0.0, z), Vec3::new(5.0, 4.0, z), Vec3::new(95.0, 0.0, z)]);
        }
        let wood: Vec<Vec3> = (0..40).map(|k| Vec3::new(0.0, 0.0, 10.0 * k as f32)).collect();
        let (of, held) = held_points(&p, &[0, 1, 2, 3, 4, 5], &wood, Vec3::Z);
        assert_eq!(of, [0, 0, 0, 1, 1, 1]);
        assert!(held[0].at.x < 6.0 && held[1].at.z > 299.0, "{held:?}");
        assert_ne!(held[0].beat, held[1].beat);
        // No wood: at its foot.
        let (_, held) = held_points(&[Vec3::ZERO, Vec3::X, Vec3::Z * 50.0], &[0, 1, 2], &[], Vec3::Z);
        assert_eq!(held[0].at.z, 0.0);
    }
}
