//! Reading and building a physics cell away from the world: the plugin records (cell,
//! placements, LAND), the models' collision (archive read, NIF parse, collision blocks
//! to `fnv_collide` objects) and the rapier shapes. All of it is pure, so it runs on the
//! loader thread ([`super::loader`]) as well as inline; only inserting the result
//! ([`super::PhysState::load`], `stream`) touches the world.
//!
//! Whether a reference is in the world is not decided here: the simulation can change
//! that while a cell is being prepared, so every reference is prepared and the check is
//! made when the cell is inserted.

use super::cells::PhysCell;
use super::drawn::DrawnFloors;
use super::LoadTimes;
use crate::PlayData;
use fnv_collide::anim::ModelAnim;
use fnv_collide::nif::NodeTree;
use fnv_collide::{CollisionObject, Iso};
use fnv_nif::file::NifFile;
use fnv_nif::scene::Decoded;
use fnv_phys::{ref_collision_with, ModelCollision, PhysParams, PreparedRef, PreparedTerrain, RefCollisionOptions, RefPose};
use fnv_world::land_surface::{block_of, load_heights, LandIds, Surface, SurfaceSpec};
use fnv_world::placed::base_object;
use fnv_world::Placement;
use nvf_assets::GameData;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

pub(super) fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

type Objects = Arc<Vec<CollisionObject>>;

/// What a model contributes: its solid collision objects, its water volumes (phantoms
/// on the Water layer, physics.md §6.6), its animation when its sequences move a node
/// of a keyframed collision object or it is a door model with "Open" and "Close"
/// sequences (`crate::doors`, [`AnimatedBodies`]), and for a model with collision the floors
/// of its drawn geometry ([`DrawnFloors`]) and its node tree (to pose the objects,
/// [`pose_stored`]), and its trigger volumes (phantoms on the Trigger layer, the traps'
/// pressure boxes, `crate::script_trigger`, and on the Gas Trap layer, the gas clouds,
/// `crate::gas_traps`); or why it could not be read.
type ModelResult = Result<(Objects, Objects, Option<Arc<ModelAnim>>, Option<Arc<DrawnFloors>>, Option<Arc<NodeTree>>, Objects), String>;

/// Collision per model path (lower case), shared by the loader thread and the main
/// thread. A model is read once: a second caller waits for the first.
#[derive(Default)]
pub struct ModelCache {
    map: Mutex<HashMap<String, Arc<OnceLock<ModelResult>>>>,
}

impl ModelCache {
    fn slot(&self, path: &str) -> Arc<OnceLock<ModelResult>> {
        self.map.lock().unwrap_or_else(|e| e.into_inner()).entry(path.to_ascii_lowercase()).or_default().clone()
    }

    fn read(&self, data: &GameData, path: &str, times: &mut LoadTimes) -> ModelResult {
        self.slot(path)
            .get_or_init(|| {
                let r = read_model(data, path, times);
                if let Err(e) = &r {
                    bevy::log::debug!("collision of {path}: {e}");
                }
                r
            })
            .clone()
    }

    /// A model's solid collision objects (empty when it has none), read through
    /// `fnv_collide::nif` once.
    pub fn objects(&self, data: &GameData, path: &str, times: &mut LoadTimes) -> Result<Objects, String> {
        self.read(data, path, times).map(|(solid, ..)| solid)
    }

    /// The floors of a model's drawn geometry, when it was read (by
    /// [`ModelCache::objects`]) and has collision and floors.
    pub fn drawn(&self, path: &str) -> Option<Arc<DrawnFloors>> {
        match self.slot(path).get() {
            Some(Ok((_, _, _, drawn, ..))) => drawn.clone(),
            _ => None,
        }
    }

    /// A door model's animation (read through the cache), when it has "Open" and
    /// "Close" sequences that move its nodes.
    pub fn door_anim(&self, data: &GameData, path: &str, times: &mut LoadTimes) -> Option<Arc<ModelAnim>> {
        self.anim(data, path, times).filter(|a| a.door().is_some())
    }

    /// A model's animation (read through the cache), when its sequences move a node of a
    /// keyframed collision object (or it is a door's).
    pub fn anim(&self, data: &GameData, path: &str, times: &mut LoadTimes) -> Option<Arc<ModelAnim>> {
        self.read(data, path, times).ok().and_then(|(_, _, anim, ..)| anim)
    }

    /// The node tree of a model with collision (read through the cache).
    pub fn tree(&self, data: &GameData, path: &str, times: &mut LoadTimes) -> Option<Arc<NodeTree>> {
        self.read(data, path, times).ok().and_then(|(_, _, _, _, tree, _)| tree)
    }

    /// A model's trigger volumes (phantoms on the Trigger and Gas Trap layers), when it was read
    /// already (by the cell loader); `None` while it was not.
    pub fn triggers(&self, path: &str) -> Option<Objects> {
        match self.slot(path).get() {
            Some(Ok((.., triggers))) => Some(triggers.clone()),
            Some(Err(_)) => Some(Arc::default()),
            None => None,
        }
    }
}

/// Collision objects read from the archives through the shared cache.
struct Models<'a> {
    data: &'a GameData,
    cache: &'a ModelCache,
    times: &'a mut LoadTimes,
}

impl ModelCollision for Models<'_> {
    fn objects(&mut self, path: &str) -> Result<Objects, String> {
        self.cache.objects(self.data, path, self.times)
    }

    fn water(&mut self, path: &str) -> Objects {
        match self.cache.slot(path).get() {
            Some(Ok((_, water, ..))) => water.clone(),
            _ => Arc::default(),
        }
    }
}

/// A panic while building a model's collision is that model's failure (no collision),
/// not the game's (`nvf_assets::guard`).
fn read_model(data: &GameData, path: &str, times: &mut LoadTimes) -> ModelResult {
    nvf_assets::guard::guarded(|| read_model_unguarded(data, path, times))
}

fn read_model_unguarded(data: &GameData, path: &str, times: &mut LoadTimes) -> ModelResult {
    let schema = &*data.schema;
    // Beside `times`: the same parts for the exit's summary of both readers (#3149).
    let mut timed = nvf_assets::load_times::Timed::start(&nvf_assets::load_times::COLLISION);
    let t = Instant::now();
    let read = data.vfs.read(path);
    times.read += ms_since(t);
    timed.read();
    let bytes = match read {
        None => return Err("not found".to_string()),
        Some(Err(e)) => return Err(e.to_string()),
        Some(Ok(bytes)) => bytes,
    };
    let t = Instant::now();
    let file = NifFile::parse(&bytes, Some(schema)).map_err(|e| e.to_string());
    timed.parsed();
    let dec = file.as_ref().ok().map(|file| Decoded::new(file, &bytes, schema));
    timed.decoded();
    times.parse += ms_since(t);
    let file = file?;
    let t = Instant::now();
    let (solid, phantoms, _) = fnv_collide::nif::collision_and_phantoms(&file, dec.as_ref().expect("decoded with the file"));
    let (water, rest): (Vec<CollisionObject>, Vec<CollisionObject>) = phantoms.into_iter().partition(|o| o.layer == fnv_phys::layers::WATER);
    // The Gas Trap layer's phantoms are the gas clouds' volumes (`TrapGasFire01.NIF`: a
    // sphere phantom on layer 24 and nothing solid [observed: `fnvtool nif decode`]):
    // kept with the triggers, so walking in, shots and blasts reach their scripts
    // (`crate::gas_traps`, #2687).
    let triggers: Vec<CollisionObject> = rest.into_iter().filter(|o| o.layer == fnv_phys::layers::TRIGGER || o.layer == fnv_phys::layers::GAS_TRAP).collect();
    let dec = dec.expect("decoded with the file");
    // Only a model with embedded sequences and a body physics does not move itself can
    // have collision that follows an animation.
    let sequenced = file.blocks.iter().any(|b| b.type_name == "NiControllerSequence");
    let anim = (sequenced && solid.iter().any(|o| o.motion != fnv_collide::Motion::Dynamic)).then(|| ModelAnim::new(&file, &dec));
    let anim = anim.filter(|a| a.door().is_some() || solid.iter().any(|o| moved_by(a, o))).map(Arc::new);
    // Only what can be stood on needs its drawn floors.
    let drawn = if solid.is_empty() { None } else { DrawnFloors::from_nif(&file, &dec).map(Arc::new) };
    let tree = (!solid.is_empty()).then(|| Arc::new(NodeTree::new(&file, &dec)));
    times.convert += ms_since(t);
    Ok((Arc::new(solid), Arc::new(water), anim, drawn, tree, Arc::new(triggers)))
}

/// What preparing needs: the plugins, the archives and the world's parameters. Cheap to
/// clone (references and `Arc`s).
#[derive(Clone)]
pub struct Source {
    pub d: PlayData,
    /// Without archives only terrain and collision primitives load.
    pub data: Option<GameData>,
    pub models: Arc<ModelCache>,
    pub params: PhysParams,
}

/// One cell to prepare.
#[derive(Debug, Clone)]
pub struct Job {
    pub cell: PhysCell,
    /// The cell's references and, outdoors, the worldspace's persistent references
    /// standing in the square: sorted by FormID, no duplicates.
    pub refs: Vec<u32>,
    /// The cell's LAND record (exterior squares with terrain).
    pub land: Option<u32>,
    /// The LAND records of the cell and the eight around it (`fnv_world::land_surface::LandIds`):
    /// a smoothed surface reads the neighbours' along its edges.
    pub lands: LandIds,
    /// The surface the terrain is built on (`crate::smooth_terrain::spec`, fixed for the
    /// run and taken when the job is made: the worker never reads the settings).
    pub surface: SurfaceSpec,
    /// References the simulation holds at another pose than their placement (position,
    /// Euler angles; `SimState::moved_pose`), by FormID: their collision is built there.
    pub poses: Vec<(u32, [f32; 3], [f32; 3])>,
    /// References a script scaled (SetScale; `SimState::script_scale`), by FormID: their
    /// collision is built at that scale, none below `crate::sim::MIN_DRAWN_SCALE`.
    pub scales: Vec<(u32, f32)>,
    /// Destroyed references' destruction models (`PhysState::destruction_models`), by
    /// FormID: their collision is built from it.
    pub models: Vec<(u32, String)>,
    /// Load doors built as doors that open (seamless doors, #5771: the `seamless-doors` row
    /// on and the door's link seamless, `crate::seamless::seamless_link`), by FormID, sorted:
    /// their collision follows their open/close clock as an in-place door's does.
    pub seamless: Vec<u32>,
}

impl Job {
    /// The simulation's pose of `r`, when it overrides the placement.
    pub(crate) fn pose_of(&self, r: u32) -> Option<([f32; 3], [f32; 3])> {
        self.poses.binary_search_by_key(&r, |p| p.0).ok().map(|i| (self.poses[i].1, self.poses[i].2))
    }

    /// The scale a script set on `r`, when it overrides the placement's.
    pub(crate) fn scale_of(&self, r: u32) -> Option<f32> {
        self.scales.binary_search_by_key(&r, |p| p.0).ok().map(|i| self.scales[i].1)
    }

    /// The destruction model `r` collides as, when it has one.
    pub(crate) fn model_of(&self, r: u32) -> Option<&str> {
        self.models.binary_search_by_key(&r, |p| p.0).ok().map(|i| self.models[i].1.as_str())
    }

    /// Whether load door `r` is built as a door that opens ([`Job::seamless`]).
    pub(crate) fn seamless_door(&self, r: u32) -> bool {
        self.seamless.binary_search(&r).is_ok()
    }
}

/// A placement at the simulation's pose `pose` (position, Euler angles), when given.
pub fn at_pose(mut pl: Placement, pose: Option<([f32; 3], [f32; 3])>) -> Placement {
    if let Some((position, rotation)) = pose {
        pl.position = position;
        pl.rotation = rotation;
    }
    pl
}

/// A reference's collision, prepared.
pub struct RefShapes {
    /// The `refs.counts` outcomes `ref_collision` reported, in order.
    pub tallies: Vec<&'static str>,
    /// Water volumes of the model in the reference's frame (`RefCollision::water`).
    pub water: Vec<CollisionObject>,
    /// The shapes, when the reference has collision objects.
    pub prepared: Option<PreparedRef>,
    /// The collision object's node and body transforms, when the model has exactly one
    /// object and it is dynamic: physics can move the reference, and the body's pose
    /// gives the reference's (`crate::dropped::ref_pose_from_body`).
    pub dynamic_local: Option<fnv_collide::Iso>,
    /// A door that opens where it stands (no XTEL, or a seamless load door, #5771): what
    /// moves its keyframed bodies.
    pub door: Option<DoorDrive>,
    /// Any other reference whose model's sequences move its keyframed bodies (a gate, a
    /// lift, a drawbridge built as an activator): they follow the group its drawn model
    /// plays (`super::pose_groups`; issue #1396).
    pub animated: Option<AnimatedBodies>,
    /// The floors of the model's drawn geometry, for a reference whose collision stays
    /// where it was placed (not dynamic, not a door that opens in place).
    pub drawn: Option<Arc<DrawnFloors>>,
    /// The destruction model the collision was built from (`Job::models`).
    pub model: Option<String>,
}

/// The keyframed bodies of a door that opens in place (`crate::doors`), posed from its
/// model's "Open" and "Close" sequences.
#[derive(Clone)]
pub struct DoorBodies {
    pub anim: Arc<ModelAnim>,
    /// (object index in the reference's collision objects, node block, body transform)
    /// of each keyframed object.
    pub objects: Vec<(u16, usize, fnv_collide::Iso)>,
}

/// The keyframed bodies of a reference that is not a door opening in place, posed from
/// whichever of its model's sequences plays on it (`PlayGroup`, an idle, an activator's
/// Open and Close): the same shape as [`DoorBodies`], only the bodies a sequence moves.
pub type AnimatedBodies = DoorBodies;

/// The keyframed bodies of a load door built to open whose model has no sequences (seamless
/// doors, #5771): one leaf, turned as a piece about a vertical edge of its bounds, or a double
/// door's two (`fnv_world::doorway::DoorKind::Double`, [`split_double`]), each about its own
/// outer edge (`super::PosedDoor`, `fnv_collide::swing`).
#[derive(Clone)]
pub struct SwingBodies {
    /// Where its hinges stand (model space, min and max): one leaf's own collision's bounds
    /// (its DOOR record's, with none), or a double door's two leaves together.
    pub bounds: ([f32; 3], [f32; 3]),
    /// (object index in the reference's collision objects, node transform, body transform)
    /// of each body the swing turns: every one physics does not move itself, keyframed.
    pub objects: Vec<(u16, fnv_collide::Iso, fnv_collide::Iso)>,
    /// A double door's: the side of its middle (-1 / +1) each of `objects` swings with, in
    /// their order; empty for one leaf.
    pub sides: Vec<f32>,
}

/// What moves a door's keyframed bodies (`super::PosedDoor`).
#[derive(Clone)]
pub enum DoorDrive {
    /// Its model's "Open" and "Close" sequences.
    Sequences(DoorBodies),
    /// A seamless load door's single leaf, swung about its hinge (#5771).
    Swing(SwingBodies),
}

impl DoorDrive {
    /// It moves no body.
    pub fn is_empty(&self) -> bool {
        match self {
            DoorDrive::Sequences(b) => b.objects.is_empty(),
            DoorDrive::Swing(b) => b.objects.is_empty(),
        }
    }
}

/// Whether some sequence of `anim` moves the node of object `o`, which physics does not
/// move itself (keyframed or fixed: a dynamic body falls and is pushed on its own).
fn moved_by(anim: &ModelAnim, o: &CollisionObject) -> bool {
    o.motion != fnv_collide::Motion::Dynamic && anim.moves_block(o.node_block)
}

/// The model of a DOOR reference that opens where it stands: one without XTEL, or a load
/// door built to open (`seamless`: the `seamless-doors` row on and its link seamless, #5771).
fn in_place_door_model(src: &Source, pl: &Placement, seamless: bool) -> Option<String> {
    if pl.teleport && !seamless {
        return None;
    }
    let base = base_object(src.d.lo, src.d.schema, pl.base?)?;
    (&base.sig == b"DOOR").then(|| base.model_path()).flatten()
}

/// Model-space bounds (min, max).
type Bounds = ([f32; 3], [f32; 3]);

/// Bounds `b` grown to take in `p`.
fn grow(b: Option<Bounds>, p: [f32; 3]) -> Option<Bounds> {
    Some(match b {
        None => (p, p),
        Some((lo, hi)) => (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k]))),
    })
}

/// [design, #5771] The bounds of collision objects `objects` (model space, game units), what
/// a door with an empty OBND swings by here (`fnv_world::door_shape::door_bounds`); `None`
/// without any.
fn collision_bounds(objects: &[CollisionObject]) -> Option<Bounds> {
    objects.iter().map(CollisionObject::root_bounds).filter(|b| b.min[0] <= b.max[0]).fold(None, |acc, b| grow(grow(acc, b.min), b.max))
}

/// [design, #5771] A double door's collision split into its two leaves at the middle of its
/// DOOR record's `bounds` (`fnv_world::doorway::{width_axis, side_of}`), as nvforever splits
/// its drawing (nvf-assets `ModelCtx::door_halves`): a body thicker than a leaf can be (its
/// frame) stays where it is; a body wholly on one side swings with that leaf; a body across
/// the middle (one holding both leaves: a static double door's slab, `hoteldoor01.nif`'s hull)
/// is cut there into two (`fnv_collide::cut::cut`: a mesh's triangles by side, those across
/// clipped; a box or hull clipped exactly). The two leaves' bounds together and the (object
/// index, side) of every body that swings, `objects` then holding the cut halves; `Err` why
/// not (a body across the middle of a kind not cut: a sphere, a capsule, a compound; a side
/// with nothing, a leaf too wide: `halves_fit`), `objects` left as they were.
pub fn split_double(objects: &mut Vec<CollisionObject>, bounds: Bounds) -> Result<(Bounds, Vec<(usize, f32)>), String> {
    use fnv_world::doorway::{halves_fit, side_of, width_axis, LEAF_THICKNESS_MAX, SPLIT_REACH};
    let (w, mid) = width_axis(bounds);
    let thin = 1 - w;
    let mut sides = Vec::new();
    let mut cuts = Vec::new();
    let (mut along, mut leaves): ([Option<(f32, f32)>; 2], Option<Bounds>) = ([None; 2], None);
    let mut take = |side: f32, lo: [f32; 3], hi: [f32; 3], leaves: &mut Option<Bounds>| {
        let a = &mut along[usize::from(side > 0.0)];
        *a = Some(a.map_or((lo[w], hi[w]), |(l, h)| (l.min(lo[w]), h.max(hi[w]))));
        *leaves = grow(grow(*leaves, lo), hi);
    };
    for (i, o) in objects.iter().enumerate().filter(|(_, o)| o.motion != fnv_collide::Motion::Dynamic) {
        let iso = o.node_transform.compose(&o.body_transform);
        let mut b = None;
        o.shape.bound_points(&iso, &mut |p| b = grow(b, p));
        let Some((lo, hi)) = b else { continue };
        if hi[thin] - lo[thin] > LEAF_THICKNESS_MAX {
            continue;
        }
        if let Some(side) = side_of(lo[w], hi[w], mid) {
            take(side, lo, hi, &mut leaves);
            sides.push((i, side));
            continue;
        }
        let parts = fnv_collide::cut::cut(&o.shape, &iso, w, mid, SPLIT_REACH)
            .ok_or_else(|| format!("body {i} ({}) crosses the middle and is not a shape that is cut", o.node.as_deref().unwrap_or("?")))?;
        for (k, part) in parts.iter().enumerate() {
            if let Some(s) = part {
                s.bound_points(&iso, &mut |p| take(if k == 0 { -1.0 } else { 1.0 }, p, p, &mut leaves));
            }
        }
        match parts {
            [Some(below), Some(above)] => cuts.push((i, [below, above])),
            // Everything on one side after all: the body swings whole with that leaf.
            [None, _] => sides.push((i, 1.0)),
            [_, None] => sides.push((i, -1.0)),
        }
    }
    halves_fit(bounds, along[0], along[1])?;
    let leaves = leaves.ok_or("no leaf")?;
    for (i, [below, above]) in cuts {
        let mut upper = objects[i].clone();
        upper.shape = above.into();
        objects[i].shape = below.into();
        sides.push((i, -1.0));
        sides.push((objects.len(), 1.0));
        objects.push(upper);
    }
    Ok((leaves, sides))
}

/// A reference of a prepared cell.
pub struct Entry {
    pub form_id: u32,
    /// `None` when its record could not be read.
    pub placement: Option<Placement>,
    pub shapes: Option<RefShapes>,
}

/// A cell ready to insert.
pub struct Prepared {
    pub cell: PhysCell,
    /// The landscape surface the terrain collider was built on (exterior squares with
    /// terrain): the LAND grid as stored or smoothed, as the renderer draws it.
    pub surface: Option<Surface>,
    pub terrain: Option<PreparedTerrain>,
    /// The job's references, in its (FormID) order.
    pub refs: Vec<Entry>,
    /// Time spent preparing, per part (on whichever thread prepared it).
    pub times: LoadTimes,
}

/// Prepare a cell: terrain, then every reference's collision (in the world or not).
pub fn cell(src: &Source, job: &Job) -> Prepared {
    let mut times = LoadTimes::default();
    let d = &src.d;
    let mut out =
        Prepared { cell: job.cell, surface: None, terrain: None, refs: Vec::with_capacity(job.refs.len()), times: LoadTimes::default() };
    if let (PhysCell::Exterior(x, y), Some(land)) = (job.cell, job.land) {
        let t = Instant::now();
        let mut ids = job.lands;
        ids[1][1] = Some(land);
        let heights = load_heights(d.lo, d.schema, &ids, job.surface.is_smoothed());
        times.records += ms_since(t);
        let t = Instant::now();
        out.surface = Surface::new(&block_of(&heights), job.surface);
        if let Some(s) = &out.surface {
            out.terrain = Some(PreparedTerrain::from_surface(&src.params, (x, y), s));
        }
        times.shapes += ms_since(t);
    }
    for &r in &job.refs {
        let t = Instant::now();
        let mut pl = d.index.placement(d.lo, d.schema, r).map(|pl| at_pose(pl, job.pose_of(r)));
        if let Some(s) = job.scale_of(r) {
            pl = pl.filter(|_| s > crate::sim::MIN_DRAWN_SCALE).map(|mut pl| {
                pl.scale = s;
                pl
            });
        }
        times.records += ms_since(t);
        let shapes = pl.as_ref().map(|pl| reference(src, pl, job.model_of(r), job.seamless_door(r), &mut times));
        out.refs.push(Entry { form_id: r, placement: pl, shapes });
    }
    out.times = times;
    out
}

/// A placed reference with more than one dynamic collision object (a hanging lamp and its
/// chain, a globe on its stand, a bucket and its handle: the parts the model's constraints
/// join) keeps them keyframed where it was placed (physics.md §4.3.1): the constraints are
/// not modelled, so the parts fell apart, and the reference is drawn where it was placed
/// whatever its bodies do. Tallied as `jointed_held`. A destroyed car's hulk
/// (`vehicles\carhulk01.nif`: doors, hood, trunk, chassis, no constraints) is held so
/// too, until the drawing lets its parts fall (nvforever `wrecks.rs`).
fn hold_jointed(objects: &mut [fnv_collide::CollisionObject], tallies: &mut Vec<&'static str>) {
    use fnv_collide::Motion;
    if objects.iter().filter(|o| o.motion == Motion::Dynamic).count() < 2 {
        return;
    }
    for o in objects.iter_mut().filter(|o| o.motion == Motion::Dynamic) {
        o.motion = Motion::Keyframed;
    }
    tallies.push("jointed_held");
}

/// The record types of the things the player carries [design: as the world's drawing
/// counts items, nvforever `world.rs`].
fn is_item_base(sig: &[u8; 4]) -> bool {
    matches!(sig, b"WEAP" | b"ARMO" | b"AMMO" | b"MISC" | b"ALCH" | b"BOOK" | b"KEYM" | b"NOTE" | b"IMOD" | b"CHIP" | b"CMNY" | b"CCRD")
}

/// A placed item whose model is several dynamic bodies (a teddy bear: six on five limited
/// hinges) is joined into one rigid body as a dropped one is ([`super::one_dynamic_body`]),
/// instead of being held by [`hold_jointed`]: held, the grab key found no loose body on it,
/// and shots and blasts could not move it (#3428). It moves as one piece in the pose its
/// file draws [design: the hinges are not simulated]. Fixtures (a hanging lamp, a globe on
/// its stand) are not items and stay held. One posed from its XRGD is joined in that pose.
/// Tallied as `jointed_item_joined`.
pub(super) fn join_jointed_item(base_sig: Option<[u8; 4]>, objects: &mut Vec<CollisionObject>, tallies: &mut Vec<&'static str>) {
    if !base_sig.as_ref().is_some_and(is_item_base) {
        return;
    }
    if let Some(one) = super::one_dynamic_body(objects) {
        *objects = vec![one];
        tallies.push("jointed_item_joined");
    }
}

/// A jointed clutter object its designer left posed (`XRGD`, a fallen skeleton: dead-on-spawn.md
/// §5.1): its collision objects put where the drawing puts their nodes
/// (`nvforever::clutter_pose`), entry k on object k's node under its parent, the other nodes
/// as in the file. The same count rule as the drawing (`fnv_world::xrgd::matching`, so a
/// skeleton part copied with a whole skeleton's `XRGD` poses from the first entries).
/// `false` (objects untouched) when the entries do not fit.
pub(super) fn pose_stored(tree: &NodeTree, bones: &[fnv_world::xrgd::Bone], objects: &mut [CollisionObject]) -> bool {
    let Ok(n) = fnv_world::xrgd::matching(bones.len(), objects.len()) else { return false };
    let bones = &bones[..n];
    if !bones.iter().all(|b| b.position.iter().chain(&b.angles).all(|v| v.is_finite())) {
        return false;
    }
    let locals: Vec<Iso> = bones.iter().map(|b| Iso { translation: b.position, rotation: b.rotation() }).collect();
    tree.pose_objects(objects, &locals)
}

/// A placed static (base STAT, or a static collection SCOL) never moves, whatever its
/// model's Havok data says: its dynamic bodies are made fixed (physics.md §4.3.2;
/// playtest list 5 item 59). Tallied as `static_base_fixed`.
///
/// [observed: the three motorcycles outside the Goodsprings saloon are STAT
/// `Motorcycle01Static` references whose model, `vehicles\motorcycle01.nif`, has one dynamic
/// body (Props layer, 600 kg), the same model as the MSTT `Motorcycle01`; the owner reports
/// they do not move in the game. 1,131 STAT and 19 SCOL references placed in FalloutNV.esm use a
/// model with dynamic bodies, most of them `1stPerson…` weapon statics; hypothesis: the
/// game simulates Havok only for the moveable record types]
pub(super) fn fix_static_base(base_sig: Option<[u8; 4]>, objects: &mut [fnv_collide::CollisionObject], tallies: &mut Vec<&'static str>) {
    use fnv_collide::Motion;
    if !matches!(base_sig.as_ref(), Some(b"STAT" | b"SCOL")) || !objects.iter().any(|o| o.motion == Motion::Dynamic) {
        return;
    }
    for o in objects.iter_mut().filter(|o| o.motion == Motion::Dynamic) {
        o.motion = Motion::Static;
    }
    tallies.push("static_base_fixed");
}

/// Prepare one placed reference's collision (`fnv_phys::ref_collision`, the rule
/// `fnvtool phys cell` uses), its dynamic bodies asleep, a static's fixed
/// ([`fix_static_base`]), a posed one's put in its stored pose ([`pose_stored`]) and a
/// jointed object's held ([`hold_jointed`]); `seamless`: a load door built to open
/// ([`Job::seamless`]). A panic while preparing it (bad data met by a bug of ours,
/// `nvf_assets::guard`) leaves that reference without collision, logged.
pub fn reference(src: &Source, pl: &Placement, model: Option<&str>, seamless: bool, times: &mut LoadTimes) -> RefShapes {
    nvf_assets::guard::guarded(|| Ok(reference_unguarded(src, pl, model, seamless, times))).unwrap_or_else(|e| {
        bevy::log::warn!("phys: 0x{:08X}: collision not prepared ({e}); the reference has none", pl.form_id);
        RefShapes { tallies: vec!["prepare_failed"], water: Vec::new(), prepared: None, dynamic_local: None, door: None, animated: None, drawn: None, model: None }
    })
}

fn reference_unguarded(src: &Source, pl: &Placement, model: Option<&str>, seamless: bool, times: &mut LoadTimes) -> RefShapes {
    let t0 = Instant::now();
    let before = *times;
    let mut tallies = Vec::new();
    // A door with an animation keeps its moving parts even when it starts open: they are
    // posed from the animation (`fnv_phys::RefCollisionOptions::posed_doors`).
    let door_model = in_place_door_model(src, pl, seamless);
    let anim = match (&src.data, &door_model) {
        (Some(data), Some(path)) => src.models.door_anim(data, path, times),
        _ => None,
    };
    let in_place_door = anim.is_some();
    let options = RefCollisionOptions { posed_doors: in_place_door, model };
    let mut models = src.data.as_ref().map(|data| Models { data, cache: &src.models, times: &mut *times });
    let rc = ref_collision_with(
        src.d.lo,
        src.d.schema,
        pl,
        models.as_mut().map(|m| m as &mut dyn ModelCollision),
        &mut |what| tallies.push(what),
        options,
    );
    let in_models = (times.read - before.read) + (times.parse - before.parse) + (times.convert - before.convert);
    times.records += ms_since(t0) - in_models;
    let mut rc = rc;
    let model_path = match model {
        Some(m) => fnv_world::placed::archive_path(m),
        None => pl.base.and_then(|b| base_object(src.d.lo, src.d.schema, b)).and_then(|b| b.world_model_path()),
    };
    fix_static_base(rc.base_sig, &mut rc.objects, &mut tallies);
    let posed = match (&src.data, rc.base_sig, &model_path) {
        (Some(data), Some(sig), Some(path)) if fnv_world::xrgd::posable(&sig) && !rc.objects.is_empty() => fnv_world::xrgd::stored(src.d.lo, pl.form_id)
            .zip(src.models.tree(data, path, times))
            .is_some_and(|(bones, tree)| pose_stored(&tree, &bones, &mut rc.objects)),
        _ => false,
    };
    if posed {
        tallies.push("xrgd_posed");
        bevy::log::info!("phys: 0x{:08X} {}: collision posed from XRGD ({} bodies)", pl.form_id, model_path.as_deref().unwrap_or(""), rc.objects.len());
    }
    // After the pose: an item its designer left posed (a teddy bear lying on its side,
    // XRGD) is joined in that pose, as its drawing shows it.
    join_jointed_item(rc.base_sig, &mut rc.objects, &mut tallies);
    hold_jointed(&mut rc.objects, &mut tallies);
    // Not a door that opens in place, nor an actor: its bodies that a sequence moves
    // follow what its drawn model plays (issue #1396), keyframed (a fixed one under a
    // moving node is made keyframed: it would stay where the file stores it). Read from
    // the model it collides with (a destruction model's own, when it has one).
    let animated = match (&src.data, &model_path) {
        (Some(data), Some(path)) if !in_place_door && !posed && !rc.base_sig.is_some_and(|s| fnv_phys::placed::is_actor_base(&s)) => {
            src.models.anim(data, path, times).and_then(|anim| {
                let objects: Vec<_> = rc
                    .objects
                    .iter_mut()
                    .enumerate()
                    .filter(|(_, o)| moved_by(&anim, o))
                    .map(|(i, o)| {
                        o.motion = fnv_collide::Motion::Keyframed;
                        (i as u16, o.node_block, o.body_transform)
                    })
                    .collect();
                (!objects.is_empty()).then_some(AnimatedBodies { anim, objects })
            })
        }
        _ => None,
    };
    if let Some(a) = &animated {
        tallies.push("animated_collision");
        bevy::log::debug!("phys: 0x{:08X} {}: {} collision bodies follow its sequences", pl.form_id, model_path.as_deref().unwrap_or(""), a.objects.len());
    }
    // A load door built to open whose model has no Open and Close sequences (seamless doors,
    // #5771: a single leaf's generated swing, `super::PosedDoor`): every body physics does not
    // move itself is keyframed and turned as one piece about the leaf's hinge, which those
    // bodies' bounds place (the record's take in its handles; the drawing is not read here);
    // the record's bounds, or for an empty OBND its collision's, say whether it is a door at
    // all (`fnv_world::door_shape::door_bounds`); with neither it has no swing. A door too
    // wide for one leaf whose bodies split at its middle swings them as two ([`split_double`]).
    // An elevator's door or the Legion's tent keeps the fade (`fnv_world::door_shape::
    // model_fade_exception`): it never swings, so its collision stays as built.
    let leaf = door_model.is_some() && pl.teleport && !in_place_door && animated.is_none() && !posed && model_path.as_deref().is_none_or(|m| fnv_world::door_shape::model_fade_exception(m).is_none());
    let record = pl.base.filter(|_| leaf).and_then(|b| fnv_world::placed::door_record(src.d.lo, src.d.schema, b));
    let bounds = record.as_ref().and_then(|r| fnv_world::door_shape::door_bounds(r.bounds, collision_bounds(&rc.objects)));
    let double = record.as_ref().zip(bounds).filter(|(r, b)| fnv_world::doorway::may_be_double(r.flags, *b, pl.scale)).map(|(_, b)| (b, split_double(&mut rc.objects, b)));
    if let Some((_, Err(why))) = &double {
        bevy::log::info!("phys: 0x{:08X} {}: a wide load door, its collision not split in two leaves: {why}", pl.form_id, model_path.as_deref().unwrap_or(""));
    }
    let swing = match double {
        Some((_, Ok((leaves, sides)))) => {
            bevy::log::info!("phys: 0x{:08X} {}: a double door's collision, {} bodies on its lower leaf and {} on its upper", pl.form_id, model_path.as_deref().unwrap_or(""), sides.iter().filter(|s| s.1 < 0.0).count(), sides.iter().filter(|s| s.1 > 0.0).count());
            let objects = sides.iter().map(|&(i, _)| {
                let o = &mut rc.objects[i];
                o.motion = fnv_collide::Motion::Keyframed;
                (i as u16, o.node_transform, o.body_transform)
            });
            Some(SwingBodies { bounds: leaves, objects: objects.collect(), sides: sides.iter().map(|s| s.1).collect() })
        }
        // One leaf: hinged on its own collision's bounds, as a double door's two are on theirs
        // (the record's take in the handles standing out of its faces, which would set its
        // hinge off its face and leave a slit at its jamb, `fnv_world::doorway::hinge_bounds`).
        _ => bounds.map(|bounds| {
            let swinging: Vec<usize> = rc.objects.iter().enumerate().filter(|(_, o)| o.motion != fnv_collide::Motion::Dynamic).map(|(i, _)| i).collect();
            let own = swinging.iter().map(|&i| rc.objects[i].root_bounds()).filter(|b| b.min[0] <= b.max[0]).fold(None, |acc, b| grow(grow(acc, b.min), b.max));
            SwingBodies {
                bounds: own.unwrap_or(bounds),
                objects: swinging
                    .into_iter()
                    .map(|i| {
                        let o = &mut rc.objects[i];
                        o.motion = fnv_collide::Motion::Keyframed;
                        (i as u16, o.node_transform, o.body_transform)
                    })
                    .collect(),
                sides: Vec::new(),
            }
        }),
    };
    // Clutter starts asleep (physics.md §4.3.1).
    let prepared = (!rc.objects.is_empty()).then(|| {
        let t = Instant::now();
        let p = PreparedRef::new(&src.params, &RefPose::from_placement(pl), &rc.objects).asleep();
        times.shapes += ms_since(t);
        p
    });
    let dynamic_local = match rc.objects.as_slice() {
        [o] if o.motion == fnv_collide::Motion::Dynamic => Some(o.node_transform.compose(&o.body_transform)),
        _ => None,
    };
    let door = match (anim, swing) {
        (Some(anim), _) => Some(DoorDrive::Sequences(DoorBodies {
            anim,
            objects: rc
                .objects
                .iter()
                .enumerate()
                .filter(|(_, o)| o.motion == fnv_collide::Motion::Keyframed)
                .map(|(i, o)| (i as u16, o.node_block, o.body_transform))
                .collect(),
        })),
        (None, swing) => swing.filter(|s| !s.objects.is_empty()).map(DoorDrive::Swing),
    };
    // A posed object's drawn floors would be the file's unposed geometry; so would an
    // animated one's once it moves.
    let fixed = prepared.is_some() && dynamic_local.is_none() && door.is_none() && animated.is_none() && !posed;
    let drawn = match (&src.data, model_path) {
        (Some(_), Some(path)) if fixed => src.models.drawn(&path),
        _ => None,
    };
    RefShapes { tallies, water: rc.water, prepared, dynamic_local, door, animated, drawn, model: model.map(str::to_string) }
}
