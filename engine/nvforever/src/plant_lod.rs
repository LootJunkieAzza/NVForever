//! Placed plants in the wind (docs/design/weather-wind.md): creosote bushes, yuccas, Joshua
//! trees and the other static plant models lean and flutter in the frame's gusts with the
//! grass and the trees, and are drawn with fewer triangles the farther they are.
//!
//! - *wind*: the models are told and their bend baked when they are prepared
//!   (`nvf_assets::model::plant`); their material draws with `plant_wind.wesl` in every pass,
//!   which this plugin loads and hands over ([`PLANT_WIND_SHADER`]). The shader moves nothing
//!   while Advanced weather is off.
//! - *detail*: a plant's shapes of many triangles get reduced index lists over their own
//!   vertices when prepared (`grass_lod::levels`, through [`PLANT_LEVELS`]); each frame a shape
//!   takes the coarsest whose error is under a pixel at its nearest point ([`choose`]), the
//!   full mesh while Advanced weather is off.
//!
//! [design] The shapes keep their culling box padded for the bend (`PlantShape::aabb`), so a
//! leaning top is not culled at the screen's edge. `NVF_PLANT_LOD=0` draws every plant whole.

use crate::grass_lod::{level_for, levels};
use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::camera::visibility::NoAutoAabb;
use bevy::mesh::{Indices, VertexAttributeValues};
use bevy::prelude::*;
use nvf_assets::model::plant::{PlantShape, PLANT_LEVELS, PLANT_WIND_SHADER};
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

const SHADER: Handle<Shader> = uuid_handle!("2f7d4c81-6a3e-4b95-8e12-c4a07b3d9e56");

/// The focal length and pixels to a unit at a unit's distance without a perspective view: the
/// game's 75 degrees across on a 16:9 screen, 1080 rows (grass.rs `cull` alike).
const FOCAL: f32 = 2.316;
/// Seconds the totals must hold before they are logged again, and the least time between two
/// lines [design].
const STEADY: f32 = 2.0;
const LOG_EVERY: f32 = 10.0;
/// Seconds between two counts for the log: not a frame's work.
const COUNT_EVERY: f32 = 0.5;

pub struct PlantLodPlugin;

impl Plugin for PlantLodPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "plant_wind.wesl", |s, _| Shader::from_wesl(s, "embedded://nvforever/plant_wind.wesl"));
        // Before any model is prepared: the models read both when they are.
        let _ = PLANT_WIND_SHADER.set(SHADER);
        if lod_built() {
            let _ = PLANT_LEVELS.set(plant_levels);
        }
        app.add_systems(
            PostUpdate,
            choose
                .after(bevy::transform::TransformSystems::Propagate)
                .after(bevy::camera::CameraUpdateSystems)
                .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate)
                .before(bevy::asset::AssetEventSystems),
        );
    }
}

/// Whether plants get cheaper with distance (test aid `NVF_PLANT_LOD=0`: every plant whole).
fn lod_on() -> bool {
    crate::wind_field::advanced() && lod_built()
}

/// Whether plant shapes get their levels when they are prepared: they outlive a change of the
/// setting.
fn lod_built() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("NVF_PLANT_LOD").map_or(true, |v| v.trim() != "0"))
}

/// A plant mesh's reduced copies (`nvf_assets::model::plant::LevelBuilder`): the same vertices,
/// fewer triangles (`grass_lod::levels`, which keeps each piece's foot and tip), each with its
/// error in the mesh's units. None for a mesh without plain positions or indices.
fn plant_levels(mesh: &Mesh) -> Vec<(Mesh, f32)> {
    let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return Vec::new() };
    let Some(indices) = mesh.indices() else { return Vec::new() };
    let positions: Vec<Vec3> = p.iter().map(|v| Vec3::from_array(*v)).collect();
    let uvs = match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
        Some(VertexAttributeValues::Float32x2(u)) if u.len() == p.len() => u.clone(),
        _ => vec![[0.0; 2]; p.len()],
    };
    let colors = match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
        Some(VertexAttributeValues::Float32x4(c)) if c.len() == p.len() => c.clone(),
        _ => vec![[1.0; 4]; p.len()],
    };
    let indices: Vec<u32> = indices.iter().map(|i| i as u32).collect();
    levels(&positions, &uvs, &colors, &indices)
        .into_iter()
        .map(|l| {
            let mut m = mesh.clone();
            m.insert_indices(Indices::U32(l.indices));
            (m, l.error)
        })
        .collect()
}

/// A plant's drawn shape: its levels and the one it is drawn with.
#[derive(Component)]
pub struct PlantLod {
    shape: Arc<PlantShape>,
    /// The model's own mesh: level 0, or 1 after the one with split cards.
    full: Handle<Mesh>,
    /// The errors of the levels after the first, in order (`grass_lod::level_for`).
    errors: Vec<f32>,
    level: usize,
}

impl PlantLod {
    fn new(mesh: &Handle<Mesh>, plant: &Arc<PlantShape>) -> Self {
        let errors = plant.near.iter().map(|n| n.1).chain(plant.levels.iter().map(|l| l.1)).collect();
        let mut lod = PlantLod { shape: plant.clone(), full: mesh.clone(), errors, level: 0 };
        lod.level = lod.own();
        lod
    }

    /// The level of the model's own mesh, the one spawned and the one drawn without Advanced
    /// weather.
    fn own(&self) -> usize {
        usize::from(self.shape.near.is_some())
    }

    /// The level's mesh and triangles where it is not the model's own.
    fn other(&self, level: usize) -> Option<&(Handle<Mesh>, f32, usize)> {
        match level.checked_sub(self.own()) {
            None => self.shape.near.as_ref(),
            Some(0) => None,
            Some(k) => self.shape.levels.get(k - 1),
        }
    }

    fn mesh(&self, level: usize) -> &Handle<Mesh> {
        self.other(level).map_or(&self.full, |l| &l.0)
    }

    fn triangles(&self, level: usize) -> usize {
        self.other(level).map_or(self.shape.triangles, |l| l.2)
    }

    /// The shape placed at `at` as a ball in the world: its box's middle and the box's half
    /// diagonal (Bevy units; veg_wet.rs sheds drops from it).
    pub fn crown(&self, at: &GlobalTransform) -> (Vec3, f32) {
        let a = at.affine();
        let scale = a.matrix3.x_axis.length().max(a.matrix3.y_axis.length()).max(a.matrix3.z_axis.length());
        (Vec3::from(a.transform_point3a(self.shape.aabb.center)), Vec3::from(self.shape.aabb.half_extents).length() * scale)
    }
}

/// Marks a plant's shape `e` just spawned with `mesh` (world.rs `spawn_model`): its culling box
/// padded for the bend, and its levels.
pub fn mark(commands: &mut Commands, e: Entity, mesh: &Handle<Mesh>, plant: &Arc<PlantShape>) {
    commands.entity(e).insert((plant.aabb, NoAutoAabb, PlantLod::new(mesh, plant)));
}

type PlantView = Or<(crate::fly::WorldCamera, With<crate::scope_view::LensCamera>)>;

/// The totals last logged and those seen, with how long they held.
#[derive(Default)]
struct Tally {
    logged: (usize, usize, usize),
    seen: (usize, usize, usize),
    steady: f32,
    since: f32,
    /// Seconds since the last count.
    uncounted: f32,
    /// Advanced weather is off and every shape has its full mesh back: nothing to choose.
    restored: bool,
}

/// Give every plant shape the mesh for its distance: the coarsest level whose error projects
/// under a pixel at the shape's nearest point (`grass_lod::level_for`, its hysteresis), the
/// full mesh while Advanced weather is off. Logs `plants by distance` when the totals settle.
fn choose(
    camera: Query<&GlobalTransform, crate::fly::WorldCamera>,
    views: Query<(&Camera, &Projection), PlantView>,
    mut plants: Query<(Entity, &mut PlantLod, &mut Mesh3d, &GlobalTransform, Option<&ChildOf>)>,
    mut late: Option<ResMut<crate::world::LateMeshes>>,
    time: Res<Time>,
    mut tally: Local<Tally>,
) {
    let on = lod_on();
    tally.uncounted += time.delta_secs();
    let count = tally.uncounted >= COUNT_EVERY;
    if !on && tally.restored && !count {
        return;
    }
    tally.restored = !on;
    let eye = camera.single().ok().map(|c| c.translation());
    // The most pixels to a unit at a unit's distance, over the perspective views (a 3D scope's
    // lens draws the same meshes zoomed in).
    let pixels = views
        .iter()
        .filter(|(c, p)| c.is_active && matches!(p, Projection::Perspective(_)))
        .map(|(c, p)| p.get_clip_from_view().y_axis.y * c.physical_target_size().map_or(1080.0, |s| s.y as f32) / 2.0)
        .filter(|f| f.is_finite())
        .reduce(f32::max)
        .unwrap_or(FOCAL * 540.0);
    let mut places = HashSet::new();
    let (mut drawn, mut whole) = (0, 0);
    for (entity, mut lod, mut mesh, transform, parent) in &mut plants {
        let level = match eye.filter(|_| on && !lod.errors.is_empty()) {
            Some(eye) => {
                let a = transform.affine();
                let scale = a.matrix3.x_axis.length().max(a.matrix3.y_axis.length()).max(a.matrix3.z_axis.length());
                let centre = a.transform_point3a(lod.shape.aabb.center);
                let from = (Vec3::from(centre).distance(eye) - Vec3::from(lod.shape.aabb.half_extents).length() * scale).max(0.0);
                level_for(&lod.errors, from, pixels * scale, lod.level)
            }
            None => lod.own(),
        };
        if level != lod.level {
            mesh.0 = lod.mesh(level).clone();
            lod.level = level;
            // A mesh not yet on the GPU would leave the shape undrawn until something else
            // changed it (world.rs `LateMeshes::replaced`).
            if let Some(late) = late.as_deref_mut() {
                late.replaced(entity);
            }
        }
        if count {
            drawn += lod.triangles(lod.level);
            whole += lod.triangles(lod.own());
            places.insert(parent.map_or(entity, |p| p.parent()));
        }
    }
    if !count {
        return;
    }
    let now = (places.len(), drawn, whole);
    let dt = std::mem::take(&mut tally.uncounted);
    tally.since += dt;
    if now != tally.seen {
        tally.seen = now;
        tally.steady = 0.0;
    } else {
        tally.steady += dt;
    }
    if now.0 > 0 && now != tally.logged && tally.steady >= STEADY && tally.since >= LOG_EVERY {
        info!("plants by distance: {} placed plants, {} of {} triangles{}", now.0, now.1, now.2, if on { "" } else { " (whole: Advanced weather off or NVF_PLANT_LOD=0)" });
        tally.logged = now;
        tally.since = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::PrimitiveTopology;

    /// A bush of `n` by `n` quads on a slope, one sheet: something the simplifier can reduce.
    fn sheet(n: u32) -> Mesh {
        let mut positions = Vec::new();
        let mut uvs = Vec::new();
        for y in 0..=n {
            for x in 0..=n {
                positions.push([x as f32 * 4.0, 0.0, y as f32 * 4.0]);
                uvs.push([x as f32 / n as f32, y as f32 / n as f32]);
            }
        }
        let mut indices = Vec::new();
        for y in 0..n {
            for x in 0..n {
                let i = y * (n + 1) + x;
                indices.extend([i, i + 1, i + n + 1, i + 1, i + n + 2, i + n + 1]);
            }
        }
        let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::all());
        m.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        m.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
        m.insert_indices(Indices::U32(indices));
        m
    }

    #[test]
    fn a_flat_sheet_gets_fewer_triangles_over_the_same_vertices() {
        let mesh = sheet(16);
        let full = mesh.indices().unwrap().len() / 3;
        let reduced = plant_levels(&mesh);
        assert!(!reduced.is_empty(), "a flat sheet of {full} triangles reduces");
        let mut last = full;
        for (m, error) in &reduced {
            let n = m.indices().unwrap().len() / 3;
            assert!(n < last, "each level has fewer triangles: {n} after {last}");
            assert!(error.is_finite() && *error >= 0.0);
            assert_eq!(m.count_vertices(), mesh.count_vertices(), "the same vertices");
            last = n;
        }
        let mut bare = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::all());
        bare.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
        assert!(plant_levels(&bare).is_empty(), "no indices: no levels");
    }

    #[test]
    fn a_shape_takes_its_level_by_distance() {
        let shape = Arc::new(PlantShape { aabb: default(), near: None, levels: vec![(Handle::default(), 0.5, 100), (Handle::default(), 2.0, 40)], triangles: 200 });
        let lod = PlantLod { shape, full: Handle::default(), errors: vec![0.5, 2.0], level: 0 };
        assert_eq!((lod.triangles(0), lod.triangles(1), lod.triangles(2), lod.triangles(9)), (200, 100, 40, 200));
        let pixels = FOCAL * 540.0;
        // Near: whole; a level only where its error is under the pixel.
        assert_eq!(level_for(&lod.errors, 100.0, pixels, 0), 0);
        let far = 0.5 * pixels / 0.75 * 1.01;
        assert_eq!(level_for(&lod.errors, far, pixels, 0), 1);
        assert_eq!(level_for(&lod.errors, 2.0 * pixels / 0.75 * 1.01, pixels, 1), 2);
        // A shape scaled up shows its error larger: it keeps detail farther out.
        assert_eq!(level_for(&lod.errors, far, pixels * 2.0, 0), 0);
    }

    /// The split cards are a level before the model's own mesh, which is what is spawned and what
    /// the setting's off goes back to.
    #[test]
    fn the_models_own_mesh_is_drawn_without_the_setting() {
        let mut meshes = Assets::<Mesh>::default();
        let [split, own, few] = [1, 2, 3].map(|n| meshes.add(sheet(n)));
        let shape = Arc::new(PlantShape { aabb: default(), near: Some((split.clone(), 0.5, 320)), levels: vec![(few.clone(), 2.0, 8)], triangles: 20 });
        let lod = PlantLod::new(&own, &shape);
        assert_eq!((lod.level, lod.own()), (1, 1));
        assert_eq!((lod.mesh(0), lod.mesh(1), lod.mesh(2)), (&split, &own, &few));
        assert_eq!((lod.triangles(0), lod.triangles(1), lod.triangles(2)), (320, 20, 8));
        assert_eq!(lod.errors, [0.5, 2.0]);
        let plain = PlantLod::new(&own, &Arc::new(PlantShape { near: None, ..(*shape).clone() }));
        assert_eq!((plain.level, plain.mesh(0), plain.mesh(1)), (0, &own, &few));
    }

    #[test]
    fn the_shader_moves_nothing_without_the_field() {
        let wesl = include_str!("plant_wind.wesl");
        assert!(wesl.contains("return on > 0.5 && wind.w > 0.0;") && wesl.contains("if bending(globals.nvf_weather.x, wind)") && wesl.contains("if bending(globals.nvf_weather.z, previous_wind)"), "bends only with the shared field and some wind");
        assert!(wesl.contains("out.position = position_world_to_clip(out.world_position.xyz);"), "Bevy's position from Bevy's world position");
        let constant = |name: &str| -> f32 {
            let line = wesl.lines().find(|l| l.starts_with(&format!("const {name}: f32 = "))).unwrap_or_else(|| panic!("no {name}"));
            line.rsplit(' ').next().unwrap().trim_end_matches(';').parse().unwrap()
        };
        // The culling box has room for the most the shader moves a vertex at a push of 1 in a
        // gust's crest: the lean with the tree's sway, and the leaves' swing.
        use nvf_assets::model::plant::{BOUND_PAD, LEAF_PAD};
        let most = constant("LEAN") * Vec2::new(1.0 + constant("SWAY_ALONG"), constant("SWAY_ACROSS")).length();
        assert!(most < BOUND_PAD, "{most}");
        let (nod, ripple) = (constant("NOD"), constant("RIPPLE"));
        let swing = Vec3::new(1.5 * (nod + ripple) + constant("STREAM"), 1.5 * 0.6 * (nod + ripple), 1.5 * ripple).length();
        assert!(swing < LEAF_PAD, "{swing}");
        // Wood never takes a phase from its own place: only the leaves' swing reads `points`.
        let wood = &wesl[wesl.find("fn plant_offset").unwrap()..wesl.find("fn swing").unwrap()];
        assert!(wood.contains("nvf_tree_sway(place, ") && !wood.contains("points"), "one sway for the whole tree");
    }
}
