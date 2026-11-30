use super::{Reflection, ReflectionCamera, setup_reflection};
use bevy::camera::{Camera, CameraMainTextureUsages, ClearColor, RenderTargetInfo, primitives::Frustum, visibility::VisibleEntities};
use bevy::core_pipeline::{
    Core3d,
    core_3d::{extract_camera_prepass_phase, prepare_core_3d_depth_textures, prepare_prepass_textures},
    deferred::{AlphaMask3dDeferred, Opaque3dDeferred},
    prepass::{AlphaMask3dPrepass, Opaque3dPrepass, ViewPrepassTextures},
};
use bevy::diagnostic::FrameCount;
use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use bevy::render::{
    MainWorld,
    batching::gpu_preprocessing::{GpuPreprocessingMode, GpuPreprocessingSupport},
    camera::{CameraMainPassTextureFormats, CameraRenderGraph, ExtractedCamera, extract_cameras},
    render_asset::RenderAssets,
    render_phase::ViewBinnedRenderPhases,
    sync_world::RenderEntity,
    texture::{GpuImage, ManualTextureViews, TextureCache, update_texture_cache_system},
    view::{ViewDepthStencilTexture, ViewTarget, ViewTargetAttachments, clear_view_attachments, prepare_view_attachments, prepare_view_targets},
};

#[test]
fn reflection_attachments_are_released_and_recreated_on_the_same_render_entity() {
    let (device, adapter, _) = crate::rtgi_volume::noop_test_device();
    let mut main = MainWorld::default();
    main.init_resource::<Assets<Image>>();
    main.run_system_once(setup_reflection).unwrap();

    let mut render = World::new();
    render.init_resource::<CameraMainPassTextureFormats>();
    render.init_resource::<ManualTextureViews>();
    render.init_resource::<ViewTargetAttachments>();
    render.init_resource::<RenderAssets<GpuImage>>();
    render.init_resource::<TextureCache>();
    render.init_resource::<FrameCount>();
    render.init_resource::<ClearColor>();
    render.init_resource::<ViewBinnedRenderPhases<Opaque3dPrepass>>();
    render.init_resource::<ViewBinnedRenderPhases<AlphaMask3dPrepass>>();
    render.init_resource::<ViewBinnedRenderPhases<Opaque3dDeferred>>();
    render.init_resource::<ViewBinnedRenderPhases<AlphaMask3dDeferred>>();
    render.insert_resource(GpuPreprocessingSupport { max_supported_mode: GpuPreprocessingMode::None });

    let output = main.resource::<Reflection>().image.id();
    let image = main.resource::<Assets<Image>>().get(output).unwrap();
    let texture = device.create_texture(&image.texture_descriptor);
    let output_view = texture.create_view(&default());
    let output_view_id = output_view.id();
    render.resource_mut::<RenderAssets<GpuImage>>().insert(output, GpuImage {
        texture,
        texture_view: output_view,
        sampler: device.create_sampler(&default()),
        texture_descriptor: image.texture_descriptor.clone(),
        texture_view_descriptor: None,
        had_data: false,
    });
    let target_size = image.size();
    render.insert_resource(device);
    render.insert_resource(adapter);

    // The reflection normally runs without MSAA. Turn it on here to exercise that
    // attachment through the same persistent camera lifecycle.
    let view = render.spawn((Camera3d::default(), CameraMainTextureUsages::default(), Msaa::Sample4)).id();
    let camera = main.query_filtered::<Entity, With<ReflectionCamera>>().single(&main).unwrap();
    main.entity_mut(camera).insert((
        RenderEntity::from(view), CameraRenderGraph::new(Core3d),
        GlobalTransform::IDENTITY, VisibleEntities::default(), Frustum::default(),
    ));
    main.get_mut::<Camera>(camera).unwrap().computed.target_info =
        Some(RenderTargetInfo { physical_size: target_size, ..default() });
    render.insert_resource(main);

    let mut frame = Schedule::default();
    frame.add_systems((
        extract_cameras,
        extract_camera_prepass_phase,
        prepare_view_attachments,
        prepare_view_targets,
        prepare_core_3d_depth_textures,
        prepare_prepass_textures,
        clear_view_attachments,
        update_texture_cache_system,
    ).chain());
    let set_active = |world: &mut World, active| {
        world.resource_mut::<MainWorld>().get_mut::<Camera>(camera).unwrap().is_active = active;
    };
    let textures = |world: &World| {
        let entity = world.entity(view);
        let target = entity.get::<ViewTarget>().unwrap();
        assert_eq!(target.out_texture().unwrap().id(), output_view_id);
        assert_eq!(target.sampled_main_texture().unwrap().sample_count(), 4);
        let depth = entity.get::<ViewDepthStencilTexture>().unwrap();
        let prepass = entity.get::<ViewPrepassTextures>().unwrap().depth.as_ref().unwrap();
        [
            target.main_texture().id(),
            target.main_texture_other().id(),
            target.sampled_main_texture().unwrap().id(),
            depth.texture().id(),
            prepass.texture.texture.id(),
        ]
    };

    set_active(&mut render, true);
    frame.run(&mut render);
    let original = textures(&render);

    set_active(&mut render, false);
    frame.run(&mut render);
    let inactive = render.entity(view);
    assert!(!inactive.contains::<ExtractedCamera>());
    assert!(!inactive.contains::<ViewTarget>(), "inactive reflection retained color and MSAA");
    assert!(!inactive.contains::<ViewDepthStencilTexture>(), "inactive reflection retained main depth");
    assert!(!inactive.contains::<ViewPrepassTextures>(), "inactive reflection retained prepass depth");
    frame.run(&mut render);
    frame.run(&mut render);
    assert!(render.resource::<TextureCache>().is_empty());
    assert_eq!(render.resource::<RenderAssets<GpuImage>>().get(output).unwrap().texture_view.id(), output_view_id);

    set_active(&mut render, true);
    frame.run(&mut render);
    let recreated = textures(&render);
    assert!(original.into_iter().zip(recreated).all(|(old, new)| old != new));
}
