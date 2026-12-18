//! SpeedTree trees (TREE references): geometry generated from the `.spt` parameters by
//! `fnv_spt` (docs/spec-notes/speedtree.md §5), scaled to the record's billboard size.
//! Branches use [`BarkMaterial`] with the bark texture; leaf cards use [`LeafMaterial`],
//! which turns every card towards the camera. Both move in the frame's one wind (the view
//! globals, wind_field.rs; tree.wesl), so the materials never change with it.
//!
//! By distance (Advanced weather; test aid `NVF_PLANT_LOD=0`: full detail): coarser versions of
//! each tree, fewer and wider leaf cards and fewer branches (tree_lod.rs), all made with the
//! tree, and each part drawn with the one for its distance and, for leaf cards, the camera's
//! heading ([`pick_meshes`]).

use bevy::asset::embedded_asset;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::ecs::system::SystemParam;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;
use nvf_assets::model::ModelCtx;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::tree_lod;
use crate::world::WorldData;

pub type LeafMaterial = ExtendedMaterial<StandardMaterial, LeafCards>;
pub type BarkMaterial = ExtendedMaterial<StandardMaterial, BarkWind>;
/// Distant tree billboards (treelod.rs).
pub type BillboardMaterial = ExtendedMaterial<StandardMaterial, TreeBillboards>;

const SHADER: &str = "embedded://nvforever/tree.wesl";

/// Wind direction in game space (degrees from +x towards +y): where the wind blows to.
/// The records give none [observed: WTHR DATA has a wind speed but no direction], so it
/// is fixed: 120°, north-north-west (330° clockwise from north), where the original's
/// tumbleweeds rolled around Goodsprings [observed: o27_tumble 2026-11-06, 308–357°;
/// docs/spec-notes/wind.md]. Was 30° [chosen] until then.
const WIND_DIRECTION_DEG: f32 = 120.0;

/// The `TreeWind` uniform of tree.wesl: what the tree is, never the wind (that comes with the
/// view globals: globals.wesl `nvf_wind`, `nvf_drift`, `nvf_weather`).
#[derive(Clone, Copy, Debug, Default, ShaderType, Reflect)]
pub struct WindParams {
    /// x: unused (time comes from the view globals); y: rock angular speed; z: rustle
    /// angular speed (rad/s); w: tree height in the mesh's own units (0: stands still, the
    /// billboards).
    pub motion: Vec4,
    /// Leaf cards: the crown sphere in the mesh's own units (centre xyz, radius w), where
    /// the sun's shadow on the cards is taken (tree.wesl `NVF_CROWN_SHADOW`); zero on
    /// bark and billboards.
    pub crown: Vec4,
}

/// Leaf cards: camera-facing, leaning and rustling (vertex shaders of the main pass and
/// the prepass, so depth and shadows match).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct LeafCards {
    #[uniform(100)]
    pub wind: WindParams,
    /// The vegetation's wetness map (veg_wet.rs `VegWetImage`; tree.wesl `veg_wet_map`): the
    /// same image for every tree, written in place, so the material never changes with the rain.
    #[texture(101, sample_type = "float", filterable = false)]
    pub veg_wet: Handle<Image>,
}

/// Bark: leaning with the leaves; darkening in the wet (its own fragment, tree.wesl).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct BarkWind {
    #[uniform(100)]
    pub wind: WindParams,
    #[texture(101, sample_type = "float", filterable = false)]
    pub veg_wet: Handle<Image>,
}

/// Distant tree billboards (treelod.rs): upright cards turned about the vertical towards
/// the camera by the vertex shader (tree.wesl `TREE_BILLBOARD`). They stand still: the
/// uniform's height stays zero.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct TreeBillboards {
    #[uniform(100)]
    pub wind: WindParams,
    #[texture(101, sample_type = "float", filterable = false)]
    pub veg_wet: Handle<Image>,
}

/// The kind of tree part a pipeline draws, to the fragment stage as well as the vertex stage
/// (tree.wesl's fragment picks the wet look by it).
fn push_kind(descriptor: &mut RenderPipelineDescriptor, def: &'static str) {
    descriptor.vertex.shader_defs.push(def.into());
    if let Some(fragment) = descriptor.fragment.as_mut() {
        fragment.shader_defs.push(def.into());
    }
}

impl MaterialExtension for TreeBillboards {
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        SHADER.into()
    }
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        push_kind(descriptor, "TREE_BILLBOARD");
        // Billboards crossfade with the cells whose trees they stand in for (treelod.rs).
        nvf_assets::fade_prepass(descriptor, key.mesh_key);
        nvf_assets::enable_foliage_canopy(descriptor);
        nvf_assets::soft_edges(descriptor, key.mesh_key);
        Ok(())
    }
}

/// Whether leaf cards take the ambient occlusion in the lighting (ssao_lighting.rs) where
/// bevy_pbr's rule gives it the def (alpha-masked, in the prepass). On by default; the
/// switch to leave them out if their shimmer in shade outweighs the darker crowns in
/// pictures [engineering choice, #2897 stage two plan §4].
const LEAVES_READ_AMBIENT_OCCLUSION: bool = true;

impl MaterialExtension for LeafCards {
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        SHADER.into()
    }
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        push_kind(descriptor, "TREE_LEAVES");
        // Trees fade in and out with their cells (fade.rs).
        nvf_assets::fade_prepass(descriptor, key.mesh_key);
        nvf_assets::enable_foliage_canopy(descriptor);
        nvf_assets::soft_edges(descriptor, key.mesh_key);
        if !LEAVES_READ_AMBIENT_OCCLUSION {
            nvf_assets::ambient_occlusion_opt_out(descriptor);
        }
        // The sun's shadow from outside the crown: the cards receive none (`spawn`).
        if !descriptor.vertex.shader_defs.contains(&"PREPASS_PIPELINE".into()) {
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push("NVF_CROWN_SHADOW".into());
            }
        }
        Ok(())
    }
}

impl MaterialExtension for BarkWind {
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        SHADER.into()
    }
    /// Bevy's standard fragment, line for line (bevy_pbr pbr.wesl's forward path, decals
    /// included), with the wet bark's darkening (tree.wesl).
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        push_kind(descriptor, "TREE_BARK");
        // Trees fade in and out with their cells (fade.rs).
        nvf_assets::fade_prepass(descriptor, key.mesh_key);
        nvf_assets::depth_equal(descriptor, key.mesh_key);
        Ok(())
    }
}

pub struct TreePlugin;

impl Plugin for TreePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "tree.wesl");
        // The wetness map every tree material binds (veg_wet.rs; made here too, so a tree can be
        // built whichever plugin comes first).
        app.init_resource::<crate::veg_wet::VegWetImage>();
        app.add_plugins((
            MaterialPlugin::<LeafMaterial>::default(),
            MaterialPlugin::<BarkMaterial>::default(),
            MaterialPlugin::<BillboardMaterial>::default(),
        ))
            .init_resource::<TreeCache>()
            .add_systems(PostUpdate, pick_meshes.after(bevy::transform::TransformSystems::Propagate));
    }
}

/// The CNAM rock and rustle speeds as angular speeds (rad/s) [tuned by eye:
/// WastelandShrub01 (rock 0.07, rustle 0.35) rocks about every 4 s and rustles about
/// once a second; trees with 1.0 and 1.0 about twice as fast]. How far trees move is
/// set in tree.wesl.
fn angular_speeds(rock: f32, rustle: f32) -> (f32, f32) {
    let tau = std::f32::consts::TAU;
    (tau * (0.2 + 0.6 * rock.max(0.0)), tau * (0.5 + 1.5 * rustle.max(0.0)))
}

/// A code mod's `wind_vector` (game units a second) at which the wind is at full strength.
pub const CODEMOD_FULL_WIND: f32 = 200.0;

/// The weather's wind as drawn: xyz its direction (Bevy world space, horizontal, unit), w its
/// strength 0-1 (WTHR DATA wind speed / 255, faded with the drawn weather fade, `sky::Look`;
/// none indoors). Also the grass's, the dust's and every drawn thing's wind (grass.rs).
pub fn wind_vector(sky: &crate::sky::SkyState) -> Vec4 {
    wind_vector_by(sky, sky.look.prev.as_ref(), sky.look.fade)
}

/// [`wind_vector`] faded with the game's weather fade: the tumbleweeds' wind (tumble.rs), which
/// is physics, not a picture, and may run up to 90 s ahead of the drawn wind in a stretched fade
/// [design, #5492: the pull request author's decisions, 15 Dec 2026, after the maintainer's decision on #8079].
pub fn game_wind_vector(sky: &crate::sky::SkyState) -> Vec4 {
    wind_vector_by(sky, sky.prev.as_ref(), sky.fade)
}

/// The weather's wind with its speed faded from `prev` at `fade`.
fn wind_vector_by(sky: &crate::sky::SkyState, prev: Option<&fnv_world::sky::Weather>, fade: f32) -> Vec4 {
    if let Some(wind_game) = sky.codemod_override.as_deref().and_then(|o| o.wind_vector_game) {
        if sky.interior.is_some() {
            return Vec4::new(1.0, 0.0, 0.0, 0.0);
        }
        // Game (x, y) -> Bevy (x, 0, -y); normalize direction and scale strength to 0..1.
        let horiz = Vec3::new(wind_game[0], 0.0, -wind_game[1]);
        let speed = horiz.length();
        let dir = if speed > 1e-4 { horiz / speed } else { Vec3::X };
        let strength = (speed / CODEMOD_FULL_WIND).clamp(0.0, 1.0);
        return dir.extend((strength * 1000.0).round() / 1000.0);
    }
    let speed = |w: &fnv_world::sky::Weather| w.wind_speed as f32 / 255.0;
    let now = speed(&sky.weather);
    let strength = match prev {
        Some(p) => speed(p) + (now - speed(p)) * fade.clamp(0.0, 1.0),
        None => now,
    };
    let strength = if sky.interior.is_some() { 0.0 } else { strength };
    // A script's direction (SetWindDirection) in place of the fixed one.
    let a = sky.script_wind.unwrap_or(WIND_DIRECTION_DEG).to_radians();
    // Game (x, y, z) is Bevy (x, z, -y).
    // Steps of 1/1000 so a weather fade touches the materials a few hundred times at most.
    Vec3::new(a.cos(), 0.0, -a.sin()).extend((strength * 1000.0).round() / 1000.0)
}

#[derive(Clone)]
pub enum PartMaterial {
    Bark(Handle<BarkMaterial>),
    Leaves(Handle<LeafMaterial>),
}

#[derive(Clone)]
pub struct TreePart {
    /// Full detail (leaf cards: in the first draw order).
    pub mesh: Handle<Mesh>,
    pub material: PartMaterial,
    /// Bounds in the tree's own space (leaf cards included), for every level and the lean.
    pub aabb: Aabb,
    /// By level of detail (0 is `mesh`'s), the meshes in each draw order: [`LEAF_ORDERS`] for
    /// the leaf cards of the nearest [`ORDERED_LEVELS`], one otherwise ([`TreeMeshes`]).
    pub levels: Arc<[Vec<Handle<Mesh>>]>,
}

/// Headings around the trunk that leaf cards have a draw order for.
pub const LEAF_ORDERS: usize = 8;

/// Levels of detail whose leaf cards come in every draw order: farther out a tree is too small on
/// the screen for its overdraw to count, and one order saves the meshes [design].
const ORDERED_LEVELS: usize = 1;

/// Room in the bounds for the lean, as a share of the tree's height: tree.wesl's lean of a
/// shrub at a push of 1 with its shiver (`LEAN_SHRUB`, `SHIVER`: 0.805), and more than the
/// rock without the shared field (`ROCK`: 0.25).
const SWAY: f32 = 0.82;

/// What a tree's parts share for choosing their level of detail ([`pick_meshes`]).
pub struct TreeLod {
    /// Levels 1..: how far each moves the picture at most, in the tree's own units
    /// (tree_lod.rs `plan`).
    errors: Vec<f32>,
    /// The whole tree's triangles at each level, 0 first.
    triangles: Vec<usize>,
    /// The crown's centre and radius (the tree's own units): the distance is taken to it.
    centre: Vec3,
    radius: f32,
    /// When the meshes were made: a level taken soon after may miss the frames' upload limit.
    made: Instant,
}

/// How long after they were made a tree's meshes may still wait for the upload limit (as
/// grass.rs `FRESH_MESH`).
const FRESH_MESH: Duration = Duration::from_secs(5);

/// Whether trees get cheaper with distance: Advanced weather, and the levels were made.
fn lod_on() -> bool {
    crate::wind_field::advanced() && lod_built()
}

/// Whether trees get their levels when they are made (test aid `NVF_PLANT_LOD=0`: full detail
/// only; the same name as placed plants' levels): they outlive a change of the setting.
fn lod_built() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("NVF_PLANT_LOD").map_or(true, |v| v.trim() != "0");
        if !on {
            info!("trees by distance: off (NVF_PLANT_LOD=0)");
        }
        on
    })
}

/// Leaf cards are drawn nearest the camera first. They are alpha-tested, so the GPU tests
/// their depth only after their fragment shader has run (it may discard), and what
/// spares it the cards behind is its coarse per-tile test against the depth already
/// written: the nearer cards must be drawn first. A dense shrub filling a quarter of the
/// view ran 160 million prepass fragments a frame in the cards' authored order, 86 million
/// outermost first (docs/design/frame-rate-audit.md §10). Each leaf mesh comes in
/// [`LEAF_ORDERS`] orders, the cards sorted from the side the camera is on for each
/// heading around the trunk, and [`pick_meshes`] picks the one for the camera's heading.
///
/// The same system picks each part's level of detail: the coarsest whose error ([`TreeLod`])
/// projects under about a pixel at the tree's distance (tree_lod.rs `level_for`).
#[derive(Component)]
pub struct TreeMeshes {
    pub levels: Arc<[Vec<Handle<Mesh>>]>,
    pub lod: Arc<TreeLod>,
    /// Counted for the tree in the log (its first part).
    pub first: bool,
    pub level: usize,
    pub order: usize,
}

impl TreeMeshes {
    /// The crown of the tree a part placed at `at` belongs to, in the world: its middle and
    /// radius (Bevy units; veg_wet.rs sheds drops from it).
    pub fn crown(&self, at: &GlobalTransform) -> (Vec3, f32) {
        let scale = at.affine().matrix3.x_axis.length();
        (at.transform_point(self.lod.centre), self.lod.radius * scale)
    }
}

/// The heading (of [`LEAF_ORDERS`]) the camera at `eye` lies in from a tree whose own
/// space `local` is (game space, z up): the nearest one.
pub fn leaf_heading(local: &GlobalTransform, eye: Vec3) -> usize {
    let p = local.affine().inverse().transform_point3(eye);
    let a = p.y.atan2(p.x);
    let step = std::f32::consts::TAU / LEAF_ORDERS as f32;
    ((a / step).round() as i64).rem_euclid(LEAF_ORDERS as i64) as usize
}

/// The cameras whose picture decides the trees' detail: the world's and the 3D scope's lens (as
/// grass.rs `cull`).
type TreeView = Or<(crate::fly::WorldCamera, With<crate::scope_view::LensCamera>)>;

/// Pixels to a unit at a unit's distance without a camera to ask: 1080 lines at the usual
/// focal length (grass.rs `THIN_FOCAL`).
const USUAL_PIXELS: f32 = 2.316 * 540.0;

/// Seconds at least between two "trees by distance" lines, unless the numbers change by more
/// than a tenth [design].
const LOG_EVERY: Duration = Duration::from_secs(10);

/// What the last "trees by distance" line said and when.
#[derive(Default)]
pub struct Census {
    logged: Option<(Instant, [usize; 3])>,
}

/// Each tree part drawn with the mesh for its level of detail and, for leaf cards, the camera's
/// heading.
pub fn pick_meshes(
    player: Query<&GlobalTransform, With<nvf_play::PlayerCamera>>,
    world_camera: Query<&GlobalTransform, crate::fly::WorldCamera>,
    views: Query<(&Camera, &Projection), TreeView>,
    mut parts: Query<(Entity, &GlobalTransform, &mut TreeMeshes, &mut Mesh3d)>,
    mut late: Option<ResMut<crate::world::LateMeshes>>,
    mut census: Local<Census>,
) {
    let player_eye = player.single().ok().map(|c| c.translation());
    // The draw orders follow the player's camera (test aid: they stay as they are).
    let heading_eye = player_eye.filter(|_| leaf_orders_on());
    // The distance from the world's camera (as the grass's), else the player's.
    let eye = world_camera.single().ok().map(|c| c.translation()).or(player_eye).filter(|_| lod_on());
    // The most pixels to a unit at a unit's distance: a 3D scope's lens draws the same meshes
    // zoomed in, to an image of its own size.
    let pixels = views
        .iter()
        .filter(|(c, p)| c.is_active && matches!(p, Projection::Perspective(_)))
        .map(|(c, p)| p.get_clip_from_view().y_axis.y * c.physical_target_size().map_or(1080.0, |s| s.y as f32) / 2.0)
        .filter(|f| f.is_finite())
        .reduce(f32::max)
        .unwrap_or(USUAL_PIXELS);
    let (mut trees, mut drawn, mut whole) = (0usize, 0usize, 0usize);
    for (entity, at, mut m, mut mesh) in &mut parts {
        let count = m.levels.len();
        let mut level = 0;
        if let Some(eye) = eye.filter(|_| count > 1) {
            let scale = at.affine().matrix3.x_axis.length();
            let from = eye.distance(at.transform_point(m.lod.centre)) - m.lod.radius * scale;
            let errors = &m.lod.errors[..(count - 1).min(m.lod.errors.len())];
            level = tree_lod::level_for(errors, from, pixels * scale, m.level).min(count - 1);
        }
        let orders = m.levels[level].len();
        let order = match heading_eye {
            Some(e) if orders > 1 => leaf_heading(at, e).min(orders - 1),
            _ => m.order.min(orders - 1),
        };
        if m.first {
            trees += 1;
            drawn += m.lod.triangles.get(level).copied().unwrap_or(0);
            whole += m.lod.triangles.first().copied().unwrap_or(0);
        }
        if (level, order) != (m.level, m.order) {
            mesh.0 = m.levels[level][order].clone();
            m.level = level;
            m.order = order;
            // A mesh made lately may miss the frame's upload limit, and Bevy would then not draw
            // the part again until something else changed it.
            if let Some(late) = late.as_deref_mut().filter(|_| m.lod.made.elapsed() < FRESH_MESH) {
                late.replaced(entity);
            }
        }
    }
    let now = [trees, drawn, whole];
    let apart = |a: usize, b: usize| a.abs_diff(b) * 10 > b.max(1);
    let due = match census.logged {
        None => trees > 0,
        Some((at, was)) => (apart(now[0], was[0]) || apart(now[1], was[1])) && at.elapsed() >= LOG_EVERY,
    };
    if due && lod_built() {
        census.logged = Some((Instant::now(), now));
        info!("trees by distance: {trees} trees, {drawn} of {whole} triangles");
    }
}

/// Whether leaf cards change their draw order with the camera (test aid
/// `NVF_PLAY_TEST_LEAF_ORDER=authored` keeps the first: heading 0's).
fn leaf_orders_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("NVF_PLAY_TEST_LEAF_ORDER").map_or(true, |v| v != "authored"))
}

/// The index list of leaf cards (each `(first vertex, place)`, four vertices from the
/// first) sorted for heading `k`: the cards furthest towards that heading from the
/// cards' centre first.
fn leaf_indices(cards: &[(u32, Vec3)], k: usize) -> Vec<u32> {
    let n = cards.len().max(1) as f32;
    let centre = cards.iter().fold(Vec3::ZERO, |a, c| a + c.1) / n;
    let a = std::f32::consts::TAU * k as f32 / LEAF_ORDERS as f32;
    let dir = Vec3::new(a.cos(), a.sin(), 0.0);
    let mut sorted: Vec<&(u32, Vec3)> = cards.iter().collect();
    sorted.sort_by(|x, y| (y.1 - centre).dot(dir).total_cmp(&(x.1 - centre).dot(dir)));
    sorted.iter().flat_map(|&&(f, _)| [f, f + 1, f + 2, f, f + 2, f + 3]).collect()
}

/// One TREE base made drawable: parts in tree space (size 1) and the scale to game units.
pub struct TreeVisual {
    pub parts: Vec<TreePart>,
    pub scale: f32,
    pub lod: Arc<TreeLod>,
}

/// Generated trees per TREE FormID; `None` remembers a failure (the caller falls back
/// to the billboard).
#[derive(Resource, Default)]
pub struct TreeCache(HashMap<u32, Option<Arc<TreeVisual>>>);

impl TreeCache {
    /// Trees generated (the stress census).
    pub fn len(&self) -> usize {
        self.0.values().flatten().count()
    }
}

#[derive(SystemParam)]
pub struct TreeCtx<'w> {
    cache: ResMut<'w, TreeCache>,
    leaf_materials: ResMut<'w, Assets<LeafMaterial>>,
    bark_materials: ResMut<'w, Assets<BarkMaterial>>,
    veg_wet: Res<'w, crate::veg_wet::VegWetImage>,
}

impl TreeCtx<'_> {
    /// Whether TREE `tree`'s geometry was built (or found missing) already, so
    /// [`Self::visual`] reads nothing.
    pub fn built(&self, tree: u32) -> bool {
        self.cache.0.contains_key(&tree)
    }

    pub fn visual(&mut self, world: &WorldData, tree: u32, models: &mut ModelCtx) -> Option<Arc<TreeVisual>> {
        if let Some(v) = self.cache.0.get(&tree) {
            return v.clone();
        }
        let made = build(world, tree, models, &mut self.leaf_materials, &mut self.bark_materials, &self.veg_wet.0).map(Arc::new);
        if made.is_none() {
            warn!("TREE {tree:08X}: no generated geometry, drawing its billboard");
        }
        self.cache.0.insert(tree, made.clone());
        made
    }
}

fn build(
    world: &WorldData,
    tree: u32,
    models: &mut ModelCtx,
    leaf_materials: &mut Assets<LeafMaterial>,
    bark_materials: &mut Assets<BarkMaterial>,
    veg_wet: &Handle<Image>,
) -> Option<TreeVisual> {
    let rec = fnv_world::placed::tree_record(world.lo, world.schema, tree)?;
    let bytes = models.data.read(&rec.model)?;
    // A broken file (an error or a panic) draws the billboard instead.
    let (spt, g) = match nvf_assets::guard::guarded(|| {
        let spt = fnv_spt::Tree::parse(&bytes).map_err(|e| e.to_string())?;
        let mut g = fnv_spt::generate(&spt);
        // Physical lighting: the canopy's dome normals in place of the original-look rule
        // (fnv_spt `canopy_normals`; speedtree.md §6).
        if nvf_assets::authored::physical_pbr() {
            fnv_spt::canopy_normals(&mut g.leaves);
        }
        Ok((spt, g))
    }) {
        Ok(v) => v,
        Err(e) => {
            warn!("{}: {e}", rec.model);
            return None;
        }
    };
    let scale = rec.size? / g.width().max(g.top()).max(1e-6);
    let mut parts = Vec::new();
    let (rock, rustle) = angular_speeds(rec.rock_speed.unwrap_or(1.0), rec.rustle_speed.unwrap_or(1.0));
    let wind = WindParams { motion: Vec4::new(0.0, rock, rustle, g.top()), crown: Vec4::ZERO };
    // Room for the lean (`SWAY`).
    let sway = SWAY * g.top();
    // Full detail's bark, kept for its levels: its part and its vertices.
    let mut bark_base: Option<(usize, BarkVertices)> = None;
    // Full detail's leaf cards, kept for their levels: their part, vertices, crown sphere and
    // reach.
    let mut leaf_base: Option<(usize, CardVertices, Vec4, f32)> = None;

    if !g.indices.is_empty() {
        let bark = bark_texture(&spt.bark_texture);
        let image = bark.and_then(|b| models.textures.get(&b, true, &models.data, &mut models.images, models.formats.as_deref()));
        let mut mesh = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::RENDER_WORLD);
        let aabb = bounds(g.positions.iter().copied(), sway);
        let colour: Option<Vec<[f32; 4]>> = rec.branch_dimming.map(|d| g.positions.iter().map(|p| dim_colour(g.brightness(d, p[2]))).collect());
        if let Some(c) = &colour {
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, c.clone());
        }
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, g.positions.clone());
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, g.normals.clone());
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, g.uvs.clone());
        mesh.insert_indices(bevy::mesh::Indices::U32(g.indices.clone()));
        let mat = bark_materials.add(BarkMaterial {
            base: StandardMaterial {
                base_color: if image.is_some() { Color::WHITE } else { Color::srgb(0.3, 0.25, 0.2) },
                base_color_texture: image,
                perceptual_roughness: 0.9,
                reflectance: 0.2,
                ..default()
            },
            extension: BarkWind { wind, veg_wet: veg_wet.clone() },
        });
        let h = models.meshes.add(mesh);
        if lod_built() {
            bark_base = Some((parts.len(), BarkVertices { pos: g.positions.clone(), nor: g.normals.clone(), uv: g.uvs.clone(), colour }));
        }
        parts.push(TreePart { mesh: h.clone(), material: PartMaterial::Bark(mat), aabb, levels: Arc::from(vec![vec![h]]) });
    }

    if !g.leaves.is_empty() {
        let texture = rec.leaf_texture.as_deref()?;
        let image = models.textures.get(texture, true, &models.data, &mut models.images, models.formats.as_deref())?;
        // Each leaf-map cell's visible part (`trimmed_cells`), worked out once per tree.
        let alpha = trim_leaves().then(|| {
            let path = nvf_assets::texture::resolved_path(texture, |p| models.data.vfs.exists(p));
            models.data.read(&path).and_then(|b| nvf_assets::texture::alpha_map(&b))
        }).flatten();
        let mut kept_parts: HashMap<usize, Option<[f32; 4]>> = HashMap::new();
        let (mut whole_area, mut kept_area) = (0.0f32, 0.0f32);
        let n = g.leaves.len();
        let (mut pos, mut nor, mut uv, mut corner) = (Vec::with_capacity(4 * n), Vec::with_capacity(4 * n), Vec::with_capacity(4 * n), Vec::with_capacity(4 * n));
        let mut colour = Vec::with_capacity(4 * n);
        let mut reach = 0.0f32;
        // Canopy shading (Physical lighting): cards near the crown's core darker, out to
        // their full colour at its rim, the core a third of the way up the crown [design,
        // tuned by eye on #3828's branch].
        let canopy_depth = nvf_assets::authored::physical_pbr();
        let (crown_core, crown_max_dist) = if canopy_depth {
            let (mut c_min, mut c_max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for l in &g.leaves {
                let p = Vec3::from_array(l.position);
                c_min = c_min.min(p);
                c_max = c_max.max(p);
            }
            let core = Vec3::new((c_min.x + c_max.x) * 0.5, (c_min.y + c_max.y) * 0.5, c_min.z + 0.35 * (c_max.z - c_min.z));
            let max_d = g.leaves.iter().map(|l| Vec3::from_array(l.position).distance(core)).fold(0.0f32, f32::max).max(1e-4);
            (core, max_d)
        } else {
            (Vec3::ZERO, 1.0)
        };
        // Each card's first vertex and its place, for the draw orders (`TreeMeshes`).
        let mut cards: Vec<(u32, Vec3)> = Vec::with_capacity(n);
        for l in &g.leaves {
            let [w, h] = l.size;
            let [px, py] = l.pivot;
            let (x0, x1, y0, y1) = (-px * w, (1.0 - px) * w, -py * h, (1.0 - py) * h);
            reach = reach.max(x0.abs()).max(x1.abs()).max(y0.abs()).max(y1.abs());
            // Leaf-map cell corners as stored: bottom right, bottom left, top left, top
            // right (speedtree.md §3, tag 10002); the whole texture without one.
            let c = spt.leaf_uvs.get(l.map).copied().unwrap_or([1.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0]);
            // Corner k's texture coordinate.
            let at = |k: usize| [c[2 * k], c[2 * k + 1]];
            // The card is cut down to its cell's visible part, the texture coordinates with
            // it, so the same texels land on the same places and the clear rest is never
            // rasterised (bottom left is corner 1, bottom right 0, top left 2).
            let [s0, s1, t0, t1] = match &alpha {
                Some(a) => match *kept_parts.entry(l.map).or_insert_with(|| a.kept_part(at(1), at(0), at(2), LEAF_CLEAR, LEAF_PAD)) {
                    Some(k) => k,
                    None => continue,
                },
                None => [0.0, 1.0, 0.0, 1.0],
            };
            whole_area += w * h;
            kept_area += w * h * (s1 - s0) * (t1 - t0);
            let uv_at = |s: f32, t: f32| {
                let (bl, br, tl) = (at(1), at(0), at(2));
                [bl[0] + s * (br[0] - bl[0]) + t * (tl[0] - bl[0]), bl[1] + s * (br[1] - bl[1]) + t * (tl[1] - bl[1])]
            };
            let (x0, x1, y0, y1) = (x0 + s0 * (x1 - x0), x0 + s1 * (x1 - x0), y0 + t0 * (y1 - y0), y0 + t1 * (y1 - y0));
            let first = pos.len() as u32;
            cards.push((first, Vec3::from_array(l.position)));
            let mut tint = dim_colour(rec.leaf_dimming.map_or(1.0, |d| g.brightness(d, l.position[2])));
            if canopy_depth {
                let r_norm = (Vec3::from_array(l.position).distance(crown_core) / crown_max_dist).clamp(0.0, 1.0);
                let depth = 0.60 + 0.40 * r_norm.powf(0.75);
                tint[0] *= depth;
                tint[1] *= depth;
                tint[2] *= depth;
            }
            // Bottom left, bottom right, top right, top left: counter-clockwise on screen.
            for (cx, cy, s, t) in [(x0, y0, s0, t0), (x1, y0, s1, t0), (x1, y1, s1, t1), (x0, y1, s0, t1)] {
                pos.push(l.position);
                nor.push(l.normal);
                uv.push(uv_at(s, t));
                corner.push([cx, cy]);
                colour.push(tint);
            }
        }
        debug!("{}: leaf cards cut to {:.0} % of their area", rec.model, 100.0 * kept_area / whole_area.max(1e-6));
        LEAF_AREA.lock().unwrap_or_else(|e| e.into_inner()).add(whole_area, kept_area);
        // A card faces the camera, so a corner reaches out its whole length (up to the square
        // root of 2 times `reach`) along any axis, and it flutters along the wind by up to a
        // fifth of that; the cards widened farther out stay in the box of `reach` (tree_lod.rs
        // `fit`) and flutter by at most 0.6 `reach` past it.
        let aabb = bounds(pos.iter().copied(), LEAF_REACH * reach + sway);
        let crown = crown_sphere(cards.iter().map(|c| c.1), reach);
        let verts = CardVertices { pos, nor, uv, corner, colour: (rec.leaf_dimming.is_some() || canopy_depth).then_some(colour), cards };
        let all: Vec<(usize, f32)> = (0..verts.cards.len()).map(|i| (i, 1.0)).collect();
        let (mesh, cards) = verts.mesh(&all);
        let orders = card_orders(&mut models.meshes, &mesh, &cards, LEAF_ORDERS);
        let mat = leaf_materials.add(LeafMaterial {
            base: StandardMaterial {
                base_color_texture: Some(image),
                alpha_mode: AlphaMode::Mask(0.5),
                cull_mode: None,
                double_sided: false,
                perceptual_roughness: 1.0,
                reflectance: 0.1,
                ..default()
            },
            extension: LeafCards { wind: WindParams { crown, ..wind }, veg_wet: veg_wet.clone() },
        });
        leaf_base = Some((parts.len(), verts, crown, reach));
        parts.push(TreePart { mesh: orders[0].clone(), material: PartMaterial::Leaves(mat), aabb, levels: Arc::from(vec![orders]) });
    }
    if parts.is_empty() {
        return None;
    }

    // The crown the distance is taken to: the leaf cards' sphere, else the bark's box.
    let (centre, radius) = match &leaf_base {
        Some((_, _, crown, _)) => (crown.truncate(), crown.w),
        None => {
            let b = bounds(g.positions.iter().copied(), 0.0);
            (Vec3::from(b.center), Vec3::from(b.half_extents).length())
        }
    };
    let leaf_cards = leaf_base.as_ref().map_or(0, |l| l.1.cards.len());
    let mut lod = TreeLod { errors: Vec::new(), triangles: vec![2 * leaf_cards + g.indices.len() / 3], centre, radius, made: Instant::now() };
    if lod_built() {
        let cards: Vec<tree_lod::Card> = leaf_base.as_ref().map_or_else(Vec::new, |l| l.1.cards.iter().map(|&(first, place)| tree_lod::Card { place, reach: l.1.reach(first) }).collect());
        let (crown, pad) = leaf_base.as_ref().map_or((Vec4::ZERO, 0.0), |l| (l.2, l.3));
        let positions: Vec<Vec3> = if bark_base.is_some() { g.positions.iter().map(|p| Vec3::from_array(*p)).collect() } else { Vec::new() };
        let indices: &[u32] = if bark_base.is_some() { g.indices.as_slice() } else { Default::default() };
        let mut bark_levels: Vec<Vec<Handle<Mesh>>> = bark_base.as_ref().map(|(i, _)| parts[*i].levels.to_vec()).unwrap_or_default();
        let mut leaf_levels: Vec<Vec<Handle<Mesh>>> = leaf_base.as_ref().map(|(i, ..)| parts[*i].levels.to_vec()).unwrap_or_default();
        for (k, l) in tree_lod::plan(&cards, crown, pad, &positions, indices).into_iter().enumerate() {
            if let Some((_, base)) = &bark_base {
                let h = match l.bark {
                    Some(kept) => models.meshes.add(base.mesh(&kept)),
                    // The same branches as the level before: its mesh.
                    None => bark_levels[k][0].clone(),
                };
                bark_levels.push(vec![h]);
            }
            if let Some((_, verts, ..)) = &leaf_base {
                let (mesh, kept) = verts.mesh(&l.cards);
                leaf_levels.push(card_orders(&mut models.meshes, &mesh, &kept, if k + 1 < ORDERED_LEVELS { LEAF_ORDERS } else { 1 }));
            }
            lod.errors.push(l.error);
            lod.triangles.push(l.triangles);
        }
        if let Some((i, _)) = bark_base {
            parts[i].levels = Arc::from(bark_levels);
        }
        if let Some((i, ..)) = leaf_base {
            parts[i].levels = Arc::from(leaf_levels);
        }
        if !lod.errors.is_empty() {
            debug!("{}: {:?} triangles by level of detail, moving the picture {:?} units", rec.model, lod.triangles, lod.errors.iter().map(|e| e * scale).collect::<Vec<_>>());
        }
    }
    Some(TreeVisual { parts, scale, lod: Arc::new(lod) })
}

/// How far out a leaf card reaches, in its `reach` (the largest corner offset along one of its
/// axes), with its flutter (the leaf bounds in `build`).
const LEAF_REACH: f32 = 1.7;

/// Leaf cards' vertices as built (four a card), for the meshes of every level of detail.
struct CardVertices {
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    /// The corner's offset in the card's plane (UV_1, tree.wesl).
    corner: Vec<[f32; 2]>,
    colour: Option<Vec<[f32; 4]>>,
    /// Each card's first vertex and place.
    cards: Vec<(u32, Vec3)>,
}

impl CardVertices {
    /// How far the farthest corner of the card from vertex `first` is from its place.
    fn reach(&self, first: u32) -> f32 {
        let f = first as usize;
        self.corner.get(f..f + 4).map_or(0.0, |c| c.iter().map(|&k| Vec2::from_array(k).length()).fold(0.0, f32::max))
    }

    /// A mesh of the cards `keep` (indices into `cards`, each drawn wider by its factor), without
    /// indices, and each of its cards' first vertex and place.
    fn mesh(&self, keep: &[(usize, f32)]) -> (Mesh, Vec<(u32, Vec3)>) {
        let n = 4 * keep.len();
        let (mut pos, mut nor, mut uv, mut corner) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
        let mut colour = Vec::with_capacity(if self.colour.is_some() { n } else { 0 });
        let mut cards = Vec::with_capacity(keep.len());
        for &(c, w) in keep {
            let (first, place) = self.cards[c];
            cards.push((pos.len() as u32, place));
            for v in first as usize..first as usize + 4 {
                pos.push(self.pos[v]);
                nor.push(self.nor[v]);
                uv.push(self.uv[v]);
                corner.push([self.corner[v][0] * w, self.corner[v][1] * w]);
                if let Some(all) = &self.colour {
                    colour.push(all[v]);
                }
            }
        }
        let mut mesh = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::RENDER_WORLD);
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, nor);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, corner);
        if self.colour.is_some() {
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colour);
        }
        (mesh, cards)
    }
}

/// The bark's vertices as built, for the meshes of its levels of detail.
struct BarkVertices {
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    colour: Option<Vec<[f32; 4]>>,
}

impl BarkVertices {
    /// A mesh of the triangles `indices` with only the vertices they use, so a level with fewer
    /// branches holds no copy of the others'.
    fn mesh(&self, indices: &[u32]) -> Mesh {
        let mut new_index = vec![u32::MAX; self.pos.len()];
        let (mut pos, mut nor, mut uv, mut colour) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut kept = Vec::with_capacity(indices.len());
        for &v in indices {
            let Some(at) = new_index.get_mut(v as usize) else { continue };
            if *at == u32::MAX {
                *at = pos.len() as u32;
                let v = v as usize;
                pos.push(self.pos[v]);
                nor.push(self.nor[v]);
                uv.push(self.uv[v]);
                if let Some(c) = &self.colour {
                    colour.push(c[v]);
                }
            }
            kept.push(*at);
        }
        let mut mesh = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::RENDER_WORLD);
        if self.colour.is_some() {
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colour);
        }
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, nor);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
        mesh.insert_indices(bevy::mesh::Indices::U32(kept));
        mesh
    }
}

/// The leaf mesh `mesh` (no indices yet) in the draw orders of the first `orders` headings.
fn card_orders(meshes: &mut Assets<Mesh>, mesh: &Mesh, cards: &[(u32, Vec3)], orders: usize) -> Vec<Handle<Mesh>> {
    (0..orders)
        .map(|k| {
            let mut m = mesh.clone();
            m.insert_indices(bevy::mesh::Indices::U32(leaf_indices(cards, k)));
            meshes.add(m)
        })
        .collect()
}

/// The sphere (centre, radius; the mesh's own units) holding every leaf card as the shadow
/// pass draws it: about the centre of the cards' places, out to the farthest place plus
/// a card's reach. A tree without cards gets radius 0 (no crown shadow).
fn crown_sphere(places: impl Iterator<Item = Vec3> + Clone, reach: f32) -> Vec4 {
    let (lo, hi) = places.clone().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), p| (lo.min(p), hi.max(p)));
    if lo.x > hi.x {
        return Vec4::ZERO;
    }
    let centre = (lo + hi) * 0.5;
    let far = places.map(|p| p.distance(centre)).fold(0.0f32, f32::max);
    centre.extend(far + reach)
}

/// Leaf cards keep the part of their cell above this alpha (of 255), [`LEAF_PAD`] texels
/// wider: well under the cutoff (0.5), so the soft edge a multisampled view draws from the
/// alpha just under the cutoff (nvf_assets coverage.wesl) is kept, and a coarser mip,
/// which spreads the visible texels, loses at most a sliver at the card's edge.
const LEAF_CLEAR: u8 = 8;
const LEAF_PAD: f32 = 2.0;

/// Whether leaf cards are cut to their visible part (test aid
/// `NVF_PLAY_TEST_LEAF_CARDS=whole` keeps them whole).
fn trim_leaves() -> bool {
    std::env::var("NVF_PLAY_TEST_LEAF_CARDS").map_or(true, |v| v != "whole")
}

/// The leaf cards' area before and after cutting, over the trees built so far.
#[derive(Default)]
pub struct LeafArea {
    pub whole: f64,
    pub kept: f64,
    pub trees: u32,
}

impl LeafArea {
    fn add(&mut self, whole: f32, kept: f32) {
        self.whole += f64::from(whole);
        self.kept += f64::from(kept);
        self.trees += 1;
        if self.trees.is_power_of_two() {
            info!("leaf cards: {} tree models' cards cut to {:.0} % of their area", self.trees, 100.0 * self.kept / self.whole.max(1e-6));
        }
    }
}

pub static LEAF_AREA: std::sync::Mutex<LeafArea> = std::sync::Mutex::new(LeafArea { whole: 0.0, kept: 0.0, trees: 0 });

/// Vertex colour for a dimming brightness. The brightness is a display-space factor (the
/// original shades in display space [hypothesis]); this renderer lights in linear space,
/// where the same darkening is the factor to the power 2.2.
fn dim_colour(brightness: f32) -> [f32; 4] {
    let l = brightness.clamp(0.0, 1.0).powf(2.2);
    [l, l, l, 1.0]
}

/// `textures\trees\branches\<file name of the authored bark path, .dds>` (speedtree.md §6).
fn bark_texture(authored: &str) -> Option<String> {
    let name = authored.rsplit(['\\', '/']).next()?.trim();
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    (!stem.is_empty()).then(|| format!("textures\\trees\\branches\\{}.dds", stem.to_ascii_lowercase()))
}

fn bounds(points: impl Iterator<Item = [f32; 3]>, pad: f32) -> Aabb {
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in points {
        lo = lo.min(Vec3::from_array(p));
        hi = hi.max(Vec3::from_array(p));
    }
    if lo.x > hi.x {
        (lo, hi) = (Vec3::ZERO, Vec3::ZERO);
    }
    Aabb::from_min_max(lo - pad, hi + pad)
}

/// Spawn a tree's parts under `parent` with the reference transform `rt` (game space,
/// relative to the parent). Returns the number of parts.
pub fn spawn(commands: &mut Commands, parent: Entity, v: &TreeVisual, rt: Mat4, extra: impl Bundle + Clone) -> usize {
    let t = Transform::from_matrix(rt * Mat4::from_scale(Vec3::splat(v.scale)));
    for (i, p) in v.parts.iter().enumerate() {
        // Full detail, in the first draw order, until `pick_meshes` sees it.
        let meshes = TreeMeshes { levels: p.levels.clone(), lod: v.lod.clone(), first: i == 0, level: 0, order: 0 };
        let common = (Mesh3d(p.mesh.clone()), t, p.aabb, NoAutoAabb, extra.clone(), crate::shadow_rate::TreePart, meshes);
        match &p.material {
            PartMaterial::Bark(m) => {
                commands.entity(parent).with_child((common, MeshMaterial3d(m.clone())));
            }
            // Leaf cards cast shadows (onto the ground and other objects) but receive
            // none: in the shadow pass they face the light, in the main pass the camera,
            // so a tree's own cards blacken its lower half in hard, mismatched blocks
            // [observed]. The crown darkens by the CNAM dimming instead (vertex colours),
            // and the sun's shadow from other objects is taken outside the crown
            // (`NVF_CROWN_SHADOW`, tree.wesl).
            PartMaterial::Leaves(m) => {
                commands.entity(parent).with_child((common, MeshMaterial3d(m.clone()), bevy::light::NotShadowReceiver));
            }
        }
    }
    v.parts.len()
}

#[cfg(test)]
mod tests {
    #[test]
    fn wind_speeds() {
        let (rock, rustle) = super::angular_speeds(0.07, 0.35);
        let period = |w: f32| std::f32::consts::TAU / w;
        assert!((period(rock) - 4.0).abs() < 0.3, "{}", period(rock));
        assert!((period(rustle) - 1.0).abs() < 0.1, "{}", period(rustle));
        assert_eq!(super::angular_speeds(-1.0, -1.0), super::angular_speeds(0.0, 0.0));
    }

    #[test]
    fn crown_sphere_holds_every_card() {
        use bevy::prelude::*;
        let places = [Vec3::new(-2.0, 0.0, 10.0), Vec3::new(2.0, 0.0, 10.0), Vec3::new(0.0, 0.0, 14.0)];
        let s = super::crown_sphere(places.iter().copied(), 1.5);
        assert_eq!(s.truncate(), Vec3::new(0.0, 0.0, 12.0));
        for p in places {
            assert!(p.distance(s.truncate()) + 1.5 <= s.w + 1e-5);
        }
        assert_eq!(super::crown_sphere(std::iter::empty(), 1.0), Vec4::ZERO, "no cards: off");
    }

    #[test]
    fn leaf_cards_are_drawn_from_the_heading_side_first() {
        use bevy::prelude::*;
        // Three cards along x: at -1, 0 and +1 (first vertices 0, 4, 8).
        let cards = [(0u32, Vec3::new(-1.0, 0.0, 0.0)), (4, Vec3::ZERO), (8, Vec3::new(1.0, 0.0, 0.0))];
        // Heading 0 is +x: the card at +1 first.
        assert_eq!(super::leaf_indices(&cards, 0), [8, 9, 10, 8, 10, 11, 4, 5, 6, 4, 6, 7, 0, 1, 2, 0, 2, 3]);
        // Heading 4 is -x.
        assert_eq!(&super::leaf_indices(&cards, 4)[..6], [0, 1, 2, 0, 2, 3]);
        // A camera at +y of a tree turned a quarter turn about z lies at its -x: heading 4.
        let tree = GlobalTransform::from(Transform::from_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)));
        assert_eq!(super::leaf_heading(&tree, Vec3::new(0.0, 5.0, 0.0)), 0);
        assert_eq!(super::leaf_heading(&tree, Vec3::new(0.0, -5.0, 0.0)), 4);
        assert_eq!(super::leaf_heading(&GlobalTransform::IDENTITY, Vec3::new(-3.0, 0.1, 0.0)), 4);
        assert_eq!(super::leaf_heading(&GlobalTransform::IDENTITY, Vec3::new(1.0, 1.0, 0.0)), 1);
    }

    /// A level's mesh holds the cards kept, each widened about its place, in its own vertices.
    #[test]
    fn a_level_mesh_widens_the_cards_kept() {
        use bevy::mesh::VertexAttributeValues;
        use bevy::prelude::*;
        let card = |x: f32| [[x, 0.0, 1.0]; 4];
        let corners = [[-1.0, 0.0], [1.0, 0.0], [1.0, 2.0], [-1.0, 2.0]];
        let verts = super::CardVertices {
            pos: [card(0.0), card(5.0)].concat(),
            nor: vec![[0.0, 0.0, 1.0]; 8],
            uv: vec![[0.0, 0.0]; 8],
            corner: [corners, corners].concat(),
            colour: None,
            cards: vec![(0, Vec3::new(0.0, 0.0, 1.0)), (4, Vec3::new(5.0, 0.0, 1.0))],
        };
        assert!((verts.reach(4) - 5.0f32.sqrt()).abs() < 1e-6);
        let (mesh, cards) = verts.mesh(&[(1, 2.0)]);
        assert_eq!(cards, vec![(0, Vec3::new(5.0, 0.0, 1.0))]);
        let Some(VertexAttributeValues::Float32x2(c)) = mesh.attribute(Mesh::ATTRIBUTE_UV_1) else { panic!("corners") };
        assert_eq!(c, &vec![[-2.0, 0.0], [2.0, 0.0], [2.0, 4.0], [-2.0, 4.0]]);
        assert!(mesh.attribute(Mesh::ATTRIBUTE_COLOR).is_none());
    }

    #[test]
    fn bark_paths() {
        assert_eq!(
            super::bark_texture("C:\\Noah\\Fallout\\Trees\\WastelandShrub01\\\\WastelandShrub01Bark.tga").as_deref(),
            Some("textures\\trees\\branches\\wastelandshrub01bark.dds")
        );
        assert_eq!(super::bark_texture(""), None);
    }
}
