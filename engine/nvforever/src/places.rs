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
//! - **The opening** `O` ([`Opening`]): in the plane P of door A's frame (the current place's
//!   door of the staged pair), whose front normal points into the current place; the staged
//!   place lies behind P. Each view takes the size of its E's door ([`PlacedView::mask`]): door
//!   A's frame while E is the current place, door B's (lined up on A's by the pair's map, with
//!   its own width and height) while E is the staged place, so the doorway a view draws is the
//!   hole in the walls round its eye; grown by [`OPENING_MARGIN`].
//! - **Phase** ([`PlacedView`], [`MaskPhase`]): with the seamless-doors row on, the main
//!   camera and the scope's lens ([`PlaceEye`]) carry the mask, so their pipelines keep its
//!   key while playing. A ready Walk pair ([`warms`]) warms them until the staged place's
//!   meshes in view have their pipelines made (the render world counts them, [`Watched`];
//!   before any of them asked for one, until no pipeline is still compiling,
//!   `pipeline_gate.rs`; at least [`WARM_MIN_FRAMES`], at most [`WARM_CAP_SECS`]): they hold
//!   the staged slot and draw only E's place, so every staged mesh in view gets its pipelines
//!   before the door opens. They show the staged place while the pair shows its far side
//!   ([`shows`]); else the mask is off and the views draw the current place alone. While
//!   warming or shown the views hold the staged slot's layers (`place_layers::follow`). A
//!   warming that ends on its cap with the staged place's pipelines still compiling is logged
//!   apart, and a door that shows its far side before they are made holds it behind its
//!   backdrop ([`PlacedView::hold`]) until they are, at most [`HOLD_CAP_SECS`]: the room
//!   appears whole, never half drawn.
//! - **E**, the place a view's eye is in ([`PlaceEye`], rule 3): the current place while
//!   nothing shows; while shown, judged every frame by where the eye stands, whatever way it
//!   came (a walked crossing that leaves the eye on the plane of the door arrived at, a
//!   third-person camera pulled in and swung round, a kill camera; [`eye_place`]): in the
//!   doorway ([`DOORWAY_DEPTH`] from P, [`DOORWAY_REACH`] round `O`) by the side of P,
//!   elsewhere the staged place iff the eye is behind P, within the staged place's bounds (an
//!   interior's content box, the pair's doors left out; an exterior unbounded) and outside the
//!   current interior's. So E is the staged place only with the eye behind P, from where the
//!   current place shows through the doorway.
//! - **Drawn** ([`drawn`], rule 3): a fragment is *through* when it lies on the side of P
//!   away from E's and the segment from the eye to it meets P inside `O`; it is drawn when it
//!   is E's and not through, or the other place's (X's) and through.
//! - **Lit** ([`lit_through`], rule 4): a light lights the other place's fragments only from
//!   its own side of P through the lit gap ([`lit_gap`]: `O` narrowed by the leaves standing
//!   in it, each from its hinge, a double door's two from both ends); of the directional lights
//!   only the exterior's cross.
//! - **Culling** (rule 8): while shown, X's meshes whose box lies wholly outside the doorway's
//!   frustum (from the eye through `O`, beyond P) leave the view's visible list after
//!   `CheckVisibility` (all of the staged place's while it is held); their `ViewVisibility`
//!   stays, so shadow views keep their casters.
//! - **Drawn whole** (rule 10): while shown, an actor's body or a shot's visual
//!   ([`Straddler`]) whose box crosses P inside `O`, and the door of the place the main view's
//!   eye is in, hold `NO_MASK_LAYER` besides their place's layers: drawn whole, while their
//!   place layers still decide their shadows. A body or a shot holds both live places' place
//!   layers meanwhile, so it casts in both places' lights (handed over to the other place's
//!   root mid-doorway, it keeps them), and stays whole until its box is clear of P, or of `O`,
//!   by [`STRADDLE_RELEASE`]. The door's leaf swings beyond P, so it would be cut where the
//!   doorway shows it; the other place's door (its leaf and frame lined up with E's, a model
//!   of its own) leaves the views' visible lists instead (its shadows stay), and the two swap
//!   as E changes.
//! - **Census** ([`census`]): half a second after the doorway shows the staged place, after a
//!   crossing, after the main camera's eye changes place and after the doorway stops showing
//!   it, and every [`CENSUS_EVERY_SECS`] while it shows, the meshes of the pair's interior
//!   are counted: under its root, on another place's layers, in the main camera's visible
//!   list (and in its frustum but not in that list), and in the render world each step a mesh
//!   in view needs to be drawn ([`STEPS`]). A mesh in view missing a step that neither a
//!   pipeline still compiling nor the view's own move explains ([`PASSING`]; nor, as the
//!   doorway first shows it, a material still being prepared) is logged as not drawn: the
//!   check that the room's shell is drawn.
//!
//! Log: `seamless: placed view warming for door 0x…`, `seamless: placed view warmed for door
//! 0x… in <n> frames (<m> pipelines asked meanwhile)` or, ended on its cap, the warning
//! `seamless: placed view warmed under the cap for door 0x… with <k> pipelines still compiling
//! (<j> of the staged place's meshes waiting for theirs; <n> frames, <m> pipelines asked
//! meanwhile)` and later `seamless: placed view caught up for door 0x…: the staged place's
//! meshes have their pipelines <t> s after its warming began`, `seamless: placed view holds
//! door 0x…'s far side behind its backdrop while <j> of its meshes wait for their pipelines`
//! and `seamless: placed view holds door 0x…'s far side no longer, after <t> s (<why>)`,
//! `seamless: placed view shows door 0x… (<dest>)`, `seamless: placed view off`, `seamless:
//! eye in <place> (<why>)` (the main camera's), `seamless: placed view census of <place>
//! (<why>): …` and its warnings `seamless: placed view: <k> of the <n> meshes of <place> in
//! view are not drawn`, `seamless: placed view: <k> meshes of <place> are on another place's
//! layers` and `seamless: placed view: <k> meshes of <place> in the main camera's frustum are
//! not in its visible list, e.g. …`, and `seamless: the main view's pipeline key changed: …`
//! (with the row on: each mesh in view then asks for its pipelines again).

use crate::fly::FlyCam;
use crate::menu_view::holds_view;
use crate::pipeline_gate::PipelineGate;
use crate::place_layers::{self, PlaceLayered, PlaceRoot, PlaceSlots, Slot, NO_MASK_LAYER};
use crate::world::{game_to_bevy, StagedRoot, WorldRoot};
use bevy::camera::primitives::{Aabb, Frustum};
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers, VisibilitySystems, VisibleEntities};
use bevy::ecs::entity::{EntityHashMap, EntityHashSet};
use bevy::ecs::system::SystemParam;
use bevy::light::NvfPlaceLayers;
use bevy::math::{Affine3A, Vec3A};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::pbr::{MeshPipelineKey, PreparedMaterial, RenderMaterialInstances, RenderMeshInstances, SpecializedMaterialPipelineCache, SpecializedPrepassMaterialPipelineCache, ViewKeyCache};
use bevy::render::erased_render_asset::ErasedRenderAssets;
use bevy::render::material_bind_groups::MaterialBindGroupAllocators;
use bevy::render::mesh::{allocator::MeshAllocator, RenderMesh};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{CachedPipelineState, CachedRenderPipelineId, PipelineCache};
use bevy::render::sync_world::MainEntity;
use bevy::render::view::{ExtractedView, NvfPlaceMask, RenderVisibleEntities, RetainedViewEntity};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::transform::TransformSystems;
use fnv_collide::anim::DoorMotion;
use fnv_collide::swing::swing_angle;
use fnv_sim::refs::LinkKind;
use fnv_world::doorway::{DoorFrame, PairClass};
use nvf_play::doors::Doors;
use nvf_play::hitvol::ActorBoundsCandidate;
use nvf_play::main_menu::MainMenu;
use nvf_play::seamless::{Phase, SeamlessSettings, Staged, StagedPlace, StagedReady, SwapCount};
use nvf_play::visual_root_cache::VisualRootCache;
use nvf_play::{DrawOnly, Location, RefVisual};
use std::any::TypeId;
use std::f32::consts::FRAC_PI_2;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The placed view's per-frame debug trace (docs/design/seamless-doors.md §8a "Tracing").
#[path = "place_trace.rs"]
mod trace;

/// Door A's opening is grown by this much (game units, which draw space keeps) at its sides,
/// top and bottom for the mask, the lit gap, the culling and the straddlers, so its edge never
/// shows a seam [design, #5771].
pub const OPENING_MARGIN: f32 = 2.0;
/// What straddles the doorway (rule 10) stays drawn whole until its box is clear of P, or of
/// `O` grown by it, by this much (draw-space units): a distance, the same at every frame rate
/// [design, #5771: a frame trace of Easy Pete walking through at noon (2026-12-05) let him go
/// one frame and took him again ten frames later for one frame, his box back across P].
pub const STRADDLE_RELEASE: f32 = 32.0;
/// Warming lasts at least this many frames (the render world's pipeline counts reach the
/// main world a frame or two late) and at most this long (real seconds) [design, #5771].
pub const WARM_MIN_FRAMES: u32 = 4;
pub const WARM_CAP_SECS: f32 = 3.0;
/// The doorway (rule 3): where the eye is less than this far from P (draw-space units) and its
/// foot on P lies within `O` grown by [`DOORWAY_REACH`], the two places meet at P, the current
/// in front and the staged behind, so the side of P says which place the eye is in; elsewhere
/// the places' bounds say. An eye that moves further than this in a frame (not at a crossing)
/// is logged as the camera's jump [design, #5771].
pub const DOORWAY_DEPTH: f32 = 64.0;
/// How far the doorway reaches beyond `O`'s sides, sill and top for the eye ([`eye_place`]): a
/// third-person camera pulled in against the wall beside the doorway or above it stands there,
/// where an interior's box (its walls' thickness, its trim) reaches past P [design, #5771].
pub const DOORWAY_REACH: f32 = 32.0;
/// The interiors' content boxes ([`PlaceEye`]) are made again every this many frames: what
/// streams into a room or walks about in it changes them little [design, #5771].
const BOUNDS_FRAMES: u32 = 30;
/// The doorway culling keeps a box this near (draw-space units) the doorway's frustum, and an
/// eye this near P counts as on it: the CPU and the GPU round apart [design, #5771].
const CULL_SLACK: f32 = 0.5;
/// A door that shows its far side before the staged place's pipelines are made holds it behind
/// its backdrop at most this long (real seconds, [`Warm::hold`]): under a backlog of pipelines
/// they took 20-30 s in three games at once without their pipeline cache (2026-12-05); a stuck
/// compile does not hide the room for good [design, #5771].
pub const HOLD_CAP_SECS: f32 = 10.0;
/// The interior's census ([`census`]) is taken this long after the view changes (real
/// seconds), so the render world has drawn the change, and every [`CENSUS_EVERY_SECS`] while
/// the doorway shows it; it names at most [`CENSUS_SAMPLES`] meshes not drawn [design, #5771].
const CENSUS_DELAY_SECS: f64 = 0.5;
const CENSUS_EVERY_SECS: f64 = 5.0;
const CENSUS_SAMPLES: usize = 3;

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
/// (`fnv_collide::swing::swing_angle` on the playing sequence's end): 0 shut, 1 open. A load
/// door's clock runs on the generated swing's timing (`nvf_play::doors::LEAF_SWING_SECS` each
/// way, nvforever doors.rs `register`), which its rig is posed and its bodies turned on; a door
/// that plays its own Open and Close runs on theirs. Light passes the leaf where it stands, so
/// this is its pose, not the share of its sequence's time that walking through goes by
/// (nvf-play `seamless::doorway::openness`).
pub fn openness(m: &DoorMotion) -> f32 {
    swing_angle(m, if m.opens() { m.open_end } else { m.close_end }) / FRAC_PI_2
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

    /// Whether `p`, a point of P, lies within the opening grown by `reach` all round.
    fn within(&self, p: Vec3, reach: f32) -> bool {
        let q = p - self.origin;
        let u = q.dot(self.up());
        q.dot(self.across).abs() <= self.half_width + reach && (-self.below - reach..=self.height + reach).contains(&u)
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

    /// The part of both gaps (light passes both doors' leaves).
    pub fn and(self, other: LitGap) -> LitGap {
        let lo = (self.centre - self.half_width).max(other.centre - other.half_width);
        let hi = (self.centre + self.half_width).min(other.centre + other.half_width);
        if self.half_width <= 0.0 || other.half_width <= 0.0 || hi <= lo {
            return LitGap::NONE;
        }
        LitGap { centre: (lo + hi) * 0.5, half_width: (hi - lo) * 0.5 }
    }
}

/// How a door's leaves stand in its opening, for its lit gap ([`lit_gap`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Leaves {
    /// One leaf as wide as the opening, hinged on its `+across` end (+1) or the other (-1).
    Hinged(f32),
    /// A double door's two (nvf-play `seamless::LeafSwing::two_leaves`), each half the opening
    /// wide and hinged on its own outer end.
    Double,
}

/// The lit gap of `o` with a door's `leaves` turned `open` of their quarter turn
/// ([`pair_openness`]): `O` narrowed by each leaf from its hinge by its width times cos(turn),
/// so a shut door leaves none: a single leaf's gap opens from the free edge, a double door's
/// from the middle [design, #5771].
pub fn lit_gap(o: &Opening, leaves: Leaves, open: f32) -> LitGap {
    if open <= 0.0 {
        return LitGap::NONE;
    }
    let cos = (open.min(1.0) * FRAC_PI_2).cos();
    let half_width = o.half_width * (1.0 - cos);
    if half_width <= 0.0 {
        return LitGap::NONE;
    }
    match leaves {
        Leaves::Hinged(hinge) => LitGap { centre: -hinge.signum() * o.half_width * cos, half_width },
        // Each leaf, half the opening wide, covers `o.half_width · cos` from its own end: what
        // is left is the middle, as wide as a single leaf's gap would be.
        Leaves::Double => LitGap { centre: 0.0, half_width },
    }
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

/// `nvf_lighting_place`: the place whose lights, ambient light and fog a fragment of place
/// `code` at `p` takes, seen by a view with mask `rows` and its eye at `eye`: its own; for code
/// 0 (the player's body and arms, what is drawn whole across the doorway, rule 10) while the
/// doorway shows, the place it is seen in: X's where it is through the doorway, else E's. Code
/// 0 otherwise (lit as the current place).
#[cfg(test)]
pub fn lighting_place(rows: &[Vec4; 5], eye: Vec3, p: Vec3, code: u32) -> u32 {
    let state = rows[3];
    if code != 0 || state.z < 1.5 {
        return code;
    }
    (if (state.w > 0.5) != through(rows, eye, p) { state.y } else { state.x }) as u32
}

/// `nvf_lit_through` (rule 4): how much of a light of place `light_code` reaches a fragment
/// of place `frag_code` (its [`lighting_place`]) at `frag_pos`, 1 or 0; code 0 counts as the
/// current place's. A light lights its own place's fragments (1, as everything while the mask
/// is off). It lights the other place's only when it is on its own place's side of P
/// (current: in front; staged: behind), the fragment is on the other side, and the segment
/// from the light to the fragment meets P inside the lit gap. `light_pos_or_dir` is a point
/// light's position, or with `directional` a directional light's direction towards the light:
/// then the ray from the fragment towards it, and only the lights of row 4's z code cross.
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
    fn of(aabb: &Aabb, world: &Affine3A) -> Bounds {
        let c = Vec3::from(world.transform_point3a(aabb.center));
        let (m, h) = (world.matrix3, aabb.half_extents);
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
/// extent along P overlaps the opening. With `reach`, whether it comes within `reach` of P
/// and of the opening grown by it (what straddled stays drawn whole while it does).
fn straddles(o: &Opening, b: &Bounds, reach: f32) -> bool {
    if b.min.cmpgt(b.max).any() {
        return false;
    }
    let (c, e) = ((b.min + b.max) * 0.5 - o.origin, (b.max - b.min) * 0.5);
    let span = |axis: Vec3| (c.dot(axis), axis.abs().dot(e));
    let ((d, dr), (a, ar), (u, ur)) = (span(o.n), span(o.across), span(o.up()));
    d - dr < reach && d + dr > -reach && a - ar <= o.half_width + reach && a + ar >= -o.half_width - reach && u - ur <= o.height + reach && u + ur >= -o.below - reach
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
    /// The door shows its far side before the staged place's pipelines are made: while the
    /// staged place is a view's X its meshes leave the view's visible lists ([`cull`]) and the
    /// doorway shows its backdrop alone (rule 9, [`Warm::hold`]).
    pub hold: bool,
    /// The staged ready Walk pair: door A (here) and door B (there).
    pub pair: Option<(u32, u32)>,
    /// The staged place.
    pub dest: Option<Location>,
    /// Door A's opening `O`, and door B's on it (the same sill, plane and axes, door B's width
    /// and height): the opening of a view whose E is the current place, and of one whose E is
    /// the staged place ([`PlacedView::mask`]).
    pub opening: Opening,
    pub staged_opening: Opening,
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

    /// The mask of a view whose eye is in the staged place when `e_staged`, with the opening of
    /// its E's door.
    pub fn mask(&self, e_staged: bool) -> Mask {
        let opening = if e_staged { self.staged_opening } else { self.opening };
        Mask { opening, current: self.current, staged: self.staged, phase: self.phase, e_staged, gap: self.gap, sun: self.sun }
    }

    /// The doorway as either side sees it: the larger of the two doors' openings, for what
    /// stands in it whichever way it is seen (the eye, rule 3; the straddlers, rule 10).
    pub fn doorway(&self) -> Opening {
        let (a, b) = (&self.opening, &self.staged_opening);
        Opening { half_width: a.half_width.max(b.half_width), height: a.height.max(b.height), below: a.below.max(b.below), ..*a }
    }
}

/// On each place-aware view (the main camera, the scope's lens): E, the place its eye is in
/// (rule 3), judged each frame by where the eye stands ([`eye_place`]).
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct PlaceEye {
    /// E is the staged place, else the current place.
    pub staged: bool,
    /// The pair the doorway showed when E was judged (its two doors, the lower first: a
    /// crossing keeps it); `None` while it showed nothing.
    pair: Option<(u32, u32)>,
    /// The crossings counted then (nvf-play `SwapCount`): a crossing turns the pair round, so
    /// the place E was then plays the other role now.
    swaps: u32,
    /// Where the eye stood then (draw space): a move further than [`DOORWAY_DEPTH`] is logged
    /// as the camera's jump.
    at: Vec3,
}

/// A door pair, the lower door first: the same after a crossing turned it round.
fn unordered((a, b): (u32, u32)) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// E away from the doorway (rule 3): the staged place when the eye is behind P, within the
/// staged place and not within the current interior. `within(staged)` says whether the eye
/// lies within the content box of the staged (`true`) or the current place, `None` for an
/// exterior (the staged one unbounded, the current one no box to be in); it is asked only for
/// an eye behind P.
fn eye_by_bounds(o: &Opening, eye: Vec3, mut within: impl FnMut(bool) -> Option<bool>) -> bool {
    (eye - o.origin).dot(o.n) < 0.0 && within(true).unwrap_or(true) && !within(false).unwrap_or(false)
}

/// E for an eye at `eye` (rule 3), judged by where it stands, whatever way it came: in the
/// doorway (less than [`DOORWAY_DEPTH`] from P, its foot on P within `O` grown by
/// [`DOORWAY_REACH`]) by the side of P, the current place in front and on P, the staged
/// behind, so the picture does not change as the eye passes P inside `O`; elsewhere by the
/// places' bounds ([`eye_by_bounds`]). So E is the staged place only with the eye behind P:
/// the current place then shows through the doorway, and the staged interior's backdrop never
/// stands where E's own place should be. With whether the doorway decided it, for the log.
fn eye_place(o: &Opening, eye: Vec3, within: impl FnMut(bool) -> Option<bool>) -> (bool, bool) {
    let d = (eye - o.origin).dot(o.n);
    if d.abs() < DOORWAY_DEPTH && o.within(eye - o.n * d, DOORWAY_REACH) {
        (d < 0.0, true)
    } else {
        (eye_by_bounds(o, eye, within), false)
    }
}

/// What is drawn below a world root, for its content box: the hierarchy, the shapes' boxes
/// and the references drawn.
type ContentParts<'w, 's> = (Query<'w, 's, &'static Children>, Query<'w, 's, (&'static Aabb, &'static GlobalTransform, &'static InheritedVisibility)>, Query<'w, 's, &'static RefVisual>);

/// The interiors' content boxes ([`eye_place`]'s bounds), each in its root's own space, so a
/// placement or a crossing that moves the root keeps it, with the frame and the pair it was
/// made for ([`BOUNDS_FRAMES`]). The pair's doors are left out: a leaf swung open reaches past
/// P, and the box would take in the other place's side of the doorway.
#[derive(Default)]
struct RootBounds {
    frame: u32,
    boxes: EntityHashMap<(Bounds, u32, (u32, u32))>,
    stack: Vec<Entity>,
}

impl RootBounds {
    /// Whether `eye` (draw space) lies within the content box of what `root` (drawn at `at`)
    /// draws, the doors of `pair` left out.
    fn holds(&mut self, (root, at): (Entity, &GlobalTransform), eye: Vec3, pair: (u32, u32), parts: &ContentParts) -> bool {
        let RootBounds { frame, boxes, stack } = self;
        let to_root = at.affine().inverse();
        let made = boxes.get(&root).filter(|&&(_, made, p)| p == pair && frame.wrapping_sub(made) < BOUNDS_FRAMES).map(|&(b, ..)| b);
        let b = made.unwrap_or_else(|| {
            let b = content_bounds(root, &to_root, pair, parts, stack);
            boxes.insert(root, (b, *frame, pair));
            b
        });
        b.holds(to_root.transform_point3(eye))
    }
}

/// The box of what `root` draws, in its own space (`to_root`): its shown meshes' boxes, the
/// doors of `pair` left out.
fn content_bounds(root: Entity, to_root: &Affine3A, pair: (u32, u32), (children, shapes, refs): &ContentParts, stack: &mut Vec<Entity>) -> Bounds {
    let mut bounds = Bounds::EMPTY;
    stack.clear();
    stack.push(root);
    while let Some(e) = stack.pop() {
        if refs.get(e).is_ok_and(|r| r.0 == pair.0 || r.0 == pair.1) {
            continue;
        }
        if let Ok((aabb, at, shown)) = shapes.get(e) {
            if shown.get() {
                bounds.grow(Bounds::of(aabb, &(*to_root * at.affine())));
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
    /// The staged place's meshes that asked the main view for pipelines have them all made: the
    /// warming ended clean, or caught up after its cap. Then nothing is held, and the watch
    /// ends once they can all be drawn ([`Warm::watches`]).
    ready: bool,
    /// When the door's far side began to be held ([`Warm::hold`]), with the staged slot and
    /// the door then, and whether it no longer is.
    held: Option<(f32, Slot, u32)>,
    released: bool,
    /// The render world's last count of the staged place's meshes ([`Watched`]), and the
    /// frames since their list was last given it.
    watched: Option<Watched>,
    listed: Option<u32>,
}

impl Warm {
    fn new(pair: (u32, u32)) -> Warm {
        Warm { pair, began: None, frames: 0, done: false, ready: false, held: None, released: false, watched: None, listed: None }
    }

    /// How many of the staged place's meshes wait for a pipeline still compiling: the render
    /// world's count once any of them has asked for one, else every pipeline still compiling
    /// (`busy`).
    fn compiling(&self, busy: u32) -> usize {
        match self.watched {
            Some(w) if w.asked > 0 => w.compiling,
            _ => busy as usize,
        }
    }

    /// Whether the render world goes on counting the staged place's meshes ([`Watched`]):
    /// until the hold gives up on them, or the warming is [`Warm::ready`] and the last count
    /// has every mesh that asked for a pipeline drawable. Kept on past the pipelines' last
    /// compile: that frame's count may still lack a step (another pipeline not asked yet, a
    /// bind group or a mesh slab not in), and a count kept from it would hold the readiness
    /// gate shut ([`Warm::drawable`]).
    fn watches(&self) -> bool {
        !self.released && !(self.ready && self.drawable() == Some(true))
    }

    /// Whether every staged mesh that asked the main view for a pipeline can be drawn, by the
    /// render world's last count; none before any asked.
    fn drawable(&self) -> Option<bool> {
        self.watched.filter(|c| c.asked > 0).map(|c| c.drawable == c.asked)
    }

    /// Whether the door's far side is held behind its backdrop this frame
    /// ([`PlacedView::hold`]): while the doorway shows it (`shown`) before the staged place's
    /// pipelines are made (not [`Warm::ready`]) and `compiling` of its meshes still wait for
    /// theirs, at most [`HOLD_CAP_SECS`], until a crossing (the staged `slot` changes: the
    /// place held is the eye's now), once a pair; logged as it begins and ends.
    fn hold(&mut self, shown: bool, compiling: usize, now: f32, door: u32, slot: Slot) -> bool {
        let hold = shown && !self.released && !self.ready && compiling > 0 && self.held.is_none_or(|(t, s, _)| now - t < HOLD_CAP_SECS && s == slot);
        match (hold, self.held) {
            (true, None) => {
                self.held = Some((now, slot, door));
                info!("seamless: placed view holds door 0x{door:08X}'s far side behind its backdrop while {compiling} of its meshes wait for their pipelines");
            }
            (false, Some((t, s, held))) if !self.released => {
                self.released = true;
                let why = if s == slot { format!("{compiling} of its meshes still waiting for their pipelines") } else { "a crossing".to_string() };
                info!("seamless: placed view holds door 0x{held:08X}'s far side no longer, after {:.2} s ({why})", now - t);
            }
            _ => {}
        }
        hold
    }
}

/// The row, the staged place, the doors' clocks and the place slots.
type Doorway<'w> = (Option<Res<'w, SeamlessSettings>>, Option<Res<'w, Staged>>, Option<Res<'w, Doors>>, Res<'w, PlaceSlots>);
/// The main menu (which holds the view), the real clock and the render world's pipeline counts.
type WarmClock<'w> = (Option<Res<'w, MainMenu>>, Res<'w, Time<Real>>, Option<Res<'w, PipelineGate>>);
/// The trade with the render world, the main camera, the world roots and what is drawn below
/// them: the staged place's meshes whose pipelines the render world watches ([`Watched`]).
type Watch<'w, 's> = (Res<'w, Census>, Query<'w, 's, Entity, With<FlyCam>>, Query<'w, 's, (Entity, &'static PlaceRoot)>, Query<'w, 's, &'static Children>, Query<'w, 's, (), With<Mesh3d>>);

/// The placed view of this frame ([`PlacedView`]): phase, opening, codes, lit gap; warming
/// once per staged pair (a crossing turns it round and keeps it), until the staged place's
/// meshes in view have their pipelines made ([`Watched`]; every pipeline still compiling
/// before any of them asked for one) or its cap. What the warming found is published for the
/// smoke aids' readiness gate (nvf-play `StagedReady`): the staged place, [`Warm::ready`], and
/// whether every staged mesh that asked the main view for a pipeline can be drawn; the default
/// for anything but a ready Walk pair with the row on.
fn update(
    mut view: ResMut<PlacedView>,
    (settings, staged, doors, slots): Doorway,
    (menu, time, gate): WarmClock,
    (trade, camera, roots, children, meshes): Watch,
    published: Option<ResMut<StagedReady>>,
    mut warm: Local<Option<Warm>>,
) {
    let row = settings.is_some_and(|s| s.on);
    let mut next = PlacedView { row, current: code(slots.current), ..default() };
    let mut readiness = StagedReady::default();
    match staged.as_deref().and_then(|s| s.0.as_ref()).filter(|s| row && warms(s)).zip(slots.staged) {
        Some((s, slot)) => {
            let (door, partner) = (s.link.door, s.link.partner);
            let pair = unordered((door, partner));
            if warm.as_ref().is_some_and(|w| w.pair != pair) {
                *warm = None;
            }
            let w = warm.get_or_insert_with(|| {
                info!("seamless: placed view warming for door 0x{door:08X}");
                Warm::new(pair)
            });
            let now = time.elapsed_secs();
            let busy = gate.as_deref().map_or(0, PipelineGate::busy);
            if let Some(counted) = trade.trade().watched.take() {
                w.watched = Some(counted);
            }
            if !w.done && !holds_view(menu.as_deref()) {
                let asked = gate.as_deref().map_or(0, PipelineGate::asked);
                let (began, asked_then) = *w.began.get_or_insert((now, asked));
                w.frames += 1;
                let compiling = w.compiling(busy);
                if w.frames >= WARM_MIN_FRAMES && (compiling == 0 || now - began >= WARM_CAP_SECS) {
                    w.done = true;
                    let asked = asked.saturating_sub(asked_then);
                    if compiling == 0 {
                        w.ready = true;
                        info!("seamless: placed view warmed for door 0x{door:08X} in {} frames ({asked} pipelines asked meanwhile)", w.frames);
                    } else {
                        // Never logged as a clean warm (the seamless-door scenarios forbid this
                        // line); the render world lists the pipelines still compiling next.
                        warn!("seamless: placed view warmed under the cap for door 0x{door:08X} with {busy} pipelines still compiling ({compiling} of the staged place's meshes waiting for theirs; {} frames, {asked} pipelines asked meanwhile)", w.frames);
                        if let Some(g) = gate.as_deref() {
                            g.list_busy();
                        }
                    }
                }
            }
            if w.done && !w.ready && w.compiling(busy) == 0 {
                w.ready = true;
                info!("seamless: placed view caught up for door 0x{door:08X}: the staged place's meshes have their pipelines {:.1} s after its warming began", w.began.map_or(0.0, |(t, _)| now - t));
            }
            let shown = shows(s, doors.as_deref());
            let phase = if shown {
                MaskPhase::Shown
            } else if w.done {
                MaskPhase::Off
            } else {
                MaskPhase::Warming
            };
            let hold = w.hold(shown, w.compiling(busy), now, door, slot);
            // The render world counts the staged place's meshes (`Warm::watches`), their list
            // made again every `BOUNDS_FRAMES` (cells stream in).
            if w.watches() {
                let listed = w.listed.map_or(BOUNDS_FRAMES, |f| f + 1);
                w.listed = Some(listed);
                if listed >= BOUNDS_FRAMES {
                    w.listed = Some(0);
                    let root = roots.iter().find(|(_, r)| r.slot == slot).map(|(e, _)| e);
                    if let (Some(root), Ok(camera)) = (root, camera.single()) {
                        let list: Arc<[MainEntity]> = children.iter_descendants(root).filter(|&e| meshes.contains(e)).map(MainEntity::from).collect();
                        trade.trade().watch = Some((MainEntity::from(camera), list));
                    }
                }
            } else if w.listed.take().is_some() {
                let mut t = trade.trade();
                t.watch = None;
                t.watched = None;
            }
            let opening = Opening::of(&s.link.near);
            // Door B's frame lies on A's (the pair's map takes A's sill centre to B's, its
            // plane to B's), with its own size.
            let staged_opening = Opening { half_width: s.link.far.half_width + OPENING_MARGIN, height: s.link.far.height + OPENING_MARGIN, ..opening };
            // Light passes both doors' openings and leaves: each door's gap on its own opening,
            // their common part. Door B's single leaf, mirrored through the pair (nvf-play
            // `pair::choose_swing`), has its `+u` end on A's `-u` end; a door with no swing of
            // its own (one that plays its sequences, or none drawn yet) takes its partner's, and a
            // pair with none at all is taken as hinged on `+across`.
            let leaves = |l: nvf_play::seamless::LeafSwing, mirror: f32| if l.two_leaves { Leaves::Double } else { Leaves::Hinged(l.hinge * mirror) };
            let (near_leaves, far_leaves) = (s.swing.near.map(|l| leaves(l, 1.0)), s.swing.far.map(|l| leaves(l, -1.0)));
            let fallback = near_leaves.or(far_leaves).unwrap_or(Leaves::Hinged(1.0));
            let open = doors.as_deref().map_or(0.0, |d| pair_openness(d, door, partner));
            let outdoors = matches!(s.link.kind, LinkKind::ExteriorInterior | LinkKind::InteriorExterior);
            readiness = StagedReady { dest: Some(s.link.dest), warmed: w.ready, drawable: w.drawable() };
            next = PlacedView {
                phase,
                hold,
                pair: Some((door, partner)),
                dest: Some(s.link.dest),
                opening,
                staged_opening,
                staged: code(slot),
                gap: lit_gap(&opening, near_leaves.unwrap_or(fallback), open).and(lit_gap(&staged_opening, far_leaves.unwrap_or(fallback), open)),
                sun: if outdoors { code(Slot::A) } else { 0 },
                current_interior: s.link.kind != LinkKind::ExteriorInterior,
                staged_interior: s.link.dest.interior.is_some(),
                ..next
            };
        }
        None => {
            if warm.take().is_some_and(|w| w.listed.is_some()) {
                let mut t = trade.trade();
                t.watch = None;
                t.watched = None;
            }
        }
    }
    match (view.phase == MaskPhase::Shown, next.phase == MaskPhase::Shown, next.pair, next.dest) {
        (false, true, Some((door, _)), Some(dest)) => info!("seamless: placed view shows door 0x{door:08X} ({dest:?})"),
        (true, false, ..) => info!("seamless: placed view off"),
        _ => {}
    }
    view.set_if_neq(next);
    if let Some(mut published) = published {
        published.set_if_neq(readiness);
    }
}

/// The place-aware views: their eye, E, their mask, and whether it is the main camera (whose
/// E is logged).
type Views<'a> = (Entity, &'a GlobalTransform, &'a mut PlaceEye, Option<&'a mut NvfPlaceMask>, Has<FlyCam>);
/// The two world roots (as drawn) and what is drawn below them, for the interiors' bounds.
type Content<'w, 's> = (
    Query<'w, 's, (Entity, &'static GlobalTransform), With<WorldRoot>>,
    Query<'w, 's, (Entity, &'static GlobalTransform), With<StagedRoot>>,
    ContentParts<'w, 's>,
);

/// Each place-aware view's E ([`eye_place`], every frame while the doorway shows) and mask
/// (`NvfPlaceMask`, which bevy_render extracts onto its view): there while the row is on, so
/// the view's pipelines keep the mask's key; gone with the row off. After the transforms are
/// propagated: the eye where it is drawn from. The main camera's E is logged when the place
/// it is in changes (a crossing alone changes its role, not the place).
fn eyes(
    mut commands: Commands,
    view: Res<PlacedView>,
    (swaps, location): (Option<Res<SwapCount>>, Option<Res<Location>>),
    (current_root, staged_root, parts): Content,
    mut views: Query<Views>,
    mut bounds: Local<RootBounds>,
) {
    let swaps = swaps.map_or(0, |s| s.0);
    bounds.frame = bounds.frame.wrapping_add(1);
    let shown = view.pair.filter(|_| view.phase == MaskPhase::Shown).map(unordered);
    for (e, at, mut eye, mask, main) in &mut views {
        let pos = at.translation();
        if !view.row {
            if mask.is_some() {
                commands.entity(e).remove::<NvfPlaceMask>();
            }
            eye.set_if_neq(PlaceEye { swaps, at: pos, ..default() });
            continue;
        }
        let was = *eye;
        let crossed = swaps != was.swaps;
        // The place E was in last frame, in this frame's roles (a crossing turned the pair
        // round), while the doorway showed.
        let before = was.pair.map(|_| was.staged != crossed);
        let (staged, why) = match shown {
            Some(pair) => {
                let (staged, doorway) = eye_place(&view.doorway(), pos, |staged| {
                    let (root, interior) = if staged { (staged_root.single().ok(), view.staged_interior) } else { (current_root.single().ok(), view.current_interior) };
                    interior.then(|| root.is_some_and(|r| bounds.holds(r, pos, pair, &parts)))
                });
                // A crossing moves the eye with the world: no jump of the camera.
                let why = if !crossed && was.at.distance(pos) > DOORWAY_DEPTH {
                    "the camera jumped"
                } else if doorway {
                    "through the doorway"
                } else {
                    "by the places' bounds"
                };
                let why = match before.filter(|_| was.pair == shown) {
                    Some(b) => (b != staged).then_some(why),
                    None => staged.then_some("the doorway shows it"),
                };
                (staged, why)
            }
            None => (false, before.unwrap_or(false).then_some("the doorway no longer shows")),
        };
        if let (true, Some(why)) = (main, why) {
            if let Some(place) = if staged { view.dest } else { location.as_deref().copied() } {
                info!("seamless: eye in {place:?} ({why})");
            }
        }
        let next = PlaceEye { staged, pair: shown, swaps, at: pos };
        let rows = view.mask(staged).rows();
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

/// What [`drawn_whole`] keeps between frames and for [`cull`]: the meshes it gave
/// `NO_MASK_LAYER`, and this frame's meshes of the shown pair's two doors (door A's, door B's;
/// sorted), of which the one not of a view's E leaves its visible lists.
#[derive(Resource, Default)]
struct Whole {
    marked: EntityHashSet,
    doors: [Vec<Entity>; 2],
}

/// The actors' drawn parts (nvf-play `hitvol`'s), never a draw-only copy.
type ActorParts<'w, 's> = Query<'w, 's, (Entity, &'static RefVisual, &'static Aabb, &'static GlobalTransform, &'static InheritedVisibility), (With<ActorBoundsCandidate>, Without<DrawOnly>)>;
/// The meshes below a [`Straddler`]: the holders, the hierarchy and the shapes' boxes.
type ShotParts<'w, 's> = (
    Query<'w, 's, Entity, With<Straddler>>,
    Query<'w, 's, &'static Children>,
    Query<'w, 's, (&'static Aabb, &'static GlobalTransform, &'static InheritedVisibility), With<Mesh3d>>,
);
/// What [`drawn_whole`] keeps between frames: the actors' boxes by reference, the meshes
/// drawn whole now (with whether they take both live places' place layers), a walk's stack
/// and group, and the actors drawn whole last frame by reference.
type WholeScratch<'s> = (Local<'s, HashMap<u32, Bounds>>, Local<'s, EntityHashMap<bool>>, Local<'s, Vec<Entity>>, Local<'s, Vec<Entity>>, Local<'s, HashSet<u32>>);
/// The meshes' layers and the slot of the place each is drawn in (none: slot A).
type WholeLayers<'w, 's> = Query<'w, 's, (Option<&'static mut RenderLayers>, Option<&'static PlaceLayered>), With<Mesh3d>>;

/// Rule 10: while the pair shows, the meshes of an actor's body (the box of all its shown
/// parts) or of a [`Straddler`] that crosses P inside `O`, and the door of the place the main
/// view's eye is in (E's door: door A while E is the current place, door B while it is the
/// staged), hold `NO_MASK_LAYER` besides their own layers, so each view draws them whole and
/// lights them as the current place; their place layers still decide their shadows. A body or
/// a shot also holds both live places' place layers meanwhile, so the lights of both places
/// cast it (`place_layers::twin` keeps them under `NO_MASK_LAYER`: a hand-over to the other
/// place's root changes none of them), and stays whole until its box is clear of P, or of
/// `O`, by [`STRADDLE_RELEASE`]. A door's leaf swings beyond P, where the doorway would cut
/// it; the other door, lined up with it, leaves the views' visible lists instead ([`cull`]).
/// It goes once they are let go, E's door changes, or the doorway no longer shows: their
/// layers their own slot's again (`place_layers::twin`), the component gone when only the
/// world's layer 0 is left (none of their own, as `place_layers::tag` leaves slot A's). What
/// has no place code to lose is left alone (the player's body and arms).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn drawn_whole(
    mut commands: Commands,
    (view, codes, visuals, slots): (Res<PlacedView>, Res<NvfPlaceLayers>, Option<Res<VisualRootCache>>, Res<PlaceSlots>),
    main_eye: Query<&PlaceEye, With<FlyCam>>,
    mut whole: ResMut<Whole>,
    actors: ActorParts,
    (holders, children, shapes): ShotParts,
    mut layers: WholeLayers,
    (mut bodies, mut now, mut stack, mut group, mut was): WholeScratch,
) {
    now.clear();
    let Whole { marked, doors } = &mut *whole;
    for list in doors.iter_mut() {
        list.clear();
    }
    if view.phase == MaskPhase::Shown {
        let o = &view.doorway();
        // Whole now: across P inside `O`, or whole already and not yet clear of them.
        let held = |b: &Bounds, was: bool| straddles(o, b, 0.0) || (was && straddles(o, b, STRADDLE_RELEASE));
        bodies.clear();
        was.clear();
        for (e, r, aabb, at, shown) in &actors {
            if shown.get() {
                bodies.entry(r.0).or_insert(Bounds::EMPTY).grow(Bounds::of(aabb, &at.affine()));
            }
            if marked.contains(&e) {
                was.insert(r.0);
            }
        }
        if let (Some((a, b)), Some(visuals)) = (view.pair, visuals.as_deref()) {
            // Every entity drawn for each door (its holders, leaf and shapes), and below them.
            for (list, door) in doors.iter_mut().zip([a, b]) {
                stack.extend_from_slice(visuals.entities(door));
                while let Some(e) = stack.pop() {
                    if layers.contains(e) {
                        list.push(e);
                    }
                    if let Ok(c) = children.get(e) {
                        stack.extend(c.iter());
                    }
                }
                list.sort_unstable();
                list.dedup();
            }
            let e_staged = main_eye.iter().next().is_some_and(|e| e.staged);
            now.extend(doors[usize::from(e_staged)].iter().map(|&e| (e, false)));
        }
        now.extend(actors.iter().filter(|(_, r, ..)| bodies.get(&r.0).is_some_and(|b| held(b, was.contains(&r.0)))).map(|(e, ..)| (e, true)));
        for holder in &holders {
            group.clear();
            let mut b = Bounds::EMPTY;
            stack.push(holder);
            while let Some(e) = stack.pop() {
                if let Ok((aabb, at, shown)) = shapes.get(e) {
                    if shown.get() {
                        b.grow(Bounds::of(aabb, &at.affine()));
                        group.push(e);
                    }
                }
                if let Ok(c) = children.get(e) {
                    stack.extend(c.iter());
                }
            }
            if held(&b, group.iter().any(|e| marked.contains(e))) {
                now.extend(group.iter().map(|&e| (e, true)));
            }
        }
    }
    let no_mask = RenderLayers::layer(NO_MASK_LAYER);
    marked.retain(|&e| {
        if now.contains_key(&e) {
            return true;
        }
        if let Ok((Some(mut l), placed)) = layers.get_mut(e) {
            if l.intersects(&no_mask) {
                // Its own slot's layers again: the other place's go this frame too.
                let rest = place_layers::twin(placed.map_or(Slot::A, |p| p.0), &l.clone().without(NO_MASK_LAYER));
                if rest == RenderLayers::default() {
                    commands.entity(e).try_remove::<RenderLayers>();
                } else {
                    *l = rest;
                }
            }
        }
        false
    });
    let live: RenderLayers = std::iter::once(slots.current).chain(slots.staged).map(|s| s.place()).collect();
    for (&e, &both) in now.iter() {
        let Ok((l, _)) = layers.get_mut(e) else { continue };
        let have = l.as_deref().cloned().unwrap_or_default();
        // As it is drawn when not whole (another system may have rewritten the layers since:
        // look each time); with no place layer there is no place code to lose.
        let base = have.clone().without(NO_MASK_LAYER);
        if codes.code(Some(&base)) == 0 {
            continue;
        }
        let mut want = base.with(NO_MASK_LAYER);
        if both {
            want = want.union(&live);
        }
        if want != have {
            match l {
                Some(mut l) => *l = want,
                None => {
                    commands.entity(e).insert(want);
                }
            }
        }
        marked.insert(e);
    }
}

/// A view's eye, mask and visible lists.
type CulledViews<'a> = (&'a GlobalTransform, &'a NvfPlaceMask, &'a mut VisibleEntities);

/// Rule 8: while the pair shows, each place-aware view's visible meshes of X (the place its
/// eye is not in) whose box lies wholly outside the doorway's frustum leave its visible list,
/// after `CheckVisibility` made it: a staged exterior seen from inside costs what the doorway
/// shows. While the view is held ([`PlacedView::hold`]) all of the staged place's do as X, so
/// the doorway shows its backdrop alone. So do the meshes of the door that is not of the
/// view's E ([`drawn_whole`]: the other door draws whole in its place). Never
/// `ViewVisibility`, so shadow views keep their casters; never what has no box or is drawn
/// unculled (`NoFrustumCulling`: the staged interior's backdrop at the eye).
fn cull(
    (view, codes, whole): (Res<PlacedView>, Res<NvfPlaceLayers>, Res<Whole>),
    mut views: Query<CulledViews, With<PlaceEye>>,
    shapes: Query<(Option<&RenderLayers>, &Aabb, &GlobalTransform), Without<NoFrustumCulling>>,
) {
    if view.phase != MaskPhase::Shown {
        return;
    }
    for (at, mask, mut visible) in &mut views {
        let rows = &mask.rows;
        let e_staged = rows[3].w > 0.5;
        let x = (if e_staged { rows[3].x } else { rows[3].y }) as u32;
        let held = view.hold && x == view.staged;
        let cone = Cone::of(rows, at.translation()).filter(|_| !held);
        // Door A's while E is the staged place, door B's while it is the current.
        let other = &whole.doors[usize::from(!e_staged)];
        visible.get_mut(TypeId::of::<Mesh3d>()).retain(|&e| {
            if other.binary_search(&e).is_ok() {
                return false;
            }
            let Ok((layers, aabb, world)) = shapes.get(e) else { return true };
            codes.code(layers) != x || cone.as_ref().is_some_and(|c| !c.misses(aabb, &world.affine()))
        });
    }
}

/// The steps a mesh in the main camera's view needs to be drawn, as the render world holds
/// them, in the order they are needed ([`census_render`]; pipboy_ready.rs's): a mesh counts at
/// the first it misses. The depth steps hold for a mesh the depth prepass draws, whose main
/// pass then draws only where that depth is (nvf-assets `depth_equal`).
const STEPS: [&str; 9] = [
    "not in the render world's view",
    "no material prepared",
    "its material not bound",
    "its mesh not on the GPU",
    "its mesh in no slab",
    "no pipeline asked",
    "its pipeline compiling",
    "no depth pipeline asked",
    "its depth pipeline compiling",
];
/// The steps a mesh misses for a while without being lost: out of the render world's view (it
/// left the view in the frame or two between the worlds, the camera moving), and its
/// pipelines compiling (Bevy draws it once they are made; a warming that ends with them
/// compiling is logged apart).
const PASSING: [usize; 3] = [0, 6, 8];
/// The steps a mesh may still miss as the doorway first shows the interior: its material
/// being prepared or bound, which Bevy tries again each frame.
const PREPARING: [usize; 2] = [1, 2];
/// The census taken as the doorway first shows the interior.
const AS_SHOWN: &str = "the doorway shows it";

/// The trade between the worlds for [`census`]: what the main world asks the render world
/// about and its answer. A clone lives in each world.
#[derive(Resource, Clone, Default)]
struct Census(Arc<Mutex<CensusTrade>>);

impl Census {
    fn trade(&self) -> MutexGuard<'_, CensusTrade> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Default)]
struct CensusTrade {
    ask: Option<CensusAsk>,
    answer: Option<(u32, Drawn)>,
    /// The staged place's meshes whose pipelines in the camera's view the render world counts
    /// each frame while [`update`] asks, and its last count.
    watch: Option<(MainEntity, Arc<[MainEntity]>)>,
    watched: Option<Watched>,
    /// The main camera while the seamless-doors row is on: a change of its view's pipeline key
    /// is logged (each mesh in view then asks for its pipelines again).
    camera: Option<MainEntity>,
}

/// Of the staged place's meshes [`update`] watches, those with a pipeline asked for in the
/// main camera's view (its main or its depth pass), those of them waiting for one still
/// compiling, and those that can be drawn: every step past their visibility ([`STEPS`]), or,
/// for one no view draws this frame (not extracted), its pipelines' steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Watched {
    asked: usize,
    compiling: usize,
    drawable: usize,
}

/// The interior's meshes in the main camera's visible list, and the camera. Answered the
/// second time the render world sees it, so from a frame extracted after it was asked.
struct CensusAsk {
    seq: u32,
    camera: MainEntity,
    meshes: Vec<MainEntity>,
    seen: bool,
}

/// The render world's answer: the meshes drawn, those missing each of [`STEPS`] (the first
/// they miss), and a few missing one, with the step.
#[derive(Default)]
struct Drawn {
    drawn: usize,
    missing: [usize; STEPS.len()],
    samples: Vec<(Entity, String)>,
}

/// What the render world holds for a mesh to be drawn in a view ([`STEPS`]).
#[derive(SystemParam)]
struct DrawState<'w> {
    main: Res<'w, SpecializedMaterialPipelineCache>,
    depth: Res<'w, SpecializedPrepassMaterialPipelineCache>,
    cache: Res<'w, PipelineCache>,
    mesh_instances: Res<'w, RenderMeshInstances>,
    meshes: Res<'w, RenderAssets<RenderMesh>>,
    allocator: Res<'w, MeshAllocator>,
    instances: Res<'w, RenderMaterialInstances>,
    materials: Res<'w, ErasedRenderAssets<PreparedMaterial>>,
    allocators: Res<'w, MaterialBindGroupAllocators>,
}

/// A mesh's [`STEPS`] in a view past its visibility (the first left out), with its main and
/// depth pipelines.
struct MeshSteps {
    ok: [bool; STEPS.len() - 1],
    pipeline: Option<CachedRenderPipelineId>,
    depth: Option<CachedRenderPipelineId>,
}

impl DrawState<'_> {
    fn steps(&self, view: &RetainedViewEntity, e: MainEntity) -> MeshSteps {
        let material = self.instances.instances.get(&e).and_then(|i| self.materials.get(i.asset_id).map(|m| (i, m)));
        let mesh = self.mesh_instances.render_mesh_queue_data(e).map(|q| q.mesh_asset_id());
        let pipeline = self.main.get(view).and_then(|c| c.get(&e).copied());
        let depths = self.depth.get(view);
        let depth = depths.and_then(|c| c.get(&e)).map(|&(_, p, _)| p);
        // Drawn in the depth prepass: an opaque or alpha-tested material's.
        let needs_depth = depths.is_some()
            && material.is_some_and(|(_, m)| {
                let p = &m.properties;
                p.prepass_enabled && !p.reads_view_transmission_texture && matches!(p.alpha_mode, AlphaMode::Opaque | AlphaMode::Mask(_))
            });
        let made = |p: Option<CachedRenderPipelineId>| p.is_some_and(|p| self.cache.get_render_pipeline(p).is_some());
        let ok = [
            material.is_some(),
            material.is_some_and(|(i, m)| self.allocators.get(&i.asset_id.type_id()).and_then(|a| a.get(m.binding.group)).is_some_and(|b| b.bind_group().is_some())),
            mesh.is_some_and(|m| self.meshes.get(m).is_some()),
            mesh.is_some_and(|m| self.allocator.mesh_slabs(&m).is_some()),
            pipeline.is_some(),
            made(pipeline),
            !needs_depth || depth.is_some(),
            !needs_depth || made(depth),
        ];
        MeshSteps { ok, pipeline, depth }
    }

    /// Whether pipeline `p` is asked for and still compiling.
    fn compiling(&self, p: Option<CachedRenderPipelineId>) -> bool {
        p.is_some_and(|p| matches!(self.cache.get_render_pipeline_state(p), CachedPipelineState::Queued | CachedPipelineState::Creating(_)))
    }
}

/// The render world's half of [`census`] (each mesh asked about, as the main camera's view
/// holds it) and of [`update`]'s watch ([`Watched`]); and the log of a change of the main
/// view's pipeline key.
fn census_render(
    trade: Res<Census>,
    views: Query<(&ExtractedView, &RenderVisibleEntities)>,
    state: DrawState,
    keys: Res<ViewKeyCache>,
    mut key: Local<Option<(MainEntity, MeshPipelineKey)>>,
) {
    let (watch, camera) = {
        let trade = trade.trade();
        (trade.watch.clone(), trade.camera)
    };
    if let Some(camera) = camera {
        if let Some(&now) = keys.get(&RetainedViewEntity::new(camera, None, 0)) {
            if let Some((c, was)) = key.replace((camera, now)) {
                if c == camera && was != now {
                    info!("seamless: the main view's pipeline key changed: +{:?} -{:?} (each mesh in view asks for its pipelines again)", now.difference(was), was.difference(now));
                }
            }
        }
    }
    if let Some((camera, list)) = watch {
        let view = RetainedViewEntity::new(camera, None, 0);
        let mut watched = Watched::default();
        for &e in list.iter() {
            let s = state.steps(&view, e);
            if s.pipeline.is_none() && s.depth.is_none() {
                continue;
            }
            watched.asked += 1;
            watched.compiling += usize::from(state.compiling(s.pipeline) || state.compiling(s.depth));
            // A mesh no view draws this frame is not extracted (the door shut after the warming,
            // out of every light's view): its mesh steps cannot be read, and it is drawable once
            // its pipelines are made (extracted again, it takes them from the caches).
            let extracted = state.mesh_instances.render_mesh_queue_data(e).is_some();
            let steps = if extracted { &s.ok[..] } else { &s.ok[4..] };
            watched.drawable += usize::from(steps.iter().all(|&ok| ok));
        }
        trade.trade().watched = Some(watched);
    }
    let Some(ask) = ({
        let mut trade = trade.trade();
        match &mut trade.ask {
            Some(a) if !a.seen => {
                a.seen = true;
                None
            }
            ask => ask.take(),
        }
    }) else {
        return;
    };
    let view = RetainedViewEntity::new(ask.camera, None, 0);
    let visible: HashSet<MainEntity> = views
        .iter()
        .find(|(v, _)| v.retained_view_entity == view)
        .and_then(|(_, r)| r.get::<Mesh3d>())
        .map_or_else(HashSet::default, |c| c.iter_visible().map(|(_, &m)| m).collect());
    let mut d = Drawn::default();
    for &e in &ask.meshes {
        let s = state.steps(&view, e);
        let first = if visible.contains(&e) { s.ok.iter().position(|ok| !ok).map(|i| i + 1) } else { Some(0) };
        let Some(step) = first else {
            d.drawn += 1;
            continue;
        };
        d.missing[step] += 1;
        if d.samples.len() < CENSUS_SAMPLES {
            let compiling = match step {
                6 => s.pipeline,
                8 => s.depth,
                _ => None,
            };
            let note = compiling.map_or_else(String::new, |p| format!(": pipeline {} {}", p.id(), pipeline_state(&state.cache, p)));
            d.samples.push((e.id(), format!("{}{note}", STEPS[step])));
        }
    }
    trade.trade().answer = Some((ask.seq, d));
}

/// A pipeline's state, for the census's samples.
fn pipeline_state(cache: &PipelineCache, id: CachedRenderPipelineId) -> String {
    match cache.get_render_pipeline_state(id) {
        CachedPipelineState::Queued => "queued".into(),
        CachedPipelineState::Creating(_) => "being made".into(),
        CachedPipelineState::Ok(_) => "made".into(),
        CachedPipelineState::Err(e) => format!("failed ({e})"),
    }
}

/// The main world's half of a census between asking and the answer.
struct Counted {
    seq: u32,
    why: &'static str,
    place: Option<Location>,
    meshes: usize,
    elsewhere: usize,
    unplaced: usize,
    hidden: usize,
    in_view: usize,
    /// In the main camera's frustum where its E's place or the doorway shows them, but not in
    /// its visible list; a few of them.
    unseen: usize,
    unseen_named: Vec<Entity>,
}

/// When [`census`] counts next and what it saw last frame.
#[derive(Default)]
struct CensusClock {
    seq: u32,
    /// When (real seconds) and why the next census is taken.
    due: Option<(f64, &'static str)>,
    last: f64,
    /// The phase, the main camera's E and the crossings counted.
    seen: Option<(MaskPhase, bool, u32)>,
    counted: Option<Counted>,
    stack: Vec<Entity>,
    /// The camera the render world was told of ([`CensusTrade::camera`]).
    told: Option<MainEntity>,
}

/// The check that the pair's interior (the staged place, or the current one after a
/// crossing) is drawn: [`CENSUS_DELAY_SECS`] after the doorway shows it, after a crossing,
/// after the main camera's eye changes place and after the doorway stops showing it, and
/// every [`CENSUS_EVERY_SECS`] while it shows, its meshes are counted (under its root, the
/// pair's doors left out): on another place's layers or on none, hidden, in the main camera's
/// visible list, and in its frustum where the view should draw them (E's place, or X's
/// through the doorway) but not in its visible list; and of those in view, by the render
/// world ([`census_render`]), the ones drawn and the first step each other one misses. A mesh
/// in view not drawn stays so as long as it stays in view and unchanged (Bevy asks a mesh's
/// pipelines again only then; a pipeline still compiling aside): it is logged as a warning,
/// as are a mesh on another place's layers and one missing from the visible list
/// [design, #5771].
#[allow(clippy::type_complexity)]
fn census(
    view: Res<PlacedView>,
    (codes, trade, time, location, swaps): (Res<NvfPlaceLayers>, Res<Census>, Res<Time<Real>>, Option<Res<Location>>, Option<Res<SwapCount>>),
    camera: Query<(Entity, &VisibleEntities, &PlaceEye, &Frustum, &GlobalTransform, Option<&NvfPlaceMask>), With<FlyCam>>,
    roots: Query<(Entity, &PlaceRoot)>,
    (children, shapes, refs, parents): (Query<&Children>, Query<CensusShape, With<Mesh3d>>, Query<&RefVisual>, Query<&ChildOf>),
    mut clock: Local<CensusClock>,
) {
    let now = time.elapsed_secs_f64();
    let clock = &mut *clock;
    if let Some(c) = &clock.counted {
        let answer = trade.trade().answer.take_if(|(seq, _)| *seq == c.seq);
        if let Some((_, d)) = answer {
            report_census(c, &d, &parents, &refs);
            clock.counted = None;
        }
    }
    let Ok((camera, visible, eye, frustum, at, mask)) = camera.single() else { return };
    let told = view.row.then(|| MainEntity::from(camera));
    if clock.told != told {
        clock.told = told;
        trade.trade().camera = told;
    }
    let state = (view.phase, eye.staged, swaps.map_or(0, |s| s.0));
    let shown = view.phase == MaskPhase::Shown;
    let why = match clock.seen.replace(state) {
        Some((was, ..)) if shown && was != MaskPhase::Shown => Some(AS_SHOWN),
        Some((MaskPhase::Shown, ..)) if !shown => Some("the doorway no longer shows it"),
        Some((_, _, swaps)) if swaps != state.2 => Some("a crossing"),
        Some((_, e, _)) if e != state.1 => Some("the eye changed place"),
        _ => None,
    };
    if let Some(why) = why.filter(|_| view.pair.is_some()) {
        clock.due = Some((now + CENSUS_DELAY_SECS, why));
    } else if shown && clock.due.is_none() && now - clock.last >= CENSUS_EVERY_SECS {
        clock.due = Some((now, "while it shows"));
    }
    let Some((_, why)) = clock.due.filter(|&(at, _)| now >= at && clock.counted.is_none()) else { return };
    clock.due = None;
    clock.last = now;
    let interior = if view.staged_interior {
        view.staged
    } else if view.current_interior {
        view.current
    } else {
        return;
    };
    let Some((root, _)) = roots.iter().find(|(_, r)| code(r.slot) == interior) else { return };
    let pair = view.pair.unwrap_or_default();
    let in_view: EntityHashSet = visible.get(TypeId::of::<Mesh3d>()).iter().copied().collect();
    let place = if interior == view.staged { view.dest } else { location.as_deref().copied() };
    // Where the view should draw the interior: everywhere in the frustum as E's place; as X
    // only through the doorway while it shows and is not held.
    let e_code = if eye.staged { view.staged } else { view.current };
    let cone = mask.filter(|_| shown && interior != e_code && !(view.hold && interior == view.staged)).and_then(|m| Cone::of(&m.rows, at.translation()));
    let mut c = Counted { seq: clock.seq.wrapping_add(1), why, place, meshes: 0, elsewhere: 0, unplaced: 0, hidden: 0, in_view: 0, unseen: 0, unseen_named: Vec::new() };
    let mut ask = Vec::new();
    let stack = &mut clock.stack;
    stack.clear();
    stack.push(root);
    while let Some(e) = stack.pop() {
        if refs.get(e).is_ok_and(|r| r.0 == pair.0 || r.0 == pair.1) {
            continue;
        }
        if let Ok((layers, shown, aabb, world, unculled)) = shapes.get(e) {
            c.meshes += 1;
            let placed = codes.code(layers);
            match placed {
                0 => c.unplaced += 1,
                x if x != interior => c.elsewhere += 1,
                _ => {}
            }
            c.hidden += usize::from(!shown.get());
            if in_view.contains(&e) {
                c.in_view += 1;
                ask.push(MainEntity::from(e));
            } else if shown.get() && placed == interior {
                let affine = world.affine();
                let in_frustum = unculled || aabb.is_none_or(|b| frustum.intersects_obb(b, &affine, true, false));
                let wanted = interior == e_code || cone.as_ref().is_some_and(|k| aabb.is_none_or(|b| !k.misses(b, &affine)));
                if in_frustum && wanted {
                    c.unseen += 1;
                    if c.unseen_named.len() < CENSUS_SAMPLES {
                        c.unseen_named.push(e);
                    }
                }
            }
        }
        if let Ok(ch) = children.get(e) {
            stack.extend(ch.iter());
        }
    }
    clock.seq = c.seq;
    trade.trade().ask = Some(CensusAsk { seq: c.seq, camera: MainEntity::from(camera), meshes: ask, seen: false });
    clock.counted = Some(c);
}

/// What [`census`] reads of each mesh: its layers, whether it is shown, its box and where it
/// is drawn, and whether it is drawn unculled.
type CensusShape<'a> = (Option<&'a RenderLayers>, &'a InheritedVisibility, Option<&'a Aabb>, &'a GlobalTransform, Has<NoFrustumCulling>);

/// Log a census ([`census`]): its counts, the steps missed and a few meshes not drawn named by
/// their reference; warnings for meshes in view not drawn (but for the steps a mesh misses in
/// passing, [`PASSING`], and as the doorway first shows the interior materials being
/// prepared), for meshes on another place's layers and for meshes of its place missing from
/// the main camera's visible list.
fn report_census(c: &Counted, d: &Drawn, parents: &Query<&ChildOf>, refs: &Query<&RefVisual>) {
    let place = c.place.map_or_else(|| "the interior".to_string(), |p| format!("{p:?}"));
    // A mesh by the reference it is drawn for.
    let name = |e: Entity| {
        let r = std::iter::once(e).chain(parents.iter_ancestors(e)).find_map(|a| refs.get(a).ok());
        r.map_or_else(|| e.to_string(), |r| format!("0x{:08X}", r.0))
    };
    let missed: Vec<String> = STEPS.iter().zip(d.missing).filter(|&(_, n)| n > 0).map(|(step, n)| format!("{n} {step}")).collect();
    let named: Vec<String> = d.samples.iter().map(|(e, step)| format!("{} ({step})", name(*e))).collect();
    let not = if missed.is_empty() { String::new() } else { format!("; not drawn: {}, e.g. {}", missed.join(", "), named.join(", ")) };
    let unseen: Vec<String> = c.unseen_named.iter().map(|&e| name(e)).collect();
    info!(
        "seamless: placed view census of {place} ({}): {} meshes ({} on another place's layers, {} on none, {} hidden), {} in the main view ({} more in its frustum), {} drawn{not}",
        c.why, c.meshes, c.elsewhere, c.unplaced, c.hidden, c.in_view, c.unseen, d.drawn
    );
    if c.elsewhere > 0 {
        warn!("seamless: placed view: {} meshes of {place} are on another place's layers", c.elsewhere);
    }
    if c.unseen > 0 {
        warn!("seamless: placed view: {} meshes of {place} in the main camera's frustum are not in its visible list, e.g. {}", c.unseen, unseen.join(", "));
    }
    let lost: usize = d.missing.iter().enumerate().filter(|&(i, _)| !PASSING.contains(&i) && !(c.why == AS_SHOWN && PREPARING.contains(&i))).map(|(_, n)| n).sum();
    if lost > 0 {
        warn!("seamless: placed view: {lost} of the {} meshes of {place} in view are not drawn", c.in_view);
    }
}

/// The placed view (`--play` only: the staged place is nvf-play's).
pub struct PlacesPlugin;

impl Plugin for PlacesPlugin {
    fn build(&self, app: &mut App) {
        // In both worlds before anything is extracted: a mesh keeps the code it was extracted
        // with until it is extracted again.
        let codes = place_layers::place_codes();
        let trade = Census::default();
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(codes.clone()).insert_resource(trade.clone()).add_systems(Render, census_render.in_set(RenderSystems::Cleanup));
        }
        app.insert_resource(codes)
            .insert_resource(trade)
            .init_resource::<PlacedView>()
            .init_resource::<Whole>()
            // The main camera is a place-aware view; the scope's lens is given its own
            // (scope_view.rs).
            .register_required_components::<FlyCam, PlaceEye>()
            .add_systems(
                PostUpdate,
                (
                    update.before(place_layers::follow),
                    (eyes, drawn_whole.after(eyes).after(place_layers::tag).after(VisibilitySystems::CalculateBounds))
                        .after(update)
                        .after(TransformSystems::Propagate)
                        .before(VisibilitySystems::CheckVisibility),
                    cull.after(VisibilitySystems::CheckVisibility),
                    census.after(cull),
                ),
            );
        trace::build(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvf_play::doors::{DoorTiming, LEAF_SWING_SECS};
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
    /// does not change as the eye passes through, though each side takes its own door's opening
    /// (door B larger here, as the saloon's).
    #[test]
    fn an_eye_on_the_doorway_s_plane_sees_the_same_from_either_side() {
        let view = PlacedView { row: true, phase: MaskPhase::Shown, opening: opening(), staged_opening: Opening { half_width: 60.0, height: 240.0, ..opening() }, current: STREET, staged: ROOM, ..default() };
        let (current, staged) = (view.mask(false).rows(), view.mask(true).rows());
        let on = at(10.0, 150.0, 0.0);
        let (front, back) = (at(10.0, 150.0, 1e-3), at(10.0, 150.0, -1e-3));
        for p in round_the_doorway() {
            for code in [0, STREET, ROOM] {
                let seen = drawn(&current, on, p, code);
                assert_eq!(seen, drawn(&staged, on, p, code), "on P, {p} of {code}");
                assert_eq!(seen, drawn(&current, front, p, code), "just in front, {p} of {code}");
                assert_eq!(seen, drawn(&staged, back, p, code), "just behind, {p} of {code}");
            }
        }
    }

    /// A third-person eye still outside after the player walked in is in the street, staged
    /// now: nothing on screen changes; it sees the street round it and the room through the
    /// doorway only.
    #[test]
    fn a_crossing_changes_nothing_on_screen_for_an_eye_left_outside() {
        let a = opening();
        // After the crossing the room is current: door B's opening lies on A's, its front (the
        // room) behind A's plane.
        let b = Opening { n: -a.n, across: -a.across, ..a };
        let room = bounds([-200.0, -10.0, -500.0], [200.0, 300.0, -5.0]);
        let before = rows(false);
        // Far out in the street (the places' bounds: outside the room, current now), and just
        // outside the doorway (its side of P).
        for (eye, doorway) in [(at(30.0, 180.0, 250.0), false), (at(30.0, 180.0, 40.0), true)] {
            let (staged, by_doorway) = eye_place(&b, eye, |staged| (!staged).then(|| room.holds(eye)));
            assert!(staged && by_doorway == doorway, "the street, in the other role: {eye}");
            let after = Mask { opening: b, current: ROOM, staged: STREET, phase: MaskPhase::Shown, e_staged: staged, gap: LitGap::NONE, sun: STREET }.rows();
            for p in round_the_doorway() {
                for code in [STREET, ROOM] {
                    assert_eq!(drawn(&before, eye, p, code), drawn(&after, eye, p, code), "{p} of {code} from {eye}");
                }
            }
            assert!(drawn(&after, eye, at(200.0, 0.0, 100.0), STREET), "the street round it");
            assert!(drawn(&after, eye, at(0.0, 100.0, -200.0), ROOM), "the room through the doorway");
            assert!(!drawn(&after, eye, at(400.0, 100.0, -200.0), ROOM), "not behind the wall");
        }
    }

    /// A kill camera jumps into the room, or behind the building: E by the places' bounds.
    #[test]
    fn a_jumped_camera_is_in_the_room_only_within_its_bounds_behind_the_doorway() {
        let o = opening();
        // The street current, the room staged behind the doorway.
        let room = bounds([-200.0, -10.0, -500.0], [200.0, 300.0, -5.0]);
        let judge = |eye: Vec3| eye_place(&o, eye, |staged| staged.then(|| room.holds(eye)));
        assert_eq!(judge(at(0.0, 150.0, -200.0)), (true, false), "into the room");
        assert_eq!(judge(at(0.0, 150.0, -800.0)), (false, false), "behind the building, beyond the room");
        assert_eq!(judge(at(500.0, 150.0, 300.0)), (false, false), "out in the street");
        // From inside a house, the street staged: behind P is the street unless it lies within
        // the house (its walls poke past the door's plane).
        let house = bounds([-300.0, -10.0, -40.0], [300.0, 300.0, 600.0]);
        let judge = |eye: Vec3| eye_by_bounds(&o, eye, |staged| (!staged).then(|| house.holds(eye)));
        assert!(judge(at(0.0, 150.0, -300.0)), "out in the street");
        assert!(!judge(at(250.0, 150.0, -20.0)), "within the house's walls");
        assert!(!judge(at(0.0, 150.0, 200.0)), "in the house");
        // The bounds are asked for only behind P.
        assert!(!eye_by_bounds(&o, at(0.0, 150.0, 10.0), |_| panic!("asked for an eye in front")));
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

    /// In the doorway E is the place on the eye's side of P, whatever way the eye came (walked,
    /// carried by a crossing, swung round by a third-person camera); elsewhere the places'
    /// bounds say.
    #[test]
    fn in_the_doorway_the_eye_is_in_the_place_on_its_side_of_p() {
        let o = opening();
        let room = bounds([-200.0, -10.0, -500.0], [200.0, 300.0, -5.0]);
        let judge = |eye: Vec3| eye_place(&o, eye, |staged| staged.then(|| room.holds(eye)));
        assert_eq!(judge(at(0.0, 150.0, 10.0)), (false, true), "just outside");
        assert_eq!(judge(at(0.0, 150.0, -10.0)), (true, true), "just inside");
        assert_eq!(judge(at(0.0, 150.0, 0.0)), (false, true), "on P: in front");
        assert_eq!(judge(at(-78.0, 240.0, -60.0)), (true, true), "beside and above the opening, within its reach");
        assert_eq!(judge(at(0.0, 150.0, -70.0)), (true, false), "deeper in: within the room's box");
        assert_eq!(judge(at(300.0, 150.0, -10.0)), (false, false), "behind the wall beside the doorway, outside the room");
        assert_eq!(judge(at(300.0, 150.0, 10.0)), (false, false), "before the wall");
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
        assert_eq!(lit_gap(&o, Leaves::Hinged(1.0), 0.0), LitGap::NONE, "shut");
        let whole = lit_gap(&o, Leaves::Hinged(1.0), 1.0);
        assert!(whole.centre.abs() < 1e-4 && (whole.half_width - o.half_width).abs() < 1e-4, "standing open: all of O");
        let half = lit_gap(&o, Leaves::Hinged(1.0), 0.5);
        let cos = FRAC_PI_4.cos();
        assert!((half.half_width - o.half_width * (1.0 - cos)).abs() < 1e-4);
        assert!((half.centre - half.half_width + o.half_width).abs() < 1e-4, "from the free edge, away from the hinge");
        assert_eq!(lit_gap(&o, Leaves::Hinged(-1.0), 0.5), LitGap { centre: -half.centre, half_width: half.half_width }, "hinged on the other end");
        // A double door's two leaves, each on its own end: the gap opens from the middle,
        // between the two leaves' free edges.
        assert_eq!(lit_gap(&o, Leaves::Double, 0.0), LitGap::NONE, "a double door shut");
        let double = lit_gap(&o, Leaves::Double, 0.5);
        assert!(double.centre.abs() < 1e-6 && (double.half_width - half.half_width).abs() < 1e-4, "{double:?}");
        let leaf_reach = o.half_width * cos;
        assert!((double.centre + double.half_width - (o.half_width - leaf_reach)).abs() < 1e-4, "up to the free edge of the leaf on `+across`");
        // Light passes both doors: a single leaf beside a double door leaves what both leave
        // (at 45° they leave nothing straight through; nearer open, the part they share).
        assert_eq!(half.and(double), LitGap::NONE, "the single leaf's gap and the double's miss");
        let both = lit_gap(&o, Leaves::Hinged(1.0), 0.8).and(lit_gap(&o, Leaves::Double, 0.8));
        // The double door's leaf on `-across` reaches in to -hw(1-c), the single leaf (hinged on
        // `+across`) to hw(1-2c).
        let (hw, c) = (o.half_width, (0.8 * FRAC_PI_2).cos());
        let (lo, hi) = (-hw * (1.0 - c), hw * (1.0 - 2.0 * c));
        assert!((both.centre - (lo + hi) * 0.5).abs() < 1e-3 && (both.half_width - (hi - lo) * 0.5).abs() < 1e-3, "{both:?}");
        assert_eq!(half.and(LitGap::NONE), LitGap::NONE, "one door shut: none");
        // A load door's clock runs on the generated swing's timing: its pose is the clock's
        // share of it.
        let mut m = DoorMotion::new(false, LEAF_SWING_SECS, LEAF_SWING_SECS);
        assert_eq!(openness(&m), 0.0);
        m.set_open(true);
        m.update(LEAF_SWING_SECS * 0.5);
        assert!((openness(&m) - 0.5).abs() < 1e-6, "half its swing: half turned");
        m.update(LEAF_SWING_SECS * 0.25);
        assert!(openness(&m) > 0.8, "eased as the leaf is drawn: {}", openness(&m));
        m.update(2.0);
        assert_eq!(openness(&m), 1.0);
        // A door that plays its own Open and Close goes by their own ends.
        let mut played = DoorMotion::new(false, 2.0, 3.0);
        played.set_open(true);
        played.update(1.0);
        assert!((openness(&played) - 0.5).abs() < 1e-6, "half its own Open: {}", openness(&played));
        played.update(1.0);
        assert_eq!(openness(&played), 1.0);
        played.set_open(false);
        played.update(1.5);
        assert!((openness(&played) - 0.5).abs() < 1e-6, "half its own Close: {}", openness(&played));
        let mut doors = Doors::default();
        doors.register(1, true, DoorTiming::leaf());
        doors.register(2, false, DoorTiming::leaf());
        assert_eq!((pair_openness(&doors, 1, 1), pair_openness(&doors, 1, 2), pair_openness(&doors, 1, 3)), (1.0, 0.0, 0.0), "the less open; no clock: shut");
    }

    /// A body walking through the doorway and a tracer through it are drawn whole while they
    /// straddle P inside the doorway, holding both places' place layers (cast by the lights of
    /// both), until they are clear of it by `STRADDLE_RELEASE`; then given their own slot's
    /// layers back, and taken again only by crossing P.
    #[test]
    fn a_body_or_a_shot_across_the_doorway_is_drawn_whole_while_it_straddles() {
        let mut world = World::new();
        world.insert_resource(PlacedView { row: true, phase: MaskPhase::Shown, opening: opening(), current: STREET, staged: ROOM, ..default() });
        world.insert_resource(place_layers::place_codes());
        world.insert_resource(PlaceSlots { current: Slot::A, staged: Some(Slot::B) });
        world.init_resource::<Whole>();
        let mut schedule = Schedule::default();
        schedule.add_systems(drawn_whole);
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
        world.entity_mut(pete).insert(PlaceLayered(Slot::B));
        let holder = world.spawn((Straddler, Transform::default())).id();
        let tracer = world.spawn((Mesh3d::default(), cube, GlobalTransform::from_translation(at(0.0, 120.0, 0.0)), InheritedVisibility::VISIBLE, ChildOf(holder))).id();
        schedule.run(&mut world);
        let of = |world: &World, e: Entity| world.get::<RenderLayers>(e).cloned();
        let whole = || Some(RenderLayers::from_layers(&[0, 5, NO_MASK_LAYER]));
        assert_eq!((of(&world, front), of(&world, back)), (whole(), whole()));
        assert_eq!(of(&world, pete), whole());
        assert_eq!(of(&world, tracer), whole());
        assert_eq!(of(&world, wall), None, "across the wall, not the doorway");
        assert_eq!(world.resource::<NvfPlaceLayers>().code(world.get::<RenderLayers>(pete)), 0);
        let walk = |world: &mut World, (f, b): (f32, f32)| {
            world.entity_mut(front).insert(GlobalTransform::from_translation(at(0.0, 100.0, f)));
            world.entity_mut(back).insert(GlobalTransform::from_translation(at(0.0, 100.0, b)));
        };
        // In, 20 clear of P: still whole.
        walk(&mut world, (-30.0, -50.0));
        schedule.run(&mut world);
        assert_eq!((of(&world, front), of(&world, back)), (whole(), whole()), "not yet clear of the doorway");
        // 50 clear: its layers its own again (none).
        walk(&mut world, (-60.0, -80.0));
        schedule.run(&mut world);
        assert_eq!((of(&world, front), of(&world, back)), (None, None));
        assert_eq!(of(&world, pete), whole(), "still across");
        // Back at 20 clear: only crossing P takes it again.
        walk(&mut world, (-30.0, -50.0));
        schedule.run(&mut world);
        assert_eq!((of(&world, front), of(&world, back)), (None, None), "let go, it is taken again only across P");
        // The doorway no longer shows: everything given its own slot's layers back.
        world.resource_mut::<PlacedView>().phase = MaskPhase::Off;
        schedule.run(&mut world);
        assert_eq!((of(&world, pete), of(&world, tracer)), (Some(RenderLayers::layer(5)), None));
        assert!(world.resource::<Whole>().marked.is_empty());
    }

    /// Easy Pete walking through the open saloon door at noon (a frame trace, 2026-12-05):
    /// handed over to the room's root while he straddled P, his layers went from the street's
    /// place to the room's there, and the street sun's shadow of him went with them. While he
    /// straddles he holds both places' place layers, so the lights of both cast him on every
    /// frame, the hand-over's included (`place_layers::tag` leaves them), and once clear of the
    /// doorway he holds the room's alone.
    #[test]
    fn a_body_handed_over_while_it_straddles_casts_in_both_places_every_frame() {
        let mut world = World::new();
        world.insert_resource(PlacedView { row: true, phase: MaskPhase::Shown, opening: opening(), current: STREET, staged: ROOM, ..default() });
        world.insert_resource(place_layers::place_codes());
        world.insert_resource(PlaceSlots { current: Slot::A, staged: Some(Slot::B) });
        world.init_resource::<Whole>();
        let mut schedule = Schedule::default();
        schedule.add_systems((place_layers::tag, drawn_whole).chain());
        let street = world.spawn(PlaceRoot { slot: Slot::A }).id();
        let room = world.spawn(PlaceRoot { slot: Slot::B }).id();
        let cube = Aabb::from_min_max(Vec3::splat(-10.0), Vec3::splat(10.0));
        // The mark after the spawn, as `part` above: `RefVisual`'s hook settles it from the
        // simulation, which a test world lacks.
        let pete = world.spawn((Mesh3d::default(), RefVisual(9), cube, InheritedVisibility::VISIBLE, GlobalTransform::default(), ChildOf(street))).insert(ActorBoundsCandidate).id();
        // The street's lights (the sun) and the room's, by their place layers.
        let (street_lights, room_lights) = (RenderLayers::layer(Slot::A.place()), RenderLayers::layer(Slot::B.place()));
        let mut before: Option<RenderLayers> = None;
        // From 40 in front of P to 60 behind it, 4 units a frame; the box is 20 deep.
        for step in 0..=25u8 {
            let ahead = 40.0 - 4.0 * f32::from(step);
            if ahead == 0.0 {
                // The hand-over: his body goes on under the room's root, re-slotted.
                world.entity_mut(pete).insert((ChildOf(room), place_layers::Retag));
            }
            world.entity_mut(pete).insert(GlobalTransform::from_translation(at(0.0, 100.0, ahead)));
            schedule.run(&mut world);
            let l = world.get::<RenderLayers>(pete).cloned().unwrap_or_default();
            assert_eq!(l.intersects(&street_lights), ahead >= -40.0, "the street's lights cast him until he is clear inside: {ahead} {l:?}");
            assert_eq!(l.intersects(&room_lights), ahead <= 8.0, "the room's lights cast him from when he straddles: {ahead} {l:?}");
            assert_eq!(l.intersects(&RenderLayers::layer(NO_MASK_LAYER)), (-40.0..=8.0).contains(&ahead), "drawn whole: {ahead} {l:?}");
            if ahead == 0.0 {
                assert_eq!(Some(&l), before.as_ref(), "the hand-over changes nothing while he straddles");
            }
            before = Some(l);
        }
        assert_eq!(world.get::<PlaceLayered>(pete), Some(&PlaceLayered(Slot::B)));
        assert_eq!(world.get::<RenderLayers>(pete), Some(&room_lights));
    }

    /// The owner's door (2026-12-05: "when I open the door the door changes, the handle is in
    /// the wrong place"): door A's leaf, swung past P into the room, was cut where the doorway
    /// shows it and door B's leaf (lined up with it, another model) drawn there instead. While
    /// the pair shows, E's door is drawn whole and the other door leaves the view's visible
    /// list (its `ViewVisibility`, and so its shadows, untouched); they swap as E changes, and
    /// both are as they were once the doorway no longer shows.
    #[test]
    fn the_door_of_e_s_place_is_drawn_whole_and_the_other_door_is_not_drawn() {
        const DOOR_A: u32 = 0x0010_636F;
        const DOOR_B: u32 = 0x0010_618E;
        let mut world = World::new();
        let o = opening();
        world.insert_resource(PlacedView { row: true, phase: MaskPhase::Shown, pair: Some((DOOR_A, DOOR_B)), opening: o, staged_opening: o, current: STREET, staged: ROOM, ..default() });
        world.insert_resource(place_layers::place_codes());
        world.insert_resource(PlaceSlots { current: Slot::A, staged: Some(Slot::B) });
        world.init_resource::<Whole>();
        // Before anything is drawn: `RefVisual`'s hook fills it.
        world.init_resource::<VisualRootCache>();
        let mut schedule = Schedule::default();
        schedule.add_systems((drawn_whole, cull).chain());
        let cube = Aabb::from_min_max(Vec3::splat(-10.0), Vec3::splat(10.0));
        // A door: its holder (the reference) and its leaf's shape below it, swung behind P;
        // door B's in the room's slot (layer 5), lined up with A's.
        let mut door = |reference: u32, layers: Option<RenderLayers>| {
            let holder = world.spawn((RefVisual(reference), Transform::default())).id();
            let mut leaf = world.spawn((Mesh3d::default(), cube, GlobalTransform::from_translation(at(-40.0, 100.0, -40.0)), InheritedVisibility::VISIBLE, ChildOf(holder)));
            if let Some(l) = layers {
                leaf.insert(l);
            }
            leaf.id()
        };
        let (a_leaf, b_leaf) = (door(DOOR_A, None), door(DOOR_B, Some(RenderLayers::layer(5))));
        world.entity_mut(b_leaf).insert(PlaceLayered(Slot::B));
        // The room's bar, seen through the doorway.
        let bar = world.spawn((Mesh3d::default(), cube, GlobalTransform::from_translation(at(0.0, 100.0, -200.0)), InheritedVisibility::VISIBLE, RenderLayers::layer(5))).id();
        let camera = world.spawn((FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 }, PlaceEye::default(), GlobalTransform::from_translation(at(0.0, 150.0, 300.0)), NvfPlaceMask { rows: rows(false) }, VisibleEntities::default())).id();
        // A frame: everything in view, then what the view draws.
        let mut frame = |world: &mut World| {
            *world.get_mut::<VisibleEntities>(camera).unwrap().get_mut(TypeId::of::<Mesh3d>()) = vec![a_leaf, b_leaf, bar];
            schedule.run(world);
            world.get::<VisibleEntities>(camera).unwrap().get(TypeId::of::<Mesh3d>()).to_vec()
        };
        let of = |world: &World, e: Entity| world.get::<RenderLayers>(e).cloned();
        let whole = |l: &[usize]| Some(RenderLayers::from_layers(l));
        // From the street (E the current place): door A whole, door B not drawn.
        assert_eq!(frame(&mut world), vec![a_leaf, bar]);
        assert_eq!((of(&world, a_leaf), of(&world, b_leaf)), (whole(&[0, NO_MASK_LAYER]), Some(RenderLayers::layer(5))));
        // In the room (E the staged place): door B whole, door A not drawn.
        world.entity_mut(camera).insert((PlaceEye { staged: true, ..default() }, NvfPlaceMask { rows: rows(true) }, GlobalTransform::from_translation(at(0.0, 150.0, -100.0))));
        assert_eq!(frame(&mut world), vec![b_leaf, bar]);
        assert_eq!((of(&world, a_leaf), of(&world, b_leaf)), (None, whole(&[5, NO_MASK_LAYER])));
        // The doorway no longer shows: both doors as they were, nothing taken off the list.
        world.resource_mut::<PlacedView>().phase = MaskPhase::Off;
        assert_eq!(frame(&mut world), vec![a_leaf, b_leaf, bar]);
        assert_eq!((of(&world, a_leaf), of(&world, b_leaf)), (None, Some(RenderLayers::layer(5))));
        assert!(world.resource::<Whole>().marked.is_empty());
    }

    /// The owner's walk in and out (2026-12-05: "walk in, the building inside is not loaded";
    /// walking out, the world was not): a walked crossing fires the frame the eye passes P, so
    /// that frame the eye stands just inside the door arrived at. E is the place entered, the
    /// current one now, from that frame on: the room drawn round the eye and the street only
    /// through the doorway. E kept as the place left (relabelled at the crossing, then changed
    /// only by the eye's way through P) drew the place left round the eye instead.
    #[test]
    fn a_walked_crossing_puts_the_eye_in_the_place_entered() {
        let a = opening();
        // After the crossing door B's opening, the room's, lies on A's: its front the room.
        let b = Opening { n: -a.n, across: -a.across, ..a };
        let shown = |opening: Opening, (current, staged): (u32, u32), pair: (u32, u32)| PlacedView {
            row: true,
            phase: MaskPhase::Shown,
            pair: Some(pair),
            opening,
            staged_opening: opening,
            current,
            staged,
            current_interior: current == ROOM,
            staged_interior: staged == ROOM,
            ..default()
        };
        let mut world = World::new();
        world.insert_resource(shown(a, (STREET, ROOM), (1, 2)));
        world.init_resource::<SwapCount>();
        let mut schedule = Schedule::default();
        schedule.add_systems(eyes);
        let camera = world.spawn((FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 }, PlaceEye::default(), GlobalTransform::from_translation(at(0.0, 150.0, 30.0)))).id();
        let mut step = |world: &mut World, eye: Vec3| {
            world.entity_mut(camera).insert(GlobalTransform::from_translation(eye));
            schedule.run(world);
            (world.get::<PlaceEye>(camera).unwrap().staged, world.get::<NvfPlaceMask>(camera).map(|m| m.rows[3].w))
        };
        assert_eq!(step(&mut world, at(0.0, 150.0, 30.0)), (false, Some(0.0)), "in the street, before the doorway");
        assert_eq!(step(&mut world, at(0.0, 150.0, 0.13)), (false, Some(0.0)), "on the doorway's plane");
        // The crossing's frame: the eye 0.77 past P, the places' roles traded.
        world.insert_resource(shown(b, (ROOM, STREET), (2, 1)));
        world.resource_mut::<SwapCount>().0 += 1;
        assert_eq!(step(&mut world, at(0.0, 150.0, -0.77)), (false, Some(0.0)), "in the room, the current place now");
        let inside = at(0.0, 150.0, -150.0);
        assert_eq!(step(&mut world, inside), (false, Some(0.0)), "on into the room, past the doorway's depth");
        let r = world.get::<NvfPlaceMask>(camera).unwrap().rows;
        let bar = at(100.0, 100.0, -300.0);
        assert!(drawn(&r, inside, bar, ROOM) && !drawn(&r, inside, bar, STREET), "the room round the eye");
        assert!(drawn(&r, inside, at(0.0, 100.0, 300.0), STREET), "the street through the doorway");
        assert!(!drawn(&r, inside, at(400.0, 100.0, 300.0), STREET), "not through the wall");
        // Walking back out is the same crossing the other way.
        world.insert_resource(shown(a, (STREET, ROOM), (1, 2)));
        world.resource_mut::<SwapCount>().0 += 1;
        assert_eq!(step(&mut world, at(0.0, 150.0, 0.5)), (false, Some(0.0)), "in the street, the current place again");
    }

    /// The owner's third-person view from the doorway (2026-12-05: the flat backdrop round the
    /// player, neither place drawn): the camera orbits a player standing in the open doorway,
    /// its boom cut short by the building's front either side of the doorway, swinging through
    /// the room and the street. E is the place the eye stands in at every step, the room only
    /// with the eye behind P, so the street round an eye in it is drawn and the room's backdrop
    /// only through the doorway.
    #[test]
    fn a_third_person_eye_orbiting_a_player_in_the_doorway_is_in_the_place_it_stands_in() {
        let o = opening();
        let room = bounds([-200.0, -10.0, -500.0], [200.0, 300.0, -5.0]);
        let view = PlacedView { row: true, phase: MaskPhase::Shown, opening: o, staged_opening: o, current: STREET, staged: ROOM, ..default() };
        // The building's front: 10 thick on P, but for the doorway.
        let in_wall = |p: Vec3| {
            let q = p - o.origin;
            q.dot(o.n).abs() < 5.0 && !(q.dot(o.across).abs() < 45.0 && (0.0..210.0).contains(&q.dot(o.up())))
        };
        // The player's head in the doorway, 20 inside; the boom 170 long, cut short 15 before
        // the wall where it meets it.
        let head = at(0.0, 150.0, -20.0);
        let (mut in_room, mut in_street) = (0, 0);
        for step in 0..72 {
            let yaw = (step * 5) as f32 * std::f32::consts::PI / 180.0;
            for pitch in [-0.5f32, 0.0, 0.6] {
                let dir = (o.n * yaw.cos() + o.across * yaw.sin()) * pitch.cos() + o.up() * pitch.sin();
                let boom = (0..=340).map(|i| i as f32 * 0.5).find(|&s| in_wall(head + dir * s)).map_or(170.0, |s| (s - 15.0).max(0.0));
                let eye = head + dir * boom;
                let (staged, _) = eye_place(&view.doorway(), eye, |staged| staged.then(|| room.holds(eye)));
                let behind = (eye - o.origin).dot(o.n) < 0.0;
                assert_eq!(staged, behind, "the place the eye stands in: {eye} (yaw {}°, pitch {pitch})", step * 5);
                let r = view.mask(staged).rows();
                if staged {
                    in_room += 1;
                    assert!(drawn(&r, eye, eye - o.n * 30.0, ROOM), "the room round the eye: {eye}");
                } else {
                    in_street += 1;
                    let far = eye + dir * 1e4;
                    assert!(drawn(&r, eye, far, STREET) && !drawn(&r, eye, far, ROOM), "the street round the eye, never the room's backdrop: {eye}");
                    // Back past the player's head: through the doorway the boom came out by.
                    let beyond = head - dir * 100.0;
                    assert!(drawn(&r, eye, beyond, ROOM) && !drawn(&r, eye, beyond, STREET), "the room through the doorway: {eye}");
                }
            }
        }
        assert!(in_room > 50 && in_street > 50, "{in_room} eyes in the room, {in_street} in the street");
    }

    /// Seen from inside the room the doorway is door B's opening, the hole in the room's wall
    /// (the saloon's inside door is 128 wide and 175 high, its outside door 105 by 144): the
    /// street shows through all of it, not only within door A's frame, where the band above and
    /// beside it took the room's backdrop (2026-12-05). From the street it is door A's.
    #[test]
    fn each_view_sees_through_the_opening_of_its_own_place_s_door() {
        let a = Opening::of(&DoorFrame { origin: [0.0, 0.0, 0.0], n: [0.0, 1.0], half_width: 52.5, height: 144.0 });
        let b = Opening { half_width: 64.0 + OPENING_MARGIN, height: 175.0 + OPENING_MARGIN, ..a };
        let view = PlacedView { row: true, phase: MaskPhase::Shown, opening: a, staged_opening: b, current: STREET, staged: ROOM, ..default() };
        // A point of P above and beside door A's frame, within door B's.
        let on_p = a.origin + a.up() * 160.0 + a.across * 58.0;
        let (inside, outside) = (a.origin + a.up() * 120.0 - a.n * 150.0, a.origin + a.up() * 120.0 + a.n * 150.0);
        let beyond = |eye: Vec3| eye + (on_p - eye) * 3.0;
        let (from_room, from_street) = (view.mask(true).rows(), view.mask(false).rows());
        assert!(drawn(&from_room, inside, beyond(inside), STREET) && !drawn(&from_room, inside, beyond(inside), ROOM), "the street through the room's hole");
        assert!(drawn(&from_street, outside, beyond(outside), STREET) && !drawn(&from_street, outside, beyond(outside), ROOM), "the room only within the street's hole");
        let d = view.doorway();
        assert_eq!((d.half_width, d.height), (b.half_width, b.height), "what stands in the doorway: the larger");
    }

    /// Rule 9's end: a door that shows its far side before the staged place's pipelines are
    /// made holds it until none of its meshes waits for one, at most `HOLD_CAP_SECS`, once a
    /// pair; a door opened after a clean warming holds nothing. The count is the staged
    /// place's own once any of its meshes asked for a pipeline, else every pipeline compiling.
    #[test]
    fn the_far_side_is_held_while_its_pipelines_compile_once_a_pair() {
        let door = 0x0010_636F;
        let mut w = Warm::new((1, 2));
        let b = Slot::B;
        assert!(!w.hold(false, 5, 0.0, door, b), "shut: nothing held");
        assert!(w.hold(true, 5, 0.1, door, b) && w.hold(true, 3, 1.0, door, b), "shown while warming");
        assert!(!w.hold(true, 0, 1.2, door, b), "nothing compiling: the room shows");
        assert!(!w.hold(true, 4, 1.3, door, b), "held once a pair");
        let mut w = Warm { done: true, ..Warm::new((1, 2)) };
        assert!(w.hold(true, 2, 10.0, door, b) && w.hold(true, 2, 10.0 + HOLD_CAP_SECS - 0.01, door, b), "warmed under the cap");
        assert!(!w.hold(true, 2, 10.0 + HOLD_CAP_SECS, door, b), "never past the hold's cap");
        let mut w = Warm { done: true, ..Warm::new((1, 2)) };
        assert!(w.hold(true, 2, 0.0, door, b));
        assert!(!w.hold(true, 2, 0.1, 0x0010_618E, Slot::A), "a crossing: the place held is the eye's now");
        let mut w = Warm { done: true, ready: true, ..Warm::new((1, 2)) };
        assert!(!w.hold(true, 7, 0.0, door, b), "a clean warming (or one caught up) holds nothing");
        w.watched = Some(Watched { asked: 0, ..Watched::default() });
        assert_eq!(w.compiling(9), 9, "none of the staged meshes asked yet: every pipeline compiling");
        w.watched = Some(Watched { asked: 40, compiling: 3, drawable: 37 });
        assert_eq!(w.compiling(9), 3, "then the staged place's own");
    }

    /// The readiness gate's count (#5771): a warming that ended under its cap and caught up
    /// keeps the render world counting until every staged mesh that asked for a pipeline can be
    /// drawn. A count kept from the pipelines' last compile frame, a step still missing there,
    /// held every Walk scenario's `test aid: ready` for its whole minute.
    #[test]
    fn the_staged_meshes_are_counted_past_the_warming_until_all_can_be_drawn() {
        let count = |drawable| Some(Watched { asked: 40, compiling: 0, drawable });
        let mut w = Warm { done: true, ready: true, watched: count(39), ..Warm::new((1, 2)) };
        assert!(w.watches() && w.drawable() == Some(false), "caught up, one mesh still missing a step: counted on, not drawable");
        w.watched = count(40);
        assert!(!w.watches() && w.drawable() == Some(true), "all drawable: the count ends");
        let w = Warm { done: true, watched: count(40), ..Warm::new((1, 2)) };
        assert!(w.watches(), "not ready: counted on");
        let w = Warm { watched: Some(Watched::default()), ..Warm::new((1, 2)) };
        assert!(w.watches() && w.drawable().is_none(), "none asked yet: counted on, nothing to publish");
        let w = Warm { released: true, watched: count(39), ..Warm::new((1, 2)) };
        assert!(!w.watches(), "the hold gave up on them");
    }
}
