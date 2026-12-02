//! Exercise the render-world shadow view lifecycle with wgpu's no-op backend.

use bevy::camera::primitives::{CubemapFrusta, Frustum};
use bevy::camera::visibility::RenderLayers;
use bevy::core_pipeline::schedule::RootNonCameraView;
use bevy::light::cluster::Clusters;
use bevy::light::{DirectionalLightShadowMap, PointLightShadowMap};
use bevy::pbr::{
    ExtractedClusterConfig, ExtractedPointLight, GlobalClusterableObjectMeta, HoldLightShadowMaps,
    LightEntity, LightKeyCache, LightMeta, NvfParkedView, NvfStaticShadowFace,
    PointAndSpotLightViewEntities, Shadow, ShadowView, SpecializedShadowMaterialPipelineCache,
    prepare_lights,
};
use bevy::prelude::*;
use bevy::render::batching::gpu_preprocessing::{GpuPreprocessingMode, GpuPreprocessingSupport};
use bevy::render::camera::SortedCameras;
use bevy::render::render_phase::ViewBinnedRenderPhases;
use bevy::render::render_resource::{BufferBindingType, TextureFormat};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::sync_world::MainEntity;
use bevy::render::texture::{DepthStencilViews, TextureCache};
use bevy::render::view::{ExtractedView, RetainedViewEntity};
use bevy::tasks::block_on;

const LAYERS: u32 = 12;
const ALL_FACES: u8 = 0b11_1111;

fn setup(hold: HoldLightShadowMaps) -> (World, Schedule) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        backend_options: wgpu::BackendOptions {
            noop: wgpu::NoopBackendOptions {
                enable: true,
                ..default()
            },
            ..default()
        },
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = block_on(instance.request_adapter(&default())).unwrap();
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits {
            max_texture_array_layers: LAYERS,
            min_uniform_buffer_offset_alignment: 256,
            ..adapter.limits()
        },
        ..default()
    }))
    .unwrap();
    let mut world = World::new();
    world.insert_resource(RenderDevice::from(device));
    world.insert_resource(RenderQueue::new(queue));
    world.init_resource::<TextureCache>();
    world.insert_resource(GlobalClusterableObjectMeta::new(BufferBindingType::Uniform));
    world.init_resource::<LightMeta>();
    world.init_resource::<GlobalAmbientLight>();
    world.insert_resource(PointLightShadowMap { size: 16 });
    world.insert_resource(DirectionalLightShadowMap { size: 16 });
    world.init_resource::<ViewBinnedRenderPhases<Shadow>>();
    world.init_resource::<SortedCameras>();
    world.init_resource::<LightKeyCache>();
    world.init_resource::<SpecializedShadowMaterialPipelineCache>();
    world.insert_resource(GpuPreprocessingSupport {
        max_supported_mode: GpuPreprocessingMode::None,
    });
    world.insert_resource(hold);

    // Supply a view for the uniform writer while focusing on shared shadow preparation.
    let camera = world.spawn_empty().id();
    world.entity_mut(camera).insert((
        Camera3d::default(),
        MainEntity::from(camera),
        ExtractedClusterConfig::from(&Clusters {
            near: 1.0,
            far: 10.0,
            dimensions: UVec3::ONE,
            ..default()
        }),
        ExtractedView {
            retained_view_entity: RetainedViewEntity::new(MainEntity::from(camera), None, 0),
            clip_from_view: Mat4::IDENTITY,
            world_from_view: GlobalTransform::IDENTITY,
            clip_from_world: None,
            target_format: TextureFormat::Rgba8Unorm,
            viewport: UVec4::new(0, 0, 16, 16),
            color_grading: default(),
            invert_culling: false,
        },
    ));
    let mut schedule = Schedule::default();
    schedule.add_systems(prepare_lights);
    (world, schedule)
}

fn spawn_light(world: &mut World, spot: bool) -> (Entity, Entity) {
    let main = world.spawn_empty().id();
    let mut light = world.spawn((
        MainEntity::from(main),
        ExtractedPointLight {
            color: LinearRgba::WHITE,
            intensity: 1.0,
            range: 10.0,
            radius: 0.0,
            transform: GlobalTransform::IDENTITY,
            shadow_maps_enabled: true,
            contact_shadows_enabled: false,
            shadow_depth_bias: 0.0,
            shadow_normal_bias: 0.0,
            shadow_map_near_z: 0.1,
            spot_light_angles: spot.then_some((0.3, 0.5)),
            volumetric: false,
            soft_shadows_enabled: false,
            affects_lightmapped_mesh_diffuse: false,
        },
        RenderLayers::default(),
    ));
    if spot {
        light.insert(Frustum::default());
    } else {
        light.insert(CubemapFrusta::default());
    }
    (main, light.id())
}

fn frame(world: &mut World, schedule: &mut Schedule) {
    world.resource_mut::<TextureCache>().update();
    schedule.run(world);
    world.resource::<RenderQueue>().submit([]);
}

fn shadow_views(world: &World, light: Entity) -> &[Entity] {
    world.get::<PointAndSpotLightViewEntities>(light).unwrap()
}

fn draw_shadows(world: &mut World, light: Entity, enabled: bool) {
    world
        .get_mut::<ExtractedPointLight>(light)
        .unwrap()
        .shadow_maps_enabled = enabled;
}

#[test]
fn prepare_lights_wakes_and_evicts_a_parked_spot_view() {
    let (mut world, mut schedule) = setup(HoldLightShadowMaps {
        active: true,
        spot_capacity: LAYERS,
        ..default()
    });
    let (main, spot) = spawn_light(&mut world, true);
    world
        .resource_mut::<HoldLightShadowMaps>()
        .spot_slots
        .insert(main, 0);

    frame(&mut world, &mut schedule);
    let &[view] = shadow_views(&world, spot) else {
        panic!("expected one spot shadow view");
    };
    assert!(matches!(world.get::<LightEntity>(view),
        Some(LightEntity::Spot { light_entity }) if *light_entity == spot));
    assert!(world.get::<RootNonCameraView>(view).is_some());

    draw_shadows(&mut world, spot, false);
    frame(&mut world, &mut schedule);
    assert_eq!(shadow_views(&world, spot), &[view]);
    assert!(world.get::<NvfParkedView>(view).is_some());
    assert!(world.get::<RootNonCameraView>(view).is_none());

    world
        .resource_mut::<HoldLightShadowMaps>()
        .held
        .insert(main, 1);
    draw_shadows(&mut world, spot, true);
    frame(&mut world, &mut schedule);
    assert_eq!(shadow_views(&world, spot), &[view]);
    assert!(world.get::<NvfParkedView>(view).is_none());
    assert!(
        world.get::<RootNonCameraView>(view).is_none(),
        "held layer should remain unscheduled"
    );

    world
        .resource_mut::<HoldLightShadowMaps>()
        .held
        .remove(&main);
    frame(&mut world, &mut schedule);
    assert_eq!(shadow_views(&world, spot), &[view]);
    assert!(
        world.get::<RootNonCameraView>(view).is_some(),
        "refresh should reschedule the existing view"
    );

    draw_shadows(&mut world, spot, false);
    frame(&mut world, &mut schedule);
    assert!(world.get::<NvfParkedView>(view).is_some());

    // Enabled spots fill every layer ahead of the disabled spot. Only the sweep can evict it.
    world
        .resource_mut::<HoldLightShadowMaps>()
        .spot_slots
        .remove(&main);
    let fillers: Vec<_> = (0..LAYERS)
        .map(|_| spawn_light(&mut world, true).1)
        .collect();
    frame(&mut world, &mut schedule);
    assert!(
        fillers
            .iter()
            .all(|&light| shadow_views(&world, light).len() == 1)
    );
    assert!(shadow_views(&world, spot).is_empty());
    assert!(world.get_entity(view).is_err());
}

#[test]
fn parked_point_faces_wake_in_the_compacted_slot_and_replacement_texture() {
    let (mut world, mut schedule) = setup(HoldLightShadowMaps {
        active: true,
        point_capacity: 2,
        static_cache: true,
        ..default()
    });
    let (main, point) = spawn_light(&mut world, false);
    let mut hold = world.resource_mut::<HoldLightShadowMaps>();
    hold.slots.insert(main, 1);
    hold.to_static.insert(main, ALL_FACES);
    frame(&mut world, &mut schedule);

    let views = shadow_views(&world, point).to_vec();
    assert_eq!(views.len(), 6);
    let original = world
        .get::<NvfStaticShadowFace>(views[0])
        .unwrap()
        .copy
        .sampled
        .clone();
    assert_eq!(original.depth_or_array_layers(), 12);
    for (face, &view) in views.iter().enumerate() {
        let copy = &world.get::<NvfStaticShadowFace>(view).unwrap().copy;
        assert_eq!(copy.layer, 6 + face as u32);
    }

    draw_shadows(&mut world, point, false);
    frame(&mut world, &mut schedule);
    assert_eq!(shadow_views(&world, point), views);
    for &view in &views {
        assert!(world.get::<NvfParkedView>(view).is_some());
        assert!(world.get::<RootNonCameraView>(view).is_none());
        assert!(world.get::<NvfStaticShadowFace>(view).is_none());
    }

    // This is the render-world update produced by point-pool compaction in #5240.
    let mut hold = world.resource_mut::<HoldLightShadowMaps>();
    hold.slots.insert(main, 0);
    hold.point_capacity = 1;
    frame(&mut world, &mut schedule);
    assert_eq!(shadow_views(&world, point), views);
    assert!(
        views
            .iter()
            .all(|&view| world.get::<NvfParkedView>(view).is_some())
    );

    draw_shadows(&mut world, point, true);
    frame(&mut world, &mut schedule);
    assert_eq!(shadow_views(&world, point), views);
    for (face, view) in views.into_iter().enumerate() {
        assert!(world.get::<NvfParkedView>(view).is_none());
        assert!(world.get::<RootNonCameraView>(view).is_some());
        assert!(matches!(world.get::<LightEntity>(view),
            Some(LightEntity::Point { light_entity, face_index })
                if *light_entity == point && *face_index == face));
        let copy = &world.get::<NvfStaticShadowFace>(view).unwrap().copy;
        assert_eq!(copy.layer, face as u32);
        assert_ne!(copy.sampled.id(), original.id());
        assert_eq!(copy.sampled.depth_or_array_layers(), 6);
        let attachment = &world.get::<ShadowView>(view).unwrap().depth_attachment;
        let DepthStencilViews::DepthOnly { depth_view } = &attachment.depth_stencil_views else {
            panic!("expected a depth-only point shadow attachment");
        };
        assert_eq!(depth_view.texture(), &*copy.sampled);
    }
}
