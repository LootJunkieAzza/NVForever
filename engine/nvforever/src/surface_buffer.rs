//! The thin surface buffer (#6151, docs/design/graphics-enhanced.md §3.28), slice S1: the
//! plumbing alone. [design] Extra colour targets that the main opaque pass of the world camera
//! writes beside the picture, for screen-space passes that need what the depth cannot give
//! (the first reader, a later slice, is a screen-space reflection pass). The targets are
//! listed once, in vendored bevy_core_pipeline's `NVF_SURFACE_BUFFER_TARGETS`.
//!
//! In this slice nothing reads the buffer and no shader writes a value of its own: every
//! shader that returns bevy_pbr's `FragmentOutput` writes zero ("no surface data"). So it
//! exists only behind the developer aid [`AID`] (builds with `dev-aids`, as every developer
//! aid, crate::dev_aids), to measure what the targets cost and to see that nothing changes.
//!
//! - **Off** (the aid unset, and every release build): this module adds one start line and no
//!   system, component, key bit, shader def, target or texture; the pipelines and the composed
//!   shaders are main's (nvf-shader-tests `surface_buffer`, the tests below).
//! - **On**: at each extraction the world camera's view gets bevy_core_pipeline's
//!   `NvfSurfaceBuffer` when [`decide`] says so (one sample, HDR, a perspective projection),
//!   which gives its mesh pipelines bevy_pbr's key bit `NVF_SURFACE_BUFFER` the same frame (and
//!   with it the targets and the def), and [`prepare`] fills it with one texture a target the
//!   size of the view's main texture. A change of multisampling while playing moves the
//!   decision at the next extraction; the opaque pipelines are specialised again.
//! - **One line** says the decision and why, at the start and again when it changes.

use bevy::camera::Hdr;
use bevy::core_pipeline::core_3d::{NvfSurfaceBuffer, NVF_SURFACE_BUFFER_TARGETS};
use bevy::prelude::*;
use bevy::render::render_resource::{TextureDescriptor, TextureDimension, TextureUsages};
use bevy::render::renderer::RenderDevice;
use bevy::render::sync_world::RenderEntity;
use bevy::render::texture::TextureCache;
use bevy::render::view::ViewTarget;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};

use crate::fly::FlyCam;

/// The developer aid: `1` puts the buffer on the world camera's view where [`decide`] allows;
/// unset, empty or `0` leaves it off. Read once at the start.
pub(crate) const AID: &str = "NVF_PLAY_DEBUG_SURFACE_BUFFER";

/// Whether the aid's value asks for the buffer; `Err` with the warning for an unknown value
/// (which leaves it off).
fn asked(value: Option<&str>) -> Result<bool, String> {
    match value.map(str::trim) {
        None | Some("" | "0") => Ok(false),
        Some("1") => Ok(true),
        Some(other) => Err(format!("{AID}={other:?} is not 1 or 0; the surface buffer stays off")),
    }
}

/// Why a view has no surface buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// Nothing reads it: in this slice, the aid not set.
    NoReader,
    /// The view is drawn with this many samples a pixel (only single-sample views get it).
    Multisampled(u32),
    /// The view's main texture is not HDR.
    NotHdr,
    /// The view's projection is not a perspective one.
    NotPerspective,
}

/// Whether the world camera's view gets the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    On,
    Off(Why),
}

/// The rule for a view [design, plan of #6151 §5]: asked for, one sample, HDR, perspective.
pub(crate) fn decide(asked: bool, samples: u32, hdr: bool, perspective: bool) -> Decision {
    if !asked {
        Decision::Off(Why::NoReader)
    } else if samples > 1 {
        Decision::Off(Why::Multisampled(samples))
    } else if !hdr {
        Decision::Off(Why::NotHdr)
    } else if !perspective {
        Decision::Off(Why::NotPerspective)
    } else {
        Decision::On
    }
}

/// The bytes the buffer's textures take at a main texture of `width` x `height`.
pub(crate) fn bytes_at(width: u32, height: u32) -> u64 {
    let per_pixel: u64 = NVF_SURFACE_BUFFER_TARGETS.iter().map(|t| u64::from(t.format.block_copy_size(None).unwrap_or(0))).sum();
    per_pixel * u64::from(width) * u64::from(height)
}

/// The start line, and the line when the decision changes. `size`: the view's main texture.
pub(crate) fn line(decision: Decision, size: Option<UVec2>) -> String {
    match decision {
        Decision::On => {
            let formats: Vec<String> = NVF_SURFACE_BUFFER_TARGETS.iter().map(|t| format!("{:?}", t.format)).collect();
            let size = match size {
                Some(s) => format!("{:.1} MB at {}x{}", bytes_at(s.x, s.y) as f64 / 1e6, s.x, s.y),
                None => "the size not known yet".to_string(),
            };
            format!("surface buffer: on (single-sample; targets {}; {size}; readers: none yet, developer aid {AID})", formats.join(", "))
        }
        Decision::Off(Why::NoReader) => "surface buffer: off: no reader".to_string(),
        Decision::Off(Why::Multisampled(n)) => format!("surface buffer: off: {n}x multisampling"),
        Decision::Off(Why::NotHdr) => "surface buffer: off: the view is not HDR".to_string(),
        Decision::Off(Why::NotPerspective) => "surface buffer: off: the view is not perspective".to_string(),
    }
}

pub(crate) struct SurfaceBufferPlugin;

impl Plugin for SurfaceBufferPlugin {
    fn build(&self, app: &mut App) {
        let on = match asked(crate::dev_aids::var(AID).as_deref()) {
            Ok(on) => on,
            Err(warning) => {
                warn!("{warning}");
                false
            }
        };
        if !on {
            // Off: the line and nothing else.
            app.add_systems(Startup, || info!("{}", line(Decision::Off(Why::NoReader), None)));
            return;
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .add_systems(ExtractSchedule, extract)
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources));
    }
}

/// Give the world camera's view the buffer, or take it away, by [`decide`]; inserted here at
/// extraction, so bevy_pbr sets the key bit the same frame. Says the decision when it changes.
#[allow(clippy::type_complexity)]
fn extract(
    mut commands: Commands,
    cameras: Extract<Query<(RenderEntity, &Camera, &Msaa, Has<Hdr>, &Projection), With<FlyCam>>>,
    with_buffer: Query<Entity, With<NvfSurfaceBuffer>>,
    mut said: Local<Option<Decision>>,
) {
    let mut wanted = Vec::new();
    for (entity, camera, msaa, hdr, projection) in &cameras {
        let decision = decide(true, msaa.samples(), hdr, matches!(projection, Projection::Perspective(_)));
        if *said != Some(decision) {
            info!("{}", line(decision, camera.physical_target_size()));
            *said = Some(decision);
        }
        if decision == Decision::On {
            wanted.push(entity);
            if !with_buffer.contains(entity) {
                commands.entity(entity).try_insert(NvfSurfaceBuffer::default());
            }
        }
    }
    for entity in &with_buffer {
        if !wanted.contains(&entity) {
            commands.entity(entity).try_remove::<NvfSurfaceBuffer>();
        }
    }
}

/// One texture a target of the buffer, single-sample, the size of the view's main texture
/// (under an upscaler the main pass draws a smaller rectangle of it, and the buffer is written
/// there alone). The texture cache keeps them from frame to frame.
fn prepare(
    mut views: Query<(&ViewTarget, &mut NvfSurfaceBuffer)>,
    mut textures: ResMut<TextureCache>,
    device: Res<RenderDevice>,
) {
    for (target, mut buffer) in &mut views {
        // A multisampled view never gets the buffer (extract); its pass would say why.
        if target.sampled_main_texture().is_some() {
            buffer.textures.clear();
            continue;
        }
        let size = target.main_texture().size();
        buffer.textures = NVF_SURFACE_BUFFER_TARGETS
            .iter()
            .map(|t| {
                textures.get(
                    &device,
                    TextureDescriptor {
                        label: Some(t.label),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: TextureDimension::D2,
                        format: t.format,
                        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                )
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::material::RenderPhaseType;
    use bevy::pbr::{
        check_views_need_specialization, nvf_drawn_in_main_opaque_pass, nvf_main_pass_phase, nvf_surface_buffer_fragment,
        nvf_surface_buffer_writes_off, MeshPipelineKey, ViewKeyCache, NVF_SURFACE_BUFFER_DEF,
    };
    use bevy::render::camera::DirtySpecializations;
    use bevy::render::render_resource::{ColorTargetState, ColorWrites, FragmentState, RenderPipelineDescriptor, TextureFormat};
    use bevy::render::sync_world::MainEntity;
    use bevy::render::view::{ExtractedView, RetainedViewEntity};
    use bevy::shader::ShaderDefVal;

    #[test]
    fn the_aid_asks_with_1_alone() {
        assert_eq!(asked(None), Ok(false));
        assert_eq!(asked(Some("")), Ok(false));
        assert_eq!(asked(Some("0")), Ok(false));
        assert_eq!(asked(Some("1")), Ok(true));
        assert_eq!(asked(Some(" 1 ")), Ok(true));
        assert!(asked(Some("on")).is_err());
    }

    #[test]
    fn decides_per_view() {
        assert_eq!(decide(false, 1, true, true), Decision::Off(Why::NoReader), "nothing asked: off whatever the view");
        assert_eq!(decide(true, 1, true, true), Decision::On);
        assert_eq!(decide(true, 4, true, true), Decision::Off(Why::Multisampled(4)));
        assert_eq!(decide(true, 8, false, false), Decision::Off(Why::Multisampled(8)), "multisampling is said first");
        assert_eq!(decide(true, 1, false, true), Decision::Off(Why::NotHdr));
        assert_eq!(decide(true, 1, true, false), Decision::Off(Why::NotPerspective));
    }

    #[test]
    fn the_lines() {
        assert_eq!(line(Decision::Off(Why::NoReader), None), "surface buffer: off: no reader");
        assert_eq!(line(Decision::Off(Why::Multisampled(4)), None), "surface buffer: off: 4x multisampling");
        let on = line(Decision::On, Some(UVec2::new(1920, 1080)));
        assert!(on.starts_with("surface buffer: on (single-sample; targets Rgb10a2Unorm; 8.3 MB at 1920x1080;"), "{on}");
    }

    #[test]
    fn bytes_per_resolution() {
        // One 4-byte target today (Rgb10a2Unorm).
        assert_eq!(NVF_SURFACE_BUFFER_TARGETS.len(), 1);
        assert_eq!(bytes_at(1920, 1080), 4 * 1920 * 1080);
        assert_eq!(bytes_at(1280, 800), 4 * 1280 * 800);
        assert_eq!(bytes_at(3840, 2160), 33_177_600);
    }

    /// The list of targets and `FragmentOutput`'s members under the def agree: one
    /// `nvf_surface_<n>` member a target, at locations 1, 2, ... in the list's order.
    #[test]
    fn the_targets_match_forward_io() {
        let source = include_str!("../../vendor/bevy_pbr/src/render/forward_io.wesl").replace("\r\n", "\n");
        let start = source.find("struct FragmentOutput {").expect("FragmentOutput");
        let body = &source[start..start + source[start..].find("\n}").expect("its end")];
        let lines: Vec<&str> = body.lines().map(str::trim).filter(|l| !l.starts_with("//")).collect();
        let members: Vec<&str> = lines.iter().copied().filter(|l| l.contains("nvf_surface_")).collect();
        assert_eq!(members.len(), NVF_SURFACE_BUFFER_TARGETS.len(), "{members:?}");
        for (n, member) in members.iter().enumerate() {
            assert_eq!(*member, format!("@location({}) nvf_surface_{n}: vec4<f32>,", n + 1));
            let at = lines.iter().position(|l| l == member).unwrap();
            assert_eq!(lines[at - 1], format!("@if({NVF_SURFACE_BUFFER_DEF})"), "the member is under the def");
        }
        for (n, target) in NVF_SURFACE_BUFFER_TARGETS.iter().enumerate() {
            assert_eq!(target.label, format!("nvf_surface_{n}"));
        }
    }

    fn fragment(key: MeshPipelineKey) -> (Vec<ShaderDefVal>, Vec<Option<ColorTargetState>>) {
        let mut defs = vec![ShaderDefVal::from("VERTEX_UVS")];
        let mut targets = vec![Some(ColorTargetState { format: TextureFormat::Rgba16Float, blend: None, write_mask: ColorWrites::ALL })];
        nvf_surface_buffer_fragment(key, &mut defs, &mut targets);
        (defs, targets)
    }

    /// Off: no def, no target, the pipeline Bevy made. On: the def and one target a list entry.
    #[test]
    fn the_bit_adds_the_targets_and_the_def_and_nothing_without_it() {
        let (defs, targets) = fragment(MeshPipelineKey::empty() | MeshPipelineKey::NVF_RT_EFFECTS | MeshPipelineKey::DEPTH_PREPASS);
        assert_eq!(defs, vec![ShaderDefVal::from("VERTEX_UVS")]);
        assert_eq!(targets.len(), 1);

        let (defs, targets) = fragment(MeshPipelineKey::NVF_SURFACE_BUFFER);
        assert_eq!(defs, vec![ShaderDefVal::from("VERTEX_UVS"), ShaderDefVal::from(NVF_SURFACE_BUFFER_DEF)]);
        assert_eq!(targets.len(), 1 + NVF_SURFACE_BUFFER_TARGETS.len());
        for (target, want) in targets[1..].iter().zip(NVF_SURFACE_BUFFER_TARGETS) {
            assert_eq!(target, &Some(ColorTargetState { format: want.format, blend: None, write_mask: ColorWrites::ALL }));
        }
    }

    /// The opt-out keeps the targets (a pipeline names every attachment of its pass) and writes
    /// none of them; the main target is untouched, and without the bit nothing changes.
    #[test]
    fn writes_off_keeps_the_targets_unwritten() {
        let descriptor = |key| {
            let (shader_defs, targets) = fragment(key);
            RenderPipelineDescriptor { fragment: Some(FragmentState { shader_defs, targets, ..default() }), ..default() }
        };
        let mut on = descriptor(MeshPipelineKey::NVF_SURFACE_BUFFER);
        nvf_surface_buffer_writes_off(&mut on, MeshPipelineKey::NVF_SURFACE_BUFFER);
        let targets = &on.fragment.as_ref().unwrap().targets;
        assert_eq!(targets.len(), 1 + NVF_SURFACE_BUFFER_TARGETS.len());
        assert_eq!(targets[0].as_ref().unwrap().write_mask, ColorWrites::ALL);
        assert!(targets[1..].iter().all(|t| t.as_ref().unwrap().write_mask == ColorWrites::empty()));

        let mut off = descriptor(MeshPipelineKey::empty());
        let before = off.fragment.as_ref().unwrap().targets.clone();
        nvf_surface_buffer_writes_off(&mut off, MeshPipelineKey::empty());
        assert_eq!(off.fragment.as_ref().unwrap().targets, before);
    }

    /// The phase rule the specialization and the queue share (plan of #6151, risk 3): only what
    /// the main opaque pass draws keeps the bit.
    #[test]
    fn only_opaque_phases_keep_the_bit() {
        use RenderPhaseType::*;
        let drawn = |alpha, phase, transmission| nvf_drawn_in_main_opaque_pass(nvf_main_pass_phase(alpha, phase, transmission));
        for transmission in [false, true] {
            assert!(drawn(AlphaMode::Opaque, Opaque, transmission));
            assert!(drawn(AlphaMode::AlphaToCoverage, Opaque, transmission));
            assert!(drawn(AlphaMode::Mask(0.5), AlphaMask, transmission));
            for alpha in [AlphaMode::Blend, AlphaMode::Premultiplied, AlphaMode::Add, AlphaMode::Multiply] {
                assert!(!drawn(alpha, Transparent, transmission), "{alpha:?}");
            }
        }
        // A material that reads the transmission texture or renders before transmission (water,
        // refracting shapes, marks under them) is transmissive on a view with
        // `ScreenSpaceTransmission` (every Camera3d, nvf-assets nif_material.rs) ...
        assert!(!drawn(AlphaMode::Opaque, Transmissive, true));
        assert!(!drawn(AlphaMode::Blend, Transmissive, true));
        // ... and drawn by its alpha mode on a view without it.
        assert!(drawn(AlphaMode::Opaque, Transmissive, false));
        assert!(!drawn(AlphaMode::Blend, Transmissive, false));
    }

    fn extracted(view: RetainedViewEntity) -> ExtractedView {
        ExtractedView {
            retained_view_entity: view,
            clip_from_view: Mat4::IDENTITY,
            world_from_view: GlobalTransform::default(),
            clip_from_world: None,
            target_format: TextureFormat::Rgba16Float,
            viewport: UVec4::ZERO,
            color_grading: default(),
            invert_culling: false,
        }
    }

    /// bevy_pbr's view key takes the bit from the component, on a single-sample view only, and
    /// a view without the component has the key it had without this module.
    #[test]
    fn the_view_key_has_the_bit_with_the_component_and_one_sample() {
        let mut world = World::new();
        let spawn = |world: &mut World, msaa: Msaa, buffer: bool| {
            let view = RetainedViewEntity::new(MainEntity::from(world.spawn_empty().id()), None, 0);
            let mut entity = world.spawn((extracted(view), msaa));
            if buffer {
                entity.insert(NvfSurfaceBuffer::default());
            }
            view
        };
        let plain = spawn(&mut world, Msaa::Off, false);
        let with = spawn(&mut world, Msaa::Off, true);
        let multisampled = spawn(&mut world, Msaa::Sample4, true);
        let plain_multisampled = spawn(&mut world, Msaa::Sample4, false);
        world.init_resource::<ViewKeyCache>();
        world.init_resource::<DirtySpecializations>();
        world.run_system_cached(check_views_need_specialization).unwrap();
        let key = |view| world.resource::<ViewKeyCache>()[&view];
        assert!(!key(plain).contains(MeshPipelineKey::NVF_SURFACE_BUFFER));
        assert_eq!(key(with), key(plain) | MeshPipelineKey::NVF_SURFACE_BUFFER);
        assert_eq!(key(multisampled), key(plain_multisampled), "a multisampled view never takes it");
    }
}
