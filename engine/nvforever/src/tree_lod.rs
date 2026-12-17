//! SpeedTree trees by distance (docs/design/weather-wind.md): coarser versions of a tree's leaf
//! cards and bark ([`plan`]) and the version a tree is drawn with at a distance ([`level_for`]).
//! Plain arithmetic on the CPU, no ECS and no GPU: tree.rs makes the meshes and picks them.
//!
//! Leaf cards: each coarser level keeps a share of the cards ([`SHARES`]), the first of one fixed
//! order ([`keep_order`]), so a level's cards are in every finer level too and spread evenly
//! through the crown. The cards kept are drawn wider ([`widen`]), so the crown keeps most of its
//! cover, but never out of the crown ([`fit`]). Bark: the thinnest branches go first ([`twigs`]).
//! A level's error is how far its picture moves from full detail, in the tree's own units: the
//! cards' spacing, their widened edges, the thickest branch left out.

use bevy::math::{Vec3, Vec4};
use std::collections::HashMap;

/// The share of the leaf cards each coarser level keeps [design: smaller steps than halving, so
/// no single step shows; each still at least a third fewer triangles than the one before].
pub const SHARES: [f32; 4] = [0.6, 0.36, 0.22, 0.13];
/// A kept card's area grows by (1 / share) to this power [design: softened, the cards overlap;
/// the cards kept then cover share^(1 - power) of the whole area, before [`fit`]].
const AREA_POWER: f32 = 0.8;
/// A level is made only with at most this share of the triangles of the one before [design].
const MOST_KEPT: f32 = 2.0 / 3.0;
/// A level is drawn where its error projects to less than this many pixels [design: about a
/// pixel for the cards' spacing].
const PIXELS: f32 = 1.25;
/// A tree keeps a level until the camera is this share nearer than where it took it [design].
const HYSTERESIS: f32 = 0.1;
/// Cards whose nearest neighbour is measured for a level's spacing, at most [design].
const SPACING_SAMPLE: usize = 256;
/// A tree of fewer cards than this counts a card left out at its whole size [design].
const FEW_CARDS: usize = 24;

/// A leaf card as the levels see it: where it hangs and how far its farthest corner is from
/// there (tree units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
    pub place: Vec3,
    pub reach: f32,
}

/// One coarser level of a tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    /// The cards kept (indices into the cards given to [`plan`]) and how much wider each is drawn.
    pub cards: Vec<(usize, f32)>,
    /// The bark's triangles kept, or `None`: the same as the level before.
    pub bark: Option<Vec<u32>>,
    /// How far the picture moves from full detail at most (tree units), never less than the
    /// level before's.
    pub error: f32,
    /// The whole tree's triangles.
    pub triangles: usize,
}

/// The coarser levels of a tree with leaf `cards` (crown sphere `crown`: centre xyz, radius w;
/// the cards' box is their places' padded by `pad`) and bark triangles `indices` over
/// `positions`, level 1 first. Each keeps the cards of [`SHARES`] in turn and as much of the
/// bark, thinnest branches out first (the thickest always stays). Stops at the first level that
/// would not drop a third of the triangles. Deterministic.
pub fn plan(cards: &[Card], crown: Vec4, pad: f32, positions: &[Vec3], indices: &[u32]) -> Vec<Level> {
    let places: Vec<Vec3> = cards.iter().map(|c| c.place).collect();
    let order = keep_order(&places);
    let (lo, hi) = bbox(&places);
    let (lo, hi) = (lo - pad, hi + pad);
    let base_spacing = spacing(&places, &order);
    let twigs = twigs(positions, indices);
    let mut bark_tris: usize = twigs.iter().map(|t| t.indices.len() / 3).sum();
    let mut kept_twigs = twigs.len();
    let mut last = 2 * cards.len() + bark_tris;
    let (mut error, mut share_before) = (0.0f32, 1.0f32);
    let mut out = Vec::new();
    for &share in &SHARES {
        // Bark: as much less as the cards, thinnest out first.
        let budget = (bark_tris as f32 * share / share_before) as usize;
        let (mut t, mut tris) = (kept_twigs, bark_tris);
        while t > 1 && tris > budget {
            t -= 1;
            tris -= twigs[t].indices.len() / 3;
        }
        let n = kept(cards.len(), share);
        let triangles = 2 * n + tris;
        if triangles == 0 || triangles as f32 > MOST_KEPT * last as f32 {
            break;
        }
        let w = widen(share);
        let kept_cards: Vec<(usize, f32)> = order[..n].iter().map(|&i| (i, fit(cards[i].place, cards[i].reach, crown, lo, hi).min(w))).collect();
        // The cards' grain coarsens with their spacing; a widened card's edge moves out; a branch
        // left out (the thickest of those out so far: they go thinnest first).
        let spread = spacing(&places, &order[..n]) - base_spacing;
        let edges = if n > 0 { kept_cards.iter().map(|&(i, w)| (w - 1.0) * cards[i].reach).sum::<f32>() / n as f32 } else { 0.0 };
        let branch = twigs.get(t).map_or(0.0, |d| d.thickness);
        error = error.max(spread).max(edges).max(branch);
        // Among a few cards each one is seen to go, however even the rest stand.
        if cards.len() < FEW_CARDS {
            error = order[n..].iter().map(|&i| cards[i].reach).fold(error, f32::max);
        }
        let bark = (t != kept_twigs).then(|| twigs[..t].iter().flat_map(|d| d.indices.iter().copied()).collect());
        out.push(Level { cards: kept_cards, bark, error, triangles });
        (kept_twigs, bark_tris, last, share_before) = (t, tris, triangles, share);
    }
    out
}

/// The level to draw at `distance` (from the camera to the tree's crown, world units): 0 is full
/// detail, k is `errors[k - 1]` (levels 1.., world units at a scale of 1, so
/// `pixels_per_unit_at_1` carries the tree's scale). The coarsest whose error projects under
/// [`PIXELS`], where a level no coarser than `current` is judged [`HYSTERESIS`] farther away, so
/// a camera at the edge does not flicker between two. Full detail for a distance that is zero,
/// negative or not a number.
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

/// The order the cards are kept in: every prefix is spread evenly through the crown. The cards
/// along a space-filling curve (Morton order of their places in the crown's box), then taken
/// every other one, every fourth, and so on (the curve's positions in bit-reversed order).
pub fn keep_order(places: &[Vec3]) -> Vec<usize> {
    let n = places.len();
    if n == 0 {
        return Vec::new();
    }
    let (lo, hi) = bbox(places);
    let span = (hi - lo).max(Vec3::splat(1e-6));
    let mut curve: Vec<(u32, usize)> = places
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let q = ((p - lo) / span * 1023.0).clamp(Vec3::ZERO, Vec3::splat(1023.0));
            (spread_bits(q.x as u32) | spread_bits(q.y as u32) << 1 | spread_bits(q.z as u32) << 2, i)
        })
        .collect();
    curve.sort_unstable();
    let bits = usize::BITS - (n - 1).leading_zeros();
    let mut order: Vec<(u32, usize)> = curve.iter().enumerate().map(|(k, &(_, i))| (if bits == 0 { 0 } else { (k as u32).reverse_bits() >> (32 - bits) }, i)).collect();
    order.sort_unstable();
    order.into_iter().map(|(_, i)| i).collect()
}

/// The low 10 bits of `v`, two zero bits between each (a Morton code's one axis).
fn spread_bits(v: u32) -> u32 {
    let mut x = v & 0x3ff;
    x = (x | (x << 16)) & 0x0300_00ff;
    x = (x | (x << 8)) & 0x0300_f00f;
    x = (x | (x << 4)) & 0x030c_30c3;
    (x | (x << 2)) & 0x0924_9249
}

/// Cards kept of `n` at `share`.
fn kept(n: usize, share: f32) -> usize {
    ((n as f32 * share).ceil() as usize).min(n)
}

/// How much wider (each side) a kept card is drawn at keep share `share`: its area by
/// (1 / share)^[`AREA_POWER`].
fn widen(share: f32) -> f32 {
    share.clamp(0.01, 1.0).powf(-0.5 * AREA_POWER)
}

/// The most a card of `reach` at `place` may be widened by, at least 1: its corners, whichever
/// way it faces, stay within the crown sphere `crown` and the box `lo`..`hi`, so the bounds made
/// for full detail hold every level and the crown's outline stays where it is.
fn fit(place: Vec3, reach: f32, crown: Vec4, lo: Vec3, hi: Vec3) -> f32 {
    if reach.is_nan() || reach <= 0.0 {
        return 1.0;
    }
    let sphere = (crown.w - place.distance(crown.truncate())) / reach;
    let room = (place - lo).min(hi - place).min_element() / reach;
    // `max` and `min` pass over a NaN: 1 for a card with no place.
    sphere.min(room).max(1.0)
}

/// The mean distance from a card to its nearest neighbour among `kept` (indices into `places`),
/// over an even sample of at most [`SPACING_SAMPLE`] of them; 0 for fewer than two.
fn spacing(places: &[Vec3], kept: &[usize]) -> f32 {
    if kept.len() < 2 {
        return 0.0;
    }
    let step = kept.len().div_ceil(SPACING_SAMPLE);
    let (mut sum, mut count) = (0.0f32, 0usize);
    for &a in kept.iter().step_by(step) {
        let p = places[a];
        let near = kept.iter().filter(|&&b| b != a).map(|&b| places[b].distance_squared(p)).fold(f32::INFINITY, f32::min);
        if near.is_finite() {
            sum += near.sqrt();
            count += 1;
        }
    }
    if count == 0 {
        0.0
    } else {
        sum / count as f32
    }
}

/// One separate piece of the bark: a branch (fnv_spt makes each a tube of its own).
struct Twig {
    /// The diameter: its side's area over pi times its length (a tube's side is 2 pi r times its
    /// length), the length taken as its box's diagonal.
    thickness: f32,
    indices: Vec<u32>,
}

/// The bark's pieces, thickest first (ties in the mesh's order).
fn twigs(positions: &[Vec3], indices: &[u32]) -> Vec<Twig> {
    let n = positions.len();
    let tris: Vec<[u32; 3]> = indices.as_chunks::<3>().0.iter().copied().filter(|t| t.iter().all(|&v| (v as usize) < n)).collect();
    let mut parent: Vec<u32> = (0..n as u32).collect();
    for t in &tris {
        for &v in &t[1..] {
            let (a, b) = (root(&mut parent, t[0]), root(&mut parent, v));
            if a != b {
                parent[a.max(b) as usize] = a.min(b);
            }
        }
    }
    let mut piece_of: HashMap<u32, usize> = HashMap::new();
    // Per piece: triangles, area, box.
    let mut pieces: Vec<(Vec<u32>, f32, Vec3, Vec3)> = Vec::new();
    for t in &tris {
        let r = root(&mut parent, t[0]);
        let k = *piece_of.entry(r).or_insert_with(|| {
            pieces.push((Vec::new(), 0.0, Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)));
            pieces.len() - 1
        });
        let p = t.map(|v| positions[v as usize]);
        let piece = &mut pieces[k];
        piece.0.extend_from_slice(t);
        piece.1 += 0.5 * (p[1] - p[0]).cross(p[2] - p[0]).length();
        for q in p {
            piece.2 = piece.2.min(q);
            piece.3 = piece.3.max(q);
        }
    }
    let mut out: Vec<Twig> = pieces
        .into_iter()
        .map(|(indices, area, lo, hi)| Twig { thickness: area / (std::f32::consts::PI * (hi - lo).length().max(1e-6)), indices })
        .collect();
    out.sort_by(|a, b| b.thickness.total_cmp(&a.thickness));
    out
}

fn root(parent: &mut [u32], mut v: u32) -> u32 {
    while parent[v as usize] != v {
        let up = parent[parent[v as usize] as usize];
        parent[v as usize] = up;
        v = up;
    }
    v
}

fn bbox(places: &[Vec3]) -> (Vec3, Vec3) {
    let (lo, hi) = places.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), &p| (lo.min(p), hi.max(p)));
    if lo.x > hi.x {
        (Vec3::ZERO, Vec3::ZERO)
    } else {
        (lo, hi)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic scatter of `n` places in a ball of radius `r` about (0, 0, z).
    fn crown(n: usize, r: f32, z: f32) -> Vec<Vec3> {
        let mut s = 0x2545_f491u32;
        let mut f = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            let p = Vec3::new(f(), f(), f());
            if p.length() <= 1.0 {
                out.push(p * r + Vec3::new(0.0, 0.0, z));
            }
        }
        out
    }

    /// A tube of `sides` around and `segs` along, from `base` up `length`, as fnv_spt makes them.
    fn tube(positions: &mut Vec<Vec3>, indices: &mut Vec<u32>, base: Vec3, length: f32, radius: f32, sides: u32, segs: u32) {
        let first = positions.len() as u32;
        for i in 0..=segs {
            for k in 0..=sides {
                let a = k as f32 / sides as f32 * std::f32::consts::TAU;
                positions.push(base + Vec3::new(a.cos() * radius, a.sin() * radius, length * i as f32 / segs as f32));
            }
        }
        let row = sides + 1;
        for i in 0..segs {
            for k in 0..sides {
                let a = first + i * row + k;
                indices.extend([a, a + 1, a + row + 1, a, a + row + 1, a + row]);
            }
        }
    }

    /// A shrub like WastelandShrub01: 1,995 cards in a round crown, bark of a trunk and stems.
    fn shrub() -> (Vec<Card>, Vec4, f32, Vec<Vec3>, Vec<u32>) {
        let cards: Vec<Card> = crown(1995, 0.4, 0.5).into_iter().map(|p| Card { place: p, reach: 0.05 }).collect();
        let (mut positions, mut indices) = (Vec::new(), Vec::new());
        tube(&mut positions, &mut indices, Vec3::ZERO, 0.3, 0.03, 6, 4);
        for k in 0..43 {
            let a = k as f32 * 2.4;
            let radius = 0.004 + 0.0002 * k as f32;
            tube(&mut positions, &mut indices, Vec3::new(a.cos() * 0.1, a.sin() * 0.1, 0.3), 0.4, radius, 6, 8);
        }
        let places: Vec<Vec3> = cards.iter().map(|c| c.place).collect();
        let s = Vec3::new(0.0, 0.0, 0.5).extend(places.iter().map(|p| p.distance(Vec3::new(0.0, 0.0, 0.5))).fold(0.0, f32::max) + 0.05);
        (cards, s, 0.05, positions, indices)
    }

    #[test]
    fn the_kept_cards_are_nested_and_spread_evenly() {
        let places = crown(2000, 1.0, 0.0);
        let order = keep_order(&places);
        let mut seen = order.clone();
        seen.sort_unstable();
        assert_eq!(seen, (0..places.len()).collect::<Vec<_>>(), "every card once");
        assert_eq!(order, keep_order(&places), "deterministic");
        // Each octant keeps about its share at every level (a prefix of the one order, so nested).
        for share in SHARES {
            let n = kept(places.len(), share);
            for octant in 0..8 {
                let inside = |p: Vec3| (p.x > 0.0) as usize | ((p.y > 0.0) as usize) << 1 | ((p.z > 0.0) as usize) << 2 == octant;
                let all = places.iter().filter(|&&p| inside(p)).count() as f32;
                let some = order[..n].iter().filter(|&&i| inside(places[i])).count() as f32;
                assert!((some / all - share).abs() < 0.05, "share {share}, octant {octant}: {some} of {all}");
            }
        }
        // Halving keeps every other card along the curve: the half's spacing is wider, not clumped.
        let half = spacing(&places, &order[..1000]);
        assert!(half > spacing(&places, &order) * 1.1, "{half}");
        assert_eq!(keep_order(&[]), Vec::<usize>::new());
        assert_eq!(keep_order(&[Vec3::ONE]), vec![0]);
    }

    #[test]
    fn the_kept_cards_keep_most_of_the_area_and_stay_in_the_bounds() {
        let (cards, sphere, pad, positions, indices) = shrub();
        let levels = plan(&cards, sphere, pad, &positions, &indices);
        let places: Vec<Vec3> = cards.iter().map(|c| c.place).collect();
        let (lo, hi) = bbox(&places);
        let (lo, hi) = (lo - pad, hi + pad);
        let whole: f32 = cards.iter().map(|c| c.reach * c.reach).sum();
        for (l, share) in levels.iter().zip(SHARES) {
            let area: f32 = l.cards.iter().map(|&(i, w)| (w * cards[i].reach).powi(2)).sum();
            let ratio = area / whole;
            // Cards near the rim are not widened (they would poke out): some of the area goes.
            assert!((share.powf(1.0 - AREA_POWER) * 0.75..=1.0).contains(&ratio), "share {share}: area {ratio}");
            for &(i, w) in &l.cards {
                let c = cards[i];
                assert!((1.0..=widen(share) + 1e-6).contains(&w));
                // Every corner, whichever way the card faces: within the crown sphere and the box.
                let far = c.place.distance(sphere.truncate()) + w * c.reach;
                assert!(far <= sphere.w + 1e-4 || w == 1.0, "card {i} pokes out of the crown: {far} > {}", sphere.w);
                assert!(w == 1.0 || ((c.place - w * c.reach).cmpge(lo - 1e-4).all() && (c.place + w * c.reach).cmple(hi + 1e-4).all()), "card {i} leaves the box");
            }
        }
    }

    /// Three cards in an even triangle: the two that stay stand as far apart as before, yet the
    /// third is seen to go.
    #[test]
    fn a_card_of_a_few_counts_at_its_size() {
        let cards: Vec<Card> = [0.0f32, 120.0, 240.0].iter().map(|a| Card { place: Vec3::new(a.to_radians().cos(), a.to_radians().sin(), 0.0) * 50.0, reach: 20.0 }).collect();
        let levels = plan(&cards, Vec4::new(0.0, 0.0, 0.0, 70.0), 0.0, &[], &[]);
        assert!(!levels.is_empty() && levels.iter().all(|l| l.error >= 20.0), "{levels:?}");
    }

    #[test]
    fn every_level_draws_a_third_fewer_triangles() {
        let (cards, sphere, pad, positions, indices) = shrub();
        let levels = plan(&cards, sphere, pad, &positions, &indices);
        assert_eq!(levels.len(), SHARES.len(), "{levels:?}");
        let mut last = 2 * cards.len() + indices.len() / 3;
        let (mut error, mut bark) = (0.0, indices.clone());
        for l in &levels {
            assert!(l.triangles as f32 <= last as f32 * MOST_KEPT, "{} after {last}", l.triangles);
            assert!(l.error > 0.0 && l.error >= error, "{} after {error}", l.error);
            if let Some(b) = &l.bark {
                assert!(b.len() < bark.len());
                bark = b.clone();
            }
            assert_eq!(l.triangles, 2 * l.cards.len() + bark.len() / 3);
            (last, error) = (l.triangles, l.error);
        }
        // Nested: each level's cards are among the level before's.
        for pair in levels.windows(2) {
            let before: Vec<usize> = pair[0].cards.iter().map(|c| c.0).collect();
            assert!(pair[1].cards.iter().all(|c| before.contains(&c.0)));
        }
    }

    #[test]
    fn the_thinnest_branches_go_first_and_the_trunk_stays() {
        let (mut positions, mut indices) = (Vec::new(), Vec::new());
        for (k, r) in [0.002, 0.05, 0.01, 0.004].into_iter().enumerate() {
            tube(&mut positions, &mut indices, Vec3::new(k as f32, 0.0, 0.0), 1.0, r, 6, 8);
        }
        let t = twigs(&positions, &indices);
        let d: Vec<f32> = t.iter().map(|t| t.thickness).collect();
        assert!(d.windows(2).all(|w| w[0] >= w[1]) && (d[0] - 0.1).abs() < 0.01, "{d:?}");
        // No cards: the bark alone, down to the trunk.
        let levels = plan(&[], Vec4::ZERO, 0.0, &positions, &indices);
        let last = levels.last().expect("levels");
        assert_eq!(last.triangles, 96, "the trunk alone: {levels:?}");
        assert!((last.error - 0.02).abs() < 0.003, "the thickest branch left out: {}", last.error);
    }

    #[test]
    fn the_level_follows_the_distance_with_hysteresis() {
        let errors = [1.0, 2.0, 4.0];
        let ppu = 1000.0;
        // Level k from error * ppu / PIXELS: 800, 1600, 3200.
        assert_eq!(level_for(&errors, 700.0, ppu, 0), 0);
        assert_eq!(level_for(&errors, 900.0, ppu, 0), 1);
        assert_eq!(level_for(&errors, 1700.0, ppu, 0), 2);
        assert_eq!(level_for(&errors, 5000.0, ppu, 0), 3);
        // Coming nearer: level 2 is kept to 10 % inside where it was taken.
        assert_eq!(level_for(&errors, 1500.0, ppu, 2), 2);
        assert_eq!(level_for(&errors, 1400.0, ppu, 2), 1);
        // Going out again from 1: not before 1600.
        assert_eq!(level_for(&errors, 1500.0, ppu, 1), 1);
        // A zoomed-in view (twice the pixels) takes each level twice as far out.
        assert_eq!(level_for(&errors, 1700.0, 2.0 * ppu, 0), 1);
        for bad in [0.0, -5.0, f32::NAN] {
            assert_eq!(level_for(&errors, bad, ppu, 3), 0);
        }
    }
}
