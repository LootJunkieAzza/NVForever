//! Static props wet by the rain in their own material (`graphics.rs` switch `advanced-weather`;
//! docs/design/weather-wind.md §4): every placed static, furniture, container, door, activator and
//! clutter shape near the camera takes the weather's film by its own porosity and, where sealed,
//! resting drops and beads running down its sides, in the NIF material before the lighting, and
//! owns its pixel, so the wet ground's screen-space composite (rain_wet.wesl) leaves it alone.
//!
//! Before: these shapes were wetted by the composite like any pixel, and their drops were guessed
//! from the depth buffer (rain_wet.wesl `wet_beads`, since removed): triangular holes where the
//! depth normal broke, drops painted onto the ground beside a truck. After: the drops lie on the
//! mesh's real normal in the model's own axes, so they stay on the object and on it alone.
//!
//! Sources [documented: Weick and Zhou, "Simulating Tropical Weather in Far Cry 6", GDC 2022;
//! E:\Modding\reports\Far-Cry-6-Weather-Implementation-Guide.md, cited as "guide NN"; no code
//! taken; numbers taken only where marked]:
//!
//! | Source | What is built from it | Where |
//! |---|---|---|
//! | slide 28 / guide 05: share final weather signals | one film (rain_wet.rs `RainWetness::film`) read by the ground and the props | [`publish`] |
//! | slides 33, 35 / guide 07: wetness = shadow factor x global WetnessFactor | film x the prop's exposure (4 bits in the tag) | [`exposure_at`], prop_wet.wesl `nvf_prop_apply` |
//! | slide 36 / guide 08: darken by porosity, sealed surfaces gloss | the composite's darkening by porosity, metal exempt | prop_wet.wesl `NVF_PROP_DARKEN` |
//! | slide 37 / guide 09: porosity from the existing smoothness | the composite's roughness curve, mirrored (tested) | prop_wet.wesl `nvf_prop_porosity` |
//! | slide 39 / guide 10: per-material presets carry the wet response | a per-shape [`Class`] from the dry material, in the tag | [`class_for`] |
//! | slide 40 / guide 11, "Material arithmetic": wet smoothness formula (0.9, 0.6, -0.6, 0.4, cap 0.9) | taken as shown [documented numbers] | prop_wet.wesl `nvf_prop_wet_rough` |
//! | slide 44 / guide 12: dynamic assets on own clocks, vehicles need several rays | drops on their own store and clock; 5 cover samples on a prop wider than [`CORNERS_FROM`] | [`PropWet::step_weather`], [`exposure_at`] |
//! | slides 48-50 / guide 15-17: streaks down vertical faces, droplets on upward faces, local space, reversed upside down, ID-phased droplets | live resting drops in two layers half a life apart and the gear's runs, world sizes on the model's axes | prop_wet.wesl `nvf_prop_drop_layer` (gear_wet.wesl `nvf_gear_runs`) |
//!
//! The talk gives props the static path only (film, no droplets; guide 15: droplets are for
//! weapons and vehicles). Drops on every sealed prop, fewer and smaller on middling ones, none on
//! porous ones, are an NVForever adaptation [design].
//!
//! - **Which shapes** ([`shape_wets`]): a shape spawned for a placed reference (`RefVisual`) that
//!   is no actor's (`LimbShape`), no first-person gear's (`GearPart`), no tree's or plant's
//!   (`TreePart`, `TreeBillboard`, `PlantLod`), not drawn-only far scenery (`DrawOnly`), whose
//!   material is lit and opaque or alpha-tested (gear_wet.rs `solid`) and none of skin, hair,
//!   eyes, foliage, plant, decal, refraction, first person, far LOD block; and not named as glass,
//!   a lens or a screen (gear_wet.rs `clear_part`: glass is left out for now). A uniform glow
//!   does not keep a shape out (a burning barrel's body, a lit sign's frame: [`prop_solid`]); the
//!   shader leaves its glowing texels dry. The material decides the look ([`class_for`]), never
//!   whether the shape is wet. Within [`TAG_RANGE`] of the camera (from the nearest point of the
//!   shape's world box), whatever its size: a bus stop or a building's shell too, since the
//!   shelter is asked per pixel in the material (prop_wet.wesl `nvf_prop_open`), so a porch stays
//!   dry under its own roof.
//! - **The tag** ([`tag`]): `TAG_BASE` (0x5057, not the gear's 0x4757 or the actors' 0x4157) in
//!   the high half; bits 0-3 the exposure quantised to 0..15, bit 4 the cover's metal class at the
//!   prop's top, bit 5 the test view, bits 6-7 the [`Class`], bit 8 [`WIDE_BIT`] (a shape wider
//!   than [`WIDE_FROM`]: its faces turned up stay the composite's, for puddles on ground meshes).
//!   Written only when its value changes.
//! - **Exposure** ([`exposure_at`]): the cover's level-aware answer (`RainCover::exposure_at_level`,
//!   along the streaks' slant, as the actors ask) [`LIFT`] above the shape's world top, the mean of
//!   five points on a wide shape; the part not known counted as [`UNKNOWN_OPEN`] (the composite's
//!   own); 0 indoors. In the shader it is the early-out (0: dry, no lookup) and the answer where
//!   the grid knows nothing; elsewhere each pixel asks the cover grid itself, off its face along
//!   the mesh's real normal, level-aware and soft over a texel (mesh view binding 63, bevy_pbr
//!   `NvfRainCoverView`, shared by [`share_cover`] from rain_cover_gpu.rs `CoverGpu`).
//! - **Round robin** ([`PropWet::sweep`]): at most [`SCAN_BUDGET`] shapes looked at a frame (one
//!   distance each) and at most [`SAMPLE_BUDGET`] of them sampled (one to five cover queries);
//!   a sampled shape keeps its tag unless its 4-bit exposure moved by more than [`HOLD_STEPS`].
//!   Only while it rains, the film is not dry or drops stand; dry, the tags stand as they are and
//!   nothing is looked at (a shape not yet tagged is the composite's, which draws nothing dry).
//! - **Amounts** ([`publish`]): the frame's globals carry no slot for the props, so three unused
//!   components of the actors' vector are taken (vendored bevy_render globals.rs `NvfActorWet::info`
//!   y, z, w, "unused"): y the weather's film, z the props' drops, w their clock. Written in `Last`,
//!   after actor_wet.rs's `track` (which writes its whole table, y and z 0 and w its own clock), and
//!   only where they differ. The actors' living drops run on the same `w`; while the props are off
//!   `w` is left as actor_wet.rs wrote it (actor_wet.rs `clock_step`).
//! - **Off**: Advanced weather off or `NVF_PROP_WET=0`: every tag this module wrote goes back to 0
//!   once, the lists are emptied, zeros published once; then no scan, query or write. The pipelines
//!   keep the def (it is set once at start, as the actors' is): one uniform test a pixel.
//! - **Reset**: another worldspace or a travel (rain_wet.rs `PlaceTrack`) dries the drops' store;
//!   the film is the composite's, which resets itself. Nothing is saved.
//!
//! Test aids: `NVF_PROP_WET` = `0` off, `full` or a number 0-1: film and drops held at it and every
//! tagged shape's exposure taken as whole. `NVF_PROP_WET_VIEW=kind`: tagged shapes drawn blue
//! (sealed), green (middling) or orange (porous), brighter the more open. Log lines: `prop wet:
//! N shape(s) tagged ...` on a change (at most every [`LOG_SECS`]), `prop wet: off (...)`, `prop
//! wet: reset (...)`, `prop wet: more than ... shapes`.
//!
//! Cost [design; counted, not measured]: CPU per frame at most 256 distance tests and 16 visits
//! (each 1 or 5 cover queries, a compare, at most one component write), the drops' store (two
//! exponentials); a shape spawned or given another material is classified once (an asset lookup,
//! a hash insert). GPU, in the main pass of every NIF shape a placed object can have: one uniform
//! test a pixel; with Advanced weather on, a tag read and a compare; on a tagged prop's pixel in
//! the rain about 40 ALU operations for the film and the shelter: four coarse level-aware walks of
//! the cover (each a layer read and up to 9 grid steps, some 40 to 80 texel loads in all, the reads
//! the composite no longer spends on an owned pixel); on a sealed or middling prop within 8 m, two
//! drop layers (two hashes each) and a run, and a few dozen more. No derivatives; one view binding
//! (63), no new pass.

use crate::fly::FlyCam;
use crate::gear_wet::{clear_part, parse_aid, Aid, GearPart, Store};
use crate::rain_cover::{RainCover, Surface};
use crate::rain_haze::RainField;
use crate::rain_wet::{Place, PlaceTrack, RainWetness};
use crate::sky::SkyState;
use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::camera::primitives::Aabb;
use bevy::mesh::MeshTag;
use bevy::pbr::NvfRainCoverView;
use bevy::prelude::*;
use bevy::render::globals::NvfActorWet;
use bevy::render::{Render, RenderApp, RenderSystems};
use nvf_assets::actor::{LimbShape, ShapeName};
use nvf_assets::nif_material::NifMaterial;
use nvf_play::phys::cells::Space;
use nvf_play::phys::PhysState;
use nvf_play::{DrawOnly, RefVisual};
use std::collections::HashMap;

const SHADER: Handle<Shader> = uuid_handle!("5e2a9c41-7b3d-4f08-a6e1-2c94d7b0f853");

/// The high half of a prop shape's mesh tag (prop_wet.wesl `NVF_PROP_TAG_BASE`); not gear_wet.rs's
/// or actor_wet.rs's `TAG_BASE`.
pub const TAG_BASE: u32 = 0x5057_0000;
/// The exposure's steps in the tag (bits 0-3).
pub const EXPOSURE_STEPS: u32 = 15;
/// The cover's metal class at the prop's top (bit 4).
pub const METAL_BIT: u32 = 0x10;
/// The test view (bit 5).
pub const VIEW_BIT: u32 = 0x20;
/// Where the [`Class`] sits (bits 6-7).
pub const CLASS_SHIFT: u32 = 6;
/// A wide shape (bit 8): its faces turned up stay the composite's (prop_wet.wesl
/// `nvf_prop_owns`), which lays puddles, ripples and runoff on them; its walls, roofs' edges and
/// undersides are the material's.
pub const WIDE_BIT: u32 = 0x100;
/// A shape whose world box reaches farther than this from its middle across (world units, about
/// 7 m) is wide: it may carry ground (a road piece, a courtyard, a porch's floor in a building's
/// shell) [design: a truck is some 300 across].
pub const WIDE_FROM: f32 = 500.0;
/// Shapes this near the camera are tagged (world units, 60 m; prop_wet.wesl `NVF_PROP_OWN_FAR`)
/// [design].
pub const TAG_RANGE: f32 = 4200.0;
/// A tagged shape is let go only past this (world units, 70 m) [design: hysteresis].
pub const UNTAG_RANGE: f32 = 4900.0;
/// At most this many shapes are looked at a frame (a distance each) [design].
pub const SCAN_BUDGET: usize = 256;
/// At most this many of them are sampled a frame (one to five cover queries each) [design].
pub const SAMPLE_BUDGET: usize = 16;
/// At most this many shapes are kept [design: a bound; a loaded exterior holds some thousands].
pub const MOST_SHAPES: usize = 32_768;
/// At most this many shapes wait for their material to load [design].
pub const PENDING_MOST: usize = 4096;
/// A shape wider than this (world units from its middle) is sampled at five points [design; after
/// guide 12, slide 44: larger vehicles need several rays; the count is ours].
pub const CORNERS_FROM: f32 = 100.0;
/// The corner samples lie this share of the way out to the box's corners [design].
pub const CORNER_INSET: f32 = 0.7;
/// The cover is asked this far above the shape's world top (world units) [design: as the
/// composite's lift off a surface, rain_wet.wesl COVER_LIFT_NORMAL].
pub const LIFT: f32 = 16.0;
/// A place the cover does not know counts this open (rain_wet.wesl `UNKNOWN_OPEN`, the
/// composite's own, so a prop beyond the grid is as wet as the ground beside it).
pub const UNKNOWN_OPEN: f32 = 0.8;
/// A sampled exposure moves the tag only when it lies more than this many steps from the step the
/// tag holds [design: more than half a step, so a value on a step's edge does not flicker].
pub const HOLD_STEPS: f32 = 0.6;
/// The drops' and runs' clock runs this fast in full rain (a unit a second) [design, from the
/// owner's play test: a drop lives 2.6 to 6.4 seconds then (prop_wet.wesl DROP_TURNS), beads run some
/// 6 to 30 cm a second on a steep face].
pub const CLOCK_RATE: f32 = 1.0;
/// With no rain falling the clock runs at this share of its pace, times the drops still standing,
/// so the last drops fade out and no new ones come [design; 0.1 before a play test: the drops
/// stood nearly still after the rain].
pub const CLOCK_IDLE: f32 = 0.25;
/// With no rain falling the props' drops dry this many times faster than the gear's (gear_wet.rs
/// `DROPS_DRY_SECS`: 45 s there, 15 s here) [design, from a play test: drops on cars and props
/// outlasted the shower by most of a minute].
pub const DRY_GAIN: f32 = 3.0;
/// The clock wraps here: gear_wet.wesl's drops turn a whole number of times a wrap, its runs
/// (whose wrap is a quarter of it) four times as many, and half as many at a middling shape's
/// half pace.
pub const CLOCK_WRAP: f64 = crate::gear_wet::DROP_WRAP;
/// A non-authored material this metallic or more is sealed [design, as actor_wet.rs METAL_FROM].
pub const METAL_FROM: f32 = 0.5;
/// A material this smooth or smoother (perceptual roughness) is sealed, this rough or rougher
/// porous [design: the composite's SEALED_ROUGH .. POROUS_ROUGH band, widened at the smooth end to
/// actor_wet.rs SEALED_BELOW].
pub const SEALED_BELOW: f32 = 0.35;
pub const POROUS_FROM: f32 = 0.7;
/// The tagged count is logged at most this often (seconds), on a change.
pub const LOG_SECS: f32 = 5.0;

/// prop_wet.wesl's constants that mirror other shaders' (the tests compare the texts).
#[cfg(test)]
pub mod wesl {
    /// rain_wet.wesl's.
    pub const SEALED_ROUGH: f32 = 0.25;
    pub const POROUS_ROUGH: f32 = 0.7;
    pub const SEALED_POROSITY: f32 = 0.15;
    pub const DARKEN: f32 = 0.4;
    pub const SIDE_WET: f32 = 0.35;
    pub const WIND_SIDE: f32 = 0.5;
    /// Slide 40's [documented: guide "Material arithmetic"].
    pub const WET_SMOOTH_SEALED: f32 = 0.9;
    pub const WET_SMOOTH_POROUS: f32 = 0.6;
    pub const SMOOTH_ADJUST_LOW: f32 = -0.6;
    pub const SMOOTH_ADJUST_HIGH: f32 = 0.4;
    pub const WET_SMOOTH_MOST: f32 = 0.9;
    /// gear_wet.wesl's.
    pub const DROP_ROUGH: f32 = 0.08;
    pub const STRONG_FROM: f32 = 0.08;
    pub const STRONG_TO: f32 = 0.3;
    pub const STRONG_KEEP: f32 = 0.75;
    pub const RIM_DARK: f32 = 0.45;
    pub const CAP_GREY: f32 = 0.16;
    pub const CAP_SHARE: f32 = 0.6;
    pub const GLOW_FROM: f32 = 0.02;
    pub const GLOW_TO: f32 = 0.15;
    /// Its own [design].
    pub const METAL_HINT_KEEP: f32 = 0.5;
    pub const MIDDLING_PACE: f32 = 0.5;
}

/// How a shape's material holds water (prop_wet.wesl `NVF_PROP_SEALED` .. `NVF_PROP_POROUS`): the
/// look, never whether it is wet [design; per-material wet response, after guide 10, slide 39].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Metal, paint, plastic, an environment-mapped finish: little darkening, gloss, full drops
    /// and running beads.
    Sealed = 1,
    /// Varnished wood, smooth stone, concrete, and any authored set (its texels decide): some
    /// darkening, fewer and smaller drops, short slow runs.
    Middling = 2,
    /// Raw wood, cloth, rough stone: darkening and a damp sheen only; water soaks in.
    Porous = 3,
}

/// Whether a placed shape named `shape` on material `m` takes the props' wetness at all (module
/// notes, "Which shapes").
pub fn shape_wets(shape: Option<&str>, m: &NifMaterial) -> bool {
    let s = &m.extension;
    prop_solid(m)
        && !s.first_person
        && !s.eye
        && !s.skin
        && !s.skin_body
        && !s.hair
        && s.facegen_offset.is_none()
        && !s.foliage
        && !s.plant_wind
        && !s.decal
        && !s.lod_terrain
        && !s.hard_edges
        && !shape.is_some_and(clear_part)
}

/// Whether material `m` is lit and solid enough to hold water: gear_wet.rs `solid` without its
/// whole-glow rule. A placed shape with a uniform emitted colour (a burning barrel's body, a lit
/// sign's frame) is still wet; prop_wet.wesl leaves its glowing texels dry by their emitted light
/// [hypothesis: the uniform glow rule is what kept the owner's burning barrel dry; not checked
/// against its model].
pub fn prop_solid(m: &NifMaterial) -> bool {
    let opaque = matches!(m.base.alpha_mode, AlphaMode::Opaque | AlphaMode::Mask(_) | AlphaMode::AlphaToCoverage);
    let s = &m.extension;
    !m.base.unlit && opaque && !s.refract && !s.pipboy_screen && !s.add_linear
}

/// The class of material `m` (module notes): from its dry values alone.
pub fn class_for(m: &NifMaterial) -> Class {
    let s = &m.extension;
    // An authored set's metallic and roughness are factors, not values (actor_wet.rs
    // `kind_for`): its texels decide the film; the drops take the middle course.
    let authored = nvf_assets::authored::is_authored(m);
    if (!authored && m.base.metallic >= METAL_FROM) || s.env_cube.is_some() || s.outfit_kind > 2.5 {
        return Class::Sealed;
    }
    if authored {
        return Class::Middling;
    }
    let rough = m.base.perceptual_roughness;
    if rough <= SEALED_BELOW {
        Class::Sealed
    } else if rough >= POROUS_FROM {
        Class::Porous
    } else {
        Class::Middling
    }
}

/// A prop shape's mesh tag: exposure step `q` (0..15), the cover's metal class at its top (which
/// also makes it [`Class::Sealed`]), the test view, its class.
pub fn tag(q: u32, metal: bool, view: bool, class: Class) -> u32 {
    let class = if metal { Class::Sealed } else { class };
    let metal_bit = if metal { METAL_BIT } else { 0 };
    let view_bit = if view { VIEW_BIT } else { 0 };
    TAG_BASE | q.min(EXPOSURE_STEPS) | metal_bit | view_bit | ((class as u32) << CLASS_SHIFT)
}

fn unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Exposure `e` (0..1) as a step 0..15, kept at `held` (the step the tag holds) unless `e` lies
/// more than [`HOLD_STEPS`] from it.
pub fn quantise(e: f32, held: Option<u32>) -> u32 {
    let v = unit(e) * EXPOSURE_STEPS as f32;
    match held {
        Some(q) if (v - q as f32).abs() <= HOLD_STEPS => q.min(EXPOSURE_STEPS),
        _ => (v.round() as u32).min(EXPOSURE_STEPS),
    }
}

/// A shape's world box: its middle and half extents (Bevy, world units).
pub fn world_box(gt: &GlobalTransform, aabb: &Aabb) -> (Vec3, Vec3) {
    let a = gt.affine();
    let centre = a.transform_point3(Vec3::from(aabb.center));
    let h = Vec3::from(aabb.half_extents);
    let m = a.matrix3;
    let half = Vec3::new(
        m.x_axis.x.abs() * h.x + m.y_axis.x.abs() * h.y + m.z_axis.x.abs() * h.z,
        m.x_axis.y.abs() * h.x + m.y_axis.y.abs() * h.y + m.z_axis.y.abs() * h.z,
        m.x_axis.z.abs() * h.x + m.y_axis.z.abs() * h.y + m.z_axis.z.abs() * h.z,
    );
    (centre, half)
}

/// The exposure of a shape whose world box has middle `centre` and half extents `half`, and
/// whether the cover's class over its top is metal (module notes, "Exposure"): 0 indoors,
/// [`UNKNOWN_OPEN`] with no cover at all.
pub fn exposure_at(cover: Option<&RainCover>, slant: Vec2, centre: Vec3, half: Vec3, indoors: bool) -> (f32, bool) {
    if indoors {
        return (0.0, false);
    }
    let Some(c) = cover else { return (UNKNOWN_OPEN, false) };
    let top = centre + Vec3::Y * (half.y + LIFT);
    let one = |p: Vec3| c.exposure_at_level(p, slant).share(UNKNOWN_OPEN);
    let mut sum = one(top);
    let mut n = 1.0;
    if Vec2::new(half.x, half.z).length() > CORNERS_FROM {
        for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            sum += one(top + Vec3::new(sx * half.x, 0.0, sz * half.z) * CORNER_INSET);
            n += 1.0;
        }
    }
    (unit(sum / n), c.surface(top.x, -top.z) == Surface::Metal)
}

/// A kept shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub entity: Entity,
    pub class: Class,
    /// The exposure step its tag holds; `None` untagged.
    pub q: Option<u32>,
    pub metal: bool,
}

/// What a visit found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// The shape is gone (or no longer ours): forget it.
    Gone,
    /// Looked at, not sampled.
    Looked,
    /// Sampled (counts against [`SAMPLE_BUDGET`]).
    Sampled,
}

/// Tag `t` with [`WIDE_BIT`] where the shape's world box reaches `radius` across from its
/// middle beyond [`WIDE_FROM`]; 0 (untag) stays 0.
pub fn widen(t: u32, radius: f32) -> u32 {
    if t != 0 && radius.is_finite() && radius > WIDE_FROM {
        t | WIDE_BIT
    } else {
        t
    }
}

/// The distance from `eye` to the nearest point of the world box with middle `centre` and half
/// extents `half` (0 inside it): a building's shell is in range where the camera is near its wall.
pub fn box_distance(eye: Vec3, centre: Vec3, half: Vec3) -> f32 {
    ((eye - centre).abs() - half).max(Vec3::ZERO).length()
}

/// One visit to `entry`, `distance` from the camera (its world box's nearest point): the tag to
/// write (0 to untag), if it changes, and whether the cover was sampled. Out of range: untagged
/// without a sample; any size is taken (the shelter is asked per pixel). Else `sample` gives the
/// exposure and the metal class; `held` (the aid) takes the exposure as whole.
pub fn visit(entry: &mut Entry, distance: f32, view: bool, held: bool, sample: impl FnOnce() -> (f32, bool)) -> (Option<u32>, bool) {
    let tagged = entry.q.is_some();
    let within = distance.is_finite() && (distance <= TAG_RANGE || (tagged && distance <= UNTAG_RANGE));
    if !within {
        if tagged {
            entry.q = None;
            return (Some(0), false);
        }
        return (None, false);
    }
    let (e, metal) = sample();
    let q = quantise(if held { 1.0 } else { e }, entry.q);
    let changed = entry.q != Some(q) || entry.metal != metal;
    entry.q = Some(q);
    entry.metal = metal;
    (changed.then_some(tag(q, metal, view, entry.class)), true)
}

/// The props' shapes, their drops and clock (module notes): the one owner of the props' water.
#[derive(Resource, Debug)]
pub struct PropWet {
    entries: Vec<Entry>,
    index: HashMap<Entity, usize>,
    cursor: usize,
    /// Shapes whose material had not loaded, looked at again each frame.
    pending: Vec<Entity>,
    /// The drops on a prop under open sky (the film is unused: the props take the composite's).
    pub store: Store,
    /// The drops' and runs' clock, within [`CLOCK_WRAP`].
    clock: f64,
    off: bool,
    /// It rains or something is wet: the round robin runs (dry, the tags stand as they are).
    active: bool,
    /// Classify every placed shape at the next frame (at start, and on again after off).
    rescan: bool,
    /// Said once: more than [`MOST_SHAPES`].
    full_told: bool,
}

impl Default for PropWet {
    fn default() -> Self {
        PropWet { entries: Vec::new(), index: HashMap::new(), cursor: 0, pending: Vec::new(), store: Store::DRY, clock: 0.0, off: false, active: false, rescan: true, full_told: false }
    }
}

impl PropWet {
    /// How many shapes are kept.
    pub fn kept(&self) -> usize {
        self.entries.len()
    }

    /// Shape `entity` of class `class` kept (or its class changed: then it is tagged afresh at
    /// its next visit). False when the list is full.
    pub fn keep(&mut self, entity: Entity, class: Class) -> bool {
        if let Some(&i) = self.index.get(&entity) {
            let e = &mut self.entries[i];
            if e.class != class {
                e.class = class;
                e.q = None;
            }
            return true;
        }
        if self.entries.len() >= MOST_SHAPES {
            return false;
        }
        self.index.insert(entity, self.entries.len());
        self.entries.push(Entry { entity, class, q: None, metal: false });
        true
    }

    /// Shape `entity` forgotten; its entry, if it was kept.
    pub fn forget(&mut self, entity: Entity) -> Option<Entry> {
        let i = self.index.get(&entity).copied()?;
        Some(self.remove_at(i))
    }

    fn remove_at(&mut self, i: usize) -> Entry {
        let e = self.entries.swap_remove(i);
        self.index.remove(&e.entity);
        if let Some(moved) = self.entries.get(i) {
            self.index.insert(moved.entity, i);
        }
        e
    }

    /// The next shapes in turn, each handed to `look`: at most [`SCAN_BUDGET`] (and no more than
    /// are kept), stopping after [`SAMPLE_BUDGET`] samples; a shape `look` finds gone is
    /// forgotten. Returns how many were looked at and sampled.
    pub fn sweep(&mut self, mut look: impl FnMut(&mut Entry) -> Seen) -> (usize, usize) {
        let total = self.entries.len().min(SCAN_BUDGET);
        let (mut scanned, mut sampled) = (0, 0);
        while scanned < total && sampled < SAMPLE_BUDGET && !self.entries.is_empty() {
            if self.cursor >= self.entries.len() {
                self.cursor = 0;
            }
            scanned += 1;
            let i = self.cursor;
            match look(&mut self.entries[i]) {
                // The last entry now stands at `i`: looked at next.
                Seen::Gone => {
                    self.remove_at(i);
                }
                Seen::Looked => self.cursor = i + 1,
                Seen::Sampled => {
                    sampled += 1;
                    self.cursor = i + 1;
                }
            }
        }
        (scanned, sampled)
    }

    /// `dt` seconds on with the rain `rain` (0..1) falling on the open: the drops' store and the
    /// clock (it runs while water stands, faster in rain, as the gear's streaks; gear_wet.rs
    /// `GearWet::step`).
    pub fn step_weather(&mut self, rain: f32, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let rain = unit(rain);
        // Dry air: the store's own law over DRY_GAIN times the time (exact at any frame rate).
        self.store = self.store.step(rain, false, if rain > 0.0 { dt } else { dt * DRY_GAIN });
        let flow = (CLOCK_IDLE + (1.0 - CLOCK_IDLE) * rain) * unit(self.store.drops);
        self.clock = (self.clock + f64::from(CLOCK_RATE * flow * dt)).rem_euclid(CLOCK_WRAP);
    }

    /// Off (`true`): every kept shape whose tag this module wrote, to be set back to 0 (the
    /// entities are pushed onto `untag`), every list emptied, the store dry. On again: everything
    /// classified afresh at the next frame.
    pub fn set_off(&mut self, off: bool, untag: &mut Vec<Entity>) {
        if self.off == off {
            return;
        }
        self.off = off;
        if off {
            untag.extend(self.entries.iter().filter(|e| e.q.is_some()).map(|e| e.entity));
            self.entries.clear();
            self.index.clear();
            self.pending.clear();
            self.cursor = 0;
            self.store = Store::DRY;
            self.active = false;
        } else {
            self.rescan = true;
        }
    }

    /// What the shaders get in the actors' vector's y, z, w: the weather's film `film`, the drops
    /// and the clock (the aid's value instead where held; zeros off).
    pub fn published(&self, film: f32, aid: Aid) -> Vec3 {
        if self.off || aid == Aid::Off {
            return Vec3::ZERO;
        }
        match aid {
            Aid::Held(v) => Vec3::new(unit(v), unit(v), self.clock as f32),
            _ => Vec3::new(unit(film), unit(self.store.drops), self.clock as f32),
        }
    }
}

static AID: std::sync::LazyLock<Aid> = std::sync::LazyLock::new(|| parse_aid(std::env::var("NVF_PROP_WET").ok().as_deref()));

/// The test view `NVF_PROP_WET_VIEW=kind` (module notes).
pub fn parse_view(value: Option<&str>) -> bool {
    value.map(|v| v.trim().to_ascii_lowercase()).as_deref() == Some("kind")
}

static VIEW: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| parse_view(std::env::var("NVF_PROP_WET_VIEW").ok().as_deref()));

pub struct PropWetPlugin;

impl Plugin for PropWetPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "prop_wet.wesl", |s, _| Shader::from_wesl(s, "embedded://nvforever/prop_wet.wesl"));
        nvf_assets::nif_material::enable_prop_wet();
        app.init_resource::<PropWet>()
            .init_resource::<NvfActorWet>()
            .add_systems(PostUpdate, (track.after(crate::rain_haze::follow_weather), classify.after(track), sweep.after(classify)))
            // After actor_wet.rs's `track` (PostUpdate), which writes its whole table.
            .add_systems(Last, publish);
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.init_resource::<NvfRainCoverView>().add_systems(Render, share_cover.in_set(RenderSystems::PrepareResources));
        }
    }
}

/// The cover grid's view (rain_cover_gpu.rs `CoverGpu`, made at the render world's start) handed
/// to the mesh view bind group (bevy_pbr `NvfRainCoverView`, binding 63) once it exists, and again
/// only if it is ever another: a compare of two ids a frame, no write after the first.
fn share_cover(cover: Option<Res<crate::rain_cover_gpu::CoverGpu>>, mut shared: ResMut<NvfRainCoverView>) {
    let Some(cover) = cover else { return };
    if shared.0.as_ref().map(|v| v.id()) != Some(cover.view.id()) {
        shared.0 = Some(cover.view.clone());
    }
}

/// A placed object's shape (module notes, "Which shapes"), before its material is looked at.
type Placed = (With<RefVisual>, With<Mesh3d>, Without<LimbShape>, Without<GearPart>, Without<DrawOnly>, Without<crate::shadow_rate::TreePart>, Without<crate::world::TreeBillboard>, Without<crate::plant_lod::PlantLod>);

/// What [`track`] keeps between frames.
#[derive(Default)]
struct Track {
    place: PlaceTrack,
    /// The game clock last frame (gear_wet.rs's rule for a wait).
    clock: Option<(Option<u64>, f64)>,
    off_told: Option<&'static str>,
    started: bool,
    /// The entities to untag on the way off, kept so nothing is allocated after.
    untag: Vec<Entity>,
}

/// Each frame: off with Advanced weather off or the aid's off (every tag back to 0, once), reset on
/// another world, the drops' store and clock stepped by the rain on the open at the camera.
#[allow(clippy::type_complexity)]
fn track(
    mut commands: Commands,
    (sky, field, phys, ground): (Option<Res<SkyState>>, Option<Res<RainField>>, Option<Res<PhysState>>, Option<Res<RainWetness>>),
    time: Res<Time<Virtual>>,
    (cams, tags): (Query<&GlobalTransform, With<FlyCam>>, Query<&MeshTag>),
    mut wet: ResMut<PropWet>,
    mut track: Local<Track>,
) {
    let aid = *AID;
    if !track.started {
        track.started = true;
        if aid != Aid::None {
            info!("test aid NVF_PROP_WET: prop wetness {aid:?}");
        }
        if *VIEW {
            info!("test aid NVF_PROP_WET_VIEW: tagged props drawn by their class (blue sealed, green middling, orange porous), brighter the more open");
        }
    }
    let off = if aid == Aid::Off {
        Some("NVF_PROP_WET=0")
    } else if !crate::wind_field::advanced() {
        Some("Advanced weather off")
    } else {
        None
    };
    let mut untag = std::mem::take(&mut track.untag);
    wet.set_off(off.is_some(), &mut untag);
    for e in untag.drain(..) {
        // Only a tag this module wrote goes back to 0.
        if tags.get(e).is_ok_and(|t| (t.value & 0xffff_0000) == TAG_BASE) {
            commands.entity(e).try_insert(MeshTag::new(0));
        }
    }
    track.untag = untag;
    if let Some(why) = off {
        if track.off_told != Some(why) {
            info!("prop wet: off ({why})");
            track.off_told = Some(why);
        }
        track.clock = None;
        return;
    }
    track.off_told = None;
    let skipped = sky.as_deref().map_or(0.0, |s| {
        let now = (s.clock_source(), s.clock_hours());
        let secs = crate::rain_wet::skipped_secs(track.clock, now, time.delta_secs());
        track.clock = Some(now);
        secs
    });
    let place = phys.as_deref().map(|p| Place { outdoors: matches!(p.space, Space::Exterior), worldspace: p.worldspace, travel: p.travel_serial });
    if place.is_some_and(|p| track.place.moved(p)) {
        info!("prop wet: reset (another world or a travel)");
        wet.store = Store::DRY;
    }
    let indoors = sky.as_deref().is_some_and(|s| s.interior.is_some()) || place.is_some_and(|p| !p.outdoors);
    // The rain alone: snow and ash wet nothing (rain_wet.rs).
    let rain = match cams.single().ok().map(GlobalTransform::translation) {
        Some(eye) if !indoors => field.as_deref().map_or(0.0, |f| sky.as_deref().map_or(0.0, crate::rain_streaks::rain_intensity) * f.share_at(eye)),
        _ => 0.0,
    };
    wet.step_weather(rain, time.delta_secs() + skipped);
    // The round robin runs while it rains or anything is wet (the aid holds it on).
    let film = ground.as_deref().map_or(0.0, |g| g.film);
    wet.active = rain > 0.0 || unit(film) > crate::gear_wet::GONE || !wet.store.gone() || matches!(aid, Aid::Held(_));
}

/// Each placed shape's class when it comes and when its material changes (all of them at start and
/// on again); a material not loaded yet is looked at again each frame. Nothing while off.
#[allow(clippy::type_complexity)]
fn classify(
    mut commands: Commands,
    mut wet: ResMut<PropWet>,
    materials: Res<Assets<NifMaterial>>,
    changed: Query<(Entity, &MeshMaterial3d<NifMaterial>, Option<&ShapeName>), (Placed, Changed<MeshMaterial3d<NifMaterial>>)>,
    all: Query<(Entity, &MeshMaterial3d<NifMaterial>, Option<&ShapeName>), Placed>,
    tags: Query<&MeshTag>,
    mut waiting: Local<Vec<Entity>>,
) {
    if wet.off {
        return;
    }
    let mut look = |wet: &mut PropWet, waiting: &mut Vec<Entity>, entity: Entity, material: &MeshMaterial3d<NifMaterial>, name: Option<&ShapeName>| {
        let Some(m) = materials.get(material.0.id()) else {
            if waiting.len() < PENDING_MOST {
                waiting.push(entity);
            }
            return;
        };
        if shape_wets(name.map(|n| n.0.as_str()), m) {
            if !wet.keep(entity, class_for(m)) && !wet.full_told {
                wet.full_told = true;
                info!("prop wet: more than {MOST_SHAPES} shapes kept; the rest stay the composite's");
            }
        } else if let Some(e) = wet.forget(entity) {
            if e.q.is_some() && tags.get(entity).is_ok_and(|t| (t.value & 0xffff_0000) == TAG_BASE) {
                commands.entity(entity).try_insert(MeshTag::new(0));
            }
        }
    };
    let wet: &mut PropWet = &mut wet;
    let waiting: &mut Vec<Entity> = &mut waiting;
    waiting.clear();
    if wet.rescan {
        wet.rescan = false;
        wet.pending.clear();
        for (entity, material, name) in &all {
            look(wet, waiting, entity, material, name);
        }
    } else {
        // The list's allocation is kept: taken, looked through, cleared and put back.
        let mut pending = std::mem::take(&mut wet.pending);
        for &entity in &pending {
            if let Ok((entity, material, name)) = all.get(entity) {
                look(wet, waiting, entity, material, name);
            }
        }
        pending.clear();
        wet.pending = pending;
        for (entity, material, name) in &changed {
            look(wet, waiting, entity, material, name);
        }
    }
    waiting.sort_unstable();
    waiting.dedup();
    wet.pending.extend(waiting.iter().copied());
}

/// What [`sweep`] keeps between frames.
#[derive(Default)]
struct Told {
    /// Seconds since the count was last logged.
    since: f32,
    /// Shapes tagged dry (step 0-4), partly open (5-10), open (11-15) when last logged.
    last: Option<[usize; 3]>,
}

/// The round robin (module notes): the next shapes looked at, the nearest within range sampled and
/// tagged where their step changed; the count logged on a change.
#[allow(clippy::type_complexity)]
fn sweep(
    mut commands: Commands,
    (sky, cover, wind, phys): (Option<Res<SkyState>>, Option<Res<RainCover>>, Option<Res<crate::wind_field::WindState>>, Option<Res<PhysState>>),
    time: Res<Time<Virtual>>,
    (cams, shapes, tags): (Query<&GlobalTransform, With<FlyCam>>, Query<(&GlobalTransform, Option<&Aabb>)>, Query<&MeshTag>),
    mut wet: ResMut<PropWet>,
    mut told: Local<Told>,
) {
    if wet.off || !wet.active {
        return;
    }
    let Some(eye) = cams.single().ok().map(GlobalTransform::translation) else { return };
    let indoors = sky.as_deref().is_some_and(|s| s.interior.is_some()) || phys.as_deref().is_some_and(|p| !matches!(p.space, Space::Exterior));
    let slant = crate::rain_cover::local_slant(sky.as_deref(), wind.as_deref());
    let held = matches!(*AID, Aid::Held(_));
    let view = *VIEW;
    wet.sweep(|entry| {
        let Ok((gt, aabb)) = shapes.get(entry.entity) else { return Seen::Gone };
        // A tag someone else wrote (a grass chunk's offset, a water plane's reference): not ours.
        let theirs = tags.get(entry.entity).is_ok_and(|t| t.value != 0 && (t.value & 0xffff_0000) != TAG_BASE);
        if theirs {
            return Seen::Gone;
        }
        // Bounds not worked out yet: looked at again next time round.
        let Some(aabb) = aabb else { return Seen::Looked };
        let (centre, half) = world_box(gt, aabb);
        let (write, sampled) = visit(entry, box_distance(eye, centre, half), view, held, || exposure_at(cover.as_deref(), slant, centre, half, indoors));
        let write = write.map(|t| widen(t, Vec2::new(half.x, half.z).length()));
        if let Some(t) = write {
            commands.entity(entry.entity).try_insert(MeshTag::new(t));
        }
        if sampled {
            Seen::Sampled
        } else {
            Seen::Looked
        }
    });
    told.since += time.delta_secs();
    if told.since >= LOG_SECS {
        told.since = 0.0;
        let mut counts = [0usize; 3];
        for e in wet.entries.iter() {
            match e.q {
                Some(q) if q <= 4 => counts[0] += 1,
                Some(q) if q <= 10 => counts[1] += 1,
                Some(_) => counts[2] += 1,
                None => {}
            }
        }
        if told.last != Some(counts) {
            info!(
                "prop wet: {} shape(s) tagged within {TAG_RANGE} units (exposure dry {}, part {}, open {}), {} kept",
                counts.iter().sum::<usize>(),
                counts[0],
                counts[1],
                counts[2],
                wet.kept(),
            );
            told.last = Some(counts);
        }
    }
}

/// The props' film, drops and clock into the actors' vector's unused y, z, w (module notes,
/// "Amounts"), only where they differ, so a frame that changes nothing marks nothing changed.
fn publish(wet: Res<PropWet>, ground: Option<Res<RainWetness>>, mut out: ResMut<NvfActorWet>) {
    let mut want = wet.published(ground.as_deref().map_or(0.0, |g| g.film), *AID);
    // Off, `w` stays the actors' own clock (actor_wet.rs `clock_step`), so their drops still
    // live; the props' zero film and drops skip them in the shader.
    if wet.off {
        want.z = out.info.w;
    }
    let now = Vec3::new(out.info.y, out.info.z, out.info.w);
    if now != want {
        out.info.y = want.x;
        out.info.z = want.y;
        out.info.w = want.z;
    }
}

/// prop_wet.wesl `nvf_prop_wet_rough`: the roughness slide 40's rule gives `rough` with porosity
/// `p` under the film `w`.
#[cfg(test)]
pub fn wet_rough(rough: f32, p: f32, w: f32) -> f32 {
    use wesl::*;
    let s = 1.0 - rough.clamp(0.0, 1.0);
    let base = WET_SMOOTH_SEALED + (WET_SMOOTH_POROUS - WET_SMOOTH_SEALED) * p.clamp(0.0, 1.0);
    let adjust = SMOOTH_ADJUST_LOW + (SMOOTH_ADJUST_HIGH - SMOOTH_ADJUST_LOW) * s.sqrt();
    let wet_s = (base + adjust).clamp(0.0, 1.0).min(WET_SMOOTH_MOST).max(s);
    1.0 - (s + (wet_s - s) * w.clamp(0.0, 1.0))
}

/// prop_wet.wesl `nvf_prop_porosity`.
#[cfg(test)]
pub fn porosity(rough: f32, metallic: f32, metal_hint: bool) -> f32 {
    use wesl::*;
    let t = ((rough - SEALED_ROUGH) / (POROUS_ROUGH - SEALED_ROUGH)).clamp(0.0, 1.0);
    let p = (SEALED_POROSITY + (1.0 - SEALED_POROSITY) * t * t * (3.0 - 2.0 * t)) * (1.0 - metallic.clamp(0.0, 1.0));
    if metal_hint {
        p * METAL_HINT_KEEP
    } else {
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::shader::ShaderDefVal;

    fn material(f: impl FnOnce(&mut NifMaterial)) -> NifMaterial {
        let mut m = NifMaterial { base: StandardMaterial::default(), extension: nvf_assets::nif_material::NifSurface::default() };
        m.base.emissive = LinearRgba::BLACK;
        m.base.metallic = 0.0;
        m.base.perceptual_roughness = 0.5;
        f(&mut m);
        m
    }

    fn entity(i: u32) -> Entity {
        Entity::from_raw_u32(i + 1).expect("an index")
    }

    /// The shader's tests that tell the three tags apart, on the CPU.
    fn prop_tagged(t: u32) -> bool {
        (t & 0xffff_0000) == TAG_BASE
    }
    fn gear_kind(t: u32) -> u32 {
        let kind = t & 0xffff;
        if (t & 0xffff_0000) == crate::gear_wet::TAG_BASE && (1..=3).contains(&kind) {
            kind
        } else {
            0
        }
    }
    fn actor_slot(t: u32) -> u32 {
        let slot = t & 0xff;
        if (t & 0xffff_0000) == crate::actor_wet::TAG_BASE && (1..=crate::actor_wet::SLOTS as u32).contains(&slot) {
            slot
        } else {
            0
        }
    }

    /// Which placed shapes take the props' wetness: every lit opaque or cut-out one, whatever it
    /// is made of; never glass, glows, blended or unlit ones, skin, hair, eyes, plants, decals,
    /// first-person or far LOD shapes. The material sets the class.
    #[test]
    fn the_classification_table() {
        let plain = material(|_| {});
        assert!(shape_wets(None, &plain) && shape_wets(Some("crate01"), &plain));
        assert!(!shape_wets(Some("WindowGlass"), &plain), "glass left out");
        assert!(!shape_wets(Some("screen"), &plain));
        for m in [
            material(|m| m.base.unlit = true),
            material(|m| m.base.alpha_mode = AlphaMode::Blend),
            material(|m| m.base.alpha_mode = AlphaMode::Add),
            material(|m| m.extension.first_person = true),
            material(|m| m.extension.eye = true),
            material(|m| m.extension.skin = true),
            material(|m| m.extension.skin_body = true),
            material(|m| m.extension.hair = true),
            material(|m| m.extension.foliage = true),
            material(|m| m.extension.plant_wind = true),
            material(|m| m.extension.decal = true),
            material(|m| m.extension.lod_terrain = true),
            material(|m| m.extension.hard_edges = true),
            material(|m| m.extension.refract = true),
        ] {
            assert!(!shape_wets(None, &m), "{:?}", m.extension.first_person);
        }
        assert!(shape_wets(None, &material(|m| m.base.alpha_mode = AlphaMode::Mask(0.5))), "cut-outs");
        // The look by the material, never the gate: a rough wooden cart wets too.
        assert_eq!(class_for(&material(|m| m.base.perceptual_roughness = 0.9)), Class::Porous);
        assert!(shape_wets(None, &material(|m| m.base.perceptual_roughness = 0.9)));
        assert_eq!(class_for(&material(|m| m.base.perceptual_roughness = 0.5)), Class::Middling);
        assert_eq!(class_for(&material(|m| m.base.perceptual_roughness = 0.2)), Class::Sealed);
        assert_eq!(class_for(&material(|m| m.base.metallic = 1.0)), Class::Sealed);
        assert_eq!(class_for(&material(|m| m.extension.env_cube = Some(Handle::default()))), Class::Sealed, "an environment-mapped finish");
        // The cover's metal class makes a shape sealed in its tag.
        assert_eq!((tag(9, true, false, Class::Porous) >> CLASS_SHIFT) & 3, Class::Sealed as u32);
        assert_eq!((tag(9, false, false, Class::Porous) >> CLASS_SHIFT) & 3, Class::Porous as u32);
    }

    /// Prop, gear and actor tags never read as one another, and 0 is none of them.
    #[test]
    fn the_three_tag_encodings_stay_apart() {
        use crate::actor_wet::Kind as A;
        use crate::gear_wet::Kind as G;
        let mut props = Vec::new();
        for q in 0..=EXPOSURE_STEPS {
            for metal in [false, true] {
                for view in [false, true] {
                    for class in [Class::Sealed, Class::Middling, Class::Porous] {
                        props.push(tag(q, metal, view, class));
                    }
                }
            }
        }
        for &t in &props {
            assert!(prop_tagged(t) && gear_kind(t) == 0 && actor_slot(t) == 0, "{t:08x}");
            assert_eq!(t & 15, (t & 15).min(EXPOSURE_STEPS));
        }
        for t in [G::Weapon.tag(), G::PipBoy.tag(), G::Skin.tag()] {
            assert!(!prop_tagged(t) && gear_kind(t) != 0 && actor_slot(t) == 0);
        }
        for kind in [A::Neutral, A::Cloth, A::Leather, A::Skin, A::Hair, A::Metal, A::Hide] {
            for slot in [0, 7, crate::actor_wet::SLOTS - 1] {
                let t = kind.tag(slot);
                assert!(!prop_tagged(t) && gear_kind(t) == 0 && actor_slot(t) != 0);
            }
        }
        assert!(!prop_tagged(0) && gear_kind(0) == 0 && actor_slot(0) == 0);
        assert_ne!(TAG_BASE, crate::gear_wet::TAG_BASE);
        assert_ne!(TAG_BASE, crate::actor_wet::TAG_BASE);
        // The fields as the shader reads them.
        let t = tag(11, true, true, Class::Middling);
        assert_eq!((t & 15, t & METAL_BIT != 0, t & VIEW_BIT != 0), (11, true, true));
        assert_eq!(tag(99, false, false, Class::Sealed) & 15, EXPOSURE_STEPS, "clamped");
    }

    /// Exposure to 16 steps; a step held until the value moves more than HOLD_STEPS from it; NaN
    /// and out of range bounded.
    #[test]
    fn exposure_quantisation_and_update_only_on_change() {
        assert_eq!((quantise(0.0, None), quantise(1.0, None), quantise(0.5, None)), (0, 15, 8));
        assert_eq!((quantise(f32::NAN, None), quantise(-3.0, None), quantise(7.0, None)), (0, 0, 15));
        // On a step's edge: no flicker.
        let edge = 7.5 / 15.0;
        assert_eq!(quantise(edge + 0.001, Some(7)), 7);
        assert_eq!(quantise(edge - 0.001, Some(8)), 8);
        assert_eq!(quantise(edge + 0.001, None), 8, "untagged: the nearest step");
        assert_eq!(quantise(8.7 / 15.0, Some(8)), 9, "moved past the hold");
        // A visit writes the tag only when the step or the metal class changes.
        let mut e = Entry { entity: entity(0), class: Class::Sealed, q: None, metal: false };
        let (w, s) = visit(&mut e, 100.0, false, false, || (1.0, false));
        assert_eq!((w, s), (Some(tag(15, false, false, Class::Sealed)), true));
        assert_eq!(visit(&mut e, 100.0, false, false, || (0.98, false)), (None, true), "same step: no write");
        assert_eq!(visit(&mut e, 100.0, false, false, || (0.98, true)).0, Some(tag(15, true, false, Class::Sealed)), "metal class changed");
        assert_eq!(visit(&mut e, 100.0, false, false, || (0.0, true)).0, Some(tag(0, true, false, Class::Sealed)));
        // Past the range (with hysteresis): untagged, no sample.
        assert_eq!(visit(&mut e, TAG_RANGE + 10.0, false, false, || (0.0, true)), (None, true), "a tagged shape in the hysteresis band is still sampled");
        assert_eq!(e.q, Some(0), "within the hysteresis band it stays");
        assert_eq!(visit(&mut e, UNTAG_RANGE + 1.0, false, false, || panic!("no sample")), (Some(0), false));
        assert_eq!(e.q, None);
        assert_eq!(visit(&mut e, TAG_RANGE + 10.0, false, false, || panic!("no sample")), (None, false), "not taken on in the band");
        assert_eq!(visit(&mut e, f32::NAN, false, false, || panic!("no sample")), (None, false));
        // The aid's held value takes the exposure as whole; the view bit rides on the tag.
        assert_eq!(visit(&mut e, 100.0, true, true, || (0.0, false)).0, Some(tag(15, false, true, Class::Sealed)));
    }

    /// Any size is taken, measured from the box's nearest point: a building's shell 20 m across
    /// whose wall is 5 m from the camera is in range, its middle 15 m away; a bus stop too.
    #[test]
    fn large_shapes_are_tagged_from_their_nearest_point() {
        let shell = (Vec3::new(0.0, 300.0, 0.0), Vec3::new(700.0, 300.0, 700.0));
        let eye = Vec3::new(1050.0, 100.0, 0.0);
        assert!((box_distance(eye, shell.0, shell.1) - 350.0).abs() < 1e-3);
        assert_eq!(box_distance(Vec3::new(10.0, 10.0, 10.0), shell.0, shell.1), 0.0, "inside: 0");
        let far_middle = Vec3::new(TAG_RANGE + 500.0, 300.0, 0.0);
        assert!(box_distance(far_middle, shell.0, shell.1) < TAG_RANGE && far_middle.distance(shell.0) > TAG_RANGE);
        let mut e = Entry { entity: entity(0), class: Class::Middling, q: None, metal: false };
        assert_eq!(visit(&mut e, box_distance(eye, shell.0, shell.1), false, false, || (0.6, false)).0, Some(tag(9, false, false, Class::Middling)));
        // Wide: its faces turned up stay the composite's (puddles on a road piece, a porch's
        // floor); the bit leaves the other fields as they were, and an untag stays 0.
        let t = tag(9, true, false, Class::Middling);
        assert_eq!(widen(t, WIDE_FROM + 1.0), t | WIDE_BIT);
        assert_eq!(widen(t, WIDE_FROM), t, "a truck is no ground");
        assert_eq!(widen(0, 1.0e4), 0);
        assert_eq!(((t | WIDE_BIT) & 15, ((t | WIDE_BIT) >> CLASS_SHIFT) & 3, prop_tagged(t | WIDE_BIT)), (9, Class::Sealed as u32, true));
        let source = include_str!("prop_wet.wesl");
        assert!(source.contains(&format!("const NVF_PROP_WIDE_BIT: u32 = {WIDE_BIT}u;")));
        assert!(source.contains("let ground = (tag & NVF_PROP_WIDE_BIT) != 0u && n.y > NVF_PROP_GROUND_UP * length(n);"));
        assert!(include_str!("../../nvf-assets/src/nif_material.wesl").contains("prop_owns = nvf_prop_owns(prop_tag, pbr_input.world_normal) && prop_lit_shape"));
        // A uniform glow no longer keeps a placed shape dry (its texels decide in the shader); the
        // gear's rule is unchanged.
        let barrel = material(|m| m.base.emissive = LinearRgba::rgb(1.0, 0.5, 0.1));
        assert!(shape_wets(Some("barrel01"), &barrel) && !crate::gear_wet::solid(&barrel));
    }

    /// The round robin is bounded: never more than SCAN_BUDGET looks or SAMPLE_BUDGET samples a
    /// frame, each shape looked at in turn, gone shapes forgotten, a small list not looked at
    /// twice in a frame.
    #[test]
    fn the_resample_budget() {
        let mut wet = PropWet::default();
        for i in 0..1000 {
            assert!(wet.keep(entity(i), Class::Middling));
        }
        assert!(wet.keep(entity(5), Class::Middling) && wet.kept() == 1000, "kept once");
        // Far shapes: looked at, not sampled.
        assert_eq!(wet.sweep(|_| Seen::Looked), (SCAN_BUDGET, 0));
        // Near shapes: the sample budget stops the frame.
        assert_eq!(wet.sweep(|_| Seen::Sampled), (SAMPLE_BUDGET, SAMPLE_BUDGET));
        // Every shape is looked at within ceil(N / SCAN_BUDGET) frames of far ones.
        let mut seen = std::collections::HashSet::new();
        for _ in 0..1000usize.div_ceil(SCAN_BUDGET) {
            wet.sweep(|e| {
                seen.insert(e.entity);
                Seen::Looked
            });
        }
        assert_eq!(seen.len(), 1000);
        // Gone shapes are forgotten and the index stays right.
        let even: std::collections::HashSet<Entity> = (0..1000).filter(|i| i % 2 == 0).map(entity).collect();
        let (scanned, _) = wet.sweep(|e| if even.contains(&e.entity) { Seen::Gone } else { Seen::Looked });
        assert!(scanned <= SCAN_BUDGET && wet.kept() < 1000);
        for (i, e) in wet.entries.iter().enumerate() {
            assert_eq!(wet.index.get(&e.entity), Some(&i));
        }
        let mut small = PropWet::default();
        for i in 0..3 {
            small.keep(entity(i), Class::Sealed);
        }
        assert_eq!(small.sweep(|_| Seen::Sampled), (3, 3), "three shapes, three visits");
        // The list is bounded.
        let mut full = PropWet::default();
        for i in 0..MOST_SHAPES as u32 {
            full.keep(entity(i), Class::Porous);
        }
        assert!(!full.keep(entity(MOST_SHAPES as u32), Class::Porous) && full.kept() == MOST_SHAPES);
        // A class change re-tags at the next visit.
        let mut one = PropWet::default();
        one.keep(entity(0), Class::Porous);
        one.entries[0].q = Some(5);
        one.keep(entity(0), Class::Sealed);
        assert_eq!((one.entries[0].class, one.entries[0].q), (Class::Sealed, None));
    }

    /// Off: every tag this module wrote handed back to be zeroed, nothing kept, zeros published,
    /// nothing looked at; on again: everything classified afresh.
    #[test]
    fn off_means_nothing_tagged() {
        let mut wet = PropWet::default();
        for i in 0..4 {
            wet.keep(entity(i), Class::Sealed);
        }
        wet.entries[1].q = Some(9);
        wet.entries[3].q = Some(0);
        wet.step_weather(1.0, 30.0);
        assert!(wet.published(0.7, Aid::None).y > 0.5);
        let mut untag = Vec::new();
        wet.set_off(true, &mut untag);
        // In whatever order: both, and no other.
        assert!(untag.len() == 2 && untag.contains(&entity(1)) && untag.contains(&entity(3)), "{untag:?}");
        assert_eq!((wet.kept(), wet.store), (0, Store::DRY));
        assert_eq!(wet.published(0.7, Aid::None), Vec3::ZERO, "off: zeros");
        assert_eq!(wet.sweep(|_| panic!("nothing looked at")), (0, 0));
        untag.clear();
        wet.set_off(true, &mut untag);
        assert!(untag.is_empty(), "once");
        wet.rescan = false;
        wet.set_off(false, &mut untag);
        assert!(wet.rescan, "on again: classified afresh");
        assert_eq!(wet.published(0.7, Aid::Off), Vec3::ZERO, "the aid's off");
        assert_eq!(wet.published(0.7, Aid::Held(0.4)).truncate(), Vec2::new(0.4, 0.4));
    }

    /// The drops' store and the clock do not depend on the frame rate; the clock stays in its wrap
    /// and stands still when dry.
    #[test]
    fn the_drops_are_frame_rate_independent() {
        let run = |fps: f32, secs: f32, rain: f32, wet: &mut PropWet| {
            for _ in 0..(fps * secs) as usize {
                wet.step_weather(rain, 1.0 / fps);
            }
        };
        let (mut a, mut b) = (PropWet::default(), PropWet::default());
        run(30.0, 20.0, 1.0, &mut a);
        run(144.0, 20.0, 1.0, &mut b);
        assert!((a.store.drops - b.store.drops).abs() < 1e-3 && a.store.drops > 0.9);
        run(30.0, 60.0, 0.0, &mut a);
        run(144.0, 60.0, 0.0, &mut b);
        assert!((a.store.drops - b.store.drops).abs() < 1e-3 && a.store.drops < 0.5);
        assert!((0.0..CLOCK_WRAP).contains(&a.clock));
        let mut dry = PropWet::default();
        run(60.0, 10.0, 0.0, &mut dry);
        assert_eq!(dry.clock, 0.0, "no water: no motion");
        // The wrap is whole for the drops (prop_wet.wesl: 40..99 turns a DROP_WRAP), the runs and a
        // middling shape's half-pace runs (gear_wet.wesl: 2 x (8..19) x 0.5 or 1 a STREAK_WRAP).
        assert_eq!(CLOCK_WRAP, crate::gear_wet::DROP_WRAP);
        assert_eq!(CLOCK_WRAP, f64::from(drops::DROP_WRAP));
        let half = CLOCK_WRAP * f64::from(wesl::MIDDLING_PACE) / crate::gear_wet::STREAK_WRAP;
        assert_eq!(half.fract(), 0.0);
        assert_eq!((half * 0.5 * 2.0).fract(), 0.0, "the slow speed at half pace turns whole too");
        // Full rain: the clock runs a unit a second, so a drop lives 2.6 to 6.4 seconds; after the
        // rain, at most CLOCK_IDLE of that, slowing as the drops go.
        let mut rain = PropWet::default();
        run(60.0, 30.0, 1.0, &mut rain);
        let before = rain.clock;
        run(60.0, 1.0, 1.0, &mut rain);
        let pace = rain.clock - before;
        assert!(pace > 0.95 && pace <= 1.0 + 1e-6, "{pace}");
        let (shortest, longest) = drops::lives(1.0);
        assert!(shortest >= 2.5 && longest <= 6.5, "{shortest} {longest}");
        let before = rain.clock;
        run(60.0, 1.0, 0.0, &mut rain);
        assert!(rain.clock - before <= f64::from(CLOCK_IDLE) + 1e-6, "nearly still once the rain stops");
    }

    /// prop_wet.wesl's drop life (`nvf_prop_drop_life`) and look over a life, on the CPU.
    mod drops {
        pub const DROP_WRAP: f32 = 256.0;
        pub const DROP_TURNS: u32 = 40;
        pub const DROP_TURNS_SPAN: u32 = 60;
        pub const DROP_BUD: f32 = 0.3;
        pub const DROP_GROW: f32 = 0.25;
        pub const DROP_FADE: f32 = 0.7;
        pub const DROP_CELL: f32 = 2.4;
        pub const DROP_SMALL: f32 = 0.2;
        pub const DROP_LARGE: f32 = 0.7;
        pub const RUN_SCALE: f32 = 2.5;
        pub const NEAR: f32 = 420.0;
        pub const FAR: f32 = 560.0;

        pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
            let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        }

        /// (through the life 0..1, which life modulo `turns`).
        pub fn life(clock: f32, turns: f32, phase: f32, layer: u32) -> (f32, u32) {
            let t = clock * turns / DROP_WRAP + phase + 0.5 * layer as f32;
            (t.fract(), (t.floor() as u32) % (turns as u32))
        }

        /// (the drop's radius share of its full size, how much it shows) at `life`.
        pub fn look(life: f32) -> (f32, f32) {
            let grow = DROP_BUD + (1.0 - DROP_BUD) * smooth(0.0, DROP_GROW, life);
            (grow, smooth(0.0, 0.02, life) * (1.0 - smooth(DROP_FADE, 1.0, life)))
        }

        /// The shortest and longest life in seconds at a clock rate of `rate` a second.
        pub fn lives(rate: f32) -> (f32, f32) {
            let most = (DROP_TURNS + DROP_TURNS_SPAN - 1) as f32;
            (DROP_WRAP / most / rate, DROP_WRAP / DROP_TURNS as f32 / rate)
        }

        /// gear_wet.wesl `nvf_gear_model_frame`'s scale for a face whose model axes are scaled
        /// `s1`, `s2` into the world: q in world units.
        pub fn frame_q(local: (f32, f32), s1: f32, s2: f32) -> (f32, f32) {
            (local.0 * s1, local.1 * s2)
        }
    }

    /// The drops live: each comes small, grows, sits and goes over its life; the next life is
    /// another (its count moves on, so its place and size are hashed anew); the two layers are half
    /// a life apart, so while one fades the other shows; the count holds over the clock's wrap.
    #[test]
    fn the_drops_change_over_the_clock_in_two_layers_out_of_phase() {
        use drops::*;
        for turns in [DROP_TURNS, DROP_TURNS + DROP_TURNS_SPAN / 2, DROP_TURNS + DROP_TURNS_SPAN - 1] {
            let turns = turns as f32;
            let life_secs = DROP_WRAP / turns;
            for phase in [0.0f32, 0.37, 0.93] {
                let (a, na) = life(10.0, turns, phase, 0);
                let (b, nb) = life(10.0, turns, phase, 1);
                let gap = (b - a).rem_euclid(1.0);
                assert!((gap - 0.5).abs() < 1e-4, "half a life apart: {a} {b}");
                assert!(na != nb || (a - b).abs() > 0.4, "the layers are not the same drop");
                // A life later the count has moved on: a new drop.
                let (_, later) = life(10.0 + life_secs, turns, phase, 0);
                assert_ne!(later, na, "{turns}: the next life is another drop");
                // Over the wrap: the life and the count go on as if it had not wrapped.
                let (w0, n0) = life(DROP_WRAP - 0.01, turns, phase, 0);
                let (w1, n1) = life(0.01, turns, phase, 0);
                let step = 0.02 * turns / DROP_WRAP;
                let expected = (w0 + step).fract();
                assert!((w1 - expected).abs() < 1e-3, "{turns} {phase}: {w0} {w1}");
                if w0 + step < 1.0 {
                    assert_eq!(n0, n1, "{turns} {phase}: the same drop across the wrap");
                }
            }
        }
        // Over a life: small at first, grown whole by a quarter, gone by its end.
        let (bud, first) = look(0.0);
        assert!(bud <= DROP_BUD + 1e-6 && first == 0.0, "appears, does not pop");
        assert!(look(0.01).0 < look(0.2).0 && look(0.3).0 > 0.999, "grows");
        assert!(look(0.5).1 > 0.99, "sits");
        assert!(look(0.85).1 < look(0.75).1 && look(0.999).1 < 0.01, "fades");
        // Out of phase: at any time one of the two layers shows.
        for i in 0..100 {
            let t = i as f32 / 100.0;
            let other = (t + 0.5).fract();
            assert!(look(t).1.max(look(other).1) > 0.5, "{t}: both layers dark at once");
        }
    }

    /// The drops and beads are world sizes: the model frame scales q by the instance's axes, so a
    /// face drawn at scale 1, 2 or 0.5 gets the same world cell, the same drop sizes in units; the
    /// sizes the owner asked for: drops 0.4 to 1.4 units across, beads 0.7 to 1.2 wide in lanes
    /// about 3 apart, trails 6 to 20; close-range detail to 6-8 m.
    #[test]
    fn the_drops_are_the_same_world_size_at_any_scale() {
        use drops::*;
        // A world place 10 units along the face: local 10 at scale 1, 5 at scale 2, 20 at 0.5.
        for (scale, local) in [(1.0f32, 10.0f32), (2.0, 5.0), (0.5, 20.0)] {
            let q = frame_q((local, local), scale, scale);
            assert!((q.0 - 10.0).abs() < 1e-5 && (q.1 - 10.0).abs() < 1e-5, "{scale}: {q:?}");
            assert_eq!((q.0 / DROP_CELL).floor(), (10.0f32 / DROP_CELL).floor(), "the same cell");
        }
        assert!((2.0 * DROP_SMALL - 0.4).abs() < 1e-6 && (2.0 * DROP_LARGE - 1.4).abs() < 1e-6);
        const { assert!(2.0 * DROP_LARGE < DROP_CELL, "a drop fits its cell") };
        use crate::gear_wet::runs::{RUN_COLUMN, RUN_RADIUS, RUN_RADIUS_LARGE, RUN_TRAIL};
        let (bead_small, bead_large) = (2.0 * RUN_RADIUS * RUN_SCALE, 2.0 * RUN_RADIUS_LARGE * RUN_SCALE);
        assert!(bead_small >= 0.5 && bead_large <= 1.25, "{bead_small} {bead_large}");
        let lane = RUN_COLUMN * RUN_SCALE;
        assert!((2.5..=4.5).contains(&lane), "{lane}");
        let trail = RUN_TRAIL * RUN_SCALE;
        assert!((6.0..=20.0).contains(&trail), "{trail}");
        assert!((NEAR / 70.0 - 6.0).abs() < 1e-6 && (FAR / 70.0 - 8.0).abs() < 1e-6);
    }

    /// Slide 40's wet roughness: never rougher, a raw porous surface keeps its roughness, a sealed
    /// one turns glossy, more water never less glossy; the porosity: metal 0, rough 1, the hint
    /// halves it.
    #[test]
    fn the_film_look() {
        for rough in [0.0f32, 0.1, 0.3, 0.5, 0.8, 1.0] {
            for p in [0.0f32, 0.15, 0.5, 1.0] {
                assert!((wet_rough(rough, p, 0.0) - rough).abs() < 1e-6, "dry: unchanged");
                let mut last = rough;
                for w in [0.25, 0.5, 1.0] {
                    let r = wet_rough(rough, p, w);
                    assert!(r <= last + 1e-6, "never rougher: {rough} {p} {w}");
                    last = r;
                }
            }
        }
        assert!(wet_rough(1.0, 1.0, 1.0) > 0.999, "raw porous: no polish (guide 08)");
        assert!(wet_rough(0.5, 0.0, 1.0) <= 0.1 + 1e-6, "sealed: glossy, at most 0.9 smooth");
        assert_eq!(porosity(0.1, 1.0, false), 0.0, "metal never darkens");
        assert!((porosity(1.0, 0.0, false) - 1.0).abs() < 1e-6);
        assert!((porosity(0.0, 0.0, false) - wesl::SEALED_POROSITY).abs() < 1e-6);
        assert!((porosity(1.0, 0.0, true) - wesl::METAL_HINT_KEEP).abs() < 1e-6);
    }

    #[test]
    fn the_test_aids() {
        assert!(parse_view(Some(" Kind ")) && !parse_view(Some("cells")) && !parse_view(None));
        assert_eq!(parse_aid(Some("0")), Aid::Off);
        assert_eq!(parse_aid(Some("full")), Aid::Held(1.0));
    }

    /// prop_wet.wesl's constants are the CPU's, the composite's and the gear's; the tag layout the
    /// same; the NIF shader tests the globals first, applies it before the lighting and writes the
    /// owner mark; the globals have the vector it reads.
    #[test]
    fn the_shader_has_the_same_constants() {
        let source = include_str!("prop_wet.wesl");
        let ours = |name: &str, value: f32| assert!(source.contains(&format!("const NVF_PROP_{name}: f32 = {value:?};")), "{name}");
        use wesl::*;
        for (name, value) in [
            ("SEALED_ROUGH", SEALED_ROUGH),
            ("POROUS_ROUGH", POROUS_ROUGH),
            ("SEALED_POROSITY", SEALED_POROSITY),
            ("DARKEN", DARKEN),
            ("SIDE_WET", SIDE_WET),
            ("WIND_SIDE", WIND_SIDE),
            ("WET_SMOOTH_SEALED", WET_SMOOTH_SEALED),
            ("WET_SMOOTH_POROUS", WET_SMOOTH_POROUS),
            ("SMOOTH_ADJUST_LOW", SMOOTH_ADJUST_LOW),
            ("SMOOTH_ADJUST_HIGH", SMOOTH_ADJUST_HIGH),
            ("WET_SMOOTH_MOST", WET_SMOOTH_MOST),
            ("DROP_ROUGH", DROP_ROUGH),
            ("STRONG_FROM", STRONG_FROM),
            ("STRONG_TO", STRONG_TO),
            ("STRONG_KEEP", STRONG_KEEP),
            ("RIM_DARK", RIM_DARK),
            ("CAP_GREY", CAP_GREY),
            ("CAP_SHARE", CAP_SHARE),
            ("GLOW_FROM", GLOW_FROM),
            ("GLOW_TO", GLOW_TO),
            ("METAL_HINT_KEEP", METAL_HINT_KEEP),
            ("MIDDLING_PACE", MIDDLING_PACE),
            ("OWN_FAR", TAG_RANGE),
        ] {
            ours(name, value);
        }
        // The composite's (rain_wet.wesl) and the gear's (gear_wet.wesl, gear_wet.rs) are these.
        let composite = include_str!("rain_wet.wesl");
        for (name, value) in [("SEALED_ROUGH", SEALED_ROUGH), ("POROUS_ROUGH", POROUS_ROUGH), ("SEALED_POROSITY", SEALED_POROSITY), ("DARKEN", DARKEN), ("SIDE_WET", SIDE_WET), ("WIND_SIDE", WIND_SIDE), ("UNKNOWN_OPEN", UNKNOWN_OPEN)] {
            assert!(composite.contains(&format!("const {name}: f32 = {value:?};")), "rain_wet.wesl {name}");
        }
        assert!(composite.contains("let porosity = mix(SEALED_POROSITY, 1.0, smoothstep(SEALED_ROUGH, POROUS_ROUGH, rough)) * (1.0 - metal);"), "one porosity rule");
        assert!(source.contains("let p = mix(NVF_PROP_SEALED_POROSITY, 1.0, smoothstep(NVF_PROP_SEALED_ROUGH, NVF_PROP_POROUS_ROUGH, rough)) * (1.0 - clamp(metallic, 0.0, 1.0));"));
        assert!(composite.contains("return mix(side, 1.0, smoothstep(0.0, 0.8, up)) * smoothstep(-0.5, -0.1, up);"));
        assert!(source.contains("return mix(side, 1.0, smoothstep(0.0, 0.8, up)) * smoothstep(-0.5, -0.1, up);"));
        let gear = include_str!("gear_wet.wesl");
        for (name, value) in [("DROP_ROUGH", DROP_ROUGH), ("STRONG_FROM", STRONG_FROM), ("STRONG_TO", STRONG_TO), ("STRONG_KEEP", STRONG_KEEP), ("RIM_DARK", RIM_DARK), ("CAP_GREY", CAP_GREY), ("CAP_SHARE", CAP_SHARE), ("GLOW_FROM", GLOW_FROM), ("GLOW_TO", GLOW_TO)] {
            assert!(gear.contains(&format!("const NVF_GEAR_{name}: f32 = {value:?};")), "gear_wet.wesl {name}");
        }
        assert_eq!(DROP_ROUGH, crate::gear_wet::DROP_ROUGH);
        assert!(gear.contains("let life = fract(clock * turns / NVF_GEAR_DROP_WRAP + k.x);"), "the drops' wrap the clock's");
        // The tag layout.
        assert!(source.contains(&format!("const NVF_PROP_TAG_BASE: u32 = 0x{TAG_BASE:08x}u;")));
        assert!(source.contains(&format!("const NVF_PROP_EXPOSURE_MASK: u32 = {EXPOSURE_STEPS}u;")));
        assert!(source.contains(&format!("const NVF_PROP_METAL_BIT: u32 = {METAL_BIT}u;")));
        assert!(source.contains(&format!("const NVF_PROP_VIEW_BIT: u32 = {VIEW_BIT}u;")));
        assert!(source.contains(&format!("const NVF_PROP_CLASS_SHIFT: u32 = {CLASS_SHIFT}u;")));
        for (name, class) in [("SEALED", Class::Sealed), ("MIDDLING", Class::Middling), ("POROUS", Class::Porous)] {
            assert!(source.contains(&format!("const NVF_PROP_{name}: u32 = {}u;", class as u32)), "{name}");
        }
        assert!(source.contains(&format!("return f32(tag & NVF_PROP_EXPOSURE_MASK) / {:?};", EXPOSURE_STEPS as f32)));
        assert!(!source.contains("dpdx") && !source.contains("fwidth") && !source.contains("globals.nvf"), "no derivatives, no globals");
        // Live drops (the CPU twin `drops`): their constants, the life line, two layers on one grid
        // half a life apart, a new hash a life, world sizes on the model frame.
        {
            use drops::*;
            for (name, value) in [("DROP_WRAP", DROP_WRAP), ("DROP_BUD", DROP_BUD), ("DROP_GROW", DROP_GROW), ("DROP_FADE", DROP_FADE), ("DROP_CELL", DROP_CELL), ("DROP_SMALL", DROP_SMALL), ("DROP_LARGE", DROP_LARGE), ("RUN_SCALE", RUN_SCALE), ("NEAR", NEAR), ("FAR", FAR)] {
                ours(name, value);
            }
            assert!(source.contains(&format!("const NVF_PROP_DROP_TURNS: u32 = {DROP_TURNS}u;")));
            assert!(source.contains(&format!("const NVF_PROP_DROP_TURNS_SPAN: u32 = {DROP_TURNS_SPAN}u;")));
        }
        assert!(source.contains("let t = clock * turns / NVF_PROP_DROP_WRAP + phase + 0.5 * f32(layer);"));
        assert!(source.contains("return vec2<f32>(fract(t), f32(u32(floor(t)) % u32(turns)));"));
        assert!(source.contains("let p = nvf_gear_hash(c, NVF_PROP_DROP_SEED + 1u + layer + 2u * u32(life.y));"), "a new drop a life");
        assert!(source.contains("let r = radius * mix(NVF_PROP_DROP_BUD, 1.0, smoothstep(0.0, NVF_PROP_DROP_GROW, life.x));"));
        assert!(source.contains("let shown = smoothstep(0.0, 0.02, life.x) * (1.0 - smoothstep(NVF_PROP_DROP_FADE, 1.0, life.x));"));
        assert!(source.contains("let a = nvf_prop_drop_layer(frame.q, fall, 0u, amount, amounts.z, place.footprint);"));
        assert!(source.contains("let b = nvf_prop_drop_layer(frame.q, fall, 1u, amount, amounts.z, place.footprint);"));
        assert!(!source.contains("MIDDLING_SIZE"), "one world size on every shape");
        let gear_frame = include_str!("gear_wet.wesl");
        assert!(gear_frame.contains("return NvfGearFrame(q * vec2<f32>(s1, s2), w1 / max(s1, 1.0e-6), w2 / max(s2, 1.0e-6), select(0.0, 1.0, ok));"), "the frame in world units: drops::frame_q");
        // Shelter per pixel: the view binding, read by the level-aware coarse walk, four taps, the
        // tag's exposure as the early-out and the fallback.
        assert!(source.contains("@group(0) @binding(63) var nvf_rain_cover: texture_2d<f32>;"));
        assert_eq!(source.matches("nvf_rain_shelter_level_coarse(nvf_rain_cover, at + ").count(), 4);
        assert!(source.contains("return clamp(mix(shape, mean.x, smoothstep(0.0, NVF_RAIN_STALE, mean.y)), 0.0, 1.0);"));
        assert!(source.contains("if !(exposure > 0.0) {"), "a wholly sheltered shape: no lookup");
        assert!(source.contains("let drops = clamp(amounts.y, 0.0, 1.0) * open * keep * (1.0 - under);"), "no drops on a face turned down");
        let view_bindings = include_str!("../../vendor/bevy_pbr/src/render/mesh_view_bindings.rs");
        assert!(view_bindings.contains("(63, texture_2d(TextureSampleType::Float { filterable: false })),"));
        assert!(view_bindings.contains("entries = entries.extend_with_indices(((63, rain_cover),));"));
        let pipeline = include_str!("../../nvf-assets/src/nif_material.wesl");
        assert!(pipeline.contains("@if(NVF_PROP_WET && !PREPASS_PIPELINE) import nvforever::prop_wet::"), "never in the prepass, whose layout has no binding 63");
        let globals = include_str!("../../vendor/bevy_render/src/globals.wesl");
        assert!(globals.contains("nvf_actor_info: vec4<f32>,"));
        let material = include_str!("../../nvf-assets/src/nif_material.wesl");
        assert!(material.contains("@if(NVF_PROP_WET && !PREPASS_PIPELINE) if globals.nvf_weather.x > 0.5 {"), "Advanced weather off: one uniform test");
        assert!(material.contains("let prop_out = nvf_prop_apply(prop_tag, globals.nvf_actor_info.yzw, globals.nvf_wind, prop_in, prop_place);"));
        assert!(material.contains("if prop_owns && out.color.a > -0.5 { out.color.a = NVF_WET_ACTOR_MARK; }"), "the owner's mark");
        let apply = material.find("let prop_out = nvf_prop_apply(").expect("applied");
        assert!(material.find("let actor_out = nvf_actor_apply(").unwrap() < apply, "after the actors', after the dry values");
        assert!(apply < material.find("out.color = apply_pbr_lighting(pbr_input);").unwrap(), "before the lighting");
        assert_eq!(nvf_assets::nif_material::PROP_WET_DEF, "NVF_PROP_WET");
    }

    /// The NIF shader's own source without the props' lines.
    fn without_props(source: &str) -> String {
        let mut out = String::new();
        let mut depth = 0i32;
        let braces = |l: &str| l.matches('{').count() as i32 - l.matches('}').count() as i32;
        for line in source.lines() {
            if depth > 0 {
                depth += braces(line);
                continue;
            }
            if line.trim_start().starts_with("@if(NVF_PROP_WET") {
                depth = braces(line).max(0);
                continue;
            }
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    /// nif_material.wesl composes with the props' def (alone and beside the actors'), and without
    /// it is declaration for declaration the shader with the props' lines taken out.
    #[test]
    fn the_nif_shader_composes_with_the_props_and_is_unchanged_without_it() {
        use crate::mesh_blend_shader_tests::{compose, declaration_difference, declarations, nif_defs, sources, vendored_modules};
        use nvf_assets::nif_surface_blend::HeightLayout;
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut modules = vendored_modules();
        let root = manifest.join("../nvf-assets/src");
        sources(&root, "nvf_assets", &root, &mut modules);
        modules.push(("embedded://nvforever/terrain_weights.wesl".into(), include_str!("terrain_weights.wesl").into()));
        modules.push(("embedded://nvforever/gear_wet.wesl".into(), include_str!("gear_wet.wesl").into()));
        modules.push(("embedded://nvforever/actor_wet.wesl".into(), include_str!("actor_wet.wesl").into()));
        modules.push(("embedded://nvforever/rain_cover.wesl".into(), include_str!("rain_cover.wesl").into()));
        modules.push(("embedded://nvforever/prop_wet.wesl".into(), include_str!("prop_wet.wesl").into()));
        let entry = "embedded://nvf_assets/nif_material.wesl";
        let original = modules.iter().find(|(p, _)| p == entry).map(|(_, s)| s.clone()).expect("nif_material.wesl");
        let stripped = without_props(&original);
        assert_ne!(stripped, original);
        let mut before = modules.clone();
        before.iter_mut().find(|(p, _)| p == entry).unwrap().1 = stripped;
        for bindless in [false, true] {
            for soft in [false, true] {
                let base = nif_defs(bindless, false, false, soft, HeightLayout::STORED);
                let key = format!("bindless={bindless} soft={soft}");
                let off = declarations(&compose(&modules, entry, &base));
                if let Some(d) = declaration_difference(&off, &declarations(&compose(&before, entry, &base))) {
                    panic!("{key}: without the def the shader is not the one without the props; {d}");
                }
                for with_actor in [false, true] {
                    let mut defs = base.clone();
                    defs.push(nvf_assets::nif_material::PROP_WET_DEF.into());
                    if with_actor {
                        defs.push(ShaderDefVal::from(nvf_assets::nif_material::ACTOR_WET_DEF));
                    }
                    let on = compose(&modules, entry, &defs);
                    assert!(declaration_difference(&declarations(&on), &off).is_some(), "{key} actor={with_actor}: the def changes the shader");
                }
            }
        }
    }
}
