//! The placed view's look (seamless doors, #5771; docs/design/seamless-doors.md "Placed
//! view"): while a seamless door shows the staged place, each place keeps its own image space.
//!
//! - **The grade, per pixel.** The image-space grade (imagespace.rs: saturation, tint,
//!   brightness and contrast on the tonemapped picture) is each place's own: [`PlaceGrade`] on
//!   the main camera holds the view's mask (bevy_render `NvfPlaceMask`) and the two places'
//!   grades, and a pass after the blur and before the grade ([`place_grade_pass`],
//!   place_grade.wesl) finds each pixel's place by the mask's own rule (rule 3) on the surface
//!   the depth prepass holds there, grades it with that place's grade and marks it as the
//!   Pip-Boy's screen is marked, so the grade pass then lays only the screen's effects over it
//!   (VATS mode, the fade, photo mode). A pixel with no surface (the sky, the staged interior's
//!   backdrop) belongs to the place its ray reaches through or past the opening. The room seen
//!   through the doorway is so graded as it is from inside, the street seen from inside as it
//!   is from outside, and nothing changes as the eye passes the doorway or at the crossing.
//!   Measured before this (2026-12-05, the Prospector Saloon at noon and at 23:00, eye
//!   adaptation off): seen from the porch the room took the street's grade, 8-15 % brighter
//!   and redder by day and about half as bright and blue at night, and switched to its own at
//!   the crossing; its light itself was the same from both sides.
//! - **Light in front of the doorway.** Over a staged interior seen through the doorway, the
//!   light the transparent shapes added (light beams, glows, smoke, particles: the transparent
//!   pass over the opaque frame, which [`place_grade_behind_pass`] copies before it) takes the
//!   grade of the place the eye is in, and only the room's surfaces the room's: a pass right
//!   after the transparent pass, at the main pass's resolution ([`place_grade_share_pass`],
//!   place_grade_share.wesl), keeps the share of each pixel's light they added, and the grade
//!   pass grades the pixel less that share as the room and the light it adds as E (its CPU
//!   twin: `apart_shown` in the tests). Before this (owner's screenshot,
//!   2026-12-05) the Prospector's porch lamp beam (`FXLightBeamBrtW02`, 0x0016B5EB, 150 units in
//!   front of the door) lay over the open doorway at night in the room's orange grade, an
//!   orange-brown haze over the room (the doorway (133, 107, 73) in the owner's frame, b/r 0.55,
//!   where the same beam over the shut door takes the porch's grey); graded as the porch it is
//!   (100, 87, 79), b/r 0.79, the wall's hue, with TAA and under FSR alike [observed, NVForever
//!   frames before and after, 2026-12-05]. The room's own
//!   transparent shapes seen through the doorway take E's grade too (each pixel holds one sum
//!   of them), and over a staged exterior the split is not made: its terrain's texture layers
//!   and the sky's clouds and stars are drawn in the transparent pass (fsr.rs
//!   `reference_sky_and_terrain_layers`) and are the exterior's own surfaces [design, #5771].
//! - **The view-wide parts** (eye adaptation's Target LUM and speed, the light glow's strength
//!   and bright pass: one value for the whole picture) go over from one place's to the other's
//!   by the eye's signed distance to the doorway's plane ([`staged_share`]): [`PlaceBlend`],
//!   which eye_adapt.rs and post.rs read.
//!
//! The staged place's image space is the one its own view would have it current with: a staged
//! interior lit by its cell takes its cell's (XCIM, or the scripts' `SetCellImageSpace`, read
//! at the staging, which is the cell's load), none (the neutral grade) without one; otherwise
//! the outdoor one (`SkyState::outdoor_cinematic`).
//!
//! Nothing while nothing is staged. The pass is drawn only while the doorway shows the staged
//! place and the two grades differ; its pipelines are made while the view warms. Logged:
//! `seamless: placed view grades each place with its own image space ...` and
//! `seamless: placed view grade off`; with `--log-frame-times`, its GPU time
//! (`gpu time: placed view grade ... ms`).

use super::{grade_params, GradeParams, ImageSpaceGrade, LensGrade, ScreenModifiers};
use bevy::camera::MainPassResolutionOverride;
use bevy::core_pipeline::core_3d::main_transparent_pass_3d;
use bevy::pbr::{end_deferred_resolve, main_transmissive_pass_3d};
use bevy::render::texture::{CachedTexture, FallbackImageZero, TextureCache};
use bevy::render::view::{ViewUniform, ViewUniformOffset, ViewUniforms};
use crate::fly::FlyCam;
use crate::places::{pair_openness, MaskPhase, Opening, PlacedView};
use crate::sky::{SkyState, StagedCellLighting};
use crate::world::WorldData;
use bevy::camera::visibility::VisibilitySystems;
use bevy::core_pipeline::fullscreen_material::fullscreen_material_system;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::diagnostic::DiagnosticsStore;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin};
use bevy::render::render_resource::binding_types::{sampler, texture_2d, texture_depth_2d, texture_depth_2d_multisampled, uniform_buffer};
use bevy::render::render_resource::{
    AddressMode, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, CachedRenderPipelineId, ColorTargetState, ColorWrites, Extent3d, FilterMode, FragmentState,
    Operations, Origin3d, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor, Sampler, SamplerBindingType,
    SamplerDescriptor, ShaderStages, ShaderType, TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType, TextureUsages,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::view::{ExtractedView, NvfPlaceMask, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use fnv_world::imagespace::Cinematic;
use fnv_world::sky::smoothstep;
use nvf_play::doors::Doors;
use nvf_play::seamless::Staged;

/// How far either side of the doorway's plane (game units) the view-wide parts go over from
/// the place in front to the place behind: half way on the plane, wholly the place behind
/// this far behind it [design, #5771: about three seconds of a walk through the door, over
/// which the eye adaptation follows at its own speed].
pub const BLEND_REACH: f32 = 128.0;

/// ... and how far beyond the opening's sides, sill and top the blend fades to the place the
/// eye is in [design].
pub const BLEND_SIDE: f32 = 64.0;

/// The span the pass's GPU time is recorded under (`--log-frame-times`, graphics.rs).
const SPAN: &str = "nvf_place_grade";

/// The staged place's share of the view-wide parts for an eye at `eye` (draw space): through
/// the open doorway `doorway` (the larger of the pair's openings, as either side sees it), by
/// the eye's signed distance to its plane, none [`BLEND_REACH`] in front of it, half on it, all
/// of it [`BLEND_REACH`] behind; beside the opening (fading over [`BLEND_SIDE`]), and as the
/// pair shuts (`open`, 0 shut to 1 open), the place the eye is in (`e_staged`: the staged
/// place). A crossing turns the pair round (the plane's front and the two places' roles) and
/// the share into 1 minus itself, so what it blends stays the same.
pub fn staged_share(doorway: &Opening, eye: Vec3, e_staged: bool, open: f32) -> f32 {
    let q = eye - doorway.origin;
    let up = q.dot(doorway.up());
    let beside = (q.dot(doorway.across).abs() - doorway.half_width).max(-doorway.below - up).max(up - doorway.height).max(0.0);
    let near = (1.0 - smoothstep(0.0, BLEND_SIDE, beside)) * open.clamp(0.0, 1.0);
    let behind = 1.0 - smoothstep(-BLEND_REACH, BLEND_REACH, q.dot(doorway.n));
    let own = if e_staged { 1.0 } else { 0.0 };
    own + (behind - own) * near
}

/// The view-wide parts' blend this frame ([`staged_share`]), with the staged place's image
/// space (before the screen's modifiers) and whether it is lit as indoors (by its cell's own
/// light); `None` while nothing is staged.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq)]
pub struct PlaceBlend {
    pub share: f32,
    pub staged: Option<(Cinematic, bool)>,
}

impl PlaceBlend {
    /// `current`, the current place's value, blended towards the staged place's (`of` its
    /// image space and whether it is indoors) by the share.
    pub fn mix(&self, current: f32, of: impl FnOnce(&Cinematic, bool) -> f32) -> f32 {
        match &self.staged {
            Some((c, indoors)) if self.share > 0.0 => current + (of(c, *indoors) - current) * self.share,
            _ => current,
        }
    }
}

/// On the main camera while its mask holds the staged place (warming or shown): what
/// place_grade.wesl reads. Its grade pass draws only while `eye.w` is 1.
#[derive(Component, ExtractComponent, Clone, Copy, ShaderType, Debug, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct PlaceGrade {
    /// The view's mask (`NvfPlaceMask`'s rows).
    pub rows: [Vec4; 5],
    /// World (draw space) from clip space, this frame's.
    pub world_from_clip: Mat4,
    /// The eye (draw space); w 1 while the doorway shows the staged place and the two grades
    /// differ (the pass draws), 0 while the view warms (its pipelines are made).
    pub eye: Vec4,
    /// The grade of the place the eye is in (E) and of the other (X): saturation, contrast, the
    /// luminance contrast turns round, brightness; the tint's colour and amount.
    pub e_grade: Vec4,
    pub e_tint: Vec4,
    pub x_grade: Vec4,
    pub x_tint: Vec4,
    /// x 1 while the light the transparent shapes add over the doorway is graded as E's (X a
    /// staged interior, module notes): the share pass runs and the grade pass reads its share.
    pub apart: Vec4,
}

/// The staged interior's image space, read once per staging: a cell's image space is bound at
/// its load (world.rs `cell_image_space`: `SetCellImageSpace` waits for the next one), and the
/// staging is the staged cell's; the scripts' image space traits read again when they change.
#[derive(Default)]
pub(crate) struct StagedSpace {
    key: Option<(u32, Option<(u64, u64)>)>,
    grade: Option<Cinematic>,
}

impl StagedSpace {
    /// Interior `cell`'s image space as world.rs binds it at a load: the scripts'
    /// `SetCellImageSpace` for it, else its XCIM; the neutral grade for a cell without.
    fn of(&mut self, cell: u32, world: Option<&WorldData>, game: Option<&fnv_game::Game<'_>>) -> Cinematic {
        let key = (cell, game.map(fnv_game::Game::image_space_sync_token));
        if self.key != Some(key) {
            self.key = Some(key);
            self.grade = world.and_then(|w| {
                let assigned = game.and_then(|g| g.forms.cell_image_spaces.get(&fnv_sim::FormId(cell)).map(|f| f.0));
                let space = assigned.or_else(|| fnv_world::lighting::cell_image_space(w.lo, w.schema, cell))?;
                crate::world::effective_image_space(w, game, space)
            });
        }
        self.grade.unwrap_or_default()
    }
}

/// What [`place_looks`] last logged: whether the pass grades.
#[derive(Default)]
pub(crate) struct Told(bool);

/// Each frame once the views' masks and eyes are this frame's (places.rs) and the camera
/// stands where it is drawn from: the staged place's image space and the view-wide share
/// ([`PlaceBlend`]); on the main camera, its grade made that of the place its eye is in, and
/// [`PlaceGrade`] while its mask holds the staged place.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn place_looks(
    mut commands: Commands,
    (view, doors, staged, staged_light): (Option<Res<PlacedView>>, Option<Res<Doors>>, Option<Res<Staged>>, Res<StagedCellLighting>),
    (sky, mods, world, script): (Res<SkyState>, Res<ScreenModifiers>, Option<Res<WorldData>>, Option<Res<nvf_play::script::ScriptState>>),
    mut blend: ResMut<PlaceBlend>,
    mut cams: Query<(Entity, &Camera, &GlobalTransform, Option<&NvfPlaceMask>, &mut ImageSpaceGrade, Option<&mut PlaceGrade>), (With<FlyCam>, Without<LensGrade>)>,
    (mut space, mut told): (Local<StagedSpace>, Local<Told>),
) {
    let view = view.as_deref().filter(|v| v.phase != MaskPhase::Off);
    let Some((view, place)) = view.zip(staged.as_deref().and_then(|s| s.0.as_ref())) else {
        blend.set_if_neq(PlaceBlend::default());
        for (cam, .., grade) in &cams {
            if grade.is_some() {
                commands.entity(cam).remove::<PlaceGrade>();
            }
        }
        if std::mem::take(&mut told.0) {
            info!("seamless: placed view grade off");
        }
        return;
    };
    let indoors = staged_light.0.is_some();
    let game = script.as_deref().and_then(|s| s.rt.as_ref()).map(|rt| &rt.game);
    let look = match place.link.dest.interior.filter(|_| indoors) {
        _ if !sky.grade => Cinematic::default(),
        Some(cell) => space.of(cell, world.as_deref(), game),
        None => sky.outdoor_cinematic(),
    };
    let here = grade_params(sky.cinematic(), sky.interior.is_some(), &mods.inputs);
    let beyond = grade_params(look, indoors, &mods.inputs);
    let open = view.pair.zip(doors.as_deref()).map_or(0.0, |((a, b), d)| pair_openness(d, a, b));
    for (cam, camera, at, mask, mut grade, place_grade) in &mut cams {
        let Some(rows) = mask.map(|m| m.rows) else {
            if place_grade.is_some() {
                commands.entity(cam).remove::<PlaceGrade>();
            }
            continue;
        };
        let e_staged = rows[3].w > 0.5;
        let eye = at.translation();
        blend.set_if_neq(PlaceBlend { share: staged_share(&view.doorway(), eye, e_staged, open), staged: Some((look, indoors)) });
        let (e, x) = if e_staged { (beyond, here) } else { (here, beyond) };
        // The grade pass's own grade is that of the place the eye is in.
        (grade.saturation, grade.contrast, grade.contrast_avg_lum, grade.brightness, grade.tint) = (e.grade.x, e.grade.y, e.grade.z, e.grade.w, e.tint);
        let shown = rows[3].z > 1.5 && e != x;
        // X an interior: its pixels hold no surfaces of its own drawn in the transparent pass.
        let x_interior = if e_staged { view.current_interior } else { view.staged_interior };
        let value = PlaceGrade {
            rows,
            world_from_clip: at.to_matrix() * camera.clip_from_view().inverse(),
            eye: eye.extend(if shown { 1.0 } else { 0.0 }),
            e_grade: e.grade,
            e_tint: e.tint,
            x_grade: x.grade,
            x_tint: x.tint,
            apart: Vec4::new(if x_interior { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0),
        };
        match place_grade {
            Some(mut p) => *p = value,
            None => {
                commands.entity(cam).insert(value);
            }
        }
        if shown != told.0 {
            told.0 = shown;
            if shown {
                let line = |p: &GradeParams| format!("saturation {:.2} contrast {:.2} brightness {:.2} tint x{:.2}", p.grade.x, p.grade.y, p.grade.w, p.tint.w);
                let apart = if x_interior { "; the light shapes over the doorway graded as here" } else { "" };
                info!("seamless: placed view grades each place with its own image space through door 0x{:08X}: here {}, beyond {}{apart}", place.link.door, line(&here), line(&beyond));
            } else {
                info!("seamless: placed view grade off");
            }
        }
    }
}

/// Its GPU time every two seconds while the pass draws, in a run that measures
/// (`--log-frame-times`, graphics.rs).
fn log_gpu_time(store: Res<DiagnosticsStore>, time: Res<Time<Real>>, grades: Query<&PlaceGrade>, mut last: Local<f32>) {
    if !grades.iter().any(|g| g.eye.w > 0.5) || time.elapsed_secs() - *last < 2.0 {
        return;
    }
    let path = format!("render/{SPAN}/elapsed_gpu");
    let Some(ms) = store.iter().find(|d| d.path().as_str() == path).and_then(|d| d.average()) else { return };
    *last = time.elapsed_secs();
    info!("gpu time: placed view grade {ms:.3} ms");
}

/// The passes' layouts (the grade's with single-sampled and multisampled depth, the share's),
/// sampler and pipelines.
#[derive(Resource)]
pub(crate) struct PlaceGradePipelines {
    layouts: [BindGroupLayoutDescriptor; 2],
    share_layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    base: RenderPipelineDescriptor,
    share_base: RenderPipelineDescriptor,
    /// By the picture's format and whether the depth is multisampled.
    ids: HashMap<(TextureFormat, bool), CachedRenderPipelineId>,
    share_id: Option<CachedRenderPipelineId>,
}

/// The share of each pixel's light the transparent shapes added (place_grade_share.wesl).
const SHARE_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// A view's pipeline, whether its depth is multisampled, and the format it was built for; while
/// the light over the doorway is graded apart and the doorway shows, the share's parts.
#[derive(Component)]
pub(crate) struct PlaceGradeView {
    pipeline: CachedRenderPipelineId,
    multi: bool,
    format: TextureFormat,
    share: Option<Share>,
}

/// The share pass's pipeline; the opaque frame (`behind`, laid out as the main texture, whose
/// samples may be resolved into it); the share (at the main pass's resolution); the main pass's
/// rectangle of the main texture.
struct Share {
    pipeline: CachedRenderPipelineId,
    behind: CachedTexture,
    texture: CachedTexture,
    region: UVec4,
}

impl PlaceGradeView {
    /// The share's parts when its passes draw this frame (its pipeline made). The copy, the
    /// share and the grade pass ask the same.
    fn share_drawn<'a>(&'a self, cache: &'a PipelineCache) -> Option<(&'a RenderPipeline, &'a Share)> {
        let share = self.share.as_ref()?;
        Some((cache.get_render_pipeline(share.pipeline)?, share))
    }
}

fn init_pipelines(mut commands: Commands, device: Res<RenderDevice>, assets: Res<AssetServer>, fullscreen: Res<FullscreenShader>) {
    // place_grade.wesl's bindings 0-4, in order: picture, sampler, uniform, depth, share.
    let layout = |multi: bool| {
        let depth = if multi { texture_depth_2d_multisampled() } else { texture_depth_2d() };
        let picture = texture_2d(TextureSampleType::Float { filterable: true });
        BindGroupLayoutDescriptor::new(
            "place_grade_layout",
            &BindGroupLayoutEntries::sequential(ShaderStages::FRAGMENT, (picture, sampler(SamplerBindingType::Filtering), uniform_buffer::<PlaceGrade>(true), depth, picture)),
        )
    };
    let layouts = [layout(false), layout(true)];
    let base = RenderPipelineDescriptor {
        label: Some("place_grade_pipeline".into()),
        layout: vec![layouts[0].clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState { shader: assets.load("embedded://nvforever/place_grade.wesl"), entry_point: Some("place_grade".into()), ..default() }),
        ..default()
    };
    // place_grade_share.wesl's: the picture, the opaque frame, the view.
    let read = texture_2d(TextureSampleType::Float { filterable: false });
    let share_layout = BindGroupLayoutDescriptor::new("place_grade_share_layout", &BindGroupLayoutEntries::sequential(ShaderStages::FRAGMENT, (read, read, uniform_buffer::<ViewUniform>(true))));
    let share_base = RenderPipelineDescriptor {
        label: Some("place_grade_share_pipeline".into()),
        layout: vec![share_layout.clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: assets.load("embedded://nvforever/place_grade_share.wesl"),
            entry_point: Some("added_share".into()),
            targets: vec![Some(ColorTargetState { format: SHARE_FORMAT, blend: None, write_mask: ColorWrites::ALL })],
            ..default()
        }),
        ..default()
    };
    // Linear: the share is read at the output's resolution, which an upscaler makes larger.
    let sampler = device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        address_mode_u: AddressMode::ClampToEdge,
        address_mode_v: AddressMode::ClampToEdge,
        ..default()
    });
    commands.insert_resource(PlaceGradePipelines { layouts, share_layout, sampler, base, share_base, ids: HashMap::default(), share_id: None });
}

#[allow(clippy::type_complexity)]
fn prepare(
    mut commands: Commands,
    (cache, device): (Res<PipelineCache>, Res<RenderDevice>),
    mut pipelines: ResMut<PlaceGradePipelines>,
    mut textures: ResMut<TextureCache>,
    views: Query<(Entity, &ExtractedView, &ViewTarget, &Msaa, &PlaceGrade, Option<&MainPassResolutionOverride>)>,
) {
    for (entity, view, target, msaa, grade, resolution) in &views {
        let multi = msaa.samples() > 1;
        let format = view.target_format;
        let pipeline = match pipelines.ids.get(&(format, multi)) {
            Some(id) => *id,
            None => {
                let mut d = pipelines.base.clone();
                d.layout = vec![pipelines.layouts[multi as usize].clone()];
                if let Some(f) = d.fragment.as_mut() {
                    f.targets = vec![Some(ColorTargetState { format, blend: None, write_mask: ColorWrites::ALL })];
                    if multi {
                        f.shader_defs.push("MULTISAMPLED".into());
                    }
                }
                let id = cache.queue_render_pipeline(d);
                pipelines.ids.insert((format, multi), id);
                id
            }
        };
        // The share's pipeline while the view warms too, its textures only while the pass grades.
        let p = &mut *pipelines;
        let share = (grade.apart.x > 0.5).then(|| *p.share_id.get_or_insert_with(|| cache.queue_render_pipeline(p.share_base.clone()))).filter(|_| grade.eye.w > 0.5).map(|pipeline| {
            let region = view.main_pass_viewport(resolution);
            let mut cached = |label: &'static str, size: Extent3d, format: TextureFormat, usage: TextureUsages| {
                textures.get(&device, TextureDescriptor { label: Some(label), size, mip_level_count: 1, sample_count: 1, dimension: TextureDimension::D2, format, usage, view_formats: &[] })
            };
            let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
            let behind = cached("place_grade_behind", target.main_texture().size(), target.main_texture_format(), usage | TextureUsages::COPY_DST);
            let size = Extent3d { width: region.z.max(1), height: region.w.max(1), depth_or_array_layers: 1 };
            Share { pipeline, behind, texture: cached("place_grade_share", size, SHARE_FORMAT, usage), region }
        });
        commands.entity(entity).insert(PlaceGradeView { pipeline, multi, format, share });
    }
}

/// Between the transmissive and the transparent pass, while the light over the doorway is
/// graded apart: the opaque frame into the share's `behind`, the main pass's rectangle copied,
/// or, while the view's samples wait to be resolved (bevy_pbr's one resolve, until
/// `end_deferred_resolve`), resolved into it by a pass that draws nothing.
pub(crate) fn place_grade_behind_pass(view: ViewQuery<(&ViewTarget, &PlaceGradeView)>, cache: Res<PipelineCache>, mut ctx: RenderContext) {
    let (target, pv) = view.into_inner();
    let Some((_, share)) = pv.share_drawn(&cache) else { return };
    if target.resolve_deferred() {
        let mut attachment = target.get_color_attachment();
        attachment.resolve_target = Some(&share.behind.default_view);
        drop(ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
            label: Some("place_grade_behind_resolve"),
            color_attachments: &[Some(attachment)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
    } else {
        let corner = Origin3d { x: share.region.x, y: share.region.y, z: 0 };
        let (mut from, mut to) = (target.main_texture().as_image_copy(), share.behind.texture.as_image_copy());
        (from.origin, to.origin) = (corner, corner);
        ctx.command_encoder().copy_texture_to_texture(from, to, Extent3d { width: share.region.z, height: share.region.w, depth_or_array_layers: 1 });
    }
}

/// Right after the transparent pass, while the light over the doorway is graded apart: the
/// share of each pixel's light the transparent shapes added over the opaque frame
/// ([`place_grade_behind_pass`], place_grade_share.wesl), at the main pass's resolution, before
/// the light glow, an upscaler or the temporal anti-aliasing change the picture.
pub(crate) fn place_grade_share_pass(
    view: ViewQuery<(&ViewTarget, &PlaceGradeView, &ViewUniformOffset)>,
    pipelines: Res<PlaceGradePipelines>,
    cache: Res<PipelineCache>,
    view_uniforms: Res<ViewUniforms>,
    device: Res<RenderDevice>,
    mut ctx: RenderContext,
) {
    let (target, pv, offset) = view.into_inner();
    let Some((pipeline, share)) = pv.share_drawn(&cache) else { return };
    let Some(binding) = view_uniforms.uniforms.binding() else { return };
    let layout = cache.get_bind_group_layout(&pipelines.share_layout);
    let bind_group = device.create_bind_group("place_grade_share_bind_group", &layout, &BindGroupEntries::sequential((target.main_texture_view(), &share.behind.default_view, binding)));
    let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("place_grade_share_pass"),
        color_attachments: &[Some(RenderPassColorAttachment { view: &share.texture.default_view, depth_slice: None, resolve_target: None, ops: Operations::default() })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bind_group, &[offset.offset]);
    pass.draw(0..3, 0..1);
}

/// Grade each pixel with its place's grade while the doorway shows the staged place.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn place_grade_pass(
    view: ViewQuery<(&ViewTarget, &DynamicUniformIndex<PlaceGrade>, &PlaceGrade, &PlaceGradeView, &ViewPrepassTextures)>,
    pipelines: Res<PlaceGradePipelines>,
    cache: Res<PipelineCache>,
    uniforms: Res<ComponentUniforms<PlaceGrade>>,
    device: Res<RenderDevice>,
    zero: Res<FallbackImageZero>,
    mut ctx: RenderContext,
) {
    let (target, index, grade, pv, prepass) = view.into_inner();
    if grade.eye.w < 0.5 || crate::ssao::depth_multisampled(prepass) != Some(pv.multi) || !crate::ssao::format_matches(target, pv.format) {
        return;
    }
    let Some(depth) = prepass.depth_only_view() else { return };
    let Some(pipeline) = cache.get_render_pipeline(pv.pipeline) else { return };
    let Some(binding) = uniforms.uniforms().binding() else { return };
    // The share the share pass drew this frame; else black: nothing added, graded as before.
    let share = pv.share_drawn(&cache).map_or(&zero.texture_view, |(_, s)| &s.texture.default_view);
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), SPAN);
    let post = target.post_process_write();
    let layout = cache.get_bind_group_layout(&pipelines.layouts[pv.multi as usize]);
    let bind_group = device.create_bind_group("place_grade_bind_group", &layout, &BindGroupEntries::sequential((post.source, &pipelines.sampler, binding, depth, share)));
    let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("place_grade_pass"),
        color_attachments: &[Some(RenderPassColorAttachment { view: post.destination, depth_slice: None, resolve_target: None, ops: Operations::default() })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bind_group, &[index.index()]);
    pass.draw(0..3, 0..1);
    drop(pass);
    span.end(ctx.command_encoder());
}

/// Added by imagespace.rs's plugin: the main world's parts, then the pass after the blur and
/// before the grade.
pub(super) fn build(app: &mut App) {
    bevy::asset::embedded_asset!(app, "place_grade.wesl");
    bevy::asset::embedded_asset!(app, "place_grade_share.wesl");
    app.init_resource::<PlaceBlend>()
        .add_plugins((ExtractComponentPlugin::<PlaceGrade>::default(), UniformComponentPlugin::<PlaceGrade>::default()))
        .add_systems(PostUpdate, place_looks.after(VisibilitySystems::CheckVisibility).after(bevy::camera::CameraUpdateSystems).after(bevy::transform::TransformSystems::Propagate))
        .add_systems(Update, log_gpu_time.run_if(resource_exists::<crate::graphics::MeasuringDiagnostics>));
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
    render_app
        .add_systems(RenderStartup, init_pipelines)
        .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources))
        .add_systems(
            Core3d,
            place_grade_behind_pass.in_set(Core3dSystems::MainPass).after(main_transmissive_pass_3d).before(end_deferred_resolve).before(main_transparent_pass_3d),
        )
        .add_systems(Core3d, place_grade_share_pass.in_set(Core3dSystems::MainPass).after(main_transparent_pass_3d))
        .add_systems(Core3d, place_grade_pass.in_set(Core3dSystems::PostProcess).after(super::blur_pass).before(fullscreen_material_system::<ImageSpaceGrade>));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::{lit_gap, through, Leaves, Mask};
    use fnv_world::doorway::{DoorFrame, PairClass, PairTransform};
    use nvf_play::doors::DoorTiming;
    use nvf_play::seamless::{DoorLink, PairSwing, Phase, StagedPlace};

    /// What the grade pass makes of a display colour `c` seen through the doorway
    /// (place_grade.wesl `x_shown`, its CPU twin): `added` the share of its linear light the
    /// transparent shapes added (per channel); the rest, the room's surfaces, graded as X (`x`),
    /// the light added graded as E (`e`) without its contrast's turning point, held to 0..1.
    /// With nothing added it is X's grade.
    fn apart_shown(c: Vec3, added: Vec3, e: &GradeParams, x: &GradeParams) -> Vec3 {
        let lin = Vec3::new(to_linear(c.x), to_linear(c.y), to_linear(c.z));
        let o = lin * (Vec3::ONE - added);
        let o = Vec3::new(to_srgb(o.x), to_srgb(o.y), to_srgb(o.z));
        (graded_raw(o, x) + graded_addition(c - o, e)).clamp(Vec3::ZERO, Vec3::ONE)
    }

    /// imagespace.wesl's grade on display values, unclamped (place_grade.wesl `graded_raw`).
    fn graded_raw(c: Vec3, p: &GradeParams) -> Vec3 {
        let lum = c.dot(GRADE_LUMA);
        let o = Vec3::splat(lum).lerp(c, p.grade.x);
        let o = o.lerp(lum * p.tint.truncate(), p.tint.w) * p.grade.w;
        Vec3::splat(p.grade.z).lerp(o, p.grade.y)
    }

    /// The part of the grade that scales light added to a display value (place_grade.wesl
    /// `graded_addition`).
    fn graded_addition(d: Vec3, p: &GradeParams) -> Vec3 {
        let lum = d.dot(GRADE_LUMA);
        let o = Vec3::splat(lum).lerp(d, p.grade.x);
        o.lerp(lum * p.tint.truncate(), p.tint.w) * (p.grade.w * p.grade.y)
    }

    /// The grade's luminance weights (place_grade.wesl `LUMA`).
    const GRADE_LUMA: Vec3 = Vec3::new(0.2125, 0.7154, 0.0721);

    fn to_srgb(c: f32) -> f32 {
        if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
    }

    fn to_linear(c: f32) -> f32 {
        if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    }

    /// The street (slot A) and the room (slot B).
    const STREET: u32 = 1;
    const ROOM: u32 = 2;

    /// Door A at the game origin, 90 wide and 210 high, its front (the street) towards game +y.
    fn frame() -> DoorFrame {
        DoorFrame { origin: [0.0, 0.0, 0.0], n: [0.0, 1.0], half_width: 45.0, height: 210.0 }
    }

    fn opening() -> Opening {
        Opening::of(&frame())
    }

    /// The draw-space point `a` along the opening's width, `u` above its sill and `d` in front
    /// of its plane (behind it when negative).
    fn at(a: f32, u: f32, d: f32) -> Vec3 {
        let o = opening();
        o.origin + o.across * a + o.up() * u + o.n * d
    }

    /// The mask of a view showing the room through door A, its eye in the room when `e_staged`.
    fn rows(e_staged: bool) -> [Vec4; 5] {
        let o = opening();
        Mask { opening: o, current: STREET, staged: ROOM, phase: MaskPhase::Shown, e_staged, gap: lit_gap(&o, Leaves::Hinged(1.0), 1.0), sun: STREET }.rows()
    }

    /// place_grade.wesl's `through`, line for line.
    fn through_ray(rows: &[Vec4; 5], world_from_clip: Mat4, eye: Vec3, ndc: Vec2, d: f32) -> bool {
        let side = if rows[3].w > 0.5 { -1.0 } else { 1.0 };
        let (o, n) = (rows[0].truncate(), rows[1].truncate() * side);
        let d_eye = (eye - o).dot(n);
        let h = world_from_clip * Vec4::new(ndc.x, ndc.y, d, 1.0);
        let q = h.truncate() - eye * h.w;
        let qn = q.dot(n);
        if d_eye < 0.0 || qn >= -d_eye * h.w {
            return false;
        }
        let hit = eye + q * (d_eye / -qn) - o;
        let across = rows[2].truncate();
        let up = hit.dot(rows[1].truncate().cross(across));
        hit.dot(across).abs() <= rows[0].w && up >= -rows[2].w && up <= rows[1].w
    }

    /// A camera at `eye` looking at `target`, as Bevy draws a perspective view (infinite reverse
    /// depth): its clip from world and world from clip.
    fn camera(eye: Vec3, target: Vec3) -> (Mat4, Mat4) {
        use bevy::camera::CameraProjection;
        let world_from_view = Transform::from_translation(eye).looking_at(target, Vec3::Y).to_matrix();
        let clip_from_view = PerspectiveProjection { fov: 1.2, aspect_ratio: 16.0 / 9.0, near: 0.5, ..default() }.get_clip_from_view();
        (clip_from_view * world_from_view.inverse(), world_from_view * clip_from_view.inverse())
    }

    /// Whether `p` lies within `slack` of the doorway's plane, or its ray from `eye` meets the
    /// plane within `slack` of the opening's edges, where a decision may go either way.
    fn on_an_edge(rows: &[Vec4; 5], eye: Vec3, p: Vec3, slack: f32) -> bool {
        let (o, n) = (rows[0].truncate(), rows[1].truncate());
        let (dp, de) = ((p - o).dot(n), (eye - o).dot(n));
        if dp.abs() < slack || de.abs() < slack || (dp > 0.0) == (de > 0.0) {
            return dp.abs() < slack || de.abs() < slack;
        }
        let hit = eye + (p - eye) * (de / (de - dp)) - o;
        let across = rows[2].truncate();
        let up = hit.dot(n.cross(across));
        (hit.dot(across).abs() - rows[0].w).abs() < slack || (up + rows[2].w).abs() < slack || (up - rows[1].w).abs() < slack
    }

    /// #5771: the pass takes each pixel's place by the mask's own rule (places.rs `through`,
    /// the twin of nvf_places.wesl's) from the depth the surface left there, for eyes in front
    /// of the doorway and behind it (the room's), straight on, slanted and grazing, over points
    /// all round it: what the mask drew from the room is graded as the room, the rest as the
    /// place the eye is in.
    #[test]
    fn each_pixel_takes_the_place_the_mask_drew_there() {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut rnd = move |lo: f32, hi: f32| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            lo + (hi - lo) * ((seed >> 40) as f32 / (1u64 << 24) as f32)
        };
        let (mut checked, mut through_seen) = (0, 0);
        for (e_staged, eye) in [(false, at(0.0, 150.0, 300.0)), (false, at(-120.0, 100.0, 60.0)), (false, at(200.0, 180.0, 8.0)), (true, at(10.0, 150.0, -250.0)), (true, at(-60.0, 120.0, -30.0))] {
            let r = rows(e_staged);
            // Looking at the doorway: the points fall all over the picture.
            let (clip_from_world, world_from_clip) = camera(eye, at(0.0, 105.0, 0.0));
            for _ in 0..6000 {
                let p = at(rnd(-400.0, 400.0), rnd(-100.0, 400.0), rnd(-600.0, 600.0));
                let clip = clip_from_world * p.extend(1.0);
                let (ndc, d) = ((clip.truncate() / clip.w).truncate(), clip.z / clip.w);
                if clip.w <= 0.0 || ndc.abs().max_element() > 1.0 || !(0.0..=1.0).contains(&d) || on_an_edge(&r, eye, p, 0.05) {
                    continue;
                }
                let want = through(&r, eye, p);
                assert_eq!(through_ray(&r, world_from_clip, eye, ndc, d), want, "eye {eye:?} (in the room: {e_staged}), point {p:?}");
                checked += 1;
                through_seen += usize::from(want);
            }
        }
        assert!(checked > 4_000 && through_seen > 300, "{checked} points, {through_seen} through");
    }

    /// A pixel with no surface (depth 0: the sky outside, the staged interior's backdrop) takes
    /// the place its ray reaches: through the opening, the other place's; past it, the place
    /// the eye is in; and an eye on the far side of the doorway's plane sees nothing through.
    #[test]
    fn a_pixel_with_no_surface_takes_the_place_its_ray_reaches() {
        let r = rows(false);
        let eye = at(0.0, 150.0, 300.0);
        let ray = |target: Vec3| {
            let (clip_from_world, world_from_clip) = camera(eye, target);
            let clip = clip_from_world * target.extend(1.0);
            through_ray(&r, world_from_clip, eye, (clip.truncate() / clip.w).truncate(), 0.0)
        };
        assert!(ray(at(0.0, 100.0, -500.0)), "the backdrop through the doorway");
        assert!(!ray(at(300.0, 100.0, -500.0)), "past the doorway's side: the wall's place");
        assert!(!ray(at(0.0, 400.0, -100.0)), "over the lintel");
        assert!(!ray(at(0.0, 300.0, 600.0)), "away from the doorway");
        // From inside the room (E the room), the street's sky through the doorway, the room's
        // void beside it.
        let (r, eye) = (rows(true), at(0.0, 150.0, -300.0));
        let ray = |target: Vec3| {
            let (clip_from_world, world_from_clip) = camera(eye, target);
            let clip = clip_from_world * target.extend(1.0);
            through_ray(&r, world_from_clip, eye, (clip.truncate() / clip.w).truncate(), 0.0)
        };
        assert!(ray(at(10.0, 200.0, 500.0)), "the street's sky through the doorway");
        assert!(!ray(at(400.0, 200.0, 500.0)), "beside it");
        // An eye judged in the street but standing behind the plane sees nothing through.
        let behind = at(0.0, 150.0, -40.0);
        let (clip_from_world, world_from_clip) = camera(behind, at(0.0, 150.0, -500.0));
        let clip = clip_from_world * at(0.0, 150.0, -500.0).extend(1.0);
        assert!(!through_ray(&rows(false), world_from_clip, behind, (clip.truncate() / clip.w).truncate(), clip.z / clip.w));
    }

    /// Target LUM blended in EV, as eye_adapt.rs blends it.
    fn target(current: f32, staged: f32, share: f32) -> f32 {
        PlaceBlend { share, staged: Some((Cinematic::default(), false)) }.mix(current.log2(), |_, _| staged.log2()).exp2()
    }

    /// #5771: the view-wide parts are the place in front's far in front of the doorway, half and
    /// half on its plane, the place behind's far behind; beside the opening, and with the pair
    /// shut, the place the eye is in. Across the crossing (the pair turned round: the plane's
    /// front, the current and staged places and the eye's place relabelled) the share turns
    /// into 1 minus itself, so the blended value is the same in the frame before as after; it
    /// moves little for a unit's step.
    #[test]
    fn the_view_wide_blend_is_the_same_the_frame_before_and_after_the_crossing() {
        let a = opening();
        assert_eq!(staged_share(&a, at(0.0, 150.0, BLEND_REACH + 1.0), false, 1.0), 0.0);
        assert!((staged_share(&a, at(0.0, 150.0, 0.0), false, 1.0) - 0.5).abs() < 1e-6, "on the plane");
        assert_eq!(staged_share(&a, at(0.0, 150.0, -BLEND_REACH - 1.0), true, 1.0), 1.0);
        assert_eq!(staged_share(&a, at(a.half_width + BLEND_SIDE + 1.0, 150.0, 20.0), false, 1.0), 0.0, "beside the opening");
        assert_eq!(staged_share(&a, at(0.0, 150.0, 20.0), false, 0.0), 0.0, "the pair shut");
        assert_eq!(staged_share(&a, at(0.0, 150.0, -20.0), true, 0.0), 1.0, "shut, the eye in the room");
        // Door B's opening after the crossing: on A's, its front the other way.
        let b = Opening { n: -a.n, across: -a.across, ..a };
        let (street, room) = (1.4, 0.75);
        for across in [0.0, 30.0, 70.0] {
            for up in [-30.0, 150.0, 230.0] {
                for depth in [200.0, 60.0, 3.0, 0.0, -3.0, -60.0, -200.0] {
                    for open in [1.0, 0.6, 0.0] {
                        let eye = at(across, up, depth);
                        // In the doorway E goes by the side of the plane (places.rs `eye_place`).
                        let in_room = depth < 0.0;
                        let before = staged_share(&a, eye, in_room, open);
                        let after = staged_share(&b, eye, !in_room, open);
                        assert!((before + after - 1.0).abs() < 1e-6, "{eye:?} open {open}: {before} then {after}");
                        let (lum_before, lum_after) = (target(street, room, before), target(room, street, after));
                        assert!((lum_before - lum_after).abs() < 1e-5, "{eye:?} open {open}: Target LUM {lum_before} then {lum_after}");
                        let step = staged_share(&a, eye - a.n, in_room, open);
                        assert!((step - before).abs() < 0.02, "{eye:?}: a unit's step moves it {before} to {step}");
                    }
                }
            }
        }
    }

    /// A room's door in the street, front towards game +y, and its partner in the room.
    fn link() -> DoorLink {
        let near = frame();
        let far = DoorFrame { origin: [5000.0, -2000.0, 300.0], n: [1.0, 0.0], half_width: 45.0, height: 210.0 };
        let room = nvf_play::Location { world: 0xA, interior: Some(0x10) };
        DoorLink { door: 1, partner: 2, kind: fnv_sim::refs::LinkKind::ExteriorInterior, class: PairClass::Walk, near, far, map: PairTransform::between(&near, &far), dest: room, cell: 0x10, arrival: ([5060.0, -2000.0, 300.0], 90.0) }
    }

    /// The street's image space (the grade), the room's none.
    fn street_grade() -> Cinematic {
        Cinematic { saturation: 1.1, contrast: 1.1, contrast_avg_lum: 0.2, brightness: 1.3, tint: [0.99, 0.66, 0.03], tint_amount: 0.39, ..Cinematic::default() }
    }

    /// #5771: while the doorway shows the room the main camera carries the place-aware grade,
    /// the street's grade where its eye is and the room's beyond; the frame after the crossing
    /// (the room current, the street staged, the eye in the street relabelled the staged place)
    /// grades every pixel as the frame before did, and takes the same view-wide share's value.
    /// While the view warms the pass draws nothing; with nothing staged the camera has none of it.
    #[test]
    fn the_crossing_frame_grades_and_blends_as_the_frame_before() {
        let mut app = App::new();
        let mut sky = SkyState::default();
        (sky.grade, sky.image_space, sky.interior) = (true, Some(street_grade()), None);
        let mut doors = Doors::default();
        for id in [1, 2] {
            doors.register(id, true, DoorTiming { open_end: 1.0, close_end: 1.0, open_sounds: Vec::new(), close_sounds: Vec::new() });
        }
        let a = opening();
        let b = Opening { n: -a.n, across: -a.across, ..a };
        let shown = PlacedView { row: true, phase: MaskPhase::Shown, pair: Some((1, 2)), opening: a, staged_opening: a, current: STREET, staged: ROOM, current_interior: false, staged_interior: true, ..default() };
        app.insert_resource(sky)
            .insert_resource(doors)
            .insert_resource(shown)
            .insert_resource(Staged(Some(StagedPlace { link: link(), phase: Phase::Open, since: 0.0, away_since: None, swing: PairSwing::default() })))
            .insert_resource(StagedCellLighting(Some(fnv_world::lighting::CellLighting::default())))
            .init_resource::<ScreenModifiers>()
            .init_resource::<PlaceBlend>()
            .add_systems(Update, place_looks);
        // The eye 3 units in front of door A, in the street.
        let eye = at(0.0, 150.0, 3.0);
        let mask = |rows: [Vec4; 5]| NvfPlaceMask { rows };
        let cam = app.world_mut().spawn((FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 }, Camera::default(), GlobalTransform::from_translation(eye), mask(rows(false)), ImageSpaceGrade::default())).id();
        app.update();
        let before = *app.world().get::<PlaceGrade>(cam).expect("the place-aware grade while the doorway shows the room");
        let blend_before = *app.world().resource::<PlaceBlend>();
        assert_eq!(before.eye.w, 1.0, "it draws");
        assert_eq!(before.apart.x, 1.0, "the room beyond, an interior: the light shapes over the doorway graded apart");
        let street = grade_params(street_grade(), false, &crate::imagespace::GradeInputs::default());
        let neutral = grade_params(Cinematic::default(), true, &crate::imagespace::GradeInputs::default());
        assert_eq!((before.e_grade, before.e_tint, before.x_grade, before.x_tint), (street.grade, street.tint, neutral.grade, neutral.tint), "the street's grade here, the room's beyond");
        assert_eq!(app.world().get::<ImageSpaceGrade>(cam).unwrap().brightness, street.grade.w, "the grade pass's own: the street's");
        // The crossing: the room current (its cell's light, no image space of its own), the
        // street staged, the pair turned round, the eye left in the street relabelled.
        {
            let mut sky = app.world_mut().resource_mut::<SkyState>();
            sky.interior = Some(fnv_world::lighting::CellLighting::default());
            sky.interior_grade = None;
        }
        let turned = PlacedView { opening: b, staged_opening: b, current: ROOM, staged: STREET, current_interior: true, staged_interior: false, ..shown };
        app.insert_resource(turned).insert_resource(StagedCellLighting(None));
        let mut street_link = link();
        street_link.dest = nvf_play::Location { world: 0xA, interior: None };
        app.world_mut().resource_mut::<Staged>().0.as_mut().unwrap().link = street_link;
        let after_rows = Mask { opening: b, current: ROOM, staged: STREET, phase: MaskPhase::Shown, e_staged: true, gap: lit_gap(&b, Leaves::Hinged(1.0), 1.0), sun: STREET }.rows();
        *app.world_mut().get_mut::<NvfPlaceMask>(cam).unwrap() = mask(after_rows);
        app.update();
        let after = *app.world().get::<PlaceGrade>(cam).unwrap();
        assert_eq!((after.e_grade, after.e_tint, after.x_grade, after.x_tint), (before.e_grade, before.e_tint, before.x_grade, before.x_tint), "each place keeps its grade");
        assert_eq!(after.apart.x, 1.0, "the same pixels split alike across the crossing");
        assert_eq!(app.world().get::<ImageSpaceGrade>(cam).unwrap().brightness, street.grade.w, "the eye still in the street");
        let blend_after = *app.world().resource::<PlaceBlend>();
        assert!((blend_before.share + blend_after.share - 1.0).abs() < 1e-6, "{blend_before:?} then {blend_after:?}");
        let value = |b: &PlaceBlend, current: f32| b.mix(current, |c, _| c.brightness);
        assert!((value(&blend_before, street_grade().brightness) - value(&blend_after, 1.0)).abs() < 1e-6, "a view-wide value the same in both frames");
        // The eye in the room looking out: the street beyond is no interior, nothing graded apart.
        *app.world_mut().get_mut::<NvfPlaceMask>(cam).unwrap() = mask(Mask { opening: b, current: ROOM, staged: STREET, phase: MaskPhase::Shown, e_staged: false, gap: lit_gap(&b, Leaves::Hinged(1.0), 1.0), sun: STREET }.rows());
        app.update();
        assert_eq!(app.world().get::<PlaceGrade>(cam).map(|g| (g.eye.w, g.apart.x)), Some((1.0, 0.0)));
        // Warming: the pipelines' component, no drawing.
        app.insert_resource(PlacedView { phase: MaskPhase::Warming, ..turned });
        *app.world_mut().get_mut::<NvfPlaceMask>(cam).unwrap() = mask(Mask { opening: b, current: ROOM, staged: STREET, phase: MaskPhase::Warming, e_staged: false, gap: lit_gap(&b, Leaves::Hinged(1.0), 0.0), sun: STREET }.rows());
        app.update();
        assert_eq!(app.world().get::<PlaceGrade>(cam).map(|g| g.eye.w), Some(0.0));
        // Nothing staged: none.
        app.world_mut().resource_mut::<Staged>().0 = None;
        app.update();
        assert!(app.world().get::<PlaceGrade>(cam).is_none());
        assert_eq!(*app.world().resource::<PlaceBlend>(), PlaceBlend::default());
    }

    /// place_grade.wesl composes (its fullscreen input as Bevy declares it) and validates with
    /// either depth.
    #[test]
    fn the_shader_composes_with_either_depth() {
        use bevy::shader::ShaderDefVal;
        let modules = vec![
            ("embedded://bevy_core_pipeline/fullscreen_vertex_shader.wesl".to_string(), "struct FullscreenVertexOutput { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }".to_string()),
            ("embedded://nvforever/place_grade.wesl".to_string(), include_str!("place_grade.wesl").to_string()),
        ];
        for multi in [false, true] {
            let composed = crate::mesh_blend_shader_tests::compose(&modules, "embedded://nvforever/place_grade.wesl", &[ShaderDefVal::Bool("MULTISAMPLED".into(), multi)]);
            assert_eq!(composed.contains("textureNumSamples"), multi);
            assert!(composed.contains("fn place_grade("));
        }
    }

    /// The porch at night (the log's `sky:` line at 23:00) and the Prospector Saloon's image
    /// space (`ShackInteriorWaste01`, IMGS 0x00064ECE [observed: fnvtool esm decode]).
    fn porch() -> GradeParams {
        GradeParams { grade: Vec4::new(1.1, 1.1, 0.24, 1.0), tint: Vec4::new(0.48, 0.50, 0.61, 0.63) }
    }

    fn saloon() -> GradeParams {
        GradeParams { grade: Vec4::new(0.82, 1.05, 0.07, 1.1), tint: Vec4::new(1.0, 0.71, 0.275, 0.4) }
    }

    /// #5771 (owner's screenshot, 2026-12-05: an orange-brown haze over the open saloon door at
    /// night): a lamp's light beam in front of the doorway adds over the room, as graded, what it
    /// adds over the porch's own wall, the porch's grade, where graded as the room it was far
    /// redder; the room's surfaces keep the room's grade, and with nothing added a pixel takes
    /// the room's grade as before.
    #[test]
    fn the_light_a_beam_adds_over_the_doorway_takes_the_grade_of_the_place_the_eye_is_in() {
        let (e, x) = (porch(), saloon());
        let lin = |c: Vec3| Vec3::new(to_linear(c.x), to_linear(c.y), to_linear(c.z));
        // The beam adds display light (the game's sum, nvf_assets nif_material `add_display`).
        let beam = Vec3::new(0.35, 0.29, 0.17);
        let (room, wall) = (Vec3::new(0.14, 0.11, 0.11), Vec3::new(0.3, 0.26, 0.22));
        let c = room + beam;
        // The share pass's share of the linear light the beam added.
        let added = Vec3::ONE - lin(room) / lin(c);
        let over_doorway = apart_shown(c, added, &e, &x) - apart_shown(room, Vec3::ZERO, &e, &x);
        let over_wall = graded_raw(wall + beam, &e) - graded_raw(wall, &e);
        assert!((over_doorway - over_wall).abs().max_element() < 1e-4, "over the doorway {over_doorway}, over the wall {over_wall}");
        let blue_red = |v: Vec3| v.z / v.x;
        let as_room = graded_raw(c, &x) - graded_raw(room, &x);
        assert!(blue_red(as_room) < blue_red(over_wall) - 0.3, "graded as the room it was redder: {as_room} against {over_wall}");
        let unclipped = |v: Vec3| v.clamp(Vec3::ZERO, Vec3::ONE);
        assert!((apart_shown(room, Vec3::ZERO, &e, &x) - unclipped(graded_raw(room, &x))).abs().max_element() < 1e-6, "the room's surfaces: the room's grade");
        assert!((apart_shown(c, Vec3::ZERO, &e, &x) - unclipped(graded_raw(c, &x))).abs().max_element() < 1e-6, "nothing added: as before");
    }

    /// place_grade_share.wesl composes with Bevy's view module and validates.
    #[test]
    fn the_share_shader_composes() {
        let modules = vec![
            ("embedded://bevy_core_pipeline/fullscreen_vertex_shader.wesl".to_string(), "struct FullscreenVertexOutput { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }".to_string()),
            ("embedded://bevy_render/view.wesl".to_string(), include_str!("../../vendor/bevy_render/src/view.wesl").to_string()),
            ("embedded://nvforever/place_grade_share.wesl".to_string(), include_str!("place_grade_share.wesl").to_string()),
        ];
        let composed = crate::mesh_blend_shader_tests::compose(&modules, "embedded://nvforever/place_grade_share.wesl", &[]);
        assert!(composed.contains("fn added_share(") && composed.contains("main_pass_viewport"));
    }
}
