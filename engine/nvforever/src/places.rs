//! Seamless doors' placed view (#5771, docs/design/seamless-doors.md): the staged place is
//! drawn by the view's own camera at its place behind door A's opening (its root placed by
//! the pair's map, world.rs), and each fragment a place-aware view draws is kept or cut by
//! the place it belongs to and where it lies against the opening. The rules here are the
//! Rust twin, line for line, of the shaders' (bevy_pbr `nvf_places.wesl`), and what decides
//! the rows those shaders read (bevy_render `NvfPlaceMask`). Everything here is NVForever's
//! own design [design, #5771]: the original shows a loading screen at every load door.
//!
//! - **Codes.** A place's code is its layer slot's ([`code`]: A 1, B 2, C 3), read from an
//!   entity's render layers by bevy_light's `NvfPlaceLayers` (`place_layers::place_codes`,
//!   put in both worlds when [`PlacesPlugin`] is built); 0, always drawn and lit as the
//!   current place, for what holds no place layer (the player's arms and body, the
//!   overlays) and for what holds `place_layers::NO_MASK_LAYER`.
//! - **The opening** `O` ([`Opening`]): door A's frame (the current place's door of the
//!   staged pair) grown by [`OPENING_MARGIN`], in the plane P whose front normal points into
//!   the current place; the staged place lies behind P.
//! - **Phase** ([`PlacedView`], [`MaskPhase`]): with the seamless-doors row on, the main
//!   camera and the scope's lens ([`PlaceEye`]) carry the mask, so their pipelines keep its
//!   key while playing. A ready Walk pair ([`warms`]) warms them until no pipeline is still
//!   compiling (`pipeline_gate.rs`; at least [`WARM_MIN_FRAMES`], at most [`WARM_CAP_SECS`]):
//!   they hold the staged slot and draw only E's place, so every staged mesh in view gets its
//!   pipelines before the door opens. They show the staged place while the pair shows its far
//!   side ([`shows`]); else the mask is off and the views draw the current place alone.
//!   While warming or shown the views hold the staged slot's layers (`place_layers::follow`).
//! - **E**, the place a view's eye is in ([`PlaceEye`], rule 3): the current place while
//!   nothing shows; while shown it changes only when the eye's way crosses P inside `O`, is
//!   relabelled at a crossing (the same place in the other role), and after a camera jump
//!   ([`JUMP`]: kill and VATS cameras) or when the doorway starts to show is the staged place
//!   iff the eye is behind P, within the staged place's bounds (an interior's content box; an
//!   exterior unbounded) and outside the current interior's.
//! - **Drawn** ([`drawn`], rule 3): a fragment is *through* when it lies on the side of P
//!   away from E's and the segment from the eye to it meets P inside `O`; it is drawn when it
//!   is E's and not through, or the other place's (X's) and through.
//! - **Lit** ([`lit_through`], rule 4): a light lights the other place's fragments only from
//!   its own side of P through the lit gap ([`lit_gap`]: `O` narrowed from the hinge by the
//!   leaves standing in it); of the directional lights only the exterior's cross.
//! - **Culling** (rule 8): while shown, X's meshes whose box lies wholly outside the doorway's
//!   frustum (from the eye through `O`, beyond P) leave the view's visible list after
//!   `CheckVisibility`; their `ViewVisibility` stays, so shadow views keep their casters.
//! - **Straddlers** (rule 10): while shown, an actor's body or a shot's visual ([`Straddler`])
//!   whose box crosses P inside `O` holds `NO_MASK_LAYER` besides its place's layers: it is
//!   drawn whole, while its place layers still decide its shadows.
//!
//! Log: `seamless: placed view warming for door 0x…`, `seamless: placed view warmed for door
//! 0x… in <n> frames (<m> pipelines asked meanwhile)`, `seamless: placed view shows door 0x…
//! (<dest>)`, `seamless: placed view off`, `seamless: eye in <place> (<why>)` (the main
//! camera's).

use crate::fly::FlyCam;
use crate::menu_view::holds_view;
use crate::pipeline_gate::PipelineGate;
use crate::place_layers::{self, PlaceSlots, Slot, NO_MASK_LAYER};
use crate::world::{game_to_bevy, StagedRoot, WorldRoot};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers, VisibilitySystems, VisibleEntities};
use bevy::ecs::entity::EntityHashSet;
use bevy::light::NvfPlaceLayers;
use bevy::math::{Affine3A, Vec3A};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::view::NvfPlaceMask;
use bevy::render::RenderApp;
use bevy::transform::TransformSystems;
use fnv_collide::anim::DoorMotion;
use fnv_collide::swing::swing_angle;
use fnv_sim::refs::LinkKind;
use fnv_world::doorway::{DoorFrame, PairClass};
use nvf_play::doors::{Doors, LEAF_SWING_SECS};
use nvf_play::hitvol::ActorBoundsCandidate;
use nvf_play::main_menu::MainMenu;
use nvf_play::seamless::{Phase, SeamlessSettings, Staged, StagedPlace, SwapCount};
use nvf_play::{DrawOnly, Location, RefVisual};
use std::any::TypeId;
use std::f32::consts::FRAC_PI_2;

/// Door A's opening is grown by this much (game units, which draw space keeps) at its sides,
/// top and bottom for the mask, the lit gap, the culling and the straddlers, so its edge never
/// shows a seam [design, #5771].
pub const OPENING_MARGIN: f32 = 2.0;
/// Warming lasts at least this many frames (the render world's pipeline counts reach the
/// main world a frame or two late) and at most this long (real seconds) [design, #5771].
pub const WARM_MIN_FRAMES: u32 = 4;
pub const WARM_CAP_SECS: f32 = 3.0;
/// An eye that moved farther than this in a frame (draw-space units) outside a crossing's
/// frame jumped (a kill or VATS camera): its place is judged by the places' bounds
/// ([`PlaceEye`]) [design, #5771].
pub const JUMP: f32 = 64.0;
/// The doorway culling keeps a box this near (draw-space units) the doorway's frustum, and an
/// eye this near P counts as on it: the CPU and the GPU round apart [design, #5771].
const CULL_SLACK: f32 = 0.5;

/// Whether the staged pair is a ready Walk pair: its class final (not while loading), so the
/// placed view can show it and warms for it [design, #5771].
pub fn warms(s: &StagedPlace) -> bool {
    s.link.class == PairClass::Walk && s.phase != Phase::Loading
}

/// Whether the staged pair shows its far side through door A: a ready Walk pair ([`warms`])
/// opening or open, or with door A not back at rest closed (swinging shut behind the player,
/// or left open by a crossing; else the doorway would show what lies behind A until it shuts)
/// [design, #5771].
pub fn shows(s: &StagedPlace, doors: Option<&Doors>) -> bool {
    warms(s) && (matches!(s.phase, Phase::Opening | Phase::Open) || doors.and_then(|d| d.get(s.link.door)).is_some_and(|d| !d.motion.closed()))
}

/// How far a seamless door's leaf has turned by its clock, as it is drawn and collides
/// (`fnv_collide::swing::swing_angle` on [`LEAF_SWING_SECS`]): 0 shut, 1 its quarter turn.
/// Light passes the leaf where it stands, so this is its pose, not the share of its
/// sequence's time that walking through goes by (nvf-play `seamless::doorway::openness`).
pub fn openness(m: &DoorMotion) -> f32 {
    swing_angle(m, LEAF_SWING_SECS) / FRAC_PI_2
}

/// How far a pair is open: the less open of its two doors (light passes both); a door with
/// no clock (drawn without a rig) counts as shut.
pub fn pair_openness(doors: &Doors, a: u32, b: u32) -> f32 {
    let of = |id: u32| doors.get(id).map_or(0.0, |d| openness(&d.motion));
    of(a).min(of(b))
}

/// The place code of a layer slot (bevy_light `NvfPlaceLayers`): A 1, B 2, C 3.
pub const fn code(slot: Slot) -> u32 {
    match slot {
        Slot::A => 1,
        Slot::B => 2,
        Slot::C => 3,
    }
}

/// Door A's opening `O` in draw space (Bevy world space), its margin included: rows 0 to 2
/// of the mask ([`Mask::rows`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Opening {
    /// `O0`: the bottom centre of the opening, on its sill.
    pub origin: Vec3,
    /// The unit front normal of its plane P, towards the current place.
    pub n: Vec3,
    /// The unit axis along its width, `normalize(cross(up, n))`: right, seen from the front.
    pub across: Vec3,
    /// Half its width, its height above [`Opening::origin`], and how far below the sill it
    /// reaches.
    pub half_width: f32,
    pub height: f32,
    pub below: f32,
}

impl Opening {
    /// The opening of door frame `near`, the current place's (its root draws game space at
    /// `game_to_bevy`), grown by [`OPENING_MARGIN`]; the frame's width axis `u` (its normal
    /// turned a quarter turn counter-clockwise about game +z) is `across`.
    pub fn of(near: &DoorFrame) -> Opening {
        let g = game_to_bevy();
        let u = near.u();
        Opening {
            origin: g.transform_point(Vec3::from(near.origin)),
            n: g.rotation * Vec3::new(near.n[0], near.n[1], 0.0),
            across: g.rotation * Vec3::new(u[0], u[1], 0.0),
            half_width: near.half_width + OPENING_MARGIN,
            height: near.height + OPENING_MARGIN,
            below: OPENING_MARGIN,
        }
    }

    /// Its up axis, `cross(n, across)`.
    pub fn up(&self) -> Vec3 {
        self.n.cross(self.across)
    }

    /// Whether `p`, a point of P, lies within the opening.
    fn holds(&self, p: Vec3) -> bool {
        let q = p - self.origin;
        let u = q.dot(self.up());
        q.dot(self.across).abs() <= self.half_width && (-self.below..=self.height).contains(&u)
    }
}

/// The lit gap (rule 4): along `across`, its centre's offset from `O0` and its half width
/// (none: 0): row 4 x and y of the mask.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LitGap {
    pub centre: f32,
    pub half_width: f32,
}

impl LitGap {
    pub const NONE: LitGap = LitGap { centre: 0.0, half_width: 0.0 };
}

/// The lit gap of `o` with the pair's leaves hinged on its `hinge` end (+1 the `+across` end)
/// and turned `open` of their quarter turn ([`pair_openness`]): `O` narrowed from the hinge by
/// a leaf as wide as `O` times cos(turn), so a shut pair leaves none [design, #5771].
pub fn lit_gap(o: &Opening, hinge: f32, open: f32) -> LitGap {
    if open <= 0.0 {
        return LitGap::NONE;
    }
    let cos = (open.min(1.0) * FRAC_PI_2).cos();
    let half_width = o.half_width * (1.0 - cos);
    if half_width <= 0.0 {
        return LitGap::NONE;
    }
    LitGap { centre: -hinge.signum() * o.half_width * cos, half_width }
}

/// Where the placed view is: row 3 z of the mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MaskPhase {
    /// Nothing staged shows: a view draws and lights everything it holds as without the mask.
    #[default]
    Off,
    /// The views hold the staged slot so that its pipelines are made; only E's place draws.
    Warming,
    /// The pair shows its far side: the staged place drawn through the doorway.
    Shown,
}

impl MaskPhase {
    fn value(self) -> f32 {
        match self {
            MaskPhase::Off => 0.0,
            MaskPhase::Warming => 1.0,
            MaskPhase::Shown => 2.0,
        }
    }
}

/// What a view's mask holds, as the five rows of bevy_render's `NvfPlaceMask` ([`Mask::rows`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Mask {
    pub opening: Opening,
    /// The current and the staged place's codes (0: nothing staged).
    pub current: u32,
    pub staged: u32,
    pub phase: MaskPhase,
    /// E, the place the view's eye is in, is the staged place.
    pub e_staged: bool,
    pub gap: LitGap,
    /// The code of the place whose directional lights cross the doorway: the exterior's
    /// (slot A) while one is current or staged, else 0.
    pub sun: u32,
}

impl Mask {
    /// The rows of the view uniform's `nvf_place` (`nvf_places.wesl`'s header says each).
    pub fn rows(&self) -> [Vec4; 5] {
        let o = &self.opening;
        [
            o.origin.extend(o.half_width),
            o.n.extend(o.height),
            o.across.extend(o.below),
            Vec4::new(self.current as f32, self.staged as f32, self.phase.value(), if self.e_staged { 1.0 } else { 0.0 }),
            Vec4::new(self.gap.centre, self.gap.half_width, self.sun as f32, 0.0),
        ]
    }
}

// The shaders' rules in Rust, line for line (`nvf_places.wesl`), which the GPU applies: the
// tests here and the lighting's (place_light_tests.rs) hold the CPU's rules to them.

/// `nvf_in_opening`: whether `q`, a point of P less `O0`, lies in the rectangle centred
/// `centre` along `across`, `half_width` to either side, from the margin below the sill to
/// the opening's top.
#[cfg(test)]
fn in_opening(rows: &[Vec4; 5], q: Vec3, centre: f32, half_width: f32) -> bool {
    let across = rows[2].truncate();
    let u = q.dot(rows[1].truncate().cross(across));
    (q.dot(across) - centre).abs() <= half_width && (-rows[2].w..=rows[1].w).contains(&u)
}

/// `nvf_through` (rule 3): `p` lies on the side of P away from E's and the segment from
/// `eye` to `p` meets P inside `O`. A point on P, or seen from an eye not on E's side, is not
/// through.
#[cfg(test)]
pub fn through(rows: &[Vec4; 5], eye: Vec3, p: Vec3) -> bool {
    let side = if rows[3].w > 0.5 { -1.0 } else { 1.0 };
    let (o, n) = (rows[0].truncate(), rows[1].truncate());
    let d_p = (p - o).dot(n) * side;
    let d_eye = (eye - o).dot(n) * side;
    if d_p >= 0.0 || d_eye < 0.0 {
        return false;
    }
    let hit = eye + (p - eye) * (d_eye / (d_eye - d_p));
    in_opening(rows, hit - o, 0.0, rows[0].w)
}

/// `nvf_drawn` (rule 3): whether a view with mask `rows` and its eye at `eye` draws a
/// fragment of place `code` at `p`. Drawn when the mask is off or the code is 0; while
/// warming, when it is E's code; while shown, when it is E's and not through, or X's and
/// through.
#[cfg(test)]
pub fn drawn(rows: &[Vec4; 5], eye: Vec3, p: Vec3, code: u32) -> bool {
    let state = rows[3];
    if state.z < 0.5 || code == 0 {
        return true;
    }
    let e_staged = state.w > 0.5;
    let e_code = (if e_staged { state.y } else { state.x }) as u32;
    if state.z < 1.5 {
        return code == e_code;
    }
    let x_code = (if e_staged { state.x } else { state.y }) as u32;
    if through(rows, eye, p) {
        code == x_code
    } else {
        code == e_code
    }
}

/// `nvf_lit_through` (rule 4): how much of a light of place `light_code` reaches a fragment
/// of place `frag_code` at `frag_pos`, 1 or 0; code 0 counts as the current place's. A light
/// lights its own place's fragments (1, as everything while the mask is off). It lights the
/// other place's only when it is on its own place's side of P (current: in front; staged:
/// behind), the fragment is on the other side, and the segment from the light to the
/// fragment meets P inside the lit gap. `light_pos_or_dir` is a point light's position, or
/// with `directional` a directional light's direction towards the light: then the ray from
/// the fragment towards it, and only the lights of row 4's z code cross.
#[cfg(test)]
pub fn lit_through(rows: &[Vec4; 5], light_code: u32, light_pos_or_dir: Vec3, directional: bool, frag_pos: Vec3, frag_code: u32) -> f32 {
    if rows[3].z < 0.5 {
        return 1.0;
    }
    let current = rows[3].x as u32;
    let light = if light_code == 0 { current } else { light_code };
    let frag = if frag_code == 0 { current } else { frag_code };
    if light == frag {
        return 1.0;
    }
    let in_front = light == current;
    if rows[4].y <= 0.0 || (!in_front && light != rows[3].y as u32) || (directional && light != rows[4].z as u32) {
        return 0.0;
    }
    // The light's own side: +1 in front, -1 behind.
    let side = if in_front { 1.0 } else { -1.0 };
    let (o, n) = (rows[0].truncate(), rows[1].truncate());
    let d_frag = (frag_pos - o).dot(n) * side;
    if d_frag >= 0.0 {
        return 0.0;
    }
    let hit = if directional {
        let d_dir = light_pos_or_dir.dot(n) * side;
        if d_dir <= 0.0 {
            return 0.0;
        }
        frag_pos - light_pos_or_dir * (d_frag / d_dir)
    } else {
        let d_light = (light_pos_or_dir - o).dot(n) * side;
        if d_light < 0.0 {
            return 0.0;
        }
        light_pos_or_dir + (frag_pos - light_pos_or_dir) * (d_light / (d_light - d_frag))
    };
    if in_opening(rows, hit - o, rows[4].x, rows[4].y) {
        1.0
    } else {
        0.0
    }
}

/// `nvf_is_staged`: whether a fragment of place `code` takes the staged place's ambient light
/// and fog: the mask is on and the code is the staged place's (not 0, not the current's).
#[cfg(test)]
pub fn is_staged(rows: &[Vec4; 5], code: u32) -> bool {
    let state = rows[3];
    state.z > 0.5 && code != 0 && code == state.y as u32 && code != state.x as u32
}

/// An axis-aligned box in draw space; empty while `min` lies beyond `max`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub const EMPTY: Bounds = Bounds { min: Vec3::INFINITY, max: Vec3::NEG_INFINITY };

    /// The box round `aabb` (model space) placed by `world`.
    fn of(aabb: &Aabb, world: &GlobalTransform) -> Bounds {
        let a = world.affine();
        let c = Vec3::from(a.transform_point3a(aabb.center));
        let (m, h) = (a.matrix3, aabb.half_extents);
        let e = Vec3::from(m.x_axis.abs() * h.x + m.y_axis.abs() * h.y + m.z_axis.abs() * h.z);
        Bounds { min: c - e, max: c + e }
    }

    fn grow(&mut self, b: Bounds) {
        self.min = self.min.min(b.min);
        self.max = self.max.max(b.max);
    }

    fn holds(&self, p: Vec3) -> bool {
        p.cmpge(self.min).all() && p.cmple(self.max).all()
    }
}

/// Whether box `b` crosses P inside `o` (rule 10): it reaches both sides of P, and its
/// extent along P overlaps the opening.
fn straddles(o: &Opening, b: &Bounds) -> bool {
    if b.min.cmpgt(b.max).any() {
        return false;
    }
    let (c, e) = ((b.min + b.max) * 0.5 - o.origin, (b.max - b.min) * 0.5);
    let span = |axis: Vec3| (c.dot(axis), axis.abs().dot(e));
    let ((d, dr), (a, ar), (u, ur)) = (span(o.n), span(o.across), span(o.up()));
    d - dr < 0.0 && d + dr > 0.0 && a - ar <= o.half_width && a + ar >= -o.half_width && u - ur <= o.height && u + ur >= -o.below
}

/// The half-spaces every point of X a view sees through the doorway lies in (rule 8): beyond
/// P, and within the pyramid from the eye through `O`'s edges (its sides only while the eye
/// stands clear of P). Each plane is `dot(xyz, p) - w`, positive inside.
struct Cone {
    planes: [Vec4; 5],
    len: usize,
}

impl Cone {
    /// The cone of a view with mask `rows` and its eye at `eye`; `None` while the eye stands
    /// on X's side of P, from where nothing of X is through.
    fn of(rows: &[Vec4; 5], eye: Vec3) -> Option<Cone> {
        let side = if rows[3].w > 0.5 { -1.0 } else { 1.0 };
        // `n` towards E's side.
        let (o, n) = (rows[0].truncate(), rows[1].truncate() * side);
        let d_eye = (eye - o).dot(n);
        if d_eye < -CULL_SLACK {
            return None;
        }
        let mut planes = [(-n).extend((-n).dot(o)), Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, Vec4::ZERO];
        let mut len = 1;
        if d_eye > CULL_SLACK {
            let across = rows[2].truncate();
            let up = rows[1].truncate().cross(across);
            let (w, h, below) = (across * rows[0].w, up * rows[1].w, up * rows[2].w);
            let corners = [o - w - below, o + w - below, o + w + h, o - w + h];
            let centre = o + (h - below) * 0.5;
            for (i, &c) in corners.iter().enumerate() {
                let m = (c - eye).cross(corners[(i + 1) % 4] - eye).normalize_or_zero();
                let m = if m.dot(centre - eye) < 0.0 { -m } else { m };
                if m != Vec3::ZERO {
                    planes[len] = m.extend(m.dot(eye));
                    len += 1;
                }
            }
        }
        Some(Cone { planes, len })
    }

    /// Whether the box `aabb` placed by `world` lies wholly outside one of the cone's planes,
    /// by more than [`CULL_SLACK`].
    fn misses(&self, aabb: &Aabb, world: &Affine3A) -> bool {
        let c = world.transform_point3a(aabb.center);
        let (m, h) = (world.matrix3, aabb.half_extents);
        self.planes[..self.len].iter().any(|p| {
            let n = Vec3A::from(p.truncate());
            n.dot(c) - p.w + n.dot(m.x_axis).abs() * h.x + n.dot(m.y_axis).abs() * h.y + n.dot(m.z_axis).abs() * h.z < -CULL_SLACK
        })
    }
}

/// The placed view this frame, shared by every place-aware view: its phase and the rows all
/// of them hold ([`PlacedView::mask`]). Written in `PostUpdate` before the layers follow it
/// (`place_layers::follow`); systems of `Update` read the last frame's, and decide by
/// [`shows`] and [`warms`] for this one. Off with the row off or nothing ready staged.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct PlacedView {
    /// The seamless-doors row is on: the place-aware views carry their mask.
    pub row: bool,
    pub phase: MaskPhase,
    /// The staged ready Walk pair: door A (here) and door B (there).
    pub pair: Option<(u32, u32)>,
    /// The staged place.
    pub dest: Option<Location>,
    pub opening: Opening,
    /// The current and the staged place's codes.
    pub current: u32,
    pub staged: u32,
    pub gap: LitGap,
    /// Row 4 z: the code whose directional lights cross the doorway ([`Mask::sun`]).
    pub sun: u32,
    /// Whether the current and the staged place are interiors (the bounds of [`PlaceEye`]).
    pub current_interior: bool,
    pub staged_interior: bool,
}

impl PlacedView {
    /// Whether the place-aware views hold the staged slot's layers now: while warming or shown
    /// (rule 8; with the doors shut nothing staged is drawn or clustered).
    pub fn holds_staged(&self) -> bool {
        self.phase != MaskPhase::Off
    }

    /// The mask of a view whose eye is in the staged place when `e_staged`.
    pub fn mask(&self, e_staged: bool) -> Mask {
        Mask { opening: self.opening, current: self.current, staged: self.staged, phase: self.phase, e_staged, gap: self.gap, sun: self.sun }
    }
}

/// On each place-aware view (the main camera, the scope's lens): E, the place its eye is in
/// (rule 3), and what follows it from frame to frame.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct PlaceEye {
    /// E is the staged place, else the current place.
    pub staged: bool,
    /// The eye (draw space) when last followed while the pair showed; `None` otherwise.
    at: Option<Vec3>,
    /// The pair it was followed for (its two doors, the lower first: a crossing keeps it).
    pair: Option<(u32, u32)>,
    /// The crossings counted then (nvf-play `SwapCount`).
    swaps: u32,
}

/// A door pair, the lower door first: the same after a crossing turned it round.
fn unordered((a, b): (u32, u32)) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// E after a jump or when the doorway starts to show (rule 3): the staged place when the eye
/// is behind P, within the staged place's bounds and not within the current interior's.
/// `bounds(staged)` gives the staged (`true`) or the current place's: an interior's content
/// box, `None` for an exterior (unbounded when staged, no box to be in when current); they
/// are asked for only for an eye behind P.
fn eye_by_bounds(o: &Opening, eye: Vec3, mut bounds: impl FnMut(bool) -> Option<Bounds>) -> bool {
    (eye - o.origin).dot(o.n) < 0.0 && bounds(true).is_none_or(|b| b.holds(eye)) && !bounds(false).is_some_and(|b| b.holds(eye))
}

/// E this frame (rule 3), with why it changed (the log). `was`: E (staged) and the eye last
/// frame, if the view was followed while shown; else (the doorway just shows, a new view,
/// another pair) E is judged by the bounds (`by_bounds`, [`eye_by_bounds`]). A crossing
/// (`crossed`) turns the pair round: E is the same place in the other role. An eye that
/// jumped ([`JUMP`]) is judged by the bounds; else E changes only when the eye's way left E's
/// side of P inside `O` (the eye on P counts as on E's side).
fn step_eye(o: &Opening, was: Option<(bool, Vec3)>, eye: Vec3, crossed: bool, by_bounds: impl FnOnce() -> bool) -> (bool, Option<&'static str>) {
    let Some((staged, last)) = was else {
        let staged = by_bounds();
        return (staged, staged.then_some("the doorway shows it"));
    };
    if crossed {
        return (!staged, None);
    }
    if last.distance(eye) > JUMP {
        let now = by_bounds();
        return (now, (now != staged).then_some("the camera jumped"));
    }
    let side = if staged { -1.0 } else { 1.0 };
    let (d0, d1) = ((last - o.origin).dot(o.n) * side, (eye - o.origin).dot(o.n) * side);
    if d0 >= 0.0 && d1 < 0.0 && o.holds(last + (eye - last) * (d0 / (d0 - d1))) {
        return (!staged, Some("through the doorway"));
    }
    (staged, None)
}

/// The bounds (draw space) of what `root` draws: its shown meshes' boxes.
fn content_bounds(root: Entity, children: &Query<&Children>, parts: &Query<(&Aabb, &GlobalTransform, &InheritedVisibility)>, stack: &mut Vec<Entity>) -> Bounds {
    let mut bounds = Bounds::EMPTY;
    stack.clear();
    stack.push(root);
    while let Some(e) = stack.pop() {
        if let Ok((aabb, at, shown)) = parts.get(e) {
            if shown.get() {
                bounds.grow(Bounds::of(aabb, at));
            }
        }
        if let Ok(c) = children.get(e) {
            stack.extend(c.iter());
        }
    }
    bounds
}

/// The warming of the views' pipelines for a staged pair.
struct Warm {
    pair: (u32, u32),
    /// When it began (real seconds), and the pipelines asked for in all by then.
    began: Option<(f32, u32)>,
    /// Frames counted warming (not while the main menu holds the view).
    frames: u32,
    done: bool,
}

/// The row, the staged place, the doors' clocks and the place slots.
type Doorway<'w> = (Option<Res<'w, SeamlessSettings>>, Option<Res<'w, Staged>>, Option<Res<'w, Doors>>, Res<'w, PlaceSlots>);
/// The main menu (which holds the view), the real clock and the render world's pipeline counts.
type WarmClock<'w> = (Option<Res<'w, MainMenu>>, Res<'w, Time<Real>>, Option<Res<'w, PipelineGate>>);

/// The placed view of this frame ([`PlacedView`]): phase, opening, codes, lit gap; warming
/// once per staged pair (a crossing turns it round and keeps it).
fn update(mut view: ResMut<PlacedView>, (settings, staged, doors, slots): Doorway, (menu, time, gate): WarmClock, mut warm: Local<Option<Warm>>) {
    let row = settings.is_some_and(|s| s.on);
    let mut next = PlacedView { row, current: code(slots.current), ..default() };
    match staged.as_deref().and_then(|s| s.0.as_ref()).filter(|s| row && warms(s)).zip(slots.staged) {
        Some((s, slot)) => {
            let (door, partner) = (s.link.door, s.link.partner);
            let pair = unordered((door, partner));
            if warm.as_ref().is_some_and(|w| w.pair != pair) {
                *warm = None;
            }
            let w = warm.get_or_insert_with(|| {
                info!("seamless: placed view warming for door 0x{door:08X}");
                Warm { pair, began: None, frames: 0, done: false }
            });
            if !w.done && !holds_view(menu.as_deref()) {
                let now = time.elapsed_secs();
                let asked = gate.as_deref().map_or(0, PipelineGate::asked);
                let (began, asked_then) = *w.began.get_or_insert((now, asked));
                w.frames += 1;
                if w.frames >= WARM_MIN_FRAMES && (gate.as_deref().map_or(0, PipelineGate::busy) == 0 || now - began >= WARM_CAP_SECS) {
                    w.done = true;
                    info!("seamless: placed view warmed for door 0x{door:08X} in {} frames ({} pipelines asked meanwhile)", w.frames, asked.saturating_sub(asked_then));
                }
            }
            let phase = if shows(s, doors.as_deref()) {
                MaskPhase::Shown
            } else if w.done {
                MaskPhase::Off
            } else {
                MaskPhase::Warming
            };
            let opening = Opening::of(&s.link.near);
            // Both leaves hinge on one end of `O`: door B's, mirrored through the pair
            // (nvf-play `pair::choose_swing`), has its `+u` end on A's `-u` end.
            let hinge = s.swing.near.map(|l| l.hinge).or_else(|| s.swing.far.map(|l| -l.hinge)).unwrap_or(1.0);
            let open = doors.as_deref().map_or(0.0, |d| pair_openness(d, door, partner));
            let outdoors = matches!(s.link.kind, LinkKind::ExteriorInterior | LinkKind::InteriorExterior);
            next = PlacedView {
                phase,
                pair: Some((door, partner)),
                dest: Some(s.link.dest),
                opening,
                staged: code(slot),
                gap: lit_gap(&opening, hinge, open),
                sun: if outdoors { code(Slot::A) } else { 0 },
                current_interior: s.link.kind != LinkKind::ExteriorInterior,
                staged_interior: s.link.dest.interior.is_some(),
                ..next
            };
        }
        None => *warm = None,
    }
    match (view.phase == MaskPhase::Shown, next.phase == MaskPhase::Shown, next.pair, next.dest) {
        (false, true, Some((door, _)), Some(dest)) => info!("seamless: placed view shows door 0x{door:08X} ({dest:?})"),
        (true, false, ..) => info!("seamless: placed view off"),
        _ => {}
    }
    view.set_if_neq(next);
}

/// The place-aware views: their eye, E, their mask, and whether it is the main camera (whose
/// E is logged).
type Views<'a> = (Entity, &'a GlobalTransform, &'a mut PlaceEye, Option<&'a mut NvfPlaceMask>, Has<FlyCam>);
/// The two world roots and what is drawn below them, for the places' bounds.
type Content<'w, 's> = (
    Query<'w, 's, Entity, With<WorldRoot>>,
    Query<'w, 's, Entity, With<StagedRoot>>,
    Query<'w, 's, &'static Children>,
    Query<'w, 's, (&'static Aabb, &'static GlobalTransform, &'static InheritedVisibility)>,
);

/// Each place-aware view's E and mask (`NvfPlaceMask`, which bevy_render extracts onto its
/// view): there while the row is on, so the view's pipelines keep the mask's key; gone with
/// the row off. After the transforms are propagated: the eye where it is drawn from.
fn eyes(
    mut commands: Commands,
    view: Res<PlacedView>,
    (swaps, location): (Option<Res<SwapCount>>, Option<Res<Location>>),
    (current_root, staged_root, children, parts): Content,
    mut views: Query<Views>,
    mut stack: Local<Vec<Entity>>,
) {
    let swaps = swaps.map_or(0, |s| s.0);
    for (e, at, mut eye, mask, main) in &mut views {
        if !view.row {
            if mask.is_some() {
                commands.entity(e).remove::<NvfPlaceMask>();
            }
            eye.set_if_neq(PlaceEye { swaps, ..default() });
            continue;
        }
        let pos = at.translation();
        let was = *eye;
        let mut next = PlaceEye { swaps, ..default() };
        let why = if view.phase == MaskPhase::Shown {
            let pair = view.pair.map(unordered);
            let followed = was.at.filter(|_| was.pair == pair).map(|p| (was.staged, p));
            let by_bounds = || {
                eye_by_bounds(&view.opening, pos, |staged| {
                    let (root, interior) = if staged { (staged_root.single().ok(), view.staged_interior) } else { (current_root.single().ok(), view.current_interior) };
                    interior.then(|| root.map_or(Bounds::EMPTY, |r| content_bounds(r, &children, &parts, &mut stack)))
                })
            };
            let (staged, why) = step_eye(&view.opening, followed, pos, swaps != was.swaps, by_bounds);
            next = PlaceEye { staged, at: Some(pos), pair, swaps };
            why
        } else {
            (was.staged && was.at.is_some()).then_some("the doorway no longer shows")
        };
        if let (true, Some(why)) = (main, why) {
            if let Some(place) = if next.staged { view.dest } else { location.as_deref().copied() } {
                info!("seamless: eye in {place:?} ({why})");
            }
        }
        let rows = view.mask(next.staged).rows();
        match mask {
            Some(mut m) => {
                if m.rows != rows {
                    m.rows = rows;
                }
            }
            None => {
                commands.entity(e).insert(NvfPlaceMask { rows });
            }
        }
        eye.set_if_neq(next);
    }
}

/// On the holder of something drawn that may stand across the doorway as one (a shot's
/// visual in flight): while the box of the meshes below it crosses P inside `O` they hold
/// `NO_MASK_LAYER` (rule 10). Actors' bodies need none: their drawn parts are known
/// (nvf-play `hitvol::ActorBoundsCandidate`).
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Straddler;

/// The meshes [`straddlers`] gave `NO_MASK_LAYER`.
#[derive(Resource, Default)]
struct Straddling(EntityHashSet);

/// The actors' drawn parts (nvf-play `hitvol`'s), never a draw-only copy.
type ActorParts<'w, 's> = Query<'w, 's, (Entity, &'static RefVisual, &'static Aabb, &'static GlobalTransform, &'static InheritedVisibility), (With<ActorBoundsCandidate>, Without<DrawOnly>)>;
/// The meshes below a [`Straddler`]: the holders, the hierarchy and the shapes' boxes.
type ShotParts<'w, 's> = (
    Query<'w, 's, Entity, With<Straddler>>,
    Query<'w, 's, &'static Children>,
    Query<'w, 's, (&'static Aabb, &'static GlobalTransform, &'static InheritedVisibility), With<Mesh3d>>,
);
/// What [`straddlers`] keeps between frames: the actors' boxes by reference, the meshes
/// straddling now, and a walk's stack and group.
type StraddleScratch<'s> = (Local<'s, HashMap<u32, Bounds>>, Local<'s, EntityHashSet>, Local<'s, Vec<Entity>>, Local<'s, Vec<Entity>>);

/// Rule 10: while the pair shows, the meshes of an actor's body (the box of all its shown
/// parts) or of a [`Straddler`] that crosses P inside `O` hold `NO_MASK_LAYER` besides their
/// own layers, so each view draws them whole and lights them as the current place; their
/// place layers still decide their shadows. It goes once they no longer straddle, or the
/// doorway no longer shows; with it the component, when only the world's layer 0 is left (none
/// of their own, as `place_layers::tag` leaves slot A's). What has no place code to lose is
/// left alone (the player's body and arms).
fn straddlers(
    mut commands: Commands,
    (view, codes): (Res<PlacedView>, Res<NvfPlaceLayers>),
    mut marked: ResMut<Straddling>,
    actors: ActorParts,
    (holders, children, shapes): ShotParts,
    mut layers: Query<Option<&mut RenderLayers>, With<Mesh3d>>,
    (mut bodies, mut now, mut stack, mut group): StraddleScratch,
) {
    now.clear();
    if view.phase == MaskPhase::Shown {
        let o = &view.opening;
        bodies.clear();
        for (_, r, aabb, at, shown) in &actors {
            if shown.get() {
                bodies.entry(r.0).or_insert(Bounds::EMPTY).grow(Bounds::of(aabb, at));
            }
        }
        now.extend(actors.iter().filter(|(_, r, ..)| bodies.get(&r.0).is_some_and(|b| straddles(o, b))).map(|(e, ..)| e));
        for holder in &holders {
            group.clear();
            let mut b = Bounds::EMPTY;
            stack.push(holder);
            while let Some(e) = stack.pop() {
                if let Ok((aabb, at, shown)) = shapes.get(e) {
                    if shown.get() {
                        b.grow(Bounds::of(aabb, at));
                        group.push(e);
                    }
                }
                if let Ok(c) = children.get(e) {
                    stack.extend(c.iter());
                }
            }
            if straddles(o, &b) {
                now.extend(group.iter().copied());
            }
        }
    }
    let no_mask = RenderLayers::layer(NO_MASK_LAYER);
    marked.0.retain(|&e| {
        if now.contains(&e) {
            return true;
        }
        if let Ok(Some(mut l)) = layers.get_mut(e) {
            if l.intersects(&no_mask) {
                let rest = l.clone().without(NO_MASK_LAYER);
                if rest == RenderLayers::default() {
                    commands.entity(e).try_remove::<RenderLayers>();
                } else {
                    *l = rest;
                }
            }
        }
        false
    });
    for &e in now.iter() {
        if marked.0.contains(&e) {
            continue;
        }
        let Ok(l) = layers.get_mut(e) else { continue };
        if codes.code(l.as_deref()) == 0 {
            continue;
        }
        match l {
            Some(mut l) => {
                let with = l.clone().with(NO_MASK_LAYER);
                *l = with;
            }
            None => {
                commands.entity(e).insert(RenderLayers::default().with(NO_MASK_LAYER));
            }
        }
        marked.0.insert(e);
    }
}

/// A view's eye, mask and visible lists.
type CulledViews<'a> = (&'a GlobalTransform, &'a NvfPlaceMask, &'a mut VisibleEntities);

/// Rule 8: while the pair shows, each place-aware view's visible meshes of X (the place its
/// eye is not in) whose box lies wholly outside the doorway's frustum leave its visible list,
/// after `CheckVisibility` made it: a staged exterior seen from inside costs what the doorway
/// shows. Never `ViewVisibility`, so shadow views keep their casters; never what has no box
/// or is drawn unculled (`NoFrustumCulling`: the staged interior's backdrop at the eye).
fn cull(
    (view, codes): (Res<PlacedView>, Res<NvfPlaceLayers>),
    mut views: Query<CulledViews, With<PlaceEye>>,
    shapes: Query<(Option<&RenderLayers>, &Aabb, &GlobalTransform), Without<NoFrustumCulling>>,
) {
    if view.phase != MaskPhase::Shown {
        return;
    }
    for (at, mask, mut visible) in &mut views {
        let rows = &mask.rows;
        let x = (if rows[3].w > 0.5 { rows[3].x } else { rows[3].y }) as u32;
        let cone = Cone::of(rows, at.translation());
        visible.get_mut(TypeId::of::<Mesh3d>()).retain(|&e| {
            let Ok((layers, aabb, world)) = shapes.get(e) else { return true };
            codes.code(layers) != x || cone.as_ref().is_some_and(|c| !c.misses(aabb, &world.affine()))
        });
    }
}

/// The placed view (`--play` only: the staged place is nvf-play's).
pub struct PlacesPlugin;

impl Plugin for PlacesPlugin {
    fn build(&self, app: &mut App) {
        // In both worlds before anything is extracted: a mesh keeps the code it was extracted
        // with until it is extracted again.
        let codes = place_layers::place_codes();
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(codes.clone());
        }
        app.insert_resource(codes)
            .init_resource::<PlacedView>()
            .init_resource::<Straddling>()
            // The main camera is a place-aware view; the scope's lens is given its own
            // (scope_view.rs).
            .register_required_components::<FlyCam, PlaceEye>()
            .add_systems(
                PostUpdate,
                (
                    update.before(place_layers::follow),
                    (eyes, straddlers.after(place_layers::tag).after(VisibilitySystems::CalculateBounds))
                        .after(update)
                        .after(TransformSystems::Propagate)
                        .before(VisibilitySystems::CheckVisibility),
                    cull.after(VisibilitySystems::CheckVisibility),
                ),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvf_play::doors::DoorTiming;
    use std::f32::consts::FRAC_PI_4;

    /// Door A at the game origin, its front (the street, the current place) towards game +y:
    /// 90 wide, 210 high.
    fn opening() -> Opening {
        Opening::of(&DoorFrame { origin: [0.0, 0.0, 0.0], n: [0.0, 1.0], half_width: 45.0, height: 210.0 })
    }

    /// The draw-space point `across` along the opening's width, `up` above its sill and
    /// `ahead` in front of P (behind it when negative).
    fn at(across: f32, up: f32, ahead: f32) -> Vec3 {
        let o = opening();
        o.origin + o.across * across + o.up() * up + o.n * ahead
    }

    /// The box from frame coordinates (across, up, ahead) `a` to `b`.
    fn bounds(a: [f32; 3], b: [f32; 3]) -> Bounds {
        let (p, q) = (at(a[0], a[1], a[2]), at(b[0], b[1], b[2]));
        Bounds { min: p.min(q), max: p.max(q) }
    }

    const STREET: u32 = 1;
    const ROOM: u32 = 2;

    /// The street current, the room staged behind the doorway, shown.
    fn rows(e_staged: bool) -> [Vec4; 5] {
        Mask { opening: opening(), current: STREET, staged: ROOM, phase: MaskPhase::Shown, e_staged, gap: LitGap::NONE, sun: STREET }.rows()
    }

    /// Points round the doorway, either side of P.
    fn round_the_doorway() -> impl Iterator<Item = Vec3> {
        [-300.0, -46.0, -20.0, 0.0, 30.0, 300.0].into_iter().flat_map(|a| {
            [-50.0, 0.5, 150.0, 211.0, 250.0].into_iter().flat_map(move |u| [-400.0, -40.0, -1.0, 1.0, 40.0, 400.0].into_iter().map(move |d| at(a, u, d)))
        })
    }

    fn no_jump() -> bool {
        panic!("judged by the bounds, not followed")
    }

    /// The axes as the amendments fix them: `across` points right seen from the front, up is
    /// Bevy's +y, the current place in front.
    #[test]
    fn the_opening_lies_on_door_a_s_frame() {
        let o = opening();
        assert!(o.n.abs_diff_eq(Vec3::NEG_Z, 1e-6) && o.up().abs_diff_eq(Vec3::Y, 1e-6));
        assert!(o.across.abs_diff_eq(o.up().cross(o.n).normalize(), 1e-6), "across = normalize(cross(up, n))");
        // Seen from the front, facing -n with +y up, right is (-n) × up: the frame's `u`.
        let facing = -o.n;
        assert!(o.across.abs_diff_eq(facing.cross(Vec3::Y), 1e-6), "right seen from the front");
        assert_eq!((o.half_width, o.height, o.below), (45.0 + OPENING_MARGIN, 210.0 + OPENING_MARGIN, OPENING_MARGIN));
    }

    /// Straight on, at a slant and grazing: the room only where the eye sees it through the
    /// doorway; door A's leaf and frame behind P cut there; the street's shell drawn round it.
    #[test]
    fn the_room_shows_only_through_the_doorway_straight_slanted_or_grazing() {
        let r = rows(false);
        let eye = at(0.0, 150.0, 300.0);
        let inside = at(0.0, 100.0, -200.0);
        assert!(drawn(&r, eye, inside, ROOM) && !drawn(&r, eye, inside, STREET), "through the doorway");
        let behind_wall = at(300.0, 100.0, -200.0);
        assert!(drawn(&r, eye, behind_wall, STREET) && !drawn(&r, eye, behind_wall, ROOM), "behind the wall beside it");
        let porch = at(100.0, 0.0, 100.0);
        assert!(drawn(&r, eye, porch, STREET) && !drawn(&r, eye, porch, ROOM), "in front of P");
        assert!(drawn(&r, eye, inside, 0) && drawn(&r, eye, behind_wall, 0), "no place: always");
        // 400 to the left: the room along the slant (its ray meets P at the doorway's middle),
        // not what lies straight behind the doorway.
        let eye = at(-400.0, 150.0, 300.0);
        let along = at(200.0, 120.0, -150.0);
        let straight_behind = at(0.0, 120.0, -150.0);
        assert!(drawn(&r, eye, along, ROOM) && !drawn(&r, eye, straight_behind, ROOM) && drawn(&r, eye, straight_behind, STREET));
        // 5 in front of P and 1000 aside: only the sliver the doorway shows.
        let eye = at(-1000.0, 150.0, 5.0);
        let sliver = at(1000.0, 150.0, -5.0);
        let near_wall = at(40.0, 150.0, -1.0);
        assert!(drawn(&r, eye, sliver, ROOM) && !drawn(&r, eye, near_wall, ROOM) && drawn(&r, eye, near_wall, STREET));
        // Warming draws E's place alone; off, everything.
        let warming = Mask { phase: MaskPhase::Warming, ..Mask { opening: opening(), current: STREET, staged: ROOM, ..default() } }.rows();
        assert!(!drawn(&warming, at(0.0, 150.0, 300.0), inside, ROOM) && drawn(&warming, at(0.0, 150.0, 300.0), inside, STREET));
        let off = Mask { opening: opening(), current: STREET, staged: ROOM, ..default() }.rows();
        assert!(drawn(&off, eye, inside, ROOM) && drawn(&off, eye, inside, STREET));
        // The room's fragments take the staged place's ambient light and fog; the street's and
        // the unplaced the view's, and every fragment the view's with the mask off.
        assert!(is_staged(&r, ROOM) && !is_staged(&r, STREET) && !is_staged(&r, 0) && !is_staged(&off, ROOM));
    }

    /// An eye on P inside the doorway sees the same whichever place it is said to be in, and
    /// a hair either side of P, in the place on that side, sees what it sees on P: the picture
    /// does not change as the eye passes through.
    #[test]
    fn an_eye_on_the_doorway_s_plane_sees_the_same_from_either_side() {
        let on = at(10.0, 150.0, 0.0);
        let (front, back) = (at(10.0, 150.0, 1e-3), at(10.0, 150.0, -1e-3));
        for p in round_the_doorway() {
            for code in [0, STREET, ROOM] {
                let seen = drawn(&rows(false), on, p, code);
                assert_eq!(seen, drawn(&rows(true), on, p, code), "on P, {p} of {code}");
                assert_eq!(seen, drawn(&rows(false), front, p, code), "just in front, {p} of {code}");
                assert_eq!(seen, drawn(&rows(true), back, p, code), "just behind, {p} of {code}");
            }
        }
    }

    /// A third-person eye still outside after the player walked in: the crossing relabels it
    /// (the street, staged now) and nothing on screen changes; it sees the street round it and
    /// the room through the doorway only.
    #[test]
    fn a_crossing_changes_nothing_on_screen_for_an_eye_left_outside() {
        let a = opening();
        // After the crossing the room is current: door B's opening lies on A's, its front (the
        // room) behind A's plane.
        let b = Opening { n: -a.n, across: -a.across, ..a };
        let eye = at(30.0, 180.0, 250.0);
        let (staged, why) = step_eye(&b, Some((false, eye)), eye, true, no_jump);
        assert!(staged && why.is_none(), "the same place, in the other role");
        let before = rows(false);
        let after = Mask { opening: b, current: ROOM, staged: STREET, phase: MaskPhase::Shown, e_staged: staged, gap: LitGap::NONE, sun: STREET }.rows();
        for p in round_the_doorway() {
            for code in [STREET, ROOM] {
                assert_eq!(drawn(&before, eye, p, code), drawn(&after, eye, p, code), "{p} of {code}");
            }
        }
        assert!(drawn(&after, eye, at(200.0, 0.0, 100.0), STREET), "the street round it");
        assert!(drawn(&after, eye, at(0.0, 100.0, -200.0), ROOM), "the room through the doorway");
        assert!(!drawn(&after, eye, at(400.0, 100.0, -200.0), ROOM), "not behind the wall");
    }

    /// A kill camera jumps into the room, or behind the building: E by the places' bounds.
    #[test]
    fn a_jumped_camera_is_in_the_room_only_within_its_bounds_behind_the_doorway() {
        let o = opening();
        // The street current, the room staged behind the doorway.
        let room = bounds([-200.0, -10.0, -500.0], [200.0, 300.0, -5.0]);
        let judge = |eye: Vec3| eye_by_bounds(&o, eye, |staged| staged.then_some(room));
        assert!(judge(at(0.0, 150.0, -200.0)), "into the room");
        assert!(!judge(at(0.0, 150.0, -800.0)), "behind the building, beyond the room");
        assert!(!judge(at(500.0, 150.0, 300.0)), "out in the street");
        // From inside a house, the street staged: behind P is the street unless it lies within
        // the house (its walls poke past the door's plane).
        let house = bounds([-300.0, -10.0, -40.0], [300.0, 300.0, 600.0]);
        let judge = |eye: Vec3| eye_by_bounds(&o, eye, |staged| (!staged).then_some(house));
        assert!(judge(at(0.0, 150.0, -300.0)), "out in the street");
        assert!(!judge(at(250.0, 150.0, -20.0)), "within the house's walls");
        assert!(!judge(at(0.0, 150.0, 200.0)), "in the house");
        // The bounds are asked for only behind P.
        assert!(!eye_by_bounds(&o, at(0.0, 150.0, 10.0), |_| panic!("asked for an eye in front")));
        // A jump is judged by the bounds; the eye followed through a wall is not.
        let room_eye = |eye: Vec3| eye_by_bounds(&o, eye, |staged| staged.then_some(room));
        let (from, to) = (at(0.0, 150.0, 300.0), at(0.0, 150.0, -200.0));
        assert_eq!(step_eye(&o, Some((false, from)), to, false, || room_eye(to)), (true, Some("the camera jumped")));
        let (from, to) = (at(0.0, 150.0, 300.0), at(0.0, 150.0, -800.0));
        assert_eq!(step_eye(&o, Some((false, from)), to, false, || room_eye(to)), (false, None));
    }

    /// The doorway's edge is grown by the margin at its sides, its sill and its top.
    #[test]
    fn the_doorway_is_grown_by_its_margin() {
        let r = rows(false);
        let eye = at(0.0, 100.0, 100.0);
        // The room's point 100 behind P whose ray from the eye meets P at (across, up).
        let seen = |a: f32, u: f32| drawn(&r, eye, at(a, u, 0.0) * 2.0 - eye, ROOM);
        assert!(seen(45.0 + 1.9, 100.0) && seen(-45.0 - 1.9, 100.0) && !seen(45.0 + 2.1, 100.0), "beside");
        assert!(seen(0.0, -1.9) && !seen(0.0, -2.1), "below the sill");
        assert!(seen(0.0, 211.9) && !seen(0.0, 212.1), "at the top");
    }

    /// E changes when the eye passes through the doorway, not through the wall; on P it stays;
    /// a crossing relabels it; when the doorway starts to show the bounds decide.
    #[test]
    fn the_eye_changes_place_only_through_the_doorway() {
        let o = opening();
        let through = Some("through the doorway");
        assert_eq!(step_eye(&o, Some((false, at(0.0, 150.0, 10.0))), at(0.0, 150.0, -10.0), false, no_jump), (true, through), "walked in");
        assert_eq!(step_eye(&o, Some((true, at(0.0, 150.0, -10.0))), at(0.0, 150.0, 10.0), false, no_jump), (false, through), "back out");
        assert_eq!(step_eye(&o, Some((false, at(300.0, 150.0, 10.0))), at(300.0, 150.0, -10.0), false, no_jump), (false, None), "through the wall");
        assert_eq!(step_eye(&o, Some((false, at(0.0, 150.0, 10.0))), at(0.0, 150.0, 0.0), false, no_jump), (false, None), "onto P");
        assert_eq!(step_eye(&o, Some((false, at(0.0, 150.0, 0.0))), at(0.0, 150.0, -3.0), false, no_jump), (true, through), "off P beyond it");
        assert_eq!(step_eye(&o, Some((true, at(0.0, 150.0, -10.0))), at(0.0, 150.0, 30.0), true, no_jump), (false, None), "relabelled");
        assert_eq!(step_eye(&o, None, at(0.0, 150.0, -50.0), false, || true), (true, Some("the doorway shows it")));
        assert_eq!(step_eye(&o, None, at(0.0, 150.0, 50.0), false, || false), (false, None));
    }

    /// The culling keeps every box with a point the mask draws for X, over boxes and eyes all
    /// round the doorway, and drops boxes too.
    #[test]
    fn culling_never_drops_a_mesh_the_mask_can_draw() {
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut rnd = move |lo: f32, hi: f32| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            lo + (hi - lo) * ((seed >> 40) as f32 / (1u64 << 24) as f32)
        };
        let (mut kept, mut dropped) = (0, 0);
        for _ in 0..3000 {
            let e_staged = rnd(0.0, 1.0) < 0.5;
            let r = rows(e_staged);
            let x = if e_staged { STREET } else { ROOM };
            let eye = at(rnd(-600.0, 600.0), rnd(-100.0, 400.0), rnd(-600.0, 600.0));
            let half = Vec3::new(rnd(1.0, 150.0), rnd(1.0, 150.0), rnd(1.0, 150.0));
            let turn = Quat::from_euler(EulerRot::YXZ, rnd(-3.0, 3.0), rnd(-1.5, 1.5), rnd(-3.0, 3.0));
            let world = Affine3A::from_scale_rotation_translation(Vec3::splat(rnd(0.5, 2.0)), turn, at(rnd(-800.0, 800.0), rnd(-200.0, 600.0), rnd(-800.0, 800.0)));
            let aabb = Aabb { center: Vec3A::ZERO, half_extents: half.into() };
            let misses = Cone::of(&r, eye).is_none_or(|c| c.misses(&aabb, &world));
            let step = |k: usize| k as f32 / 3.0 - 1.0;
            let seen = (0..343).any(|i| drawn(&r, eye, world.transform_point3(Vec3::new(step(i % 7), step(i / 7 % 7), step(i / 49)) * half), x));
            assert!(!(seen && misses), "dropped a box the mask draws: eye {eye}, {world:?}, {half}, E staged {e_staged}");
            if misses {
                dropped += 1;
            } else {
                kept += 1;
            }
        }
        assert!(dropped > 100 && kept > 100, "{dropped} dropped, {kept} kept");
    }

    /// The lit gap opens from the leaves' free edge as they turn, whole when they stand open
    /// and none when shut; the doors' poses are their drawn leaves'.
    #[test]
    fn the_lit_gap_opens_from_the_free_edge_as_the_leaves_turn() {
        let o = opening();
        assert_eq!(lit_gap(&o, 1.0, 0.0), LitGap::NONE, "shut");
        let whole = lit_gap(&o, 1.0, 1.0);
        assert!(whole.centre.abs() < 1e-4 && (whole.half_width - o.half_width).abs() < 1e-4, "standing open: all of O");
        let half = lit_gap(&o, 1.0, 0.5);
        let cos = FRAC_PI_4.cos();
        assert!((half.half_width - o.half_width * (1.0 - cos)).abs() < 1e-4);
        assert!((half.centre - half.half_width + o.half_width).abs() < 1e-4, "from the free edge, away from the hinge");
        assert_eq!(lit_gap(&o, -1.0, 0.5), LitGap { centre: -half.centre, half_width: half.half_width }, "hinged on the other end");
        let mut m = DoorMotion::new(false, 2.0, 1.0);
        assert_eq!(openness(&m), 0.0);
        m.set_open(true);
        m.update(LEAF_SWING_SECS * 0.5);
        assert!((openness(&m) - 0.5).abs() < 1e-6, "half its swing: half turned");
        m.update(LEAF_SWING_SECS * 0.25);
        assert!(openness(&m) > 0.8, "eased as the leaf is drawn: {}", openness(&m));
        m.update(2.0);
        assert_eq!(openness(&m), 1.0);
        let mut doors = Doors::default();
        doors.register(1, true, DoorTiming::leaf());
        doors.register(2, false, DoorTiming::leaf());
        assert_eq!((pair_openness(&doors, 1, 1), pair_openness(&doors, 1, 2), pair_openness(&doors, 1, 3)), (1.0, 0.0, 0.0), "the less open; no clock: shut");
    }

    /// A body walking through the doorway and a tracer through it are drawn whole while they
    /// straddle P inside the doorway, and given their own layers back after.
    #[test]
    fn a_body_or_a_shot_across_the_doorway_is_drawn_whole_while_it_straddles() {
        let mut world = World::new();
        world.insert_resource(PlacedView { row: true, phase: MaskPhase::Shown, opening: opening(), current: STREET, staged: ROOM, ..default() });
        world.insert_resource(place_layers::place_codes());
        world.init_resource::<Straddling>();
        let mut schedule = Schedule::default();
        schedule.add_systems(straddlers);
        let cube = Aabb::from_min_max(Vec3::splat(-10.0), Vec3::splat(10.0));
        let mut part = |reference: u32, centre: Vec3, layers: Option<RenderLayers>| {
            let mut e = world.spawn((Mesh3d::default(), RefVisual(reference), cube, GlobalTransform::from_translation(centre), InheritedVisibility::VISIBLE));
            if let Some(l) = layers {
                e.insert(l);
            }
            e.insert(ActorBoundsCandidate);
            e.id()
        };
        // A street actor walking in, a part either side of P; Easy Pete (in the room, slot B)
        // across it in the doorway; another across the wall beside it.
        let front = part(7, at(0.0, 100.0, 15.0), None);
        let back = part(7, at(0.0, 100.0, -15.0), None);
        let pete = part(9, at(10.0, 100.0, 0.0), Some(RenderLayers::layer(5)));
        let wall = part(8, at(300.0, 100.0, 0.0), None);
        let holder = world.spawn((Straddler, Transform::default())).id();
        let tracer = world.spawn((Mesh3d::default(), cube, GlobalTransform::from_translation(at(0.0, 120.0, 0.0)), InheritedVisibility::VISIBLE, ChildOf(holder))).id();
        schedule.run(&mut world);
        let of = |world: &World, e: Entity| world.get::<RenderLayers>(e).cloned();
        let whole = |l: &[usize]| Some(RenderLayers::from_layers(l));
        assert_eq!((of(&world, front), of(&world, back)), (whole(&[0, NO_MASK_LAYER]), whole(&[0, NO_MASK_LAYER])));
        assert_eq!(of(&world, pete), whole(&[5, NO_MASK_LAYER]));
        assert_eq!(of(&world, tracer), whole(&[0, NO_MASK_LAYER]));
        assert_eq!(of(&world, wall), None, "across the wall, not the doorway");
        assert_eq!(world.resource::<NvfPlaceLayers>().code(world.get::<RenderLayers>(pete)), 0);
        // In: the street actor's body wholly beyond P, its layers its own again (none).
        world.entity_mut(front).insert(GlobalTransform::from_translation(at(0.0, 100.0, -40.0)));
        world.entity_mut(back).insert(GlobalTransform::from_translation(at(0.0, 100.0, -60.0)));
        schedule.run(&mut world);
        assert_eq!((of(&world, front), of(&world, back)), (None, None));
        assert_eq!(of(&world, pete), whole(&[5, NO_MASK_LAYER]), "still across");
        // The doorway no longer shows: everything given back.
        world.resource_mut::<PlacedView>().phase = MaskPhase::Off;
        schedule.run(&mut world);
        assert_eq!((of(&world, pete), of(&world, tracer)), (Some(RenderLayers::layer(5)), None));
        assert!(world.resource::<Straddling>().0.is_empty());
    }
}
