//! Openings: load doors whose model draws nothing but darkness, for seamless doors
//! (docs/design/seamless-doors.md §13, #5771).
//!
//! Some load doors are no door in the picture at all [observed: the models' blocks and
//! textures, 2026-12-05]:
//! - the invisible doors standing in cave mouths and tunnel ends: `nvdlc04invisiblecavedoor.nif`
//!   (its shapes' material alpha 0, blended) and `nvdlc02invisiblecavedoor.nif` (blended, every
//!   vertex of each shape on one texture coordinate of `NVDLC02_Graffiti_Survivalist01.dds`,
//!   128 by 256, whose alpha is 0 there and around it);
//! - the force-field doors, `forcefieldrightimpact01.nif` (its two drawn shapes' material
//!   alpha 0, blended; only its impact sequences show it);
//! - the black curtains in doorways and mine mouths, `blackdoor.nif` (one opaque shape whose
//!   texture, `blackdoor.dds`, 64 by 64, is black in every texel, giving no light of itself).
//!
//! Seamless, such a door is an opening [design, #5771]: there is nothing to swing, so the pair
//! stands open once its far side is ready, and the player walks in. A model is told by what
//! its drawn shapes show ([`shows_nothing`]), never by its file name; its frame is the front
//! face of its box ([`opening_frame`]), so that what it draws lies behind the doorway's plane
//! and the placed view cuts it there, seen from either side.

use crate::doorway::{DoorFrame, DoorKind, PairClass, UPRIGHT_MIN};
use crate::transform::ref_rotation;

/// What one drawn shape of a door's model can show ([`shows_nothing`]), as the renderer and
/// `fnvtool sim seamless-doors` read its blocks and its base texture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeLook {
    /// Its alpha scales what it draws, by its NiAlphaProperty ([`alpha_scales`]).
    pub alpha_used: bool,
    /// Its material's alpha (NiMaterialProperty; 1 without one).
    pub material_alpha: f32,
    /// The brightest red, green and blue and the largest alpha (0..1) of its base texture
    /// where its texture coordinates reach (`fnv_dds::region::texel_max`); `None` without a
    /// base texture or when it cannot be read.
    pub texels: Option<[f32; 4]>,
    /// The light it gives of itself: its emissive colour's brightest channel times the
    /// multiplier.
    pub emits: f32,
}

/// Below this an alpha or a colour shows nothing: one step of a byte [design].
pub const NOTHING: f32 = 1.0 / 255.0;

/// [design, #5771] Whether a shape's alpha scales what it draws, by its NiAlphaProperty's
/// `flags` and `threshold` [documented: nif.xml AlphaFlags: bit 0 blending, bits 1-4 the
/// source factor (AlphaFunction 6 SRC_ALPHA), bit 9 alpha testing]: blended by its alpha (the
/// source factor SRC_ALPHA, the force fields' additive shapes included), or alpha tested
/// against a threshold above 0. A shape blended with another source factor (ONE, ZERO, a
/// colour) draws what its alpha does not scale.
pub fn alpha_scales(flags: i64, threshold: i64) -> bool {
    (flags & 1 != 0 && (flags >> 1) & 0xF == 6) || (flags & 0x200 != 0 && threshold > 0)
}

impl ShapeLook {
    /// It draws nothing: its alpha counts and is nothing, by its material or by its texture
    /// wherever it is drawn.
    pub fn invisible(&self) -> bool {
        self.alpha_used && (self.material_alpha < NOTHING || self.texels.is_some_and(|t| t[3] < NOTHING))
    }

    /// It draws black: its texture is black wherever it is drawn and it gives no light of
    /// itself.
    pub fn dark(&self) -> bool {
        self.emits < NOTHING && self.texels.is_some_and(|t| t[..3].iter().all(|&c| c < NOTHING))
    }
}

/// [design, #5771] Whether a door's model, its drawn shapes `shapes` (hidden shapes, editor
/// markers and helper shapes left out), shows nothing but darkness: it draws something, and
/// every shape is invisible or black ([`ShapeLook::invisible`], [`ShapeLook::dark`]). A shape
/// with no texture, or a texture not read, shows its material: never nothing.
pub fn shows_nothing(shapes: &[ShapeLook]) -> bool {
    !shapes.is_empty() && shapes.iter().all(|s| s.invisible() || s.dark())
}

/// [design, #5771] The opening of a door that shows nothing ([`shows_nothing`]), placed at
/// `pos` turned by `rot` (radians, as placed) and scaled by `scale`, its model's bounds
/// `bounds` (model space, min and max), `front` a point on the side its arrivals stand on: the
/// front face of its box. One of the box's axes stands upright (within [`UPRIGHT_MIN`]: an
/// invisible door may be placed turned so that its model's own up lies along the ground);
/// of the other two, the thinner is the face's normal and the longer its width. Its origin is
/// the bottom centre of the face towards `front`. `Err` with the reason when no axis stands
/// upright ("not upright"), the upright one is the box's thinnest ("lying": a black hole in a
/// floor, a hatch) or the bounds are not finite ("no bounds").
pub fn opening_frame(pos: [f32; 3], rot: [f32; 3], scale: f32, bounds: ([f32; 3], [f32; 3]), front: [f32; 3]) -> Result<DoorFrame, &'static str> {
    let (min, max) = bounds;
    let ext: [f32; 3] = std::array::from_fn(|k| (max[k] - min[k]) * scale);
    if !(scale.is_finite() && scale > 0.0) || ext.iter().any(|e| !(e.is_finite() && *e >= 0.0)) {
        return Err("no bounds");
    }
    let r = ref_rotation(rot);
    // Model axis `k` in the world: the rotation's column `k`.
    let axis = |k: usize| [r[k], r[3 + k], r[6 + k]];
    let up = (0..3).find(|&k| axis(k)[2].abs() >= UPRIGHT_MIN).ok_or("not upright")?;
    let (a, b) = match up {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let (thin, wide) = if ext[a] <= ext[b] { (a, b) } else { (b, a) };
    let (height, width, depth) = (ext[up], ext[wide], ext[thin]);
    if height <= 0.0 || width <= 0.0 {
        return Err("no bounds");
    }
    if height <= depth {
        return Err("lying");
    }
    let t = axis(thin);
    let len = t[0].hypot(t[1]);
    let mid: [f32; 3] = std::array::from_fn(|k| (min[k] + max[k]) * 0.5 * scale);
    let c: [f32; 3] = std::array::from_fn(|i| pos[i] + r[3 * i] * mid[0] + r[3 * i + 1] * mid[1] + r[3 * i + 2] * mid[2]);
    let mut n = [t[0] / len, t[1] / len];
    if (front[0] - c[0]) * n[0] + (front[1] - c[1]) * n[1] < 0.0 {
        n = [-n[0], -n[1]];
    }
    let origin = [c[0] + n[0] * depth * 0.5, c[1] + n[1] * depth * 0.5, c[2] - height * 0.5];
    Ok(DoorFrame { origin, n, half_width: width * 0.5, height })
}

/// The widths and heights of an opening (its box's front face, [`opening_frame`]): of the
/// masters' openings on links with an interior, the black curtains measure 220-609 wide by
/// 289-1009 high, the force-field doors 66-1724 by 113-1149 and one 2298 by 1411 (Lonesome
/// Road's road tunnel, NVDLC04RoadTunnelDoor02 0x040083FA), the invisible cave doors 225-609
/// by as much; their arrivals stand 17-651 in front, at most 289 to the side of the centre
/// and from 50 below the bottom to 370 above it [observed: `fnvtool sim seamless-doors`,
/// 2026-12-05] [design, #5771].
pub const OPENING_WIDTH_RANGE: std::ops::RangeInclusive<f32> = 40.0..=2560.0;
pub const OPENING_HEIGHT_RANGE: std::ops::RangeInclusive<f32> = 100.0..=1536.0;
/// Where an opening's arrivals may stand ([`classify_opening`]): in front of it (its front
/// is where they stand: [`opening_frame`]), no further than this, within this much past
/// either side, and from this far below its bottom up to as far above its top (game units).
/// The side's reach holds the 289 seen off the centre also once a wide opening is fitted to a
/// narrow partner ([`fitted`]) [design, #5771].
pub const OPENING_MARKER_FRONT_MAX: f32 = 1024.0;
pub const OPENING_MARKER_SIDE: f32 = 512.0;
pub const OPENING_MARKER_LEVEL: f32 = 256.0;

/// [design, #5771] The kind of a door that shows nothing ([`shows_nothing`]) framed as
/// `frame` ([`opening_frame`]), its arrivals standing at `marker`: an opening
/// ([`DoorKind::Opening`]) when its arrivals stand in front of it ([`OPENING_MARKER_FRONT_MAX`],
/// [`OPENING_MARKER_SIDE`], [`OPENING_MARKER_LEVEL`]) and its size is within
/// [`OPENING_WIDTH_RANGE`] and [`OPENING_HEIGHT_RANGE`]; else Instant with the reason.
pub fn classify_opening(frame: &DoorFrame, marker: Option<[f32; 3]>) -> (DoorKind, &'static str) {
    let in_front = marker.is_some_and(|m| {
        let [mu, mn, mz] = frame.local(m);
        mn > 0.0 && mn <= OPENING_MARKER_FRONT_MAX && mu.abs() <= frame.half_width + OPENING_MARKER_SIDE && (-OPENING_MARKER_LEVEL..=frame.height + OPENING_MARKER_LEVEL).contains(&mz)
    });
    if !in_front {
        return (DoorKind::Instant, "marker");
    }
    if !OPENING_WIDTH_RANGE.contains(&(2.0 * frame.half_width)) || !OPENING_HEIGHT_RANGE.contains(&frame.height) {
        return (DoorKind::Instant, "size");
    }
    (DoorKind::Opening, "")
}

/// [design, #5771] Two openings' frames fitted to each other: both as wide and as high as the
/// narrower and lower of the two, each about its own centre line and on its own bottom.
/// Walking maps one opening onto the other (`crate::doorway::PairTransform`), and with no
/// leaf and no jambs nothing keeps the player to the narrower one: crossing beside it would
/// land them beside the far opening, in its wall or its rock (a wide cave mouth leading to a
/// narrower tunnel's end).
pub fn fitted(a: DoorFrame, b: DoorFrame) -> (DoorFrame, DoorFrame) {
    let (half_width, height) = (a.half_width.min(b.half_width), a.height.min(b.height));
    (DoorFrame { half_width, height, ..a }, DoorFrame { half_width, height, ..b })
}

/// Where an opening's floor is looked for ([`floor_rays`]): under points on its middle line this
/// far in front of its plane (frame-local `n`, game units), in its own place: where a player
/// passing it stands, and a stride on [design, #5771].
pub const FLOOR_AHEAD: [f32; 2] = [16.0, 64.0];
/// The rays down look from this far over the higher of an opening's bottom and its arrivals'
/// feet to this far under the lower (game units) [design, #5771].
pub const FLOOR_REACH: f32 = 128.0;
/// The two floor heights are one floor within this of each other: the characters' step height
/// (`fnv_phys::CharacterParams::step_height`'s default) [design, #5771].
pub const FLOOR_STEP: f32 = 24.0;

/// [design, #5771] The rays down an opening `f`'s floor is looked for by: from over each of its
/// [`FLOOR_AHEAD`] points, [`FLOOR_REACH`] over the higher of its bottom and its arrivals' feet
/// (`marker`), down to [`FLOOR_REACH`] under the lower. (start, length) each.
pub fn floor_rays(f: &DoorFrame, marker: Option<[f32; 3]>) -> [([f32; 3], f32); 2] {
    let (sill, feet) = (f.origin[2], marker.map_or(f.origin[2], |m| m[2]));
    let (top, bottom) = (sill.max(feet) + FLOOR_REACH, sill.min(feet) - FLOOR_REACH);
    FLOOR_AHEAD.map(|n| {
        let [x, y, _] = f.world([0.0, n, 0.0]);
        ([x, y, top], top - bottom)
    })
}

/// [design, #5771] The floor of an opening's doorway from the heights its [`floor_rays`] met
/// first (`found`: `None` where nothing): the nearer point's, when the further's is within
/// [`FLOOR_STEP`] of it. Else none: "no floor" (nothing under the doorway: a cave whose floor
/// begins further in, into which a player walking through would fall) or "a step at its
/// doorway" (a stride on, the ground drops or rises past a step).
pub fn doorway_floor(found: [Option<f32>; 2]) -> Result<f32, &'static str> {
    match found {
        [Some(at), Some(on)] if (on - at).abs() <= FLOOR_STEP => Ok(at),
        [Some(_), Some(_)] => Err("a step at its doorway"),
        _ => Err("no floor"),
    }
}

/// [design, #5771] Opening `f` standing on its doorway's floor (`floor`, [`doorway_floor`]): its
/// bottom moved there and its top kept, so that the pair's map lines the two places' floors up.
/// An invisible door's box can reach under the ground in front of it, or stop over it: Zion's
/// cave mouth 0x02008E08 has its bottom 86 units under the rock floor walked over before it
/// [observed: `fnvtool phys walk`, 2026-12-05]. "its floor stands too high in it" when less
/// than the least opening height ([`OPENING_HEIGHT_RANGE`]) is left over the floor.
pub fn on_floor(f: DoorFrame, floor: f32) -> Result<DoorFrame, &'static str> {
    let height = f.origin[2] + f.height - floor;
    if height < *OPENING_HEIGHT_RANGE.start() {
        return Err("its floor stands too high in it");
    }
    Ok(DoorFrame { origin: [f.origin[0], f.origin[1], floor], height, ..f })
}

/// [design, #5771] The class of a pair with an opening ([`DoorKind::Opening`]) among its doors
/// `a` and `b`: Walk for two openings (the pair stands open), Instant for an opening beside
/// any other door (one door with nothing to move and its partner swinging or playing: through
/// the fade); `None` when neither is one (`crate::doorway::pair_class` decides).
pub fn opening_pair_class(a: DoorKind, b: DoorKind) -> Option<PairClass> {
    match (a == DoorKind::Opening, b == DoorKind::Opening) {
        (true, true) => Some(PairClass::Walk),
        (false, false) => None,
        _ => Some(PairClass::Instant),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(alpha_used: bool, material_alpha: f32, texels: Option<[f32; 4]>, emits: f32) -> ShapeLook {
        ShapeLook { alpha_used, material_alpha, texels, emits }
    }

    /// #5771: the four kinds of model that show nothing, as their blocks and textures read
    /// (module notes), and the ones that show something.
    #[test]
    fn a_model_shows_nothing_when_every_shape_is_invisible_or_black() {
        let force_field = look(true, 0.0, Some([0.8, 0.9, 1.0, 1.0]), 1.2);
        let cave = look(true, 1.0, Some([0.2, 0.2, 0.2, 0.0]), 0.0);
        let curtain = look(false, 1.0, Some([0.0, 0.0, 0.0, 1.0]), 0.0);
        assert!(shows_nothing(&[force_field, force_field]), "material alpha 0, blended");
        assert!(shows_nothing(&[cave, cave]), "blended, its texture's alpha 0 where drawn");
        assert!(shows_nothing(&[curtain]), "opaque and black");
        assert!(!shows_nothing(&[]), "nothing drawn at all is no curtain");
        assert!(!shows_nothing(&[curtain, look(false, 1.0, Some([0.5, 0.4, 0.3, 1.0]), 0.0)]), "a door beside the curtain");
        assert!(!shows_nothing(&[look(false, 0.0, Some([0.5, 0.4, 0.3, 1.0]), 0.0)]), "alpha 0 but neither blended nor tested: drawn");
        assert!(!shows_nothing(&[look(false, 1.0, Some([0.0, 0.0, 0.0, 1.0]), 0.5)]), "black but glowing");
        assert!(!shows_nothing(&[look(true, 1.0, None, 0.0)]), "no texture read: its material shows");
    }

    /// #5771: an opening's frame is the front face of its box, whichever of the box's axes
    /// stands upright, facing the arrivals; a box leaning over has none.
    #[test]
    fn an_openings_frame_is_its_boxs_front_face() {
        // A box 600 wide (x), 40 deep (y) and 400 high (z), standing at the origin, arrivals
        // to its -y side.
        let bounds = ([-300.0, -20.0, 0.0], [300.0, 20.0, 400.0]);
        let f = opening_frame([0.0; 3], [0.0; 3], 1.0, bounds, [0.0, -500.0, 0.0]).expect("upright");
        assert_eq!((f.n, f.half_width, f.height), ([0.0, -1.0], 300.0, 400.0));
        assert!(f.origin.iter().zip([0.0, -20.0, 0.0]).all(|(a, b)| (a - b).abs() < 1e-3), "{:?}", f.origin);
        // The same box turned a quarter turn about x: its model y stands upright, its z lies
        // along the world's y; scaled by 2.
        let turned = opening_frame([10.0, 20.0, 30.0], [std::f32::consts::FRAC_PI_2, 0.0, 0.0], 2.0, ([-300.0, 0.0, -20.0], [300.0, 400.0, 20.0]), [10.0, 1000.0, 30.0]).expect("its y upright");
        assert!((turned.half_width - 600.0).abs() < 1e-2 && (turned.height - 800.0).abs() < 1e-2, "{turned:?}");
        assert!(turned.n[1] > 0.999, "facing the arrivals: {turned:?}");
        let leaning = opening_frame([0.0; 3], [0.4, 0.0, 0.0], 1.0, bounds, [0.0, -500.0, 0.0]);
        assert_eq!(leaning, Err("not upright"));
        assert_eq!(opening_frame([0.0; 3], [0.0; 3], 1.0, ([-300.0, -200.0, 0.0], [300.0, 200.0, 5.0]), [0.0, -500.0, 0.0]), Err("lying"), "a black hole in the floor");
        assert_eq!(opening_frame([0.0; 3], [0.0; 3], 1.0, ([0.0; 3], [f32::NAN, 1.0, 1.0]), [0.0; 3]), Err("no bounds"));
    }

    /// #5771: two openings fitted to each other take the narrower width and the lower height,
    /// each keeping its own centre, bottom and facing.
    #[test]
    fn two_openings_fit_the_narrower_one() {
        let cave = DoorFrame { origin: [10.0, 0.0, -40.0], n: [0.0, 1.0], half_width: 300.0, height: 600.0 };
        let tunnel = DoorFrame { origin: [900.0, 50.0, 0.0], n: [1.0, 0.0], half_width: 160.0, height: 700.0 };
        let (a, b) = fitted(cave, tunnel);
        assert_eq!((a.half_width, a.height, b.half_width, b.height), (160.0, 600.0, 160.0, 600.0));
        assert_eq!((a.origin, a.n, b.origin, b.n), (cave.origin, cave.n, tunnel.origin, tunnel.n));
    }

    /// #5771: an opening's floor is what the rays down meet just in front of it, when a stride
    /// on is the same floor within a step; the opening then stands on it, its top kept.
    #[test]
    fn an_opening_stands_on_the_floor_in_front_of_it() {
        let f = DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 256.0, height: 512.0 };
        let rays = floor_rays(&f, Some([0.0, 150.0, 63.0]));
        assert_eq!(rays.map(|(p, _)| [p[0], p[1]]), [[0.0, 16.0], [0.0, 64.0]], "on its middle line, in front");
        assert_eq!((rays[0].0[2], rays[0].1), (63.0 + FLOOR_REACH, 63.0 + 2.0 * FLOOR_REACH), "from over its arrivals' feet to under its bottom");
        assert_eq!(doorway_floor([Some(86.0), Some(97.0)]), Ok(86.0));
        assert_eq!(doorway_floor([None, Some(20.0)]), Err("no floor"), "a cave whose floor begins further in");
        assert_eq!(doorway_floor([Some(20.0), None]), Err("no floor"));
        assert_eq!(doorway_floor([Some(20.0), Some(-40.0)]), Err("a step at its doorway"));
        let on = on_floor(f, 86.0).expect("on its floor");
        assert_eq!((on.origin, on.height, on.n, on.half_width), ([0.0, 0.0, 86.0], 426.0, f.n, f.half_width));
        assert_eq!(on_floor(f, -40.0).map(|g| g.height), Ok(552.0), "a floor under its bottom: it reaches down to it");
        assert_eq!(on_floor(f, 450.0), Err("its floor stands too high in it"));
    }

    /// #5771: an opening takes arrivals in front of it, within reach, and a size within
    /// the ranges; anything else fades.
    #[test]
    fn an_opening_takes_arrivals_in_front_within_reach() {
        let f = DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 300.0, height: 600.0 };
        assert_eq!(classify_opening(&f, Some([100.0, 300.0, 40.0])), (DoorKind::Opening, ""));
        assert_eq!(classify_opening(&f, Some([100.0, -300.0, 40.0])), (DoorKind::Instant, "marker"), "behind it");
        assert_eq!(classify_opening(&f, Some([0.0, OPENING_MARKER_FRONT_MAX + 1.0, 0.0])), (DoorKind::Instant, "marker"), "too far");
        assert_eq!(classify_opening(&f, None), (DoorKind::Instant, "marker"));
        let huge = DoorFrame { half_width: 2000.0, ..f };
        assert_eq!(classify_opening(&huge, Some([0.0, 300.0, 0.0])), (DoorKind::Instant, "size"));
    }

    /// #5771: the alpha properties of the opening models scale by alpha (module notes); one
    /// adding its colour whole, or testing against 0, does not.
    #[test]
    fn blending_by_alpha_or_testing_above_zero_scales() {
        assert!(alpha_scales(0x120D, 2) && alpha_scales(0x100D, 0) && alpha_scales(0x10ED, 128), "the opening models'");
        assert!(alpha_scales(0x200, 128), "tested");
        assert!(!alpha_scales(0x200, 0), "tested against 0: alpha 0 passes");
        assert!(!alpha_scales(0x1, 128), "blended, source factor ONE");
        assert!(!alpha_scales(0, 128), "neither");
    }
}
