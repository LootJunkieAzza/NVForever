use crate::{
    extract_resource::ExtractResource,
    render_resource::{ShaderType, UniformBuffer},
    renderer::{RenderDevice, RenderQueue},
    Extract, ExtractSchedule, GpuResourceAppExt, Render, RenderApp, RenderSystems,
};
use bevy_app::{App, Plugin};
use bevy_diagnostic::FrameCount;
use bevy_ecs::prelude::*;
use bevy_math::Vec4;
use bevy_reflect::prelude::*;
use bevy_shader::load_shader_library;
use bevy_time::Time;

pub struct GlobalsPlugin;

impl Plugin for GlobalsPlugin {
    fn build(&self, app: &mut App) {
        load_shader_library!(app, "globals.wesl");
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .init_gpu_resource::<GlobalsBuffer>()
                .init_resource::<Time>()
                .init_resource::<NvfWind>()
                .init_resource::<NvfGear>()
                .init_resource::<NvfActorWet>()
                .add_systems(ExtractSchedule, (extract_frame_count, extract_time, extract_nvf_wind, extract_nvf_gear, extract_nvf_actor_wet))
                .add_systems(
                    Render,
                    prepare_globals_buffer.in_set(RenderSystems::PrepareResources),
                );
        }
    }
}

fn extract_frame_count(mut commands: Commands, frame_count: Extract<Res<FrameCount>>) {
    commands.insert_resource(**frame_count);
}

fn extract_time(mut commands: Commands, time: Extract<Res<Time>>) {
    commands.insert_resource(**time);
}

fn extract_nvf_wind(mut commands: Commands, wind: Extract<Option<Res<NvfWind>>>) {
    if let Some(wind) = wind.as_deref() {
        commands.insert_resource(*wind);
    }
}

fn extract_nvf_gear(mut commands: Commands, gear: Extract<Option<Res<NvfGear>>>) {
    if let Some(gear) = gear.as_deref() {
        commands.insert_resource(*gear);
    }
}

/// NVForever: the actors' table copied only in a frame it changed (nvforever actor_wet.rs writes
/// it with `set_if_neq`, so with Advanced weather off it stays at zero and unchanged): no copy and
/// no command while it holds. The render world keeps its own copy between frames.
fn extract_nvf_actor_wet(mut target: ResMut<NvfActorWet>, actors: Extract<Option<Res<NvfActorWet>>>) {
    if let Some(actors) = actors.as_ref() {
        if actors.is_changed() {
            *target = **actors;
        }
    }
}

/// NVForever: the vectors of [`NvfActorWet::slots`], two actor slots each (nvforever
/// actor_wet.rs `SLOTS` is twice this; globals.wesl `nvf_actor` has as many).
pub const NVF_ACTOR_PAIRS: usize = 16;

/// NVForever: how wet each tracked actor is (nvforever actor_wet.rs), read by the main pass of
/// NIF shapes whose mesh tag names an actor slot. Written with the frame's globals, so no
/// material changes as an actor wets and dries, and two actors sharing a material stay apart.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct NvfActorWet {
    /// Slot k's film and drops (0-1 each): vector k / 2, xy for an even k, zw for an odd one.
    pub slots: [Vec4; NVF_ACTOR_PAIRS],
    /// x: the largest film or drops of any slot (0: every actor dry, the shaders' first test),
    /// plus 2 while nvforever's Droplets on characters row is on (actor_wet.rs `carry`); y, z, w:
    /// the props' film, drops and drops' clock (nvforever prop_wet.rs `publish`; w the actors'
    /// own clock while the props are off).
    pub info: Vec4,
}

/// NVForever: how wet the first-person gear is (nvforever gear_wet.rs), read by the first-person
/// shapes' main pass alone. Written with the frame's globals, so no material changes as the gear
/// wets and dries.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct NvfGear {
    /// x, y: the weapon in hand's film and drops; z, w: the Pip-Boy's (0-1 each).
    pub wet: Vec4,
    /// x: the drops' clock, y: the streaks' clock (each wrapped where its pattern repeats);
    /// z: the arms' film; w unused.
    pub clock: Vec4,
}

/// NVForever: the wind every plant, tree and raindrop is drawn with this frame and was drawn
/// with the frame before (nvforever wind_field.rs). It is written with the frame's globals, so no
/// material changes when the wind does.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct NvfWind {
    /// xyz the direction the wind blows to (world, horizontal, unit); w its strength 0-1.
    pub wind: Vec4,
    pub previous_wind: Vec4,
    /// xy how far the gusts have been carried (world x, z); zw the frame before.
    pub drift: Vec4,
    /// x: 1 with Advanced weather on, else 0; y: how much of a thunderstorm it is, 0-1; z: x the
    /// frame before; w: 1 once written.
    pub weather: Vec4,
}

/// Contains global values useful when writing shaders.
/// Currently only contains values related to time.
#[derive(Default, Clone, Resource, ExtractResource, Reflect, ShaderType)]
#[reflect(Resource, Default, Clone)]
#[extract_app(RenderApp)]
pub struct GlobalsUniform {
    /// The time since startup in seconds.
    /// Wraps to 0 after 1 hour.
    time: f32,
    /// The delta time since the previous frame in seconds
    delta_time: f32,
    /// Frame count since the start of the app.
    /// It wraps to zero when it reaches `u32::MAX`.
    frame_count: u32,
    /// NVForever: [`NvfWind`]'s fields, on the next 16 bytes.
    nvf_wind: Vec4,
    nvf_previous_wind: Vec4,
    nvf_drift: Vec4,
    nvf_weather: Vec4,
    /// NVForever: [`NvfGear`]'s fields.
    nvf_gear: Vec4,
    nvf_gear_clock: Vec4,
    /// NVForever: [`NvfActorWet`]'s fields.
    nvf_actor_info: Vec4,
    nvf_actor: [Vec4; NVF_ACTOR_PAIRS],
    /// WebGL2 structs must be 16 byte aligned.
    #[cfg(all(feature = "webgl", target_arch = "wasm32", not(feature = "webgpu")))]
    _webgl2_padding: f32,
}

/// The buffer containing the [`GlobalsUniform`]
#[derive(Resource, Default)]
pub struct GlobalsBuffer {
    pub buffer: UniformBuffer<GlobalsUniform>,
}

fn prepare_globals_buffer(
    render_device: Res<RenderDevice>,
    render_queue: Res<RenderQueue>,
    mut globals_buffer: ResMut<GlobalsBuffer>,
    time: Res<Time>,
    frame_count: Res<FrameCount>,
    wind: Res<NvfWind>,
    gear: Res<NvfGear>,
    actors: Res<NvfActorWet>,
) {
    let buffer = globals_buffer.buffer.get_mut();
    buffer.time = time.elapsed_secs_wrapped();
    buffer.delta_time = time.delta_secs();
    buffer.frame_count = frame_count.0;
    buffer.nvf_wind = wind.wind;
    buffer.nvf_previous_wind = wind.previous_wind;
    buffer.nvf_drift = wind.drift;
    buffer.nvf_weather = wind.weather;
    buffer.nvf_gear = gear.wet;
    buffer.nvf_gear_clock = gear.clock;
    // NVForever: the actors' 272 bytes are copied into the kept uniform only when the table
    // changed. They still ride the one globals write below, which upstream makes every frame for
    // the time anyway: no extra write, binding or buffer, only those bytes in it.
    if actors.is_changed() {
        buffer.nvf_actor_info = actors.info;
        buffer.nvf_actor = actors.slots;
    }

    globals_buffer
        .buffer
        .write_buffer(&render_device, &render_queue);
}
