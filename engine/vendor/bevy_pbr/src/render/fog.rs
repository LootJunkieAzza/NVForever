use bevy_app::{App, Plugin};
use bevy_color::{ColorToComponents, LinearRgba};
use bevy_ecs::prelude::*;
use bevy_math::{Vec3, Vec4};
use bevy_render::{
    extract_component::ExtractComponentPlugin,
    render_resource::{DynamicUniformBuffer, ShaderType},
    renderer::{RenderDevice, RenderQueue},
    view::ExtractedView,
    GpuResourceAppExt, Render, RenderApp, RenderSystems,
};
use bevy_shader::load_shader_library;

use crate::{DistanceFog, FogFalloff, NvfStagedLight};

/// The GPU-side representation of one fog configuration (NVForever places: the fields of
/// `mesh_view_types.wesl` `Fog` before `staged`, its `FogCore`).
#[derive(Copy, Clone, ShaderType, Default, Debug)]
pub struct GpuFogCore {
    /// Fog color
    base_color: Vec4,
    /// The color used for the fog where the view direction aligns with directional lights
    directional_light_color: Vec4,
    /// Allocated differently depending on fog mode.
    /// See `mesh_view_types.wesl` for a detailed explanation
    be: Vec3,
    /// The exponent applied to the directional light alignment calculation
    directional_light_exponent: f32,
    /// Allocated differently depending on fog mode.
    /// See `mesh_view_types.wesl` for a detailed explanation
    bi: Vec3,
    /// Unsigned int representation of the active fog falloff mode
    mode: u32,
    /// NVForever fog parameters: `DistanceFog::nvf_params` as they are (`mesh_view_types.wesl`
    /// `Fog::nvf_params`).
    nvf_params: [Vec4; 3],
}

/// The GPU-side representation of the fog configuration that's sent as a uniform to the shader
/// (`mesh_view_types.wesl` `Fog`: the view's fog's fields, then `staged`; the same bytes).
#[derive(Copy, Clone, ShaderType, Default, Debug)]
pub struct GpuFog {
    /// The view's fog.
    current: GpuFogCore,
    /// NVForever places: the staged place's fog ([`NvfStagedLight`]; zero, its mode off,
    /// without one).
    staged: GpuFogCore,
}

// Important: These must be kept in sync with `mesh_view_types.wesl`
#[expect(unused, reason = "Kept in sync with `mesh_view_types.wesl`")]
const GPU_FOG_MODE_OFF: u32 = 0;
const GPU_FOG_MODE_LINEAR: u32 = 1;
const GPU_FOG_MODE_EXPONENTIAL: u32 = 2;
const GPU_FOG_MODE_EXPONENTIAL_SQUARED: u32 = 3;
const GPU_FOG_MODE_ATMOSPHERIC: u32 = 4;

/// Metadata for fog
#[derive(Default, Resource)]
pub struct FogMeta {
    pub gpu_fogs: DynamicUniformBuffer<GpuFog>,
}

/// The GPU form of one fog (NVForever places: shared by the view's fog and the staged
/// place's).
pub fn gpu_fog(fog: &DistanceFog) -> GpuFogCore {
    let (mode, be, bi) = match &fog.falloff {
        FogFalloff::Linear { start, end } => {
            (GPU_FOG_MODE_LINEAR, Vec3::new(*start, *end, 0.0), Vec3::ZERO)
        }
        FogFalloff::Exponential { density } => {
            (GPU_FOG_MODE_EXPONENTIAL, Vec3::new(*density, 0.0, 0.0), Vec3::ZERO)
        }
        FogFalloff::ExponentialSquared { density } => {
            (GPU_FOG_MODE_EXPONENTIAL_SQUARED, Vec3::new(*density, 0.0, 0.0), Vec3::ZERO)
        }
        FogFalloff::Atmospheric {
            extinction,
            inscattering,
        } => (GPU_FOG_MODE_ATMOSPHERIC, *extinction, *inscattering),
    };
    GpuFogCore {
        base_color: LinearRgba::from(fog.color).to_vec4(),
        directional_light_color: LinearRgba::from(fog.directional_light_color).to_vec4(),
        be,
        directional_light_exponent: fog.directional_light_exponent,
        bi,
        mode,
        // NVForever fog parameters: copied for every mode.
        nvf_params: fog.nvf_params,
    }
}

/// Prepares fog metadata and writes the fog-related uniform buffers to the GPU
pub fn prepare_fog(
    mut commands: Commands,
    render_device: Res<RenderDevice>,
    render_queue: Res<RenderQueue>,
    mut fog_meta: ResMut<FogMeta>,
    views: Query<(Entity, &DistanceFog, Option<&NvfStagedLight>), With<ExtractedView>>,
) {
    let views_iter = views.iter();
    let view_count = views_iter.len();
    let Some(mut writer) = fog_meta
        .gpu_fogs
        .get_writer(view_count, &render_device, &render_queue)
    else {
        return;
    };
    for (entity, fog, staged) in views_iter {
        let uniform = GpuFog {
            current: gpu_fog(fog),
            // NVForever places.
            staged: staged
                .and_then(|staged| staged.fog.as_ref())
                .map(gpu_fog)
                .unwrap_or_default(),
        };

        // This is later read by `SetMeshViewBindGroup<I>`
        commands.entity(entity).insert(ViewFogUniformOffset {
            offset: writer.write(&uniform),
        });
    }
}

/// Inserted on each `Entity` with an `ExtractedView` to keep track of its offset
/// in the `gpu_fogs` `DynamicUniformBuffer` within `FogMeta`
#[derive(Component)]
pub struct ViewFogUniformOffset {
    pub offset: u32,
}

/// A plugin that consolidates fog extraction, preparation and related resources/assets
pub struct FogPlugin;

impl Plugin for FogPlugin {
    fn build(&self, app: &mut App) {
        load_shader_library!(app, "fog.wesl");

        app.add_plugins(ExtractComponentPlugin::<DistanceFog>::default());

        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .init_gpu_resource::<FogMeta>()
                .add_systems(Render, prepare_fog.in_set(RenderSystems::PrepareResources));
        }
    }
}
