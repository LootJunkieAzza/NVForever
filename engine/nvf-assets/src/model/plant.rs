//! Placed plants that lean in the wind: creosote bushes, yuccas, Joshua trees and the other
//! static plant models (STAT, ACTI, FLOR). Which models are plants ([`is_plant_path`]), the
//! bend each vertex takes, baked into the mesh's second UV set before upload ([`bake`]),
//! the culling box padded for it ([`padded_bounds`]), and the meshes with fewer triangles
//! nvforever draws them with by distance ([`PlantShape::levels`]).
//!
//! [design] UV_1 of a plant's mesh: x the share of the wind's bend the vertex takes, 0 at the
//! model's foot and up to the model's stiffness at its top, negative on the leaves (alpha
//! tested or blended shapes), which also flutter; y its height above the foot in the shape's
//! own units. nvforever's `plant_wind.wesl` moves the vertices by it in every pass; without
//! that shader ([`PLANT_WIND_SHADER`] unset: the viewer, tests) nothing is baked and the
//! models are as before.

use bevy::camera::primitives::Aabb;
use bevy::math::Affine3A;
use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;
use std::sync::OnceLock;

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
pub const STIFF_HEIGHT: f32 = 250.0;
/// [design] The least share of the bend a plant takes (a tall trunked tree).
pub const MIN_STIFFNESS: f32 = 0.2;
/// [design] A trunked plant (an opaque shape from its foot up past [`TRUNK_REACH`] of its
/// height) bends this much less again.
pub const TRUNK_FACTOR: f32 = 0.5;
pub const TRUNK_REACH: f32 = 0.4;
/// [design] The culling box grows by this share of the tallest vertex's height times the
/// stiffness on every side: more than the shader's lean (0.55 of the height at most) and
/// flutter (about 0.11) together move a vertex (nvforever `plant_wind.wesl`).
pub const BOUND_PAD: f32 = 0.75;
/// [design] A shape with fewer triangles than this keeps its one mesh: reducing it saves
/// too little.
pub const LEVEL_MIN_TRIANGLES: usize = 48;

/// What a plant's drawn shape carries beside its mesh.
#[derive(Debug, Clone)]
pub struct PlantShape {
    /// The culling box in the shape's own space, padded for the bend.
    pub aabb: Aabb,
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
        stiffness = (stiffness * TRUNK_FACTOR).max(MIN_STIFFNESS);
    }
    Some(Bend { foot, height, stiffness })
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

/// Bakes one shape's bend into its mesh (UV_1) and returns its padded box; `None` (and the
/// mesh unchanged) for a mesh that already has a second UV set or no plain positions.
pub fn bake(mesh: &mut Mesh, to_model: Affine3A, bend: Bend, flutter: bool) -> Option<Aabb> {
    if mesh.attribute(Mesh::ATTRIBUTE_UV_1).is_some() {
        return None;
    }
    let (uv, aabb) = {
        let p = positions(mesh)?;
        let (uv, tallest) = weights(p, to_model, bend, flutter);
        (uv, padded_bounds(p, tallest, bend.stiffness)?)
    };
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, uv);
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
        assert!((tree.stiffness - STIFF_HEIGHT / 600.0 * TRUNK_FACTOR).abs() < 1e-6, "250/600, halved for the trunk");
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
        let bend = Bend { foot: 0.0, height: 100.0, stiffness: 0.5 };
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
        let bend = Bend { foot: 0.0, height: 100.0, stiffness: 1.0 };
        assert!(bake(&mut mesh, Affine3A::IDENTITY, bend, false).is_some());
        assert!(matches!(mesh.attribute(Mesh::ATTRIBUTE_UV_1), Some(VertexAttributeValues::Float32x2(uv)) if uv.len() == 4));
        assert!(bake(&mut mesh, Affine3A::IDENTITY, bend, false).is_none(), "a second UV set is left as it is");
    }
}
