//! The placed view's trace (seamless doors, #5771; docs/design/seamless-doors.md §8a
//! "Tracing"). With the places' debug log on (`RUST_LOG=info,nvforever::places=debug`; add
//! `nvf_play::seamless::swap=debug` for the swap's own line) one line is logged per frame,
//! from [`FRAMES`] frames before to [`FRAMES`] frames after each of these:
//! - a crossing;
//! - a change of the placed view's phase (warming, shown, off) or of its hold;
//! - a change of the place the main camera's eye is in;
//! - a change of the directional lights that cast shadows;
//! - a change of what is drawn whole across the doorway (an actor or a shot straddling it,
//!   and its layers).
//!
//! With the level off its systems do not run (a run condition), so it costs nothing.
//!
//! `NVF_SEAMLESS_TRACE_SHOTS=<folder>` (with the trace on) also saves frames as
//! `<folder>/f<frame>.png`, numbered by the trace line's frame: every traced frame, and
//! every frame with the doorway showing the staged place while the eye stands within
//! [`SHOT_REACH`] of it or something straddles it. A measuring aid: a screenshot a frame slows
//! the frames down.
//!
//! At info level, once each time the doorway starts showing a pair (whatever the debug log):
//! `seamless: placed view through door 0x… open: the staged place's lamps light the floor past
//! it up to <p> % (0x<lamp>, to <u> units past the sill); the current place's up to <q> % (…)`,
//! or `light no floor past it`: how much of one lamp's light each place sends through the
//! whole opening onto the other place's floor ([`floor_light`]), the measure of rule 4's light
//! through the doorway that the smoke scenario seamless-door-light checks.

use super::{cull, MaskPhase, Opening, PlaceEye, PlacedView, Whole};
use crate::fly::FlyCam;
use crate::imagespace::place_grade::{PlaceBlend, PlaceGrade};
use crate::place_backdrop::PlaceBackdrop;
use crate::place_layers::{PlaceRoot, PlaceSlots};
use crate::sky::{StagedSun, Sun};
use crate::world::{StagedRoot, WorldRoot};
use bevy::camera::visibility::{RenderLayers, ViewVisibility, VisibilitySystems, VisibleEntities};
use bevy::diagnostic::FrameCount;
use bevy::ecs::entity::EntityHashMap;
use bevy::light::{Cascades, NvfPlaceLayers};
use bevy::log::tracing;
use bevy::pbr::{HoldDirectionalShadowMaps, HoldLightShadowMaps};
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use bevy::render::view::NvfPlaceMask;
use nvf_play::seamless::SwapCount;
use nvf_play::RefVisual;
use std::any::TypeId;
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write;
use std::path::PathBuf;
use std::sync::LazyLock;

/// The frames traced before and after each change.
pub const FRAMES: usize = 10;

/// How near the doorway (game units from its plane, and beyond its opening's edges) the eye
/// stands for `NVF_SEAMLESS_TRACE_SHOTS` to save a frame: about half a second's walk either
/// side.
pub const SHOT_REACH: f32 = 48.0;

/// How far past the doorway's plane, and beyond the opening's sides, [`floor_light`] looks at
/// the floor on the other side (game units).
pub const FLOOR_REACH: f32 = 128.0;
pub const FLOOR_SIDE: f32 = 64.0;

/// The most of one lamp's light that reaches the floor past a doorway ([`floor_light`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloorLight {
    /// The share of the lamp's light at the floor's brightest point: lights.rs's attenuation,
    /// 1 − d²/r², 0 at the lamp's range.
    pub share: f32,
    /// How far past the doorway's plane its light on that floor ends.
    pub reach: f32,
    /// The lamp's reference.
    pub lamp: Option<u32>,
}

/// Of `lamps` (where, range, reference) on the side `side` of opening `o` (+1 in front, −1
/// behind), the one that lights the floor on the other side most through the whole opening
/// (the doors open): the floor taken at the sill's level, within [`FLOOR_REACH`] of the plane
/// and [`FLOOR_SIDE`] beside the opening, each lamp as a point light (a spot's cone not looked
/// at), with no shadows. `None` when no lamp lights any of it.
pub fn floor_light(o: &Opening, side: f32, lamps: impl IntoIterator<Item = (Vec3, f32, Option<u32>)>) -> Option<FloorLight> {
    let up = o.up();
    let mut best: Option<FloorLight> = None;
    for (at, range, lamp) in lamps {
        let q = at - o.origin;
        let depth = q.dot(o.n) * side;
        let nearest = o.origin + o.across * q.dot(o.across).clamp(-o.half_width, o.half_width) + up * q.dot(up).clamp(-o.below, o.height);
        if depth <= 0.0 || at.distance(nearest) >= range {
            continue;
        }
        let (mut share, mut reach) = (0.0f32, 0.0f32);
        let half = o.half_width + FLOOR_SIDE;
        for i in 0..=(2.0 * half / 4.0) as i32 {
            for j in 0..(FLOOR_REACH / 2.0) as i32 {
                let t = 1.0 + 2.0 * j as f32;
                let floor = o.origin + o.across * (-half + 4.0 * i as f32) - o.n * (side * t);
                if !o.within(at + (floor - at) * (depth / (depth + t)), 0.0) {
                    continue;
                }
                let lit = 1.0 - at.distance_squared(floor) / (range * range);
                if lit > 0.0 {
                    share = share.max(lit);
                    reach = reach.max(t);
                }
            }
        }
        if share > 0.0 && best.is_none_or(|b| share > b.share) {
            best = Some(FloorLight { share, reach, lamp });
        }
    }
    best
}

/// The point and spot lights with what [`tell_light_through`] reads: their place, range, where,
/// reference, and whether they are shown at all.
type LampRefs<'w, 's> = Query<
    'w,
    's,
    (Option<&'static RenderLayers>, Option<&'static PointLight>, Option<&'static SpotLight>, &'static GlobalTransform, Option<&'static RefVisual>, &'static InheritedVisibility),
    Or<(With<PointLight>, With<SpotLight>)>,
>;

/// Once each time the doorway starts showing a pair (a crossing turns the pair round, so
/// again): how far each place's lamps light the floor past it with the doors open, through
/// the opening a view from the current place holds ([`floor_light`]; module notes).
fn tell_light_through(view: Option<Res<PlacedView>>, codes: Option<Res<NvfPlaceLayers>>, lamps: LampRefs, mut told: Local<Option<(u32, u32)>>) {
    let Some(view) = view.filter(|v| v.phase == MaskPhase::Shown) else {
        *told = None;
        return;
    };
    let (Some(pair), Some(codes)) = (view.pair, codes) else { return };
    if *told == Some(pair) {
        return;
    }
    *told = Some(pair);
    let codes: &NvfPlaceLayers = &codes;
    let of = |code: u32| {
        lamps.iter().filter(move |(layers, p, s, _, _, shown)| {
            code != 0 && shown.get() && codes.code(*layers) == code && p.map(|p| p.intensity).or(s.map(|s| s.intensity)).is_some_and(|i| i > 0.0)
        })
        .filter_map(|(_, p, s, at, r, _)| Some((at.translation(), p.map(|p| p.range).or(s.map(|s| s.range))?, r.map(|r| r.0))))
    };
    let says = |f: Option<FloorLight>| match f {
        Some(f) => format!("up to {:.0} % ({}, to {:.0} units past the sill)", f.share * 100.0, f.lamp.map_or_else(|| "a light".into(), |l| format!("0x{l:08X}")), f.reach),
        None => "light no floor past it".into(),
    };
    let staged = floor_light(&view.opening, -1.0, of(view.staged));
    let current = floor_light(&view.opening, 1.0, of(view.current));
    let staged_says = match staged {
        Some(_) => format!("light the floor past it {}", says(staged)),
        None => says(None),
    };
    info!(target: "nvforever::places", "seamless: placed view through door 0x{:08X} open: the staged place's lamps {staged_says}; the current place's {}", pair.0, says(current));
}

/// Whether the places' debug log is on.
fn tracing_on() -> bool {
    tracing::enabled!(target: "nvforever::places", tracing::Level::DEBUG)
}

/// `NVF_SEAMLESS_TRACE_SHOTS`: where traced frames are saved (made if missing).
static SHOTS_DIR: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
    let dir = PathBuf::from(std::env::var_os("NVF_SEAMLESS_TRACE_SHOTS").filter(|v| !v.is_empty())?);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        warn!("NVF_SEAMLESS_TRACE_SHOTS: {}: {e}", dir.display());
    }
    Some(dir)
});

/// Each place-aware view's visible meshes before and after [`cull`] this frame.
#[derive(Resource, Default)]
struct Culled(EntityHashMap<(usize, usize)>);

fn count_before(views: Query<(Entity, &VisibleEntities), With<PlaceEye>>, mut culled: ResMut<Culled>) {
    culled.0.clear();
    for (e, v) in &views {
        culled.0.insert(e, (v.get(TypeId::of::<Mesh3d>()).len(), 0));
    }
}

fn count_after(views: Query<(Entity, &VisibleEntities), With<PlaceEye>>, mut culled: ResMut<Culled>) {
    for (e, v) in &views {
        if let Some(c) = culled.0.get_mut(&e) {
            c.1 = v.get(TypeId::of::<Mesh3d>()).len();
        }
    }
}

/// What tells a change: the crossings, the phase and hold, the place of the main camera's eye
/// (staged, its code), the directional lights casting (with their place codes), and what is
/// drawn whole (by reference, its layers).
#[derive(Clone, PartialEq, Default)]
struct Key {
    swaps: u32,
    phase: MaskPhase,
    hold: bool,
    eye: Option<(bool, u32)>,
    suns: Vec<(Entity, u32)>,
    whole: BTreeMap<u32, Vec<usize>>,
}

impl Key {
    /// What changed from `was`, for the line.
    fn changes(&self, was: &Key) -> Vec<&'static str> {
        [
            (self.swaps != was.swaps, "crossed"),
            (self.phase != was.phase, "phase"),
            (self.hold != was.hold, "hold"),
            (self.eye != was.eye, "eye"),
            (self.suns != was.suns, "suns"),
            (self.whole != was.whole, "whole"),
        ]
        .into_iter()
        .filter_map(|(changed, what)| changed.then_some(what))
        .collect()
    }
}

/// What the trace keeps between frames.
#[derive(Default)]
struct Trace {
    /// The last frames' lines while no change is near.
    before: VecDeque<String>,
    /// Frames still to trace after the last change.
    after: usize,
    key: Option<Key>,
    /// The main camera's pose last frame.
    camera: Option<(Vec3, Quat)>,
}

/// A heading (degrees) of an axis in Bevy's ground plane.
fn heading(axis: Vec3) -> f32 {
    axis.x.atan2(-axis.z).to_degrees()
}

/// A pose, short: where, and the heading of its x axis (a world root: its turn about up).
fn root_pose(t: &GlobalTransform) -> String {
    let p = t.translation();
    let x = t.affine().matrix3.x_axis;
    format!("({:.0},{:.0},{:.0})>{:.1}", p.x, p.y, p.z, heading(Vec3::new(x.z, 0.0, -x.x)))
}

/// A view's pose, short: where, its heading and pitch.
fn view_pose(t: &GlobalTransform) -> String {
    let p = t.translation();
    let f = t.forward().as_vec3();
    format!("({:.1},{:.1},{:.1}) h{:.1} p{:.1}", p.x, p.y, p.z, heading(f), f.y.clamp(-1.0, 1.0).asin().to_degrees())
}

/// A set of layers, short.
fn layer_list(l: Option<&RenderLayers>) -> Vec<usize> {
    l.map_or_else(|| vec![0], |l| l.iter().collect())
}

/// The world roots (as drawn), their slots and which is staged.
type Roots<'w, 's> = Query<'w, 's, (&'static GlobalTransform, &'static PlaceRoot, Has<StagedRoot>), Or<(With<WorldRoot>, With<StagedRoot>)>>;
/// The main camera: pose, E, mask, grade, temporal anti-aliasing.
type MainView<'w, 's> = Query<'w, 's, (Entity, &'static GlobalTransform, &'static PlaceEye, Option<&'static NvfPlaceMask>, Option<&'static PlaceGrade>, Option<&'static crate::taa::TemporalAa>), With<FlyCam>>;
/// The directional lights: what they are, their layers and cascades.
type Suns<'w, 's> = Query<'w, 's, (Entity, &'static DirectionalLight, &'static GlobalTransform, Option<&'static RenderLayers>, Option<&'static Cascades>, Has<Sun>, Has<StagedSun>)>;
/// The point and spot lights: which cast, and the staged place's that could light through the
/// doorway (where, how far they reach, whether the views see them, so cluster them).
type Lamps<'w, 's> = Query<
    'w,
    's,
    (Entity, Option<&'static RenderLayers>, Option<&'static PointLight>, Option<&'static SpotLight>, &'static GlobalTransform, &'static ViewVisibility),
    Or<(With<PointLight>, With<SpotLight>)>,
>;
/// What a mesh drawn whole is drawn for: its layers, its ancestors and their references.
type WholeParts<'w, 's> = (Query<'w, 's, Option<&'static RenderLayers>, With<Mesh3d>>, Query<'w, 's, &'static ChildOf>, Query<'w, 's, &'static RefVisual>);

/// The frame's line, kept or logged (module notes), and the frame saved
/// (`NVF_SEAMLESS_TRACE_SHOTS`). In `Last`: everything of the frame is as it is drawn.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn record(
    mut commands: Commands,
    (frame, view, slots, swaps, codes): (Res<FrameCount>, Res<PlacedView>, Res<PlaceSlots>, Option<Res<SwapCount>>, Res<NvfPlaceLayers>),
    (blend, anchor, culled, whole): (Option<Res<PlaceBlend>>, Option<Res<crate::exterior_view::SkyAnchor>>, Res<Culled>, Res<Whole>),
    (held_cascades, held_lamps): (Option<Res<HoldDirectionalShadowMaps>>, Option<Res<HoldLightShadowMaps>>),
    (roots, main, views, backdrop): (Roots, MainView, Query<(Entity, Has<FlyCam>), With<PlaceEye>>, Query<(), With<PlaceBackdrop>>),
    (suns, lamps, (shapes, parents, refs)): (Suns, Lamps, WholeParts),
    mut trace: Local<Trace>,
) {
    let mut line = String::with_capacity(512);
    let swaps = swaps.map_or(0, |s| s.0);
    let main = main.iter().next();
    let _ = write!(line, "seamless trace f{}", frame.0);
    let mark = line.len();
    let _ = write!(line, ": slots {:?}/{:?}; roots", slots.current, slots.staged);
    for (t, root, staged) in &roots {
        let _ = write!(line, " {} {:?} {}", if staged { "staged" } else { "current" }, root.slot, root_pose(t));
    }
    let mut key = Key { swaps, phase: view.phase, hold: view.hold, ..default() };
    if let Some((cam, at, eye, mask, grade, taa)) = main {
        let pos = at.translation();
        let rot = at.rotation();
        let _ = write!(line, "; eye {}", view_pose(at));
        if let Some((p, r)) = trace.camera {
            let (moved, turned) = (p.distance(pos), r.angle_between(rot).to_degrees());
            if moved > 0.05 || turned > 0.05 {
                let _ = write!(line, " moved {moved:.1} turned {turned:.1}");
            }
        }
        trace.camera = Some((pos, rot));
        let e_code = if eye.staged { view.staged } else { view.current };
        key.eye = (view.phase != MaskPhase::Off).then_some((eye.staged, e_code));
        let _ = write!(line, "; E {} ({e_code})", if eye.staged { "staged" } else { "current" });
        match mask {
            Some(m) => {
                let (s, g) = (m.rows[3], m.rows[4]);
                let _ = write!(line, "; mask {}/{} {:?} e{} gap {:.1}±{:.1} sun {}", s.x, s.y, view.phase, s.w, g.x, g.y, g.z);
            }
            None => line.push_str("; no mask"),
        }
        if view.hold {
            line.push_str(" held");
        }
        if let Some(g) = grade {
            let _ = write!(line, "; grade {} pass {}", if eye.staged { "staged" } else { "current" }, if g.eye.w > 0.5 { "on" } else { "warm" });
        }
        if let Some(b) = blend.as_deref().filter(|b| b.staged.is_some()) {
            let _ = write!(line, " share {:.3}", b.share);
        }
        line.push_str(match taa {
            Some(t) if t.params.z > 0.5 => "; taa reset",
            Some(_) => "; taa kept",
            None => "",
        });
        // The suns: which cast, their place, aim, and the main camera's nearest cascade.
        line.push_str("; suns");
        for (e, light, t, layers, cascades, is_sun, is_staged) in &suns {
            let name = if is_sun {
                "Sun"
            } else if is_staged {
                "StagedSun"
            } else {
                "dir"
            };
            let code = codes.code(layers);
            let d = t.forward().as_vec3();
            let _ = write!(line, " {name}[{}] code {code} {:?} aim h{:.1} p{:.1} lux {:.0}", e.index(), layer_list(layers), heading(d), d.y.clamp(-1.0, 1.0).asin().to_degrees(), light.illuminance);
            if light.shadow_maps_enabled {
                key.suns.push((e, code));
                match cascades.and_then(|c| c.cascades.get(&cam)).and_then(|l| l.first().map(|c0| (l.len(), c0))) {
                    Some((n, c0)) => {
                        let o = c0.world_from_cascade.w_axis;
                        let _ = write!(line, " casts {n} c0 ({:.0},{:.0},{:.0}) t{:.3}", o.x, o.y, o.z, c0.texel_size);
                    }
                    None => line.push_str(" casts, no cascades"),
                }
            }
        }
        let _ = write!(line, "; held {:#06b}", held_cascades.as_deref().map_or(0, |h| h.0 & 0xF));
    } else {
        line.push_str("; no main camera");
    }
    // Lamps holding shadow maps: drawing this frame (Bevy's) and held (ALCS).
    let casting: Vec<String> = lamps
        .iter()
        .filter(|(_, _, p, s, ..)| p.is_some_and(|p| p.shadow_maps_enabled) || s.is_some_and(|s| s.shadow_maps_enabled))
        .map(|(e, l, ..)| format!("{}:{}", e.index(), codes.code(l)))
        .collect();
    let _ = write!(line, "; lamps casting {} {:?}", casting.len(), &casting[..casting.len().min(4)]);
    if let Some(h) = held_lamps.as_deref().filter(|h| h.active) {
        let _ = write!(line, " held {}", h.held.len());
    }
    // The lamps that could light the other place through the doorway (rule 4): of each place,
    // how many, how many the views see (so cluster), and the one reaching furthest past the
    // nearest point of the lit gap from its own side: that reach, its distance to the gap, its
    // range and intensity, whether seen.
    if view.phase != MaskPhase::Off {
        let o = view.opening;
        let up = o.up();
        for (name, code, own_side) in [("current", view.current, 1.0), ("staged", view.staged, -1.0)] {
            let (mut count, mut seen, mut best) = (0, 0, None::<(f32, f32, f32, f32, bool)>);
            for (_, l, p, s, at, shown) in &lamps {
                if code == 0 || codes.code(l) != code {
                    continue;
                }
                let Some((range, intensity)) = p.map(|p| (p.range, p.intensity)).or_else(|| s.map(|s| (s.range, s.intensity))) else { continue };
                count += 1;
                seen += usize::from(shown.get());
                let q = at.translation() - o.origin;
                if q.dot(o.n) * own_side <= 0.0 {
                    continue;
                }
                let across = (q.dot(o.across) - view.gap.centre).clamp(-view.gap.half_width, view.gap.half_width) + view.gap.centre;
                let gap = o.origin + o.across * across + up * q.dot(up).clamp(-o.below, o.height);
                let to_gap = at.translation().distance(gap);
                if best.is_none_or(|b| range - to_gap > b.0) {
                    best = Some((range - to_gap, to_gap, range, intensity, shown.get()));
                }
            }
            let _ = write!(line, "; {name} lamps {count} seen {seen}");
            if let Some((past, to_gap, range, intensity, shown)) = best {
                let _ = write!(line, " reach {past:.0} past the gap ({to_gap:.0} to it, range {range:.0}, {intensity:.0}{})", if shown { "" } else { ", unseen" });
            }
        }
    }
    for (e, is_main) in &views {
        if let Some((before, after)) = culled.0.get(&e) {
            let _ = write!(line, "; culled {} {}/{before}", if is_main { "main" } else { "lens" }, before - after);
        }
    }
    let _ = write!(line, "; backdrop {}", if backdrop.is_empty() { "no" } else { "yes" });
    if let Some(a) = anchor.as_deref() {
        let turn = a.turn * Vec3::X;
        let _ = write!(line, "; sky turn {:.1}{}", heading(Vec3::new(turn.z, 0.0, -turn.x)), if a.outdoors { "" } else { " (indoors)" });
    }
    // What is drawn whole, by the reference it is drawn for: the doors' leaves and frames, an
    // actor or a shot straddling the doorway.
    let is_door = |e: &Entity| whole.doors.iter().any(|d| d.binary_search(e).is_ok());
    let mut straddling = false;
    for &e in &whole.marked {
        let door = is_door(&e);
        straddling |= !door;
        let id = std::iter::once(e).chain(parents.iter_ancestors(e)).find_map(|a| refs.get(a).ok()).map_or(0, |r| r.0);
        let layers = layer_list(shapes.get(e).ok().flatten());
        let entry = key.whole.entry(id).or_insert_with(|| layers.clone());
        if *entry != layers {
            // Shapes of one reference on different layers: a frame of a handover.
            *entry = vec![usize::MAX];
        }
    }
    if !key.whole.is_empty() {
        line.push_str("; whole");
        for (id, layers) in &key.whole {
            if layers == &[usize::MAX] {
                let _ = write!(line, " {id:08X} mixed");
            } else {
                let _ = write!(line, " {id:08X} {layers:?}");
            }
        }
    }
    let _ = write!(line, "; swaps {swaps}");
    // Kept, or logged with the frames before it.
    let changes = trace.key.as_ref().map(|was| key.changes(was)).unwrap_or_default();
    trace.key = Some(key);
    if !changes.is_empty() {
        line.insert_str(mark, &format!(" ({})", changes.join(", ")));
        for earlier in trace.before.drain(..) {
            debug!(target: "nvforever::places", "{earlier}");
        }
        trace.after = FRAMES + 1;
    }
    let traced = trace.after > 0;
    if traced {
        trace.after -= 1;
        debug!(target: "nvforever::places", "{line}");
    } else {
        trace.before.push_back(line);
        if trace.before.len() > FRAMES {
            trace.before.pop_front();
        }
    }
    let Some(dir) = SHOTS_DIR.as_ref() else { return };
    let near = view.phase == MaskPhase::Shown
        && (straddling
            || main.is_some_and(|(_, at, ..)| {
                let o = view.doorway();
                let d = (at.translation() - o.origin).dot(o.n);
                d.abs() < SHOT_REACH && o.within(at.translation() - o.n * d, SHOT_REACH)
            }));
    if traced || near {
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(dir.join(format!("f{}.png", frame.0))));
    }
}

/// Added by places.rs's plugin (module notes).
pub(super) fn build(app: &mut App) {
    app.init_resource::<Culled>()
        .add_systems(
            PostUpdate,
            (count_before.after(VisibilitySystems::CheckVisibility).before(cull).run_if(tracing_on), count_after.after(cull).run_if(tracing_on)),
        )
        .add_systems(Last, (record.run_if(tracing_on), tell_light_through));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A doorway 109 wide and 148 high (margin in) on the sill at the origin, facing +z.
    fn doorway() -> Opening {
        Opening { origin: Vec3::ZERO, n: Vec3::Z, across: Vec3::X, half_width: 54.5, height: 146.0, below: 2.0 }
    }

    /// A lamp 150 up and 100 behind the doorway lights the floor in front of it most at the
    /// sill (1 − d²/r² there) and out to where its range ends, past the 128 looked at.
    #[test]
    fn a_lamp_behind_the_doorway_lights_the_floor_in_front_out_to_its_range() {
        let lit = floor_light(&doorway(), -1.0, [(Vec3::new(0.0, 150.0, -100.0), 300.0, Some(0x0010_7C94))]).expect("the floor in front is lit");
        let at_sill = 1.0 - Vec3::new(0.0, 150.0, -100.0).distance_squared(Vec3::new(0.0, 0.0, 1.0)) / (300.0 * 300.0);
        assert!((lit.share - at_sill).abs() < 1e-3, "{lit:?}");
        assert_eq!((lit.reach, lit.lamp), (127.0, Some(0x0010_7C94)));
        // 60 behind with range 170: its light reaches 80 out across the floor's level, 60 of
        // them behind the plane, so 20 past the sill, and 9 % of it at the sill.
        let short = floor_light(&doorway(), -1.0, [(Vec3::new(0.0, 150.0, -60.0), 170.0, None)]).expect("lit near the sill");
        assert!(short.reach < 20.0 && (short.share - 0.0927).abs() < 1e-3, "{short:?}");
    }

    /// A lamp whose light reaches the opening but ends before the floor past it, and one on
    /// the floor's own side, light none of it.
    #[test]
    fn a_lamp_whose_light_ends_in_the_doorway_or_stands_on_the_far_side_lights_none() {
        assert_eq!(floor_light(&doorway(), -1.0, [(Vec3::new(0.0, 150.0, -100.0), 150.0, None)]), None);
        assert_eq!(floor_light(&doorway(), -1.0, [(Vec3::new(0.0, 150.0, 100.0), 300.0, None)]), None);
        assert!(floor_light(&doorway(), 1.0, [(Vec3::new(0.0, 150.0, 100.0), 300.0, None)]).is_some(), "lighting the floor behind from in front");
    }

    /// A change is told by the field that changed, the first frame by none.
    #[test]
    fn a_change_is_named_by_what_changed() {
        let was = Key { swaps: 3, phase: MaskPhase::Shown, eye: Some((false, 1)), ..default() };
        assert!(was.changes(&was).is_empty());
        let crossed = Key { swaps: 4, eye: Some((true, 2)), ..was.clone() };
        assert_eq!(crossed.changes(&was), ["crossed", "eye"]);
        let mut handed_over = was.clone();
        handed_over.whole.insert(0x0010_4C80, vec![5, 34]);
        assert_eq!(handed_over.changes(&was), ["whole"]);
    }
}
