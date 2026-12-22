//! Render isolation of the two live places of seamless doors (#5771,
//! docs/design/seamless-doors.md §4): each place owns a fixed layer slot for its
//! lifetime; entities under a slot-B or slot-C root get twin layers.
//!
//! | Slot | Place layer | Water layer | Decal layer |
//! |---|---|---|---|
//! | A | 0 | 1 | 12 |
//! | B | 5 | 6 | 24 |
//! | C | 27 | 32 | 33 |
//!
//! The exterior place is always slot A; with the row off there is one place, slot A, as
//! before [design, #5771].
//!
//! - [`tag`] gives what is drawn under a slot-B or slot-C root its place's twin layers
//!   ([`twin`], [`PlaceLayered`]); slot-A entities keep theirs and get no component.
//! - [`follow`] keeps the cameras and lights that go with the player ([`SlotAware`]) on the
//!   current place's slot; in a seam (#8713) the cameras take only the near slot while
//!   the lights keep both, and [`seam_sky`] keeps the sky ([`SeamSky`]) on both.
//! - [`straddle`] gives a body in a ready seam's opening ([`SeamStraddle`]) both seam
//!   slots until it leaves the band.
//! - The systems that set layers on what is drawn keep a twin entity on its slot: the lamps'
//!   shadows (light_shadows.rs `set_casting`) and the rooms' culling ([`plain`],
//!   [`restored`], [`in_current`]).

use bevy::camera::visibility::{RenderLayers, VisibilitySystems};
use bevy::ecs::entity::{EntityHashMap, EntityHashSet};
use bevy::prelude::*;
use bevy::transform::TransformSystems;

/// A place's layer slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Slot {
    #[default]
    A,
    B,
    C,
}

impl Slot {
    pub const ALL: [Slot; 3] = [Slot::A, Slot::B, Slot::C];

    /// (place, water, decal) layers.
    pub const fn layers(self) -> (usize, usize, usize) {
        match self {
            Slot::A => (0, 1, 12),
            Slot::B => (5, 6, 24),
            Slot::C => (27, 32, 33),
        }
    }

    pub const fn place(self) -> usize {
        self.layers().0
    }
}

/// On the two world roots: the slot of the place under it.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceRoot {
    pub slot: Slot,
}

/// The slots of the current and staged places (mirrors the roots' [`PlaceRoot`]).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlaceSlots {
    pub current: Slot,
    pub staged: Option<Slot>,
    /// A seam (#8713): both places are exteriors, the staged one seen through the
    /// current one's opening by the portal camera (portal.rs, [`SeamView`]).
    pub seam: bool,
    /// The view-only second seam copy's slot (#8713 MultiSeam): the other gate in
    /// reach, drawn through its own opening by its own portal camera, at its own
    /// offset. Lights and the sky take its union too; cameras stay on the near slot.
    pub view: Option<Slot>,
}

/// A ready seam as the main view sees it (#8713, docs/design/seamless-locations.md §5):
/// written each frame by portal.rs in [`SeamViewSet`], read by [`follow`] (the cameras
/// that go with the player draw the near slot) and by the band of bodies straddling
/// the opening. `None` unless a seam place is staged and ready.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct SeamView(pub Option<SeamSides>);

/// The two sides of a ready seam's opening.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeamSides {
    pub opening: Opening,
    /// The slot of the world on the main camera's side of the opening: the main view and
    /// the other cameras that go with the player draw it.
    pub near: Slot,
    /// The other world's slot, seen through the opening (the portal camera).
    pub far: Slot,
}

/// The seam door's opening (`DoorLink::near`, the current place's door) in Bevy space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    /// Bottom centre.
    pub origin: Vec3,
    /// Horizontal unit normal towards the current place's side.
    pub normal: Vec3,
    /// Horizontal unit axis along the width.
    pub right: Vec3,
    pub half_width: f32,
    pub height: f32,
}

impl Opening {
    /// `p` (Bevy space) in the opening's frame: (along the width, in front of the plane
    /// towards the current place's side, above the bottom), as `DoorFrame::local` in game
    /// space.
    pub fn local(&self, p: Vec3) -> Vec3 {
        let d = p - self.origin;
        Vec3::new(d.dot(self.right), d.dot(self.normal), d.y)
    }
}

/// Writes [`SeamView`] (portal.rs): after transform propagation, before [`follow`] and the
/// straddle band read it, and before the frusta are built.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SeamViewSet;

/// The layer `layer` is in `slot`: every slot's place, water and decal layer is `slot`'s
/// own; any other layer is itself.
fn twin_layer(slot: Slot, layer: usize) -> usize {
    let (place, water, decal) = slot.layers();
    for s in Slot::ALL {
        let (p, w, d) = s.layers();
        if layer == p {
            return place;
        } else if layer == w {
            return water;
        } else if layer == d {
            return decal;
        }
    }
    layer
}

/// `layers` as an entity of a place in `slot` has them: the world's layer 0 becomes the
/// slot's place layer, the water's 1 its water layer, the decals' 12 its decal layer, and
/// the other slots' twins of those too, so an entity of a re-slotted place ([`Retag`]) goes
/// through it as well and slot A gives the plain layers back; other layers are kept
/// [design, #5771].
pub fn twin(slot: Slot, layers: &RenderLayers) -> RenderLayers {
    layers.iter().map(|l| twin_layer(slot, l)).collect()
}

/// Whether `layers` (none: the default, the world's layer 0) are those of an entity of a
/// place in `slot`: what [`tag`] leaves as it is. The particle systems' log of the place
/// they are drawn in waits for it (particles.rs `draw`), so the line proves them on their
/// place's layers [design, #8713].
pub fn on_slot(slot: Slot, layers: Option<&RenderLayers>) -> bool {
    let have = layers.cloned().unwrap_or_default();
    twin(slot, &have) == have
}

/// On an entity under a slot-B or slot-C root whose layers [`tag`] made its place's twins.
/// Slot-A entities get none, so with the row off nothing does [design, #5771].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceLayered(pub Slot);

/// On the cameras and lights that go with the player, and so see or light the current
/// place whichever slot it holds: the main camera, the water's mirror, the scope's lens,
/// JIP's extra cameras, the minimap's camera, the sun, the arms' shade light, the flashlight
/// (the Pip-Boy light) and photo mode's lights. [`follow`] re-slots their own layers; no copy
/// of them is kept, so what other systems set on them stays (the mirror's flat clouds,
/// reflection/clouds.rs; the creator's studio, creator_view.rs). In a seam (#8713) the
/// cameras take only the near slot (the world on the main camera's side of the opening,
/// [`SeamSides::near`]) while the lights keep both: lighting and shadows stay seamless
/// across the boundary [design, #5771].
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct SlotAware;

/// On the sky outside both world roots (the dome, the cloud layers, the stars and the
/// moon; sky.rs `setup_sky`): what every exterior view must see whichever slot it draws.
/// [`seam_sky`] keeps them on the current place's slot outside a seam (their plain layers
/// with the row off, or the flat clouds' layer 20 while the volumetric clouds draw in
/// their place, which `twin` keeps) and on the union of both seam slots inside one, so
/// the main view and the portal camera both draw them [design, #8713]. The current
/// place's slot, not A: after a seam walk-through the entered place is current on slot
/// B, and a seam released deep in it (the player walks away from the gate) must not
/// drop the sky to layer 0 while the camera has moved to B [observed: owner log
/// 2026-12-19, `seam released` in Freeside with `current (slot B)`, sky gone].
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeamSky;

/// How far either side of a ready seam's opening plane a drawn actor's root may stand
/// and still be a body straddling it ([`straddle`]), game units [design, #8713].
pub const STRADDLE_BAND: f32 = 96.0;

/// [`STRADDLE_BAND`] for a corpse ([`crate::ragdoll::Corpse`]): a body lying down reaches
/// about 180 units from its root, which stays at its feet, so with one slot its far limbs
/// were clipped at the plane while the root stood 97-130 units from it [observed:
/// SeamCorpse's east repro, 2026-12-19].
pub const CORPSE_BAND: f32 = 256.0;

/// How far from a ready seam's opening plane (and beyond its width, sill and lintel) a
/// lamp may stand and still light both places ([`straddle`]): a lamp's light reaches
/// across the plane, so the gate posts on the other side and the street in the other
/// world are lit by it too, and its shadows are cast in both views [design, #8713].
pub const LAMP_BAND: f32 = 512.0;

/// On every drawn descendant ([`Layered`]) of an actor whose root is in the straddle
/// band of a ready seam's opening ([`straddle`]), and on the lamps within
/// [`LAMP_BAND`] of it: both seam slots, so the main view draws its part in front of
/// the plane and the portal camera its part behind it, each view's depth and oblique
/// clip cutting it at the plane, and a lamp lights both. [`tag`] skips these; leaving
/// the band removes it and marks [`Retag`] [design, #8713].
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeamStraddle;

/// The slot of the place `e` is drawn in: its nearest [`PlaceRoot`] ancestor's; `None`
/// outside both roots.
pub fn slot_of(e: Entity, parents: &Query<&ChildOf>, roots: &Query<&PlaceRoot>) -> Option<Slot> {
    parents.iter_ancestors(e).find_map(|a| roots.get(a).ok()).map(|r| r.slot)
}

/// Whether `e` (with its [`PlaceLayered`], `placed`) is drawn in the current place. Its
/// slot says, as the two live places never share one; but an entity [`tag`] has not seen
/// yet reads as slot A, which is ambiguous while the current place holds A and a slot-B or
/// slot-C place is staged: then its root says (none: as before the row).
pub fn in_current(e: Entity, placed: Option<&PlaceLayered>, slots: &PlaceSlots, parents: &Query<&ChildOf>, roots: &Query<&PlaceRoot>) -> bool {
    match placed {
        Some(p) => p.0 == slots.current,
        None if slots.current != Slot::A => false,
        None => slots.staged.is_none() || slot_of(e, parents, roots).is_none_or(|s| s == Slot::A),
    }
}

/// Whether `e` is in the current place by the slot [`tag`] gives it: its [`PlaceLayered`]
/// slot until a [`Retag`] marks it (`retag`), else its root's (none: slot A). Unlike
/// [`in_current`], what a [`retag`] re-slotted this frame counts by its root's new slot
/// before [`tag`] runs, so the reflection's lamps (reflection_sky.rs) do not drop out for a
/// frame when an interior started in moves to B [design, #8334].
pub fn in_current_by_root(e: Entity, placed: Option<&PlaceLayered>, retag: bool, slots: &PlaceSlots, parents: &Query<&ChildOf>, roots: &Query<&PlaceRoot>) -> bool {
    let slot = match placed {
        Some(p) if !retag => Some(p.0),
        _ => slot_of(e, parents, roots),
    };
    slot.unwrap_or(Slot::A) == slots.current
}

/// Whether an entity has no layers of its own: none, or only its place's twin of the world's
/// layer 0 (slot B or C, `placed`). Only such meshes are hidden by rooms.rs, which leaves a
/// mesh with layers of its own alone in every slot as it did before the row.
pub fn plain(placed: Option<&PlaceLayered>, layers: Option<&RenderLayers>) -> bool {
    match (layers, placed) {
        (None, _) => true,
        (Some(l), Some(p)) => *l == RenderLayers::layer(p.0.place()),
        (Some(_), None) => false,
    }
}

/// The layers a mesh another system hid gets back (rooms.rs): those it had (`before`;
/// `None`: none of its own) as its place's slot wants them now, which a [`Retag`] may have
/// changed while it was hidden; `None` for none of its own again (slot A, the plain layer 0).
pub fn restored(placed: Option<&PlaceLayered>, before: Option<&RenderLayers>) -> Option<RenderLayers> {
    match (placed, before) {
        (Some(p), b) => Some(twin(p.0, b.unwrap_or_default())),
        (None, Some(b)) => Some(twin(Slot::A, b)).filter(|l| *l != RenderLayers::default()),
        (None, None) => None,
    }
}

/// The slots of the ancestors [`tag`] went up through this frame: a cell's shapes share most
/// of their way to its root.
#[derive(Default)]
pub struct Ancestry {
    known: EntityHashMap<Option<Slot>>,
    path: Vec<Entity>,
}

impl Ancestry {
    /// [`slot_of`], remembering the answer for each ancestor on the way.
    fn slot(&mut self, e: Entity, parents: &Query<&ChildOf>, roots: &Query<&PlaceRoot>) -> Option<Slot> {
        self.path.clear();
        let mut at = e;
        let slot = loop {
            let Ok(parent) = parents.get(at).map(ChildOf::parent) else { break None };
            if let Some(&slot) = self.known.get(&parent) {
                break slot;
            }
            if let Ok(root) = roots.get(parent) {
                break Some(root.slot);
            }
            self.path.push(parent);
            at = parent;
        };
        for &p in &self.path {
            self.known.insert(p, slot);
        }
        slot
    }
}

/// What [`tag`] looks at: new shapes and lights, changed layers, and what [`Retag`] marks.
type Fresh = Or<(Added<Mesh3d>, Added<PointLight>, Added<SpotLight>, Changed<RenderLayers>, With<Retag>)>;

/// Give what is drawn under a slot-B or slot-C root its place's twin layers ([`twin`] of its
/// own, or of the default layer 0) and [`PlaceLayered`]; under a slot-A root the plain layers
/// and no [`PlaceLayered`] (what a [`Retag`] moved back to A). An entity keeps the slot of its
/// [`PlaceLayered`] until a [`Retag`] marks it, so a released place's shapes, despawned over
/// frames under a root already back in A, stay off the current place's layers; the mark
/// goes once looked at. Layers already right are not written, so a change another system
/// makes (the lamps' shadows, the rooms' culling) is looked at once. Nothing is looked at
/// while every root is slot A and nothing is marked or twinned: always so with the row off
/// [design, #5771]. A body straddling a seam's opening ([`SeamStraddle`], [`straddle`])
/// is left alone: it carries both seam slots until it leaves the band [design, #8713].
#[allow(clippy::type_complexity)]
pub fn tag(
    mut commands: Commands,
    roots: Query<&PlaceRoot>,
    parents: Query<&ChildOf>,
    marked: Query<(), Or<(With<Retag>, With<PlaceLayered>)>>,
    fresh: Query<(Entity, Option<&RenderLayers>, Option<&PlaceLayered>, Has<Retag>), (Fresh, Without<SlotAware>, Without<PlaceRoot>, Without<SeamStraddle>)>,
    mut ancestry: Local<Ancestry>,
) {
    if roots.iter().all(|r| r.slot == Slot::A) && marked.is_empty() {
        return;
    }
    let _span = info_span!("place_layers::tag").entered();
    ancestry.known.clear();
    for (e, layers, placed, retag) in &fresh {
        let mut c = commands.entity(e);
        // Its own slot until marked; else its root's (outside both roots, the sky or the
        // interface: left alone).
        let slot = match placed {
            Some(p) if !retag => Some(p.0),
            _ => ancestry.slot(e, &parents, &roots),
        };
        if let Some(slot) = slot {
            let have = layers.unwrap_or_default();
            let want = twin(slot, have);
            if want != *have {
                if slot == Slot::A && want == RenderLayers::default() {
                    c.try_remove::<RenderLayers>();
                } else {
                    c.try_insert(want);
                }
            }
            let twinned = (slot != Slot::A).then_some(PlaceLayered(slot));
            if placed.copied() != twinned {
                match twinned {
                    Some(p) => c.try_insert(p),
                    None => c.try_remove::<PlaceLayered>(),
                };
            }
        }
        if retag {
            c.try_remove::<Retag>();
        }
    }
}

/// Keep the [`SlotAware`] cameras and lights on the current place's slot ([`twin`] of their
/// own layers). Written only when that changes: with the row off every place is slot A and
/// nothing is [design, #5771]. In a seam (#8713) both places are on screen (the staged
/// through the opening, by the portal camera), so the lights keep the union of both slots
/// — lighting and shadows stay seamless across the boundary — while a camera takes only
/// the near slot, the world on the main camera's side of the opening ([`SeamSides::near`]
/// from [`SeamView`], the current place's until the seam is ready): the far world reaches
/// the main view through the opening's quad, not through its own layers [design, #8713].
#[allow(clippy::type_complexity)]
pub fn follow(mut commands: Commands, slots: Res<PlaceSlots>, seam_view: Option<Res<SeamView>>, mut aware: Query<(Entity, Option<&mut RenderLayers>, Has<Camera>), With<SlotAware>>) {
    let seam = seam_view.as_deref().and_then(|s| s.0);
    for (e, layers, camera) in &mut aware {
        let have = layers.as_deref().unwrap_or_default();
        let want = match (slots.seam, slots.staged) {
            (true, Some(_)) if camera => twin(seam.map_or(slots.current, |s| s.near), have),
            (true, Some(staged)) => {
                // Lights keep every live place: current, staged, and the view-only
                // second seam copy when one is staged (#8713 MultiSeam).
                let mut want = twin(slots.current, have).union(&twin(staged, have));
                if let Some(view) = slots.view {
                    want = want.union(&twin(view, have));
                }
                want
            }
            _ => twin(slots.current, have),
        };
        if want == *have {
            continue;
        }
        match layers {
            Some(mut l) => *l = want,
            None => {
                commands.entity(e).insert(want);
            }
        }
    }
}

/// Keep the [`SeamSky`] family on the layers every exterior view draws: in a seam the
/// union of both slots ([`twin`] of each), outside one the current place's slot
/// ([`twin`] of it; slot A with the row off, slot B for a place entered through a seam
/// whose seam has since been released). Written only when that changes, so with no
/// seam and no layers of its own (the plain layer 0) nothing is written, as before the
/// row. The flat cloud layers compose with the volumetric clouds' move
/// (`volumetric_clouds.rs` `hide_flat_layers`): while the volume draws they sit on
/// layer 20 alone, and `twin` keeps every other layer, so the union of layer 20 is
/// layer 20 and neither system writes again that frame [design, #8713].
pub fn seam_sky(mut commands: Commands, slots: Res<PlaceSlots>, mut sky: Query<(Entity, Option<&mut RenderLayers>), With<SeamSky>>) {
    for (e, layers) in &mut sky {
        let have = layers.as_deref().unwrap_or_default();
        // A seam (#8713): both places are on screen, so the sky is drawn by both a
        // near-slot camera and the portal camera; outside one it stays on the current
        // place's slot (follow() puts the cameras there too).
        let want = match (slots.seam, slots.staged) {
            (true, Some(staged)) => {
                let mut want = twin(slots.current, have).union(&twin(staged, have));
                if let Some(view) = slots.view {
                    want = want.union(&twin(view, have));
                }
                want
            }
            _ => twin(slots.current, have),
        };
        if want == *have {
            continue;
        }
        match layers {
            Some(mut l) => *l = want,
            None => {
                commands.entity(e).insert(want);
            }
        }
    }
}

/// Take [`SeamStraddle`] and the both-slots layers off the drawn descendants of `root`
/// and mark them [`Retag`], so [`tag`] gives them their root's slot back. A root that
/// is gone (its actor despawned) is left alone.
fn unstraddle(commands: &mut Commands, root: Entity, children: &Query<&Children>, layered: &Query<(), Layered>, straddled: &Query<(), With<SeamStraddle>>) {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if straddled.contains(e) {
            let mut c = commands.entity(e);
            c.try_remove::<SeamStraddle>();
            if layered.contains(e) {
                c.try_insert(Retag);
            }
        }
        if let Ok(c) = children.get(e) {
            stack.extend(c.iter());
        }
    }
}

/// What [`straddle`] gives both seam slots: what is drawn ([`Layered`]) with its layers.
type DrawnLayers<'w, 's> = Query<'w, 's, (Entity, Option<&'static mut RenderLayers>), (Layered, Without<SlotAware>)>;

/// A body straddling a ready seam's opening (#8713): while [`SeamView`] is `Some`, an
/// actor rooted under a place whose root stands in the opening's width and within
/// [`STRADDLE_BAND`] of its plane ([`CORPSE_BAND`] for a corpse) gets [`SeamStraddle`] on
/// every drawn descendant ([`Layered`]) and both seam slots' layers on them, so the main
/// view draws its part in front of the plane and the portal camera its part behind it,
/// each view's depth and oblique clip cutting it at the plane. A lamp (a point or spot
/// light under either root, not an actor's) within [`LAMP_BAND`] of the opening gets the
/// same, so it lights, and casts shadows in, both places. Leaving the band, the seam
/// ending ([`SeamView`] `None`) or the actor or lamp going away removes the mark and
/// marks [`Retag`], for [`tag`] to give its root's slot back. Runs after [`SeamViewSet`]
/// (transforms propagated, the view written) and before [`tag`], with an `ApplyDeferred`
/// between them, so the marks are seen there. Only actor roots
/// ([`crate::limbs::ActorRig`], on every placed NPC's and creature's drawn root in both
/// places, and the player's third-person body under its root) and lamps are looked at,
/// and an actor's descendants are walked only for one entering, inside or leaving the
/// band: with no seam ready and nothing marked, returns at once [design, #8713].
#[allow(clippy::type_complexity, clippy::too_many_arguments)] // a Bevy system: its parameters
pub fn straddle(
    mut commands: Commands,
    seam_view: Res<SeamView>,
    slots: Res<PlaceSlots>,
    parents: Query<&ChildOf>,
    roots: Query<&PlaceRoot>,
    actors: Query<(Entity, &GlobalTransform, Has<crate::ragdoll::Corpse>), With<crate::limbs::ActorRig>>,
    lamps: Query<(Entity, &GlobalTransform), (Or<(With<PointLight>, With<SpotLight>)>, Without<SlotAware>)>,
    children: Query<&Children>,
    mut drawn: DrawnLayers,
    layered: Query<(), Layered>,
    straddled: Query<(), With<SeamStraddle>>,
    mut marked: Local<EntityHashSet>,
    mut seen: Local<EntityHashSet>,
) {
    let Some(sides) = seam_view.0 else {
        if marked.is_empty() {
            return;
        }
        for root in std::mem::take(&mut *marked) {
            unstraddle(&mut commands, root, &children, &layered, &straddled);
        }
        return;
    };
    let _span = info_span!("place_layers::straddle").entered();
    let (here, there) = (slots.current, slots.staged.unwrap_or(sides.far));
    let opening = &sides.opening;
    seen.clear();
    for (root, gt, corpse) in &actors {
        if slot_of(root, &parents, &roots).is_none() {
            continue;
        }
        seen.insert(root);
        // Its root's place in render space (the staged root's parent carries the
        // seam offset), in the opening's frame: within the width (a margin past
        // each side), from just below the sill to just above the lintel, and
        // within the band of the plane.
        let l = opening.local(gt.translation());
        let band = if corpse { CORPSE_BAND } else { STRADDLE_BAND };
        let in_band = l.x.abs() <= opening.half_width + 64.0 && (-64.0..=opening.height + 64.0).contains(&l.z) && l.y.abs() <= band;
        if !in_band {
            if marked.remove(&root) {
                unstraddle(&mut commands, root, &children, &layered, &straddled);
            }
            continue;
        }
        marked.insert(root);
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            both_slots(&mut commands, &mut drawn, e, here, there);
            if let Ok(c) = children.get(e) {
                stack.extend(c.iter());
            }
        }
    }
    // The lamps near the opening, but for those an actor carries (its body's, above).
    for (lamp, gt) in &lamps {
        if slot_of(lamp, &parents, &roots).is_none() || parents.iter_ancestors(lamp).any(|a| actors.contains(a)) {
            continue;
        }
        seen.insert(lamp);
        let l = opening.local(gt.translation());
        let near = l.x.abs() <= opening.half_width + LAMP_BAND && (-LAMP_BAND..=opening.height + LAMP_BAND).contains(&l.z) && l.y.abs() <= LAMP_BAND;
        if !near {
            if marked.remove(&lamp) {
                unstraddle(&mut commands, lamp, &children, &layered, &straddled);
            }
            continue;
        }
        marked.insert(lamp);
        both_slots(&mut commands, &mut drawn, lamp, here, there);
    }
    // A marked root no longer drawn as an actor (despawned, or no longer under a
    // root): unmarked where it survives, dropped where it is gone.
    let stale: Vec<Entity> = marked.iter().copied().filter(|e| !seen.contains(e)).collect();
    for root in stale {
        marked.remove(&root);
        unstraddle(&mut commands, root, &children, &layered, &straddled);
    }
}

/// `e`, when it is drawn ([`Layered`]): [`SeamStraddle`] and both seam slots' layers.
fn both_slots(commands: &mut Commands, drawn: &mut DrawnLayers, e: Entity, here: Slot, there: Slot) {
    let Ok((_, layers)) = drawn.get_mut(e) else { return };
    let have = layers.as_deref().unwrap_or_default().clone();
    let want = twin(here, &have).union(&twin(there, &have));
    commands.entity(e).try_insert(SeamStraddle);
    if want != have {
        match layers {
            Some(mut l) => *l = want,
            None => {
                commands.entity(e).insert(want);
            }
        }
    }
}


/// How near a placed ref may stand to an imposter ref and count as its full-size twin
/// ([`seam_twin_hide`]): the twins stand at the same spot (the sign's within 40 units)
/// [observed: refs dump 2026-12-19].
const TWIN_TOLERANCE: f32 = 128.0;

/// The meshes [`seam_twin_hide`] judges: a placed ref's mesh and visibility.
type TwinMeshes<'w, 's> = Query<'w, 's, (Entity, &'static nvf_play::RefVisual, Option<&'static MeshMaterial3d<nvf_assets::NifMaterial>>, &'static mut Visibility), With<Mesh3d>>;

/// Hide, while a seam is staged, the problem meshes of the full-size twins of the
/// imposters standing at its opening: the placed refs co-located with an imposter
/// ref within [`crate::imposters::OPENING_REACH`] of the opening (the Freeside sign
/// NW of the north gate, 1,321 units out [observed: probe 2026-12-19, refs
/// 0x001654A0 lights and 0x001693FD board at heading 285, elevation 40-77]) break
/// into screen-door dots at the glancing angles the gate affords, flickering as the
/// view turns (owner playtest IMG18): the lights family's cutout bulbs and its
/// board's painted bulb texture alike. A lights twin loses all its meshes; another
/// twin (the Strip wall stonework) loses only its non-opaque-material meshes, so
/// solid faces stay. Restored when the seam ends; when another gate's seam stages,
/// only refs near neither opening are restored — decisions near either opening are
/// kept, so neither gate pops at the hand-over (`seam_twin_hide` below).
/// Only the ref's own meshes are hidden; cells streaming in later are judged when
/// their meshes first appear (the decision per ref is kept in a local map for the
/// seam's life).
#[allow(clippy::too_many_arguments)]
fn seam_twin_hide(
    mut commands: Commands,
    slots: Res<PlaceSlots>,
    staged_place: Option<Res<nvf_play::seamless::Staged>>,
    script: Option<Res<nvf_play::script::ScriptState>>,
    world_data: Option<Res<crate::world::WorldData>>,
    staged_streamer: Option<Res<crate::world::StagedStreamer>>,
    mut meshes: TwinMeshes,
    materials: Res<Assets<nvf_assets::NifMaterial>>,
    mut key_seen: Local<Option<(u32, u32, u32)>>,
    mut imp_positions: Local<Vec<([f32; 3], bool)>>,
    mut centres: Local<Option<([f32; 3], [f32; 3])>>,
    mut decisions: Local<std::collections::HashMap<u32, u8>>,
    mut logged: Local<std::collections::HashSet<u32>>,
    mut hidden: Local<Vec<(Entity, u32, [f32; 3])>>,
) {
    let opening = (slots.seam && !crate::imposters::seam_twins_shown()).then(|| {
        let link = staged_place.as_deref()?.place.as_ref()?.link;
        let rt = script.as_deref()?.rt.as_ref()?;
        let (_, joined) = rt.game.seams.offset_via(fnv_sim::FormId(link.door))?;
        // The seam's own key (`Seam::door`), the same from either side of the gate.
        let (seam, _) = rt.game.seams.of_door(fnv_sim::FormId(link.door))?;
        let cur_ws = world_data.as_deref()?.world;
        let st_ws = staged_streamer.as_deref().map(|s| s.0.world)?;
        Some((seam.door.0, link.near.origin, joined, cur_ws, st_ws))
    }).flatten();
    // The gate and its two worlds in an order a walk-through keeps: the crossing gives the
    // staged link the other side's door and trades the current and staged worlds, but the
    // opening pair, its two centres (each in its own world's frame) and so every decision
    // stay; re-judging them all cost 3-7 ms in the frame of the crossing [observed:
    // span profile, 2026-12-22, #8713]. Only another gate's seam (a hand-over) or the
    // seam's end re-judges.
    let key = opening.map(|(seam, _, _, c, s)| (seam, c.min(s), c.max(s)));
    if *key_seen != key {
        // Restore selectively (module docs): refs near either the old opening pair
        // (in `centres`) or the new pair (from `opening`: `link.near.origin` here,
        // plus the seam offset in the staged world — the same frames as below) keep
        // their hidden meshes and twin decisions; refs near neither are restored and
        // re-judged. No new opening (the seam ended) restores everything, as before.
        let new_centres = opening.map(|(_, near, joined, _, _)| (near, [near[0] + joined[0], near[1] + joined[1], near[2] + joined[2]]));
        match (*centres, new_centres) {
            (Some(old), Some(new)) => {
                let near_either = |pos: [f32; 3]| {
                    crate::imposters::near_opening(pos, old.0) || crate::imposters::near_opening(pos, old.1) || crate::imposters::near_opening(pos, new.0)
                        || crate::imposters::near_opening(pos, new.1)
                };
                let mut kept: Vec<(Entity, u32, [f32; 3])> = Vec::new();
                for &(e, r, pos) in hidden.iter() {
                    if near_either(pos) {
                        kept.push((e, r, pos));
                    } else {
                        commands.entity(e).try_insert(Visibility::Inherited);
                    }
                }
                *hidden = kept;
                match world_data.as_deref() {
                    Some(wd) => {
                        let near_ref = |r: &u32| wd.index.placement(wd.lo, wd.schema, *r).is_some_and(|p| near_either(p.position));
                        decisions.retain(|r, v| *v != 0 && near_ref(r));
                        logged.retain(|r| near_ref(r));
                    }
                    None => {
                        decisions.clear();
                        logged.clear();
                    }
                }
            }
            _ => {
                for &(e, _, _) in hidden.iter() {
                    commands.entity(e).try_insert(Visibility::Inherited);
                }
                hidden.clear();
                decisions.clear();
                logged.clear();
            }
        }
        *key_seen = key;
        imp_positions.clear();
        *centres = new_centres;
        if let (Some((_, _, _, cur_ws, st_ws)), Some(wd), Some((cur_c, st_c))) = (opening, world_data.as_deref(), *centres) {
            for (ws, centre) in [(cur_ws, cur_c), (st_ws, st_c)] {
                for region in wd.imposters.regions.iter().filter(|r| r.world == Some(ws)) {
                    for &r in &region.refs {
                        if let Some(p) = wd.index.placement(wd.lo, wd.schema, r) {
                            if p.imposter && crate::imposters::near_opening(p.position, centre) {
                                // A lights family's imposter (the sign's): its full
                                // twins go whole (below), stone twins only where cut out.
                                let lights = p.base.and_then(|b| fnv_world::placed::base_object(wd.lo, wd.schema, b))
                                    .and_then(|b| b.model).is_some_and(|m| m.to_lowercase().contains("lights"));
                                imp_positions.push((p.position, lights));
                            }
                        }
                    }
                }
            }
        }
    }
    let (Some((cur_c, st_c)), Some(wd)) = (*centres, world_data) else { return };
    if imp_positions.is_empty() {
        return;
    }
    for (e, rv, mat, mut vis) in &mut meshes {
        // 0: not a twin, 1: a twin (its cutout meshes go), 2: a lights twin (all go).
        let verdict = match decisions.get(&rv.0) {
            Some(&v) => v,
            None => {
                let found = wd.index.placement(wd.lo, wd.schema, rv.0).filter(|p| {
                    !p.imposter && !matches!(&p.sig, b"ACHR" | b"ACRE")
                });
                let verdict = match found {
                    Some(p) if crate::imposters::near_opening(p.position, cur_c) || crate::imposters::near_opening(p.position, st_c) => {
                        // A twin in the other world stands near the other centre, and
                        // an imposter position of either world is in game coords of
                        // its own world: co-location only counts in the same frame,
                        // which the two centres' frames keep apart (positions a
                        // world away never fall within the tolerance).
                        let near_any = |q: &[f32; 3]| {
                            let d = [p.position[0] - q[0], p.position[1] - q[1], p.position[2] - q[2]];
                            d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < TWIN_TOLERANCE * TWIN_TOLERANCE
                        };
                        if imp_positions.iter().filter(|(_, lights)| *lights).any(|(q, _)| near_any(q)) {
                            2
                        } else if imp_positions.iter().any(|(q, _)| near_any(q)) {
                            1
                        } else {
                            0
                        }
                    }
                    _ => 0,
                };
                decisions.insert(rv.0, verdict);
                verdict
            }
        };
        // A lights twin goes whole; another twin loses only its cutout meshes.
        let cutout = mat.and_then(|m| materials.get(&m.0)).is_some_and(|m| m.base.alpha_mode != bevy::prelude::AlphaMode::Opaque);
        if (verdict == 2 || (verdict == 1 && cutout)) && *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
            if let Some(p) = wd.index.placement(wd.lo, wd.schema, rv.0) {
                hidden.push((e, rv.0, p.position));
            }
            if logged.insert(rv.0) {
                info!("place_layers: ref {:08X} hidden at the seam opening", rv.0);
            }
        }
    }
}

/// [`straddle`], [`tag`], [`follow`] and [`seam_sky`], before Bevy's visibility checks
/// read the layers. [`straddle`] runs after [`SeamViewSet`] and before [`tag`] (an
/// `ApplyDeferred` between them, so its [`SeamStraddle`] marks and [`Retag`]s are seen
/// there); nothing else orders [`tag`] before transform propagation.
pub struct PlaceLayersPlugin;

impl Plugin for PlaceLayersPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PlaceSlots>()
            .init_resource::<SeamView>()
            .configure_sets(PostUpdate, SeamViewSet.after(TransformSystems::Propagate).before(follow).before(VisibilitySystems::UpdateFrusta))
            .add_systems(PostUpdate, (straddle.after(SeamViewSet), ApplyDeferred, tag, seam_twin_hide, (follow.after(SeamViewSet), seam_sky)).chain().before(VisibilitySystems::CheckVisibility));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decals::DECAL_LAYER;
    use crate::reflection::{MIRROR_CLOUD_LAYER, WATER_LAYER};
    use crate::sky::{ARMS_LAYER, BODY_LAYER, SHADOW_LAYER};

    fn layers(l: &[usize]) -> RenderLayers {
        RenderLayers::from_layers(l)
    }

    /// The main camera's layers (main.rs `setup`).
    fn main_camera() -> RenderLayers {
        layers(&[0, WATER_LAYER, ARMS_LAYER, BODY_LAYER, DECAL_LAYER, crate::camera_overlay::OVERLAY_PRE_IS_LAYER, crate::volumetric_clouds::VOLUME_LAYER])
    }


    fn seam_sides(near: Slot, far: Slot) -> SeamSides {
        SeamSides { opening: Opening { origin: Vec3::ZERO, normal: Vec3::Z, right: Vec3::X, half_width: 241.0, height: 321.0 }, near, far }
    }

    #[test]
    fn twins_move_the_place_water_and_decal_layers_and_keep_the_rest() {
        let main = main_camera();
        let (overlay, volume) = (crate::camera_overlay::OVERLAY_PRE_IS_LAYER, crate::volumetric_clouds::VOLUME_LAYER);
        assert_eq!(twin(Slot::A, &main), main, "slot A: as before the row");
        assert_eq!(twin(Slot::B, &main), layers(&[5, 6, ARMS_LAYER, BODY_LAYER, 24, overlay, volume]));
        assert_eq!(twin(Slot::C, &main), layers(&[27, 32, ARMS_LAYER, BODY_LAYER, 33, overlay, volume]));
        // From any slot's twins to any other's, slot A giving the plain layers back.
        for from in Slot::ALL {
            for to in Slot::ALL {
                assert_eq!(twin(to, &twin(from, &main)), twin(to, &main), "{from:?} to {to:?}");
            }
        }
        assert_eq!(twin(Slot::B, &layers(&[SHADOW_LAYER])), layers(&[SHADOW_LAYER]), "the unseen body's layer is no place's");
        assert_eq!(twin(Slot::C, &RenderLayers::none()), RenderLayers::none());
    }

    #[test]
    fn an_entity_is_on_a_slot_when_tag_would_leave_its_layers() {
        assert!(on_slot(Slot::A, None) && on_slot(Slot::A, Some(&layers(&[0]))));
        assert!(!on_slot(Slot::B, None), "the plain layers are not slot B's");
        assert!(on_slot(Slot::B, Some(&layers(&[5]))));
        assert!(!on_slot(Slot::A, Some(&layers(&[5]))), "slot B's layer is not slot A's");
    }

    #[test]
    fn what_is_drawn_under_a_slot_b_or_c_root_gets_its_twin_layers() {
        let mut world = World::new();
        let mut schedule = Schedule::default();
        schedule.add_systems(tag);
        let current = world.spawn(PlaceRoot { slot: Slot::A }).id();
        let staged = world.spawn(PlaceRoot { slot: Slot::B }).id();
        let cell = world.spawn(ChildOf(staged)).id();
        let shape = world.spawn((Mesh3d::default(), ChildOf(cell))).id();
        let water = world.spawn((Mesh3d::default(), RenderLayers::layer(WATER_LAYER), ChildOf(cell))).id();
        let decal = world.spawn((Mesh3d::default(), RenderLayers::layer(DECAL_LAYER), ChildOf(cell))).id();
        let body = world.spawn((Mesh3d::default(), RenderLayers::layer(BODY_LAYER), ChildOf(cell))).id();
        let lamp = world.spawn((PointLight::default(), ChildOf(cell))).id();
        let here = world.spawn((Mesh3d::default(), ChildOf(current))).id();
        let sky = world.spawn(Mesh3d::default()).id();
        let follower = world.spawn((Mesh3d::default(), SlotAware, ChildOf(staged))).id();
        schedule.run(&mut world);
        let of = |world: &World, e: Entity| (world.get::<RenderLayers>(e).cloned(), world.get::<PlaceLayered>(e).copied());
        let (b, c) = (Some(PlaceLayered(Slot::B)), Some(PlaceLayered(Slot::C)));
        assert_eq!(of(&world, shape), (Some(RenderLayers::layer(5)), b));
        assert_eq!(of(&world, water), (Some(RenderLayers::layer(6)), b));
        assert_eq!(of(&world, decal), (Some(RenderLayers::layer(24)), b));
        assert_eq!(of(&world, body), (Some(RenderLayers::layer(BODY_LAYER)), b), "a layer of no place's is kept");
        assert_eq!(of(&world, lamp), (Some(RenderLayers::layer(5)), b), "lights too");
        assert_eq!(of(&world, here), (None, None), "slot A: nothing new");
        assert_eq!(of(&world, sky), (None, None), "outside the roots");
        assert_eq!(of(&world, follower), (None, None), "follow's, not tag's");
        // Another system sets plain layers again: twinned again.
        world.entity_mut(shape).insert(layers(&[0, SHADOW_LAYER]));
        schedule.run(&mut world);
        assert_eq!(of(&world, shape), (Some(layers(&[5, SHADOW_LAYER])), b));
        // The staged place re-slotted to C (`retag`): what is marked moves, the mark goes.
        world.entity_mut(staged).insert(PlaceRoot { slot: Slot::C });
        for e in [shape, water, lamp] {
            world.entity_mut(e).insert(Retag);
        }
        schedule.run(&mut world);
        assert_eq!(of(&world, shape), (Some(layers(&[27, SHADOW_LAYER])), c));
        assert_eq!(of(&world, water), (Some(RenderLayers::layer(32)), c));
        assert_eq!(of(&world, lamp), (Some(RenderLayers::layer(27)), c));
        assert!(world.get::<Retag>(shape).is_none());
        assert_eq!(of(&world, decal), (Some(RenderLayers::layer(24)), b), "not marked: left as it was");
        // Every root back to A (the staged place released; its cells despawn over frames):
        // what is not marked keeps its place's slot whatever sets its layers...
        world.entity_mut(staged).insert(PlaceRoot { slot: Slot::A });
        world.entity_mut(decal).insert(RenderLayers::layer(DECAL_LAYER));
        schedule.run(&mut world);
        assert_eq!(of(&world, decal), (Some(RenderLayers::layer(24)), b), "a released place's shape keeps its slot until marked");
        // ...and what is marked gets the plain layers, none where there were none, and no
        // component (a travel with the row off).
        for e in [shape, water, decal, body, lamp] {
            world.entity_mut(e).insert(Retag);
        }
        schedule.run(&mut world);
        assert_eq!(of(&world, shape), (Some(layers(&[0, SHADOW_LAYER])), None));
        assert_eq!(of(&world, water), (Some(RenderLayers::layer(WATER_LAYER)), None));
        assert_eq!(of(&world, decal), (Some(RenderLayers::layer(DECAL_LAYER)), None));
        assert_eq!(of(&world, body), (Some(RenderLayers::layer(BODY_LAYER)), None));
        assert_eq!(of(&world, lamp), (None, None));
        let mut marks = world.query_filtered::<Entity, With<Retag>>();
        assert_eq!(marks.iter(&world).count(), 0);
    }

    #[test]
    fn what_goes_with_the_player_follows_the_current_slot() {
        let mut world = World::new();
        let mut schedule = Schedule::default();
        schedule.add_systems(follow);
        world.insert_resource(PlaceSlots::default());
        let main = main_camera();
        let camera = world.spawn((main.clone(), SlotAware)).id();
        let flashlight = world.spawn(SlotAware).id();
        // Row off, one place in slot A: nothing written, nothing added.
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(camera), Some(&main));
        assert_eq!(world.get::<RenderLayers>(flashlight), None);
        // The current place in slot B; the mirror's flat clouds were taken off by
        // reflection/clouds.rs.
        world.insert_resource(PlaceSlots { seam: false, view: None, current: Slot::B, staged: Some(Slot::A) });
        let mirror = world.spawn((layers(&[0, ARMS_LAYER, BODY_LAYER, MIRROR_CLOUD_LAYER]), SlotAware)).id();
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(camera), Some(&twin(Slot::B, &main)));
        assert_eq!(world.get::<RenderLayers>(mirror), Some(&layers(&[5, ARMS_LAYER, BODY_LAYER, MIRROR_CLOUD_LAYER])), "what another system took off stays off");
        assert_eq!(world.get::<RenderLayers>(flashlight), Some(&RenderLayers::layer(5)));
        // The creator's studio, which draws no place: left as it is.
        let studio = layers(&[BODY_LAYER, crate::creator_view::STUDIO_LAYER]);
        world.entity_mut(camera).insert(studio.clone());
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(camera), Some(&studio));
        // The studio closes after a crossing into slot A: the layers it put back follow the
        // current slot.
        world.insert_resource(PlaceSlots { seam: false, view: None, current: Slot::A, staged: None });
        world.entity_mut(camera).insert(twin(Slot::B, &main));
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(camera), Some(&main));
        assert_eq!(world.get::<RenderLayers>(flashlight), Some(&RenderLayers::default()));
    }

    #[test]
    fn in_a_seam_cameras_take_the_near_slot_and_lights_both() {
        let mut world = World::new();
        let mut schedule = Schedule::default();
        schedule.add_systems(follow);
        let main = main_camera();
        let camera = world.spawn((Camera::default(), main.clone(), SlotAware)).id();
        let sun = world.spawn((layers(&[0, SHADOW_LAYER, BODY_LAYER]), SlotAware)).id();
        // A seam, ready, the main camera on the far side of the opening from the
        // current place (slot A current, slot B staged, near B).
        world.insert_resource(PlaceSlots { seam: true, view: None, current: Slot::A, staged: Some(Slot::B) });
        world.insert_resource(SeamView(Some(seam_sides(Slot::B, Slot::A))));
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(camera), Some(&twin(Slot::B, &main)), "a camera draws the near world only");
        assert_eq!(world.get::<RenderLayers>(sun), Some(&layers(&[0, 5, SHADOW_LAYER, BODY_LAYER])), "a light keeps both slots");
        // No seam ready yet: the camera falls back to the current place's slot.
        world.insert_resource(SeamView(None));
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(camera), Some(&main));
        assert_eq!(world.get::<RenderLayers>(sun), Some(&layers(&[0, 5, SHADOW_LAYER, BODY_LAYER])), "the lights still see both places");
        // The seam ends: both back on the current place's slot.
        world.insert_resource(PlaceSlots { seam: false, view: None, current: Slot::A, staged: None });
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(camera), Some(&main));
        assert_eq!(world.get::<RenderLayers>(sun), Some(&layers(&[0, SHADOW_LAYER, BODY_LAYER])));
    }

    #[test]
    fn the_sky_is_on_both_slots_in_a_seam_and_never_written_with_the_row_off() {
        let mut world = World::new();
        let mut schedule = Schedule::default();
        schedule.add_systems(seam_sky);
        world.insert_resource(PlaceSlots::default());
        let dome = world.spawn((Mesh3d::default(), SeamSky)).id();
        let flat = world.spawn((Mesh3d::default(), SeamSky, RenderLayers::layer(crate::volumetric_clouds::FLAT_CLOUD_LAYER))).id();
        // Row off: nothing written, and the flat cloud layer is kept as it was.
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(dome), None, "row off: never written");
        assert_eq!(world.get::<RenderLayers>(flat), Some(&RenderLayers::layer(crate::volumetric_clouds::FLAT_CLOUD_LAYER)));
        // A seam: both slots, except a flat layer the volume has taken, which
        // stays on layer 20 alone.
        world.insert_resource(PlaceSlots { seam: true, view: None, current: Slot::A, staged: Some(Slot::B) });
        world.insert_resource(SeamView(Some(seam_sides(Slot::A, Slot::B))));
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(dome), Some(&layers(&[0, 5])));
        assert_eq!(world.get::<RenderLayers>(flat), Some(&RenderLayers::layer(crate::volumetric_clouds::FLAT_CLOUD_LAYER)), "twin keeps layer 20: the volume's move stands");
        // A view-only second seam copy (MultiSeam): the sky takes its slot too.
        world.insert_resource(PlaceSlots { seam: true, view: Some(Slot::C), current: Slot::A, staged: Some(Slot::B) });
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(dome), Some(&layers(&[0, 5, 27])), "the sky on all three places' slots in a two-seam view");
        // The seam ends: back on the current place's slot alone.
        world.insert_resource(PlaceSlots { seam: false, view: None, current: Slot::A, staged: None });
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(dome), Some(&RenderLayers::layer(0)));
        assert_eq!(world.get::<RenderLayers>(flat), Some(&RenderLayers::layer(crate::volumetric_clouds::FLAT_CLOUD_LAYER)));
        // A seam entered and released deep in the far world: the place left is current
        // on slot B, and the sky follows it there, not back to slot A (the cameras are
        // on B by then; on A the dome vanished, IMG11/12 [observed: owner 2026-12-19]).
        world.insert_resource(PlaceSlots { seam: false, view: None, current: Slot::B, staged: None });
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(dome), Some(&layers(&[5])), "the sky on the current place's slot B after the seam");
    }

    #[test]
    fn a_body_in_the_seam_band_keeps_both_slots_until_it_leaves() {
        use std::sync::Arc;
        let rig = || crate::limbs::ActorRig { reference: 1, base: 1, body: 1, skeleton: String::new(), skel: Arc::new(Default::default()), nodes: vec![], base_scale: 1.0 };
        let mut world = World::new();
        let mut schedule = Schedule::default();
        schedule.add_systems((straddle, ApplyDeferred, tag).chain());
        world.insert_resource(PlaceSlots { seam: true, view: None, current: Slot::A, staged: Some(Slot::B) });
        world.insert_resource(SeamView(Some(seam_sides(Slot::A, Slot::B))));
        let current = world.spawn(PlaceRoot { slot: Slot::A }).id();
        let staged = world.spawn(PlaceRoot { slot: Slot::B }).id();
        // One body each side, its root at the plane in render space.
        let at_plane = GlobalTransform::from(Transform::from_xyz(0.0, 10.0, 50.0));
        let here = world.spawn((rig(), at_plane, ChildOf(current))).id();
        let here_part = world.spawn((Mesh3d::default(), ChildOf(here))).id();
        let here_lamp = world.spawn((PointLight::default(), ChildOf(here_part))).id();
        let there = world.spawn((rig(), at_plane, ChildOf(staged))).id();
        let there_part = world.spawn((Mesh3d::default(), ChildOf(there))).id();
        schedule.run(&mut world);
        for e in [here_part, here_lamp, there_part] {
            assert!(world.get::<SeamStraddle>(e).is_some(), "{e:?} marked");
            assert_eq!(world.get::<RenderLayers>(e), Some(&layers(&[0, 5])), "{e:?} both seam slots");
        }
        // A further straddle+tag run leaves a straddling body uncollapsed.
        schedule.run(&mut world);
        assert_eq!(world.get::<RenderLayers>(there_part), Some(&layers(&[0, 5])));
        assert!(world.get::<SeamStraddle>(there_part).is_some());
        // The near body walks out of the band: unmarked, and tag gives its
        // root's (slot A) layers back.
        world.entity_mut(here).insert(GlobalTransform::from(Transform::from_xyz(0.0, 5000.0, 50.0)));
        schedule.run(&mut world);
        assert!(world.get::<SeamStraddle>(here_part).is_none());
        assert!(world.get::<Retag>(here_part).is_none(), "tag consumed the mark");
        assert_eq!(world.get::<RenderLayers>(here_part), None, "slot A: plain layers, none written");
        assert_eq!(world.get::<RenderLayers>(here_lamp), None);
        assert_eq!(world.get::<RenderLayers>(there_part), Some(&layers(&[0, 5])), "the far body still straddles");
        // It walks out too: its root's slot (B) comes back.
        world.entity_mut(there).insert(GlobalTransform::from(Transform::from_xyz(0.0, 5000.0, 50.0)));
        schedule.run(&mut world);
        assert!(world.get::<SeamStraddle>(there_part).is_none());
        assert_eq!(world.get::<RenderLayers>(there_part), Some(&RenderLayers::layer(5)));
        assert_eq!(world.get::<PlaceLayered>(there_part), Some(&PlaceLayered(Slot::B)));
    }

    /// #8713: a lying corpse's root can stand further from the plane than a living body's
    /// and still have limbs across it, so its band is wider; the lamps within the lamp band
    /// of the opening light both places (not those an actor carries, which go with its
    /// body), and all of it goes when the seam does.
    #[test]
    fn a_corpse_straddles_from_further_and_lamps_near_the_opening_light_both_places() {
        use std::sync::Arc;
        let rig = || crate::limbs::ActorRig { reference: 1, base: 1, body: 1, skeleton: String::new(), skel: Arc::new(Default::default()), nodes: vec![], base_scale: 1.0 };
        let mut world = World::new();
        let mut schedule = Schedule::default();
        schedule.add_systems((straddle, ApplyDeferred, tag).chain());
        world.insert_resource(PlaceSlots { seam: true, view: None, current: Slot::A, staged: Some(Slot::B) });
        world.insert_resource(SeamView(Some(seam_sides(Slot::A, Slot::B))));
        let current = world.spawn(PlaceRoot { slot: Slot::A }).id();
        let staged = world.spawn(PlaceRoot { slot: Slot::B }).id();
        // In render space the plane is z = 0 and the width x; `at(z)` is z units from it.
        let at = |z: f32| GlobalTransform::from(Transform::from_xyz(0.0, 10.0, z));
        let living = world.spawn((rig(), at(200.0), ChildOf(current))).id();
        let living_part = world.spawn((Mesh3d::default(), ChildOf(living))).id();
        let corpse = world.spawn((rig(), crate::ragdoll::Corpse::default(), at(200.0), ChildOf(current))).id();
        let corpse_part = world.spawn((Mesh3d::default(), ChildOf(corpse))).id();
        let here_lamp = world.spawn((PointLight::default(), at(300.0), ChildOf(current))).id();
        let there_lamp = world.spawn((SpotLight::default(), at(-300.0), ChildOf(staged))).id();
        let distant_lamp = world.spawn((PointLight::default(), at(700.0), ChildOf(current))).id();
        let carried_lamp = world.spawn((PointLight::default(), at(300.0), ChildOf(living_part))).id();
        schedule.run(&mut world);
        assert!(world.get::<SeamStraddle>(living_part).is_none(), "a living body 200 units from the plane is not in the band");
        assert_eq!(world.get::<RenderLayers>(corpse_part), Some(&layers(&[0, 5])), "a corpse is, from 256");
        for lamp in [here_lamp, there_lamp] {
            assert!(world.get::<SeamStraddle>(lamp).is_some(), "{lamp:?} marked");
            assert_eq!(world.get::<RenderLayers>(lamp), Some(&layers(&[0, 5])), "{lamp:?} lights both places");
        }
        for lamp in [distant_lamp, carried_lamp] {
            assert!(world.get::<SeamStraddle>(lamp).is_none(), "{lamp:?} too far, or an actor's");
        }
        assert_eq!(world.get::<RenderLayers>(distant_lamp), None);
        // The lamp that stands there steps back out of the band (a lamp swung on a hook,
        // a light moved by a script): its place's slot comes back.
        world.entity_mut(here_lamp).insert(at(900.0));
        world.entity_mut(there_lamp).insert(at(-900.0));
        schedule.run(&mut world);
        assert!(world.get::<SeamStraddle>(here_lamp).is_none());
        assert_eq!(world.get::<RenderLayers>(here_lamp), None, "slot A: plain layers");
        assert_eq!(world.get::<RenderLayers>(there_lamp), Some(&RenderLayers::layer(5)), "slot B's");
        // The seam ends: the corpse's part is unmarked too.
        world.insert_resource(SeamView(None));
        world.insert_resource(PlaceSlots { seam: false, view: None, current: Slot::A, staged: None });
        schedule.run(&mut world);
        assert!(world.get::<SeamStraddle>(corpse_part).is_none());
    }

    #[test]
    fn rooms_cull_the_current_place_alone_and_give_back_the_slot_wanted_now() {
        use bevy::ecs::system::SystemState;
        let mut world = World::new();
        let current = world.spawn(PlaceRoot { slot: Slot::A }).id();
        let staged = world.spawn(PlaceRoot { slot: Slot::B }).id();
        let here = world.spawn(ChildOf(current)).id();
        let there = world.spawn(ChildOf(staged)).id();
        let mut state: SystemState<(Query<&ChildOf>, Query<&PlaceRoot>)> = SystemState::new(&mut world);
        let (parents, roots) = state.get(&world).expect("plain queries");
        let in_a = PlaceSlots { seam: false, view: None, current: Slot::A, staged: Some(Slot::B) };
        let in_b = PlaceSlots { seam: false, view: None, current: Slot::B, staged: Some(Slot::A) };
        let b = PlaceLayered(Slot::B);
        // Not tagged yet while the current place holds A: its root says.
        assert!(in_current(here, None, &in_a, &parents, &roots));
        assert!(!in_current(there, None, &in_a, &parents, &roots));
        assert!(in_current(there, Some(&b), &in_b, &parents, &roots));
        assert!(!in_current(here, None, &in_b, &parents, &roots), "the staged exterior");
        assert!(in_current(there, None, &PlaceSlots::default(), &parents, &roots), "one place: as before the row");
        // Hidden only with no layers of its own; given back what its slot wants now.
        let five = RenderLayers::layer(5);
        assert!(plain(None, None) && plain(Some(&b), Some(&five)));
        assert!(!plain(None, Some(&RenderLayers::layer(WATER_LAYER))) && !plain(Some(&b), Some(&RenderLayers::layer(6))), "layers of its own");
        assert_eq!(restored(None, None), None);
        assert_eq!(restored(Some(&b), Some(&five)), Some(five.clone()));
        assert_eq!(restored(Some(&b), None), Some(five.clone()), "moved from A to B while hidden");
        assert_eq!(restored(None, Some(&five)), None, "moved from B to A while hidden");
    }
}

// --- roots and slots (RenderWorld) ---
//
// Which slot each place takes (world.rs sets it on the roots when staging starts, at a
// crossing and at a classic travel) and the slot change of a place already drawn
// ([`retag`]).

/// On a drawn entity whose place changed slot after it was given its layers: [`retag`]
/// (or a body moved to the other root) marks it, and the propagation (`tag`) gives it the
/// twin layers of its root's slot from the ones it has, then removes the mark. A slot
/// change cannot insert `RenderLayers` on what has none (that would change which cameras
/// see it), so the entities are marked instead [design, #5771].
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Retag;

/// What the propagation gives layers to, and so what [`retag`] marks: meshes and lights.
pub type Layered = Or<(With<Mesh3d>, With<PointLight>, With<SpotLight>)>;

/// Give the place under `root` the slot `to` (it held `from`): the root's [`PlaceRoot`] is
/// set and, when the slot changes, everything drawn below it is marked [`Retag`]
/// ([`mark_retag`]), but for the subtrees `skip` names (cells about to be despawned). A
/// walk of the place's entities at a slot change only: an interior started in with the
/// row on holds A when an exterior is staged, and a classic travel moves the current root
/// to its destination's slot with the player's body still under it [design, #5771].
pub fn retag(commands: &mut Commands, root: Entity, from: Slot, to: Slot, children: &Query<&Children>, layered: &Query<(), Layered>, skip: impl Fn(Entity) -> bool) {
    commands.entity(root).insert(PlaceRoot { slot: to });
    if from == to {
        return;
    }
    for &e in children.get(root).map_or(&[][..], |c| &c[..]) {
        if !skip(e) {
            mark_retag(commands, e, children, layered);
        }
    }
}

/// Mark `top` and everything below it that is drawn ([`Layered`]) [`Retag`]: a subtree
/// that changed place slot (moved under the other root, or its root's slot changed).
/// `try_insert`: an entity the commands before these despawn is left alone.
pub fn mark_retag(commands: &mut Commands, top: Entity, children: &Query<&Children>, layered: &Query<(), Layered>) {
    let mut stack = vec![top];
    while let Some(e) = stack.pop() {
        if layered.contains(e) {
            commands.entity(e).try_insert(Retag);
        }
        if let Ok(c) = children.get(e) {
            stack.extend(c.iter());
        }
    }
}

/// The slot of a place being staged, and the slot the current place moves to first
/// (`Some` only when it holds the one wanted). The exterior is always A (links join an
/// exterior to interiors only, so `current` is then an interior's): an interior started in
/// holds A and moves to B. An interior takes B, or C when the current place holds B. So
/// the two live places never share a slot [design, #5771].
pub fn stage_slots(exterior: bool, current: Slot) -> (Slot, Option<Slot>) {
    match (exterior, current) {
        (true, Slot::A) => (Slot::A, Some(Slot::B)),
        (true, _) => (Slot::A, None),
        (false, Slot::B) => (Slot::C, None),
        (false, _) => (Slot::B, None),
    }
}

/// The current place's slot after a classic travel (behind a loading screen): the
/// exterior A; an interior B while the row is on, so an exterior can be staged from it
/// with no [`retag`]; A with the row off, as before the row [design, #5771].
pub fn travel_slot(interior: bool, row_on: bool) -> Slot {
    if interior && row_on {
        Slot::B
    } else {
        Slot::A
    }
}

#[cfg(test)]
mod slot_tests {
    use super::*;

    /// Staging never gives the staged place the current one's slot, the exterior is
    /// always A, and with the row off a travel keeps everything in A.
    #[test]
    fn live_places_never_share_a_slot_and_the_exterior_is_a() {
        for current in [Slot::A, Slot::B, Slot::C] {
            for exterior in [true, false] {
                let (staged, moved) = stage_slots(exterior, current);
                assert_ne!(staged, moved.unwrap_or(current), "{exterior} from {current:?}");
                assert_eq!(staged == Slot::A, exterior, "{exterior} from {current:?}");
            }
        }
        assert_eq!(stage_slots(true, Slot::A), (Slot::A, Some(Slot::B)));
        assert_eq!(stage_slots(false, Slot::B), (Slot::C, None));
        assert_eq!(stage_slots(false, Slot::C), (Slot::B, None));
        assert_eq!([travel_slot(true, false), travel_slot(false, true), travel_slot(true, true)], [Slot::A, Slot::A, Slot::B]);
    }
}
