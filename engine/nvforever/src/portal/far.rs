//! The far world's depth, normals and motion at the opening's pixels of the main view
//! (portal.rs module notes): a pass between the main view's prepass and its main pass, over
//! the quad only. The main pass still holds the quad's wall depth, which hides what stands
//! behind the gate plane; the prepass copies the other passes read hold the far world's, so
//! the two agree once the player walks through. `NVF_PORTAL_FAR_DEPTH=0` skips it.

use bevy::camera::MainPassResolutionOverride;
use bevy::render::camera::{ExtractedCamera, MipBias, TemporalJitter};
use bevy::core_pipeline::core_3d::CORE_3D_DEPTH_FORMAT;
use bevy::core_pipeline::prepass::{PreviousViewData, ViewPrepassTextures, MOTION_VECTOR_PREPASS_FORMAT, NORMAL_PREPASS_FORMAT};
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::prelude::*;
use bevy::render::render_resource::binding_types::{texture_2d, texture_depth_2d, texture_depth_2d_multisampled, uniform_buffer};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, ColorWrites, DepthStencilState, FragmentState, PipelineCache,
    PrimitiveState, PrimitiveTopology, RenderPipelineDescriptor, ShaderStages, ShaderType, TextureSampleType, VertexState,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue};
use bevy::render::sync_world::RenderEntity;
use bevy::shader::ShaderDefVal;
use bevy::render::view::{ExtractedView, ViewUniform, ViewUniformOffset, ViewUniforms};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};
use std::collections::HashMap;
use wgpu::{Operations, LoadOp, RenderPassColorAttachment, RenderPassDescriptor, StoreOp};

/// Whether the far-depth pass runs (`NVF_PORTAL_FAR_DEPTH`, anything but `0`).
pub(crate) fn far_depth_aid() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("NVF_PORTAL_FAR_DEPTH").map_or(true, |v| v != "0"));
    *ON
}

/// This frame's active far quads, written by `portal.rs` `view` in the main world and
/// moved into the render world by [`extract_far`]: the main camera's entity, each active
/// portal camera's entity with its quad's corners in that portal camera's view space
/// (bottom left, bottom right, top right, top left), and whether the main view has the
/// normal and motion-vector prepasses. Entities are render entities here.
#[derive(Resource, Default, Clone)]
pub(crate) struct PortalFarFrame {
    pub main: Option<Entity>,
    pub quads: [Option<(Entity, [Vec3; 4])>; 2],
    pub normals: bool,
    pub motion: bool,
    /// Per portal, whether the far-depth pass drew its quad in the last frame the render
    /// world ran it. Shared with the render world's copy (a clone shares it), so the
    /// main world's cloud composition (`portal_clouds`) turns on only once the opening's
    /// prepass really holds the far world's depth, a frame late at most [design].
    pub ran: std::sync::Arc<[std::sync::atomic::AtomicBool; 2]>,
}

/// Whether the far-depth pass is writing this frame, for the blur passes' depth choice
/// (imagespace.rs): they then read the prepass depth, which holds the far world's.
#[derive(Resource, Default)]
pub(crate) struct PortalFarOn(pub bool);

/// The far quad clipped to the main camera's near plane ([`clip_to_near`]: up to six corners
/// in the main view's space, the count being the draw's), last frame's main view
/// clip-from-world (valid when `scale.w` is 1), the far rect's origin and size in the portal
/// target (`span`), and the far target's size over the main pass's size (`scale.xy`).
#[derive(Clone, Copy, ShaderType)]
pub(crate) struct PortalFarUniform {
    corners: [Vec4; 6],
    previous_clip_from_world: Mat4,
    span: Vec4,
    scale: Vec4,
}

/// `corners` (view space, the camera looking down -z) cut to the part at or beyond `near`
/// in front of the eye, in order, as a convex polygon: a camera standing in the opening's
/// plane has corners behind it, which a projection would fold over the view. At most
/// five corners come of four.
pub(crate) fn clip_to_near(corners: &[Vec3; 4], near: f32) -> ([Vec3; 6], usize) {
    let mut out = [Vec3::ZERO; 6];
    let mut n = 0;
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        let (da, db) = (-a.z - near, -b.z - near);
        if da >= 0.0 {
            out[n] = a;
            n += 1;
        }
        if (da >= 0.0) != (db >= 0.0) {
            out[n] = a.lerp(b, da / (da - db));
            n += 1;
        }
    }
    (out, n)
}

/// The pass's pipelines by (sample count, normals, motion), queued on demand.
#[derive(Resource, Default)]
struct FarPipelines {
    layouts: [Option<BindGroupLayoutDescriptor>; 2],
    shader: Option<Handle<bevy::shader::Shader>>,
    pipelines: HashMap<(u32, bool, bool), bevy::render::render_resource::CachedRenderPipelineId>,
}

/// Move this frame's far frame into the render world, mapping the main-world entities
/// `view` wrote to their render entities.
fn extract_far(
    mut commands: Commands,
    frame: Extract<Res<PortalFarFrame>>,
    mains: Extract<Query<(Entity, &RenderEntity), With<crate::fly::FlyCam>>>,
    portals: Extract<Query<(Entity, &RenderEntity), With<super::PortalCamera>>>,
) {
    let mut taken = (**frame).clone();
    taken.main = taken.main.and_then(|e| mains.iter().find(|(m, _)| *m == e).map(|(_, r)| r.id()));
    let map = |e: Entity| portals.iter().find(|(m, _)| *m == e).map(|(_, r)| r.id());
    for slot in &mut taken.quads {
        *slot = slot.as_ref().and_then(|(e, corners)| map(*e).map(|r| (r, *corners)));
    }
    if taken.main.is_none() {
        taken.quads = [None, None];
    }
    commands.insert_resource(taken);
}

/// Copy the main view's jitter and mip bias onto the portal views, scaled to the portal's
/// target, once the upscaler has written the main view's this frame.
#[allow(clippy::type_complexity)]
fn follow_jitter(
    mains: Query<(&ExtractedView, Option<&MainPassResolutionOverride>, &TemporalJitter, &MipBias), (With<crate::fly::FlyCam>, Without<super::PortalCamera>)>,
    mut portals: Query<(&ExtractedView, &mut TemporalJitter, &mut MipBias), With<super::PortalCamera>>,
) {
    let Some((main_view, override_size, jitter, bias)) = mains.iter().next() else { return };
    let main_size = override_size.map_or(main_view.viewport.zw(), |o| o.0);
    for (view, mut pj, mut pb) in &mut portals {
        let ratio = view.viewport.zw().as_vec2() / main_size.as_vec2().max(Vec2::ONE);
        pj.offset = jitter.offset * ratio;
        pb.0 = bias.0 + ratio.y.max(1e-3).log2();
    }
}

fn layout_descriptor(multi: bool) -> BindGroupLayoutDescriptor {
    let depth = if multi { texture_depth_2d_multisampled() } else { texture_depth_2d() };
    let colour = texture_2d(TextureSampleType::Float { filterable: false });
    BindGroupLayoutDescriptor::new(
        "portal_far_layout",
        &BindGroupLayoutEntries::with_indices(
            ShaderStages::FRAGMENT | ShaderStages::VERTEX,
            (
                (0, uniform_buffer::<ViewUniform>(true)),
                (1, uniform_buffer::<ViewUniform>(true)),
                (2, uniform_buffer::<PortalFarUniform>(false)),
                (3, depth),
                (4, colour),
                (5, colour),
                (6, depth),
            ),
        ),
    )
}

fn init_pipelines(assets: Res<AssetServer>, mut pipelines: ResMut<FarPipelines>) {
    pipelines.layouts = [Some(layout_descriptor(false)), Some(layout_descriptor(true))];
    let shader = assets.load("embedded://nvforever/portal_far.wesl");
    pipelines.shader = Some(shader.clone());
}

/// Queue this frame's pipeline variant if it is not queued yet.
#[allow(clippy::type_complexity)]
fn prepare_pipelines(
    frame: Option<Res<PortalFarFrame>>,
    mut pipelines: ResMut<FarPipelines>,
    cache: Res<PipelineCache>,
    mains: Query<&ViewPrepassTextures>,
) {
    let (Some(frame), Some(shader)) = (frame, pipelines.shader.clone()) else { return };
    if frame.main.is_none() || frame.quads.iter().all(Option::is_none) {
        return;
    }
    // The main view by its render entity (`frame.main`): the main world's `FlyCam` marker is not in
    // the render world, so a marker filter here matched nothing and no pipeline was ever queued.
    let Some(samples) = frame.main.and_then(|m| mains.get(m).ok()).and_then(|p| p.depth.as_ref()).map(|d| d.texture.texture.sample_count()) else { return };
    let key = (samples, frame.normals, frame.motion);
    if pipelines.pipelines.contains_key(&key) {
        return;
    }
    let layout = pipelines.layouts[(samples > 1) as usize].clone().expect("layout");
    let mut defs: Vec<ShaderDefVal> = Vec::new();
    if samples > 1 {
        defs.push("MULTISAMPLED".into());
    }
    if frame.normals {
        defs.push("NORMAL_PREPASS".into());
    }
    if frame.motion {
        defs.push("MOTION_PREPASS".into());
    }
    let mut targets = Vec::new();
    if frame.normals {
        targets.push(Some(bevy::render::render_resource::ColorTargetState {
            format: NORMAL_PREPASS_FORMAT,
            blend: None,
            write_mask: ColorWrites::ALL,
        }));
    }
    if frame.motion {
        targets.push(Some(bevy::render::render_resource::ColorTargetState {
            format: MOTION_VECTOR_PREPASS_FORMAT,
            blend: None,
            write_mask: ColorWrites::ALL,
        }));
    }
    let descriptor = RenderPipelineDescriptor {
        label: Some("portal_far".into()),
        layout: vec![layout],
        vertex: VertexState { shader: shader.clone(), entry_point: Some("vertex".into()), shader_defs: defs.clone(), buffers: Vec::new(), constants: default() },
        primitive: PrimitiveState { topology: PrimitiveTopology::TriangleList, ..default() },
        depth_stencil: Some(DepthStencilState {
            format: CORE_3D_DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: default(),
            bias: default(),
        }),
        multisample: bevy::render::render_resource::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
        fragment: Some(FragmentState { shader, entry_point: Some("fragment".into()), shader_defs: defs, targets, constants: default() }),
        ..default()
    };
    let id = cache.queue_render_pipeline(descriptor);
    pipelines.pipelines.insert(key, id);
}

/// The far-depth pass: for each active quad, write the far world's depth (and normals and
/// motion where the main view has those prepasses) into the main view's prepass copies at
/// the opening's pixels. Set [`PortalFarOn`] for this frame.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn far_pass(
    frame: Option<Res<PortalFarFrame>>,
    mut on: ResMut<PortalFarOn>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    cache: Res<PipelineCache>,
    uniforms: Res<ViewUniforms>,
    pipelines: Res<FarPipelines>,
    mains: Query<(Entity, &ExtractedView, &bevy::render::view::ViewTarget, &ViewPrepassTextures, &bevy::render::view::ViewDepthStencilTexture, Option<&PreviousViewData>, Option<&MainPassResolutionOverride>)>,
    fars: Query<(Entity, &ExtractedView, &ExtractedCamera, &ViewPrepassTextures)>,
    offsets: Query<(Entity, &ViewUniformOffset)>,
    mut ctx: RenderContext,
) {
    on.0 = false;
    let Some(frame) = frame else { return };
    // Every camera's Core3d runs this system: the flags are written by the main view's run alone.
    let Some(main_entity) = frame.main else { return };
    if frame.quads.iter().all(Option::is_none) {
        for r in frame.ran.iter() {
            r.store(false, std::sync::atomic::Ordering::Relaxed);
        }

        return;
    }
    let Some((_, main_view, target, prepass, main_depth_tex, previous, override_size)) = mains.iter().find(|(e, ..)| *e == main_entity) else { return };
    // Each flag is written once, at the end of this quad's turn below, so the main world,
    // which reads it while the next frame's render runs, never sees a reset window.
    let Some(depth_attachment) = prepass.depth.as_ref() else { return };
    let samples = depth_attachment.texture.texture.sample_count();
    let multi = samples > 1;
    let Some(pipeline_id) = pipelines.pipelines.get(&(samples, frame.normals, frame.motion)) else { return };
    let Some(pipeline) = cache.get_render_pipeline(*pipeline_id) else { return };
    let layout = pipelines.layouts[multi as usize].clone().expect("layout");
    let layout_id = cache.get_bind_group_layout(&layout);
    let Some(view_binding) = uniforms.uniforms.binding() else { return };
    let offset_of: HashMap<Entity, u32> = offsets.iter().map(|(e, o)| (e, o.offset)).collect();
    let (Some(&main_offset),) = (offset_of.get(&main_entity),) else { return };
    let previous_clip = previous.map(|p| p.unjittered_clip_from_world).unwrap_or(Mat4::ZERO);
    let motion_on = previous.is_some() && frame.motion;
    let main_pass = main_view.main_pass_viewport(override_size);
    // The main projection's near distance (reverse-Z, infinite far: `w_axis.z`).
    let near = main_view.clip_from_view.w_axis.z.max(1e-3);
    let main_depth_view = main_depth_tex.attachment.depth_stencil_views().depth_only_view().cloned();
    let ops = Operations { load: LoadOp::Load, store: StoreOp::Store };
    let normal_attachment = if frame.normals {
        prepass.normal_view().map(|v| RenderPassColorAttachment { view: v, depth_slice: None, resolve_target: None, ops })
    } else {
        None
    };
    let motion_attachment = if frame.motion {
        prepass.motion_vectors_view().map(|v| RenderPassColorAttachment { view: v, depth_slice: None, resolve_target: None, ops })
    } else {
        None
    };
    let mut attachments = Vec::new();
    if let Some(a) = normal_attachment {
        attachments.push(Some(a));
    }
    if let Some(a) = motion_attachment {
        attachments.push(Some(a));
    }
    let dummy_colour = target.main_texture_view();
    let Some(main_depth_view) = main_depth_view else { return };
    let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("portal_far_depth_pass"),
        color_attachments: &attachments,
        depth_stencil_attachment: Some(depth_attachment.get_attachment(StoreOp::Store)),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_viewport(main_pass.x as f32, main_pass.y as f32, main_pass.z as f32, main_pass.w as f32, 0.0, 1.0);
    pass.set_pipeline(pipeline);
    for (idx, quad) in frame.quads.iter().enumerate() {
        let Some((far_entity, corners)) = quad else {
            frame.ran[idx].store(false, std::sync::atomic::Ordering::Relaxed);
            continue;
        };
        let Some((_, far_view, far_camera, far_prepass)) = fars.iter().find(|(e, ..)| e == far_entity) else { continue };
        let Some(far_depth_view) = far_prepass.depth_only_view() else { continue };
        if far_prepass.depth.as_ref().map(|d| d.texture.texture.sample_count()) != Some(samples) {
           
            continue;
        }
        let Some(&far_offset) = offset_of.get(far_entity) else { continue };
        let full = far_camera.physical_target_size.unwrap_or(far_view.viewport.zw());
        let (corners6, count) = clip_to_near(corners, near);
        if count < 3 {
            frame.ran[idx].store(false, std::sync::atomic::Ordering::Relaxed);
            continue;
        }
        let span = Vec4::new(far_view.viewport.x as f32, far_view.viewport.y as f32, far_view.viewport.z as f32, far_view.viewport.w as f32);
        let scale = full.as_vec2() / main_pass.zw().as_vec2().max(Vec2::ONE);
        let value = PortalFarUniform {
            corners: corners6.map(|c| c.extend(1.0)),
            previous_clip_from_world: previous_clip,
            span,
            scale: Vec4::new(scale.x, scale.y, 0.0, if motion_on { 1.0 } else { 0.0 }),
        };
        let mut ub = bevy::render::render_resource::UniformBuffer::from(value);
        ub.write_buffer(&device, &queue);
        let Some(far_ub) = ub.buffer() else { continue };
        let far_binding = bevy::render::render_resource::BindingResource::Buffer(bevy::render::render_resource::BufferBinding {
            buffer: far_ub,
            offset: 0,
            size: None,
        });
        let normal_view = far_prepass.normal_view().unwrap_or(dummy_colour);
        let motion_view = far_prepass.motion_vectors_view().unwrap_or(dummy_colour);
        let bind_group = device.create_bind_group(
            "portal_far_bind_group",
            &layout_id,
            &BindGroupEntries::sequential((
                view_binding.clone(),
                view_binding.clone(),
                far_binding,
                far_depth_view,
                normal_view,
                motion_view,
                &main_depth_view,
            )),
        );
        pass.set_bind_group(0, &bind_group, &[main_offset, far_offset]);
        pass.draw(0..(3 * (count as u32 - 2)), 0..1);
        on.0 = true;

        frame.ran[idx].store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

pub struct PortalFarPlugin;

impl Plugin for PortalFarPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PortalFarFrame>();
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .init_resource::<PortalFarFrame>()
                .init_resource::<PortalFarOn>()
                .init_resource::<FarPipelines>()
                .add_systems(ExtractSchedule, extract_far)
                .add_systems(RenderStartup, init_pipelines)
                .add_systems(
                    Render,
                    (
                        prepare_pipelines.in_set(RenderSystems::PrepareResources),
                        follow_jitter.in_set(RenderSystems::PrepareViews).after(crate::upscaler::prep::prepare),
                    ),
                )
                .add_systems(
                    Core3d,
                    far_pass
                        .after(Core3dSystems::Prepass)
                        .before(Core3dSystems::MainPass)
                        .before(crate::ssao::ao_lighting_pass)
                        .before(crate::medium::medium_trace_pass),
                );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(z: [f32; 4]) -> [Vec3; 4] {
        [Vec3::new(-1.0, -1.0, z[0]), Vec3::new(1.0, -1.0, z[1]), Vec3::new(1.0, 1.0, z[2]), Vec3::new(-1.0, 1.0, z[3])]
    }

    #[test]
    fn a_quad_wholly_in_front_is_kept_as_it_is() {
        let q = quad([-10.0; 4]);
        let (out, n) = clip_to_near(&q, 5.0);
        assert_eq!(n, 4);
        assert_eq!(&out[..4], &q);
    }

    #[test]
    fn a_quad_behind_the_eye_is_nothing() {
        assert_eq!(clip_to_near(&quad([3.0; 4]), 5.0).1, 0);
    }

    #[test]
    fn a_quad_across_the_near_plane_is_cut_along_it() {
        // The two right corners behind the eye (z > 0): the left edge stays, the cuts fall on z = -near,
        // halfway across the bottom and top edges (the near distance is 5, the corners 20 and -10 away).
        let (out, n) = clip_to_near(&quad([-20.0, 10.0, 10.0, -20.0]), 5.0);
        assert_eq!(n, 4);
        assert!(out[..n].iter().all(|c| -c.z >= 5.0 - 1e-4), "{out:?}");
        let cuts: Vec<_> = out[..n].iter().filter(|c| (c.z + 5.0).abs() < 1e-4).collect();
        assert_eq!(cuts.len(), 2);
        assert!(cuts.iter().all(|c| (c.x - 0.0).abs() < 1e-4), "{cuts:?}");
        // One corner behind: five corners.
        assert_eq!(clip_to_near(&quad([-20.0, -20.0, 10.0, -20.0]), 5.0).1, 5);
    }
}
