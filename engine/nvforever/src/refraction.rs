//! Per-view demand for the opaque frame copy and diagnostics for visible refraction.

use std::any::TypeId;

use bevy::asset::{AssetEventSystems, AssetId};
use bevy::camera::visibility::{RenderLayers, ViewVisibility, VisibilityClass, VisibilitySystems, VisibleEntities};
use bevy::ecs::system::SystemParam;
use bevy::pbr::ScreenSpaceTransmission;
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use nvf_assets::nif_material::{
    needs_add_display_transmission, needs_refract_transmission, TransmissionAnchor, TransmissionAnchorAssets,
};
use nvf_assets::NifMaterial;

use crate::distant_lights::GlowMaterial;
use crate::extra_camera::ExtraCameraTag;
use crate::fly::FlyCam;
use crate::reflection::ReflectionCamera;
use crate::water::WaterMaterial;

/// Seconds between counts.
const EVERY: f32 = 0.1;

#[derive(Resource, Default)]
struct Counts {
    since: f32,
    in_view: usize,
    times: u32,
    most: usize,
}

#[derive(Resource, Default)]
struct TransmissionMaterials {
    refracting: HashSet<AssetId<NifMaterial>>,
    add_display: HashSet<AssetId<NifMaterial>>,
}

pub struct RefractionPlugin;

impl Plugin for RefractionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Counts>()
            .init_resource::<TransmissionMaterials>()
            .add_systems(
                PostUpdate,
                (track_materials.after(AssetEventSystems), update_views.after(VisibilitySystems::MarkNewlyHiddenEntitiesInvisible)).chain(),
            )
            .add_systems(PostUpdate, count.after(VisibilitySystems::CheckVisibility))
            .add_systems(Last, report);
    }
}

fn track_materials(
    mut events: MessageReader<AssetEvent<NifMaterial>>,
    materials: Res<Assets<NifMaterial>>,
    mut readers: ResMut<TransmissionMaterials>,
) {
    for event in events.read() {
        let id = match *event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } | AssetEvent::Removed { id }
            | AssetEvent::LoadedWithDependencies { id } => id,
            AssetEvent::Unused { .. } => continue,
        };
        readers.refracting.remove(&id);
        readers.add_display.remove(&id);
        if let Some(material) = materials.get(id) {
            if needs_refract_transmission(material) {
                readers.refracting.insert(id);
            }
            if needs_add_display_transmission(material) {
                readers.add_display.insert(id);
            }
        }
    }
}

type Consumer = Or<(
    With<MeshMaterial3d<WaterMaterial>>,
    With<MeshMaterial3d<GlowMaterial>>,
    With<MeshMaterial3d<NifMaterial>>,
)>;

type ConsumerComponents = (
    Has<MeshMaterial3d<WaterMaterial>>,
    Has<MeshMaterial3d<GlowMaterial>>,
    Option<&'static MeshMaterial3d<NifMaterial>>,
);

#[derive(SystemParam)]
struct TransmissionConsumers<'w, 's> {
    readers: Res<'w, TransmissionMaterials>,
    materials: Res<'w, Assets<NifMaterial>>,
    meshes: Query<'w, 's, ConsumerComponents, (Consumer, Without<TransmissionAnchor>)>,
}

impl TransmissionConsumers<'_, '_> {
    /// Returns whether the view has a native copy trigger and whether it needs the anchor.
    /// A visible native trigger can still be waiting for its render material to prepare.
    fn demand(&self, visible: &VisibleEntities) -> (bool, bool) {
        let mut native = false;
        let mut needs_copy = false;
        for &entity in visible.get(TypeId::of::<Mesh3d>()) {
            let Ok((water, glow, nif)) = self.meshes.get(entity) else { continue };
            native |= water;
            needs_copy |= glow;
            if let Some(nif) = nif {
                let id = nif.0.id();
                if self.readers.refracting.contains(&id) {
                    let native_refract = self.materials.get(id).is_some_and(|m| m.base.specular_transmission > 0.0);
                    native |= native_refract;
                    needs_copy |= !native_refract;
                }
                needs_copy |= self.readers.add_display.contains(&id);
            }
            if native && needs_copy {
                break;
            }
        }
        (native, needs_copy)
    }
}

type WorldViews<'w, 's> = Query<'w, 's, (
    Entity,
    &'static Camera,
    Option<&'static RenderLayers>,
    &'static mut VisibleEntities,
    &'static mut ScreenSpaceTransmission,
), (With<Camera3d>, Or<(With<FlyCam>, With<ExtraCameraTag>, With<ReflectionCamera>)>)>;

fn update_views(
    mut commands: Commands,
    mut views: WorldViews,
    consumers: TransmissionConsumers,
    assets: Res<TransmissionAnchorAssets>,
    mut anchors: Query<(Entity, &mut Visibility, &mut ViewVisibility), With<TransmissionAnchor>>,
) {
    let existing = anchors.single_mut().ok();
    let mut anchor = existing.as_ref().map(|(entity, _, _)| *entity);
    let mut show_anchor = false;
    let world_layer = RenderLayers::layer(0);
    let mesh_class = TypeId::of::<Mesh3d>();

    for (entity, camera, layers, mut visible, mut transmission) in &mut views {
        let (native, needs_copy) = if camera.is_active { consumers.demand(&visible) } else { (false, false) };
        let steps = usize::from(native || needs_copy);
        if transmission.is_added() || transmission.steps != steps {
            debug!("screen-space transmission: view {entity}, steps={steps}, native={native}, needs_copy={needs_copy}");
        }
        if transmission.steps != steps {
            transmission.steps = steps;
        }
        if needs_copy && layers.unwrap_or_default().intersects(&world_layer) {
            let anchor = *anchor.get_or_insert_with(|| {
                let entity = assets.spawn(&mut commands);
                // [design] Select the anchor per view. The stock layer/frustum
                // check would also queue it in other world-layer views.
                commands.entity(entity).remove::<VisibilityClass>()
                    .insert((Visibility::Visible, ViewVisibility::VISIBLE));
                entity
            });
            show_anchor = true;
            let meshes = visible.get_mut(mesh_class);
            if let Err(index) = meshes.binary_search(&anchor) {
                meshes.insert(index, anchor);
            }
        }
    }

    if let Some((_, mut visibility, mut view_visibility)) = existing {
        visibility.set_if_neq(if show_anchor { Visibility::Visible } else { Visibility::Hidden });
        view_visibility.set_if_neq(if show_anchor { ViewVisibility::VISIBLE } else { ViewVisibility::HIDDEN });
    }
}

fn count(time: Res<Time>, mut c: ResMut<Counts>, materials: Res<Assets<NifMaterial>>, meshes: Query<(&MeshMaterial3d<NifMaterial>, &ViewVisibility), Without<nvf_assets::nif_material::TransmissionAnchor>>) {
    c.since += time.delta_secs();
    if c.since < EVERY {
        return;
    }
    c.since = 0.0;
    let (mut n, mut moving) = (0, 0);
    for (m, seen) in &meshes {
        if !seen.get() {
            continue;
        }
        let Some(m) = materials.get(&m.0) else { continue };
        if m.extension.refract {
            n += 1;
            if m.extension.fire_period != 0.0 {
                moving += 1;
            }
        }
    }
    if n > 0 && c.in_view == 0 {
        c.times += 1;
        info!("refraction: drawn: {n} refracting meshes in view ({moving} with a moving bend)");
    }
    c.in_view = n;
    c.most = c.most.max(n);
}

fn report(mut exit: MessageReader<AppExit>, c: Res<Counts>) {
    if exit.read().next().is_none() {
        return;
    }
    info!("refraction summary: {} times in view, at most {} meshes", c.times, c.most);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::{AssetApp, AssetPlugin};
    use bevy::camera::visibility::{NoFrustumCulling, VisibilityPlugin};
    use bevy::mesh::MeshPlugin;
    use bevy::transform::TransformPlugin;

    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), TransformPlugin, MeshPlugin, VisibilityPlugin))
            .init_asset::<NifMaterial>()
            .init_resource::<TransmissionAnchorAssets>()
            .register_required_components_with::<Camera3d, ScreenSpaceTransmission>(|| ScreenSpaceTransmission { steps: 0, ..default() })
            .add_plugins(RefractionPlugin);
        app
    }

    fn world_view(app: &mut App) -> Entity {
        app.world_mut().spawn((Camera3d::default(), FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 })).id()
    }

    fn mesh(app: &mut App, material: impl Component) -> Entity {
        app.world_mut().spawn((Mesh3d::default(), Transform::IDENTITY, NoFrustumCulling, material)).id()
    }

    fn nif_mesh(app: &mut App, material: NifMaterial) -> (Entity, Handle<NifMaterial>) {
        let handle = app.world_mut().resource_mut::<Assets<NifMaterial>>().add(material);
        (mesh(app, MeshMaterial3d(handle.clone())), handle)
    }

    fn additive() -> NifMaterial {
        NifMaterial { base: StandardMaterial { alpha_mode: AlphaMode::Add, ..default() }, ..default() }
    }

    fn steps(app: &App, camera: Entity) -> usize {
        app.world().get::<ScreenSpaceTransmission>(camera).unwrap().steps
    }

    fn anchor(app: &mut App) -> Option<(Entity, Visibility)> {
        app.world_mut().query_filtered::<(Entity, &Visibility), With<TransmissionAnchor>>()
            .single(app.world()).ok().map(|(entity, visibility)| (entity, *visibility))
    }

    fn sees(app: &App, camera: Entity, mesh: Entity) -> bool {
        app.world().get::<VisibleEntities>(camera).unwrap().get(TypeId::of::<Mesh3d>()).contains(&mesh)
    }

    #[test]
    fn dry_view_stays_at_zero_without_spawning_an_anchor() {
        let mut app = test_app();
        let camera = world_view(&mut app);
        let (mesh, _) = nif_mesh(&mut app, NifMaterial::default());
        app.update();
        assert!(sees(&app, camera, mesh));
        assert_eq!(steps(&app, camera), 0);
        assert_eq!(anchor(&mut app), None);
    }

    #[test]
    fn native_water_and_refraction_each_request_a_copy_without_an_anchor() {
        let mut app = test_app();
        let camera = world_view(&mut app);
        let water = mesh(&mut app, MeshMaterial3d::<WaterMaterial>::default());
        app.update();
        assert_eq!(steps(&app, camera), 1);
        assert_eq!(anchor(&mut app), None);

        app.world_mut().despawn(water);
        let mut refracting = NifMaterial::default();
        nvf_assets::nif_spawn::refraction_material(&mut refracting, 0.1, 0.0);
        let (refracting, _) = nif_mesh(&mut app, refracting);
        app.update();
        assert!(sees(&app, camera, refracting));
        assert_eq!(steps(&app, camera), 1);
        assert_eq!(anchor(&mut app), None);

        app.world_mut().despawn(refracting);
        app.update();
        assert_eq!(steps(&app, camera), 0);
    }

    #[test]
    fn additive_demand_creates_and_hides_the_same_anchor_as_assets_change() {
        let mut app = test_app();
        let camera = world_view(&mut app);
        let (_, handle) = nif_mesh(&mut app, additive());
        app.update();
        let (anchor_entity, visibility) = anchor(&mut app).unwrap();
        assert_eq!(steps(&app, camera), 1);
        assert_eq!(visibility, Visibility::Visible);
        assert!(sees(&app, camera, anchor_entity));

        app.world_mut().resource_mut::<Assets<NifMaterial>>()
            .get_mut(&handle).unwrap().extension.add_linear = true;
        app.update();
        assert_eq!(steps(&app, camera), 0);
        assert_eq!(anchor(&mut app), Some((anchor_entity, Visibility::Hidden)));
        assert!(!sees(&app, camera, anchor_entity));

        app.world_mut().resource_mut::<Assets<NifMaterial>>()
            .get_mut(&handle).unwrap().extension.refract = true;
        app.update();
        assert_eq!(steps(&app, camera), 1);
        assert_eq!(anchor(&mut app), Some((anchor_entity, Visibility::Visible)));

        app.world_mut().resource_mut::<Assets<NifMaterial>>().remove(handle.id());
        app.update();
        assert_eq!(steps(&app, camera), 0);
        assert_eq!(anchor(&mut app), Some((anchor_entity, Visibility::Hidden)));
    }

    #[test]
    fn visible_water_keeps_the_anchor_for_additive_readers() {
        let mut app = test_app();
        let camera = world_view(&mut app);
        let water = mesh(&mut app, MeshMaterial3d::<WaterMaterial>::default());
        let (additive, _handle) = nif_mesh(&mut app, additive());
        app.update();

        assert!(sees(&app, camera, water));
        assert!(sees(&app, camera, additive));
        assert_eq!(steps(&app, camera), 1);
        let (anchor_entity, visibility) = anchor(&mut app).unwrap();
        assert_eq!(visibility, Visibility::Visible);
        assert!(sees(&app, camera, anchor_entity));
    }

    #[test]
    fn glow_copy_is_queued_only_for_the_view_that_needs_an_anchor() {
        let mut app = test_app();
        let camera = world_view(&mut app);
        let extra = app.world_mut().spawn((Camera3d::default(), ExtraCameraTag, RenderLayers::from_layers(&[0, 1]))).id();
        let glow = mesh(&mut app, MeshMaterial3d::<GlowMaterial>::default());
        app.world_mut().entity_mut(glow).insert(RenderLayers::layer(1));
        mesh(&mut app, MeshMaterial3d::<WaterMaterial>::default());
        app.update();
        let (anchor_entity, visibility) = anchor(&mut app).unwrap();
        assert_eq!(visibility, Visibility::Visible);
        assert_eq!(steps(&app, camera), 1);
        assert_eq!(steps(&app, extra), 1);
        assert!(!sees(&app, camera, anchor_entity));
        assert!(sees(&app, extra, anchor_entity));

        app.world_mut().entity_mut(glow).insert(Visibility::Hidden);
        app.update();
        assert_eq!(steps(&app, camera), 1);
        assert_eq!(steps(&app, extra), 1);
        assert_eq!(anchor(&mut app), Some((anchor_entity, Visibility::Hidden)));
    }

    #[test]
    fn reflection_view_requests_a_copy_only_when_it_sees_a_reader() {
        let mut app = test_app();
        let camera = world_view(&mut app);
        let mirror = app.world_mut().spawn((Camera3d::default(), ReflectionCamera)).id();
        let other = app.world_mut().spawn(Camera3d::default()).id();
        let (additive, _handle) = nif_mesh(&mut app, additive());
        app.world_mut().entity_mut(additive).insert(RenderLayers::layer(1));
        app.update();
        assert_eq!(steps(&app, camera), 0);
        assert_eq!(steps(&app, mirror), 0);
        assert_eq!(anchor(&mut app), None);

        app.world_mut().entity_mut(additive).remove::<RenderLayers>();
        app.world_mut().get_mut::<Camera>(camera).unwrap().is_active = false;
        app.update();
        assert!(sees(&app, mirror, additive));
        assert!(sees(&app, other, additive));
        for camera in [camera, other] {
            assert_eq!(steps(&app, camera), 0);
        }
        assert_eq!(steps(&app, mirror), 1);
        let (anchor_entity, visibility) = anchor(&mut app).unwrap();
        assert_eq!(visibility, Visibility::Visible);
        assert!(sees(&app, mirror, anchor_entity));
    }
}
