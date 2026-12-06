//! Cutting a collision shape in two at a plane: a double door's collision split into its two
//! leaves (nvf-play `phys::prepare::split_double`, #5771). The plane is where one axis of the
//! space the shape is placed in (its model's) takes one value; the parts keep the shape's own
//! space and placement. Every rule here is NVForever's own [design, #5771].

use crate::shape::{Iso, Shape};
use std::collections::HashMap;

/// A point this near the plane counts as on it (game units) [design, #5771].
const ON_PLANE: f32 = 1e-3;

/// Which side of the plane `at` along an axis a piece spanning `lo..hi` on that axis lies on:
/// 0 below, 1 above, a piece within `reach` of the plane on both sides by its centre; `None` for
/// one that crosses it further (as `fnv_world::doorway::side_of`).
fn side(lo: f32, hi: f32, at: f32, reach: f32) -> Option<usize> {
    match (hi <= at + reach, lo >= at - reach) {
        (true, true) => Some(usize::from(lo + hi >= 2.0 * at)),
        (true, false) => Some(0),
        (false, true) => Some(1),
        (false, false) => None,
    }
}

/// `shape`, placed by `iso`, cut where axis `axis` of the space it is placed in equals `at`:
/// the part below and the part above, each in the shape's own space (still placed by `iso`),
/// `None` for a side with nothing on it. A triangle mesh keeps every triangle that lies on one
/// side, within `reach` of the plane (a leaf lapping over the other), and has those crossing
/// it further clipped at the plane; a box or a convex hull is clipped at it exactly (a box
/// becomes two hulls). `None` for a shape this does not cut (a sphere, a capsule, a compound).
pub fn cut(shape: &Shape, iso: &Iso, axis: usize, at: f32, reach: f32) -> Option<[Option<Shape>; 2]> {
    let d = |p: [f32; 3]| iso.apply(p)[axis] - at;
    match shape {
        Shape::TriMesh { vertices, triangles, materials } => Some(cut_mesh(vertices, triangles, materials, &d, reach)),
        Shape::ConvexHull { points } => Some(cut_hull(points, &d)),
        Shape::Box { half_extents: h } => {
            let corners: Vec<[f32; 3]> = (0..8).map(|i| [if i & 1 == 0 { -h[0] } else { h[0] }, if i & 2 == 0 { -h[1] } else { h[1] }, if i & 4 == 0 { -h[2] } else { h[2] }]).collect();
            Some(cut_hull(&corners, &d))
        }
        Shape::Sphere { .. } | Shape::Capsule { .. } | Shape::Compound { .. } => None,
    }
}

/// A point of segment `a`–`b` (signed distances `da`, `db` of opposite signs) on the plane.
fn on_plane(a: [f32; 3], b: [f32; 3], da: f32, db: f32) -> [f32; 3] {
    let t = da / (da - db);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn cut_mesh(vertices: &[[f32; 3]], triangles: &[[u32; 3]], materials: &[u32], d: &impl Fn([f32; 3]) -> f32, reach: f32) -> [Option<Shape>; 2] {
    let dist: Vec<f32> = vertices.iter().map(|&p| d(p)).collect();
    let mut verts = vertices.to_vec();
    // The point an edge (lower index first) meets the plane at, made once.
    let mut crossings: HashMap<(u32, u32), u32> = HashMap::new();
    let mut parts: [(Vec<[u32; 3]>, Vec<u32>); 2] = Default::default();
    for (t, &m) in triangles.iter().zip(materials.iter().chain(std::iter::repeat(&0))) {
        let ds = t.map(|k| dist.get(k as usize).copied().unwrap_or(0.0));
        let (lo, hi) = (ds.iter().copied().fold(f32::INFINITY, f32::min), ds.iter().copied().fold(f32::NEG_INFINITY, f32::max));
        if let Some(s) = side(lo, hi, 0.0, reach) {
            parts[s].0.push(*t);
            parts[s].1.push(m);
            continue;
        }
        // Each side's polygon, in the triangle's winding (Sutherland–Hodgman).
        let mut polys: [Vec<u32>; 2] = Default::default();
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            let (da, db) = (ds[i], ds[(i + 1) % 3]);
            if da <= ON_PLANE {
                polys[0].push(a);
            }
            if da >= -ON_PLANE {
                polys[1].push(a);
            }
            if (da < -ON_PLANE && db > ON_PLANE) || (da > ON_PLANE && db < -ON_PLANE) {
                let key = (a.min(b), a.max(b));
                let k = *crossings.entry(key).or_insert_with(|| {
                    verts.push(on_plane(vertices[a as usize], vertices[b as usize], da, db));
                    (verts.len() - 1) as u32
                });
                polys[0].push(k);
                polys[1].push(k);
            }
        }
        for (s, poly) in polys.iter().enumerate() {
            for i in 1..poly.len().saturating_sub(1) {
                parts[s].0.push([poly[0], poly[i], poly[i + 1]]);
                parts[s].1.push(m);
            }
        }
    }
    // Each part keeps only the vertices its triangles use.
    parts.map(|(triangles, materials)| {
        if triangles.is_empty() {
            return None;
        }
        let mut index: HashMap<u32, u32> = HashMap::new();
        let mut vertices = Vec::new();
        let triangles = triangles
            .iter()
            .map(|t| {
                t.map(|k| {
                    *index.entry(k).or_insert_with(|| {
                        vertices.push(verts[k as usize]);
                        (vertices.len() - 1) as u32
                    })
                })
            })
            .collect();
        Some(Shape::TriMesh { vertices, triangles, materials })
    })
}

fn cut_hull(points: &[[f32; 3]], d: &impl Fn([f32; 3]) -> f32) -> [Option<Shape>; 2] {
    let dist: Vec<f32> = points.iter().map(|&p| d(p)).collect();
    let mut parts: [Vec<[f32; 3]>; 2] = Default::default();
    for (&p, &dp) in points.iter().zip(&dist) {
        if dp <= ON_PLANE {
            parts[0].push(p);
        }
        if dp >= -ON_PLANE {
            parts[1].push(p);
        }
    }
    // The hull's section by the plane is the hull of where the segments between points on
    // either side meet it: every edge of the hull that crosses the plane is one of them.
    for i in 0..points.len() {
        for j in i + 1..points.len() {
            let (di, dj) = (dist[i], dist[j]);
            if (di < -ON_PLANE && dj > ON_PLANE) || (di > ON_PLANE && dj < -ON_PLANE) {
                let q = on_plane(points[i], points[j], di, dj);
                parts[0].push(q);
                parts[1].push(q);
            }
        }
    }
    // A side with no point off the plane holds no volume.
    let solid = |s: usize| dist.iter().any(|&x| if s == 0 { x < -ON_PLANE } else { x > ON_PLANE });
    let [below, above] = parts;
    [solid(0).then_some(Shape::ConvexHull { points: below }), solid(1).then_some(Shape::ConvexHull { points: above })]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(s: &Shape, iso: &Iso) -> ([f32; 3], [f32; 3]) {
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        s.bound_points(iso, &mut |p| {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        });
        (lo, hi)
    }

    /// The slab `offdoorwooddoublestatic.nif` collides as: a box of 12 triangles, 6 thick, 217
    /// wide along y, 174 high.
    fn slab() -> Shape {
        let (x, y, z) = ([-5.0, 1.0], [-108.0, 109.0], [1.0, 175.0]);
        let v = |i: usize| [x[i & 1], y[(i >> 1) & 1], z[i >> 2]];
        let vertices = (0..8).map(v).collect();
        let quads = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
        let triangles = quads.iter().flat_map(|q: &[u32; 4]| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
        Shape::TriMesh { vertices, triangles, materials: vec![7; 12] }
    }

    /// #5771: a double door's one-piece slab (every face across the middle) is cut at the
    /// middle into two halves that meet there with nothing missing: each spans its own side
    /// to the plane, at the slab's full thickness and height, and keeps the triangles' material.
    #[test]
    fn a_slab_across_the_middle_is_cut_into_two_halves_that_meet() {
        let iso = Iso { translation: [0.0, 0.0, 0.0], ..Iso::IDENTITY };
        let [Some(below), Some(above)] = cut(&slab(), &iso, 1, 0.5, 8.0).expect("a mesh cuts") else { panic!("two halves") };
        let (bl, bh) = bounds(&below, &iso);
        let (al, ah) = bounds(&above, &iso);
        assert!((bl[1] + 108.0).abs() < 1e-3 && (bh[1] - 0.5).abs() < 1e-3, "{bl:?} {bh:?}");
        assert!((al[1] - 0.5).abs() < 1e-3 && (ah[1] - 109.0).abs() < 1e-3, "{al:?} {ah:?}");
        assert!((bl[0] + 5.0).abs() < 1e-3 && (bh[0] - 1.0).abs() < 1e-3 && (bl[2] - 1.0).abs() < 1e-3 && (bh[2] - 175.0).abs() < 1e-3);
        // The faces' area is kept: the two halves' sum is the slab's.
        let area = |s: &Shape| match s {
            Shape::TriMesh { vertices, triangles, materials } => {
                assert!(materials.iter().all(|&m| m == 7));
                triangles.iter().map(|t| {
                    let [a, b, c] = t.map(|k| vertices[k as usize]);
                    let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                    0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
                }).sum::<f32>()
            }
            _ => unreachable!(),
        };
        let whole = area(&slab());
        assert!((area(&below) + area(&above) - whole).abs() < 1.0, "{} + {} vs {whole}", area(&below), area(&above));
    }

    /// #5771: a piece within the lap of the middle stays whole on the side of its centre, as
    /// a triangle lying on one side does; a hull or a box across it (`hoteldoor01.nif`'s eight
    /// points) is clipped at the plane exactly; a placed shape is cut where its placement puts
    /// it; a sphere is not cut.
    #[test]
    fn hulls_and_boxes_are_clipped_at_the_plane_where_they_are_placed() {
        // y from -4 to 3: within the lap on both sides, its centre (-0.5) below.
        let lap = Shape::TriMesh { vertices: vec![[0.0, -4.0, 0.0], [0.0, 3.0, 0.0], [0.0, 3.0, 9.0]], triangles: vec![[0, 1, 2]], materials: vec![1] };
        let [below, above] = cut(&lap, &Iso::IDENTITY, 1, 0.0, 8.0).unwrap();
        assert!(below.is_some() && above.is_none(), "within the lap: whole, by its centre");
        let hull = Shape::ConvexHull { points: (0..8).map(|i| [if i & 1 == 0 { -15.0 } else { 3.0 }, if i & 2 == 0 { -114.0 } else { 113.0 }, if i & 4 == 0 { -112.0 } else { 88.0 }]).collect() };
        let [Some(b), Some(a)] = cut(&hull, &Iso::IDENTITY, 1, 0.0, 8.0).unwrap() else { panic!("two hulls") };
        let ((bl, bh), (al, ah)) = (bounds(&b, &Iso::IDENTITY), bounds(&a, &Iso::IDENTITY));
        assert!((bl[1] + 114.0).abs() < 1e-3 && bh[1].abs() < 1e-3 && al[1].abs() < 1e-3 && (ah[1] - 113.0).abs() < 1e-3);
        assert!((bl[0] + 15.0).abs() < 1e-3 && (bh[2] - 88.0).abs() < 1e-3 && (al[2] + 112.0).abs() < 1e-3);
        // A box placed 50 along y: the plane y = 60 cuts it 10 above its centre.
        let placed = Iso { translation: [0.0, 50.0, 0.0], ..Iso::IDENTITY };
        let [Some(b), Some(a)] = cut(&Shape::Box { half_extents: [3.0, 40.0, 80.0] }, &placed, 1, 60.0, 0.0).unwrap() else { panic!("a box cuts") };
        let ((bl, bh), (al, ah)) = (bounds(&b, &placed), bounds(&a, &placed));
        assert!((bl[1] - 10.0).abs() < 1e-3 && (bh[1] - 60.0).abs() < 1e-3 && (al[1] - 60.0).abs() < 1e-3 && (ah[1] - 90.0).abs() < 1e-3, "{bl:?} {bh:?} {al:?} {ah:?}");
        assert_eq!(cut(&Shape::Sphere { radius: 5.0 }, &Iso::IDENTITY, 1, 0.0, 0.0), None);
    }
}
