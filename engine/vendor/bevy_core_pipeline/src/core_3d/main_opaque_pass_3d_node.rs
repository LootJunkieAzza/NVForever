use crate::{
    core_3d::Opaque3d,
    skybox::{SkyboxBindGroup, SkyboxPipelineId},
};
use bevy_camera::{MainPassResolutionOverride, Viewport};
use bevy_ecs::prelude::*;
use bevy_log::error;
#[cfg(feature = "trace")]
use bevy_log::info_span;
use bevy_render::{
    camera::ExtractedCamera,
    diagnostic::RecordDiagnostics,
    render_phase::ViewBinnedRenderPhases,
    render_resource::{
        Extent3d, LoadOp, Operations, PipelineCache, RenderPassColorAttachment,
        RenderPassDescriptor, StoreOp, TextureFormat,
    },
    renderer::{RenderContext, ViewQuery},
    texture::CachedTexture,
    view::{ExtractedView, ViewDepthStencilTexture, ViewTarget, ViewUniformOffset},
};
use core::sync::atomic::{AtomicBool, Ordering};

use super::AlphaMask3d;

// NVForever surface buffer (#6151, engine/vendor/README.md "bevy_core_pipeline"): extra colour
// targets written by the main opaque pass of a single-sample view that has `NvfSurfaceBuffer`.

/// One extra colour target of the surface buffer: its texture's label and format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvfSurfaceTarget {
    pub label: &'static str,
    pub format: TextureFormat,
}

/// The surface buffer's targets, at fragment locations 1, 2, ... in this order: the one list to
/// extend. bevy_pbr's mesh pipeline gives a pipeline with `MeshPipelineKey::NVF_SURFACE_BUFFER`
/// one colour target an entry (after the main one), `forward_io.wesl`'s `FragmentOutput` has
/// one `nvf_surface_<n>` member an entry under the def `NVF_SURFACE_BUFFER` (nvforever
/// surface_buffer.rs tests that the two agree) and nvforever allocates one texture an entry.
pub const NVF_SURFACE_BUFFER_TARGETS: &[NvfSurfaceTarget] = &[NvfSurfaceTarget {
    // Reserved for the first reader's surface normal and roughness; the slice that adds the
    // writers sets the encoding. Nothing writes it yet: every shader writes zero (no data).
    label: "nvf_surface_0",
    format: TextureFormat::Rgb10a2Unorm,
}];

/// A view whose main opaque pass also writes the surface buffer. nvforever (surface_buffer.rs)
/// inserts it at extraction, only on views drawn with one sample, so that
/// `check_views_need_specialization` (bevy_pbr) gives the view's mesh pipelines
/// `MeshPipelineKey::NVF_SURFACE_BUFFER` the same frame, and fills `textures` before the pass:
/// one single-sample texture an entry of [`NVF_SURFACE_BUFFER_TARGETS`], in its order and
/// format, the size of the view's main texture.
#[derive(Component, Clone, Default)]
pub struct NvfSurfaceBuffer {
    pub textures: Vec<CachedTexture>,
}

impl NvfSurfaceBuffer {
    /// The pass's extra colour attachments, cleared to 0 ("no surface data") and stored; or why
    /// they do not fit a main texture of `main_size` (`multisampled`: the view's).
    pub fn attachments(
        &self,
        main_size: Extent3d,
        multisampled: bool,
    ) -> Result<Vec<Option<RenderPassColorAttachment<'_>>>, &'static str> {
        if multisampled {
            return Err("the view is multisampled");
        }
        if self.textures.len() != NVF_SURFACE_BUFFER_TARGETS.len() {
            return Err("its textures are not prepared");
        }
        for (texture, target) in self.textures.iter().zip(NVF_SURFACE_BUFFER_TARGETS) {
            if texture.texture.size() != main_size {
                return Err("a texture's size is not the main texture's");
            }
            if texture.texture.format() != target.format || texture.texture.sample_count() != 1 {
                return Err("a texture's format or sample count is not its target's");
            }
        }
        Ok(self
            .textures
            .iter()
            .map(|texture| {
                Some(RenderPassColorAttachment {
                    view: &texture.default_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Default::default()),
                        store: StoreOp::Store,
                    },
                })
            })
            .collect())
    }
}

/// Whether the opaque pass has said once that a view's surface buffer did not fit.
static NVF_SURFACE_BUFFER_MISFIT_SAID: AtomicBool = AtomicBool::new(false);
/// Whether it has said once that it left a skybox out (its pipeline has one target).
static NVF_SURFACE_BUFFER_SKYBOX_SAID: AtomicBool = AtomicBool::new(false);

pub fn main_opaque_pass_3d(
    world: &World,
    view: ViewQuery<(
        &ExtractedCamera,
        &ExtractedView,
        &ViewTarget,
        &ViewDepthStencilTexture,
        Option<&SkyboxPipelineId>,
        Option<&SkyboxBindGroup>,
        &ViewUniformOffset,
        Option<&MainPassResolutionOverride>,
        // NVForever surface buffer.
        Option<&NvfSurfaceBuffer>,
    )>,
    opaque_phases: Res<ViewBinnedRenderPhases<Opaque3d>>,
    alpha_mask_phases: Res<ViewBinnedRenderPhases<AlphaMask3d>>,
    pipeline_cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let view_entity = view.entity();

    let (
        camera,
        extracted_view,
        target,
        depth,
        skybox_pipeline,
        skybox_bind_group,
        view_uniform_offset,
        resolution_override,
        nvf_surface_buffer,
    ) = view.into_inner();

    let (Some(opaque_phase), Some(alpha_mask_phase)) = (
        opaque_phases.get(&extracted_view.retained_view_entity),
        alpha_mask_phases.get(&extracted_view.retained_view_entity),
    ) else {
        return;
    };

    #[cfg(feature = "trace")]
    let _main_opaque_pass_3d_span = info_span!("main_opaque_pass_3d").entered();

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();

    // NVForever surface buffer: its targets after the main one. The view's opaque pipelines
    // name them (the key bit comes from the same component), so a view whose buffer does not
    // fit this frame draws no phase rather than a pass its pipelines do not match.
    let nvf_surface = nvf_surface_buffer.map(|buffer| {
        buffer.attachments(
            target.main_texture().size(),
            target.sampled_main_texture().is_some(),
        )
    });
    let nvf_surface_misfit = match &nvf_surface {
        Some(Err(why)) => {
            if !NVF_SURFACE_BUFFER_MISFIT_SAID.swap(true, Ordering::Relaxed) {
                error!("surface buffer: a view's opaque pass drew nothing this frame: {why}");
            }
            true
        }
        _ => false,
    };
    let mut color_attachments = vec![Some(target.get_color_attachment())];
    if let Some(Ok(extra)) = nvf_surface {
        color_attachments.extend(extra);
    }
    let nvf_surface_attached = color_attachments.len() > 1;
    let depth_stencil_attachment = Some(depth.get_attachment(StoreOp::Store));

    let mut render_pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("main_opaque_pass_3d"),
        color_attachments: &color_attachments,
        depth_stencil_attachment,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    let pass_span = diagnostics.pass_span(&mut render_pass, "main_opaque_pass_3d");

    if let Some(viewport) =
        Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution_override)
    {
        render_pass.set_camera_viewport(&viewport);
    }

    if !opaque_phase.is_empty() && !nvf_surface_misfit {
        #[cfg(feature = "trace")]
        let _opaque_main_pass_3d_span = info_span!("opaque_main_pass_3d").entered();
        if let Err(err) = opaque_phase.render(&mut render_pass, world, view_entity) {
            error!("Error encountered while rendering the opaque phase {err:?}");
        }
    }

    if !alpha_mask_phase.is_empty() && !nvf_surface_misfit {
        #[cfg(feature = "trace")]
        let _alpha_mask_main_pass_3d_span = info_span!("alpha_mask_main_pass_3d").entered();
        if let Err(err) = alpha_mask_phase.render(&mut render_pass, world, view_entity) {
            error!("Error encountered while rendering the alpha mask phase {err:?}");
        }
    }

    // NVForever surface buffer: the skybox pipeline has the main target alone; NVForever draws
    // no Bevy skybox, so with the buffer's targets attached it is left out, said once.
    if nvf_surface_attached
        && skybox_pipeline.is_some()
        && !NVF_SURFACE_BUFFER_SKYBOX_SAID.swap(true, Ordering::Relaxed)
    {
        error!("surface buffer: a view's Bevy skybox is not drawn while the buffer is attached");
    }
    if let (Some(skybox_pipeline), Some(SkyboxBindGroup(skybox_bind_group))) =
        (skybox_pipeline, skybox_bind_group)
        && !nvf_surface_attached
        && let Some(pipeline) = pipeline_cache.get_render_pipeline(skybox_pipeline.0)
    {
        render_pass.set_render_pipeline(pipeline);
        render_pass.set_bind_group(
            0,
            &skybox_bind_group.0,
            &[view_uniform_offset.offset, skybox_bind_group.1],
        );
        render_pass.draw(0..3, 0..1);
    }

    pass_span.end(&mut render_pass);
}
