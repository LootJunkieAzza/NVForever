//! Aperture mask (seamless locations, #8713, docs/design/seamless-locations.md):
//! with a seam staged, the far world is drawn through the near world's gate
//! opening only. Each frame this fills the binding-57 uniform (`aperture.wesl`)
//! from the staged seam's near opening and the main camera: the plane, axes and
//! the near/far place slots, the near slot being the world whose side of the
//! plane the camera is on (a lagging third-person camera stays right, lagging
//! behind the player never flips the mask early). Inactive (`params.x = 0`)
//! unless a seam is staged (`PlaceSlots::seam`).
//!
//! Main camera only: marked here, extracted to bevy_pbr's
//! `NvfApertureBindings` on its render view during extraction, as the sun
//! visibility's bindings are, and only while the Seamless locations row is in
//! effect ([`ApertureOn`]). The main pass and the view's prepass both discard: the
//! prepass's depth must leave the opening open, or the near place's depth hides the
//! far place through it (grey under the depth-equal main pass). Depth-only shadow
//! passes have no fragment stage to discard in, so far casters keep casting:
//! deliberate, it keeps the far street's shadows continuous across the swap
//! (aperture.wesl notes).

use crate::fly::FlyCam;
use crate::place_layers::{slot_number, PlaceSlots};
use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::pbr::{NvfApertureBindings, NvfApertureExempt};
use bevy::prelude::*;
use bevy::render::render_resource::{ShaderType, UniformBuffer};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::sync_world::RenderEntity;
use bevy::render::{Extract, ExtractSchedule, RenderApp};
use bevy::shader::Shader;

/// aperture.wesl, imported by the patched shaders as `nvforever::aperture`.
const SHADER: Handle<Shader> = uuid_handle!("a17e3c52-8f0e-4d55-9d77-2a61c4b78713");

/// The opening-mask uniform (`NvfAperture` of aperture.wesl, field for field),
/// in Bevy space. Written by [`fill_uniform`] on the main world, extracted to
/// the render world each frame.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct ApertureUniform {
    /// Opening plane: xyz unit normal, w = -dot(origin, normal).
    pub plane: Vec4,
    /// Opening bottom centre (xyz).
    pub origin: Vec4,
    /// Width axis (xyz unit), opening half width (w) about the bottom centre.
    pub axis_u: Vec4,
    /// Up axis (xyz unit), opening height (w).
    pub axis_v: Vec4,
    /// x: active; y: near slot; z: far slot (1=A, 2=B, 3=C).
    pub params: Vec4,
    /// The main view's world position (Bevy space).
    pub eye: Vec4,
}

/// On the main camera: its render view carries `NvfApertureBindings`.
#[derive(Component)]
pub struct ApertureView;

/// The extraction set in the render world's ExtractSchedule.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ApertureExtracted;

/// Render-world holder: the uniform buffer and what was last written to it.
#[derive(Resource, Default)]
struct ApertureGpu {
    buffer: Option<(UniformBuffer<ApertureUniform>, ApertureUniform)>,
}

/// Whether the views carry the opening mask at all (#8713): while the Seamless locations
/// row is in effect (`Game::seams.active`: the row and Seamless doors on, no co-op).
/// Off, the views get no aperture bindings, so their pipelines are as without the
/// feature: no mask call in the main pass and the depth-only prepass kept (bevy_pbr
/// gives opaque prepass draws a fragment stage for the mask only with the bindings).
/// Pipelines change only when the row does, not when a seam is staged.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct ApertureOn(pub bool);

pub struct AperturePlugin;

impl Plugin for AperturePlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "aperture.wesl", |s, _| Shader::from_wesl(s, "embedded://nvforever/aperture.wesl"));
        app.init_resource::<ApertureUniform>().init_resource::<ApertureOn>().add_systems(PostUpdate, (mark_main_camera, fill_uniform, exempt_near_opening).chain());
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app.init_resource::<ApertureGpu>().add_systems(ExtractSchedule, extract_aperture.in_set(ApertureExtracted));
    }
}

/// Mark the main camera (the `FlyCam` view) for the aperture bindings.
fn mark_main_camera(mut commands: Commands, cams: Query<(Entity, Has<ApertureView>), With<FlyCam>>) {
    for (e, marked) in &cams {
        if !marked {
            commands.entity(e).try_insert(ApertureView);
        }
    }
}

/// Fill the uniform from the staged seam (if any) and the main camera, and whether the
/// row is in effect ([`ApertureOn`]).
fn fill_uniform(
    slots: Res<PlaceSlots>,
    frames: Option<Res<nvf_play::seamless::seam::SeamFrames>>,
    location: Option<Res<nvf_play::Location>>,
    script: Option<Res<nvf_play::script::ScriptState>>,
    cams: Query<&GlobalTransform, With<ApertureView>>,
    (mut uniform, mut on): (ResMut<ApertureUniform>, ResMut<ApertureOn>),
) {
    let row = script.as_deref().and_then(|s| s.rt.as_ref()).is_some_and(|rt| rt.game.seams.active);
    if on.0 != row {
        on.0 = row;
    }
    let Ok(cam) = cams.single() else { return };
    let eye = cam.translation();
    uniform.eye = Vec4::new(eye.x, eye.y, eye.z, 0.0);
    let staged = slots.staged;
    let active = slots.seam && staged.is_some();
    uniform.params.x = if active { 1.0 } else { 0.0 };
    if !active {
        return;
    }
    let (Some(frames), Some(location)) = (frames.as_deref(), location.as_deref()) else { return };
    let Some(seam) = frames.table.iter().find(|s| s.world.0 == location.world || s.partner_world.0 == location.world) else { return };
    let door = if seam.world.0 == location.world { seam.door } else { seam.partner };
    let Some(frame) = frames.frames.get(&door.0) else { return };
    // The near slot is the world whose side of the plane the camera is on.
    let eye_game = crate::world::bevy_to_game(eye);
    let s = (eye_game.x - frame.origin[0]) * frame.n[0] + (eye_game.y - frame.origin[1]) * frame.n[1];
    let near = if s >= 0.0 { slots.current } else { staged.unwrap() };
    let far = if near == slots.current { staged.unwrap() } else { slots.current };
    uniform.params.y = slot_number(near) as f32;
    uniform.params.z = slot_number(far) as f32;
    let r = crate::world::game_to_bevy();
    let origin = r.transform_vector(Vec3::from_array(frame.origin));
    let n = r.transform_vector(Vec3::new(frame.n[0], frame.n[1], 0.0));
    let u = frame.u();
    let axis_u = r.transform_vector(Vec3::new(u[0], u[1], 0.0));
    let up = r.transform_vector(Vec3::Z);
    uniform.plane = Vec4::new(n.x, n.y, n.z, -origin.dot(n));
    uniform.origin = Vec4::new(origin.x, origin.y, origin.z, 0.0);
    uniform.axis_u = Vec4::new(axis_u.x, axis_u.y, axis_u.z, frame.half_width);
    uniform.axis_v = Vec4::new(up.x, up.y, up.z, frame.height);
}

/// Bodies halfway through the opening are never cut (#8713): actor parts (every
/// `ActorRig` entity, the player's included) whose feet stand within 96 units of
/// the near opening's plane, inside its width, carry `NvfApertureExempt`;
/// removed again once clear (or when no seam is staged).
#[allow(clippy::type_complexity)] // a Bevy system: its parameters
fn exempt_near_opening(
    mut commands: Commands,
    slots: Res<PlaceSlots>,
    frames: Option<Res<nvf_play::seamless::seam::SeamFrames>>,
    location: Option<Res<nvf_play::Location>>,
    mut parts: Query<(Entity, &GlobalTransform, Has<NvfApertureExempt>), With<crate::limbs::ActorRig>>,
) {
    let frame = if slots.seam {
        let (Some(frames), Some(location)) = (frames.as_deref(), location.as_deref()) else { return };
        frames.table.iter().find_map(|s| {
            let door = if s.world.0 == location.world {
                Some(s.door)
            } else if s.partner_world.0 == location.world {
                Some(s.partner)
            } else {
                None
            }?;
            frames.frames.get(&door.0).copied()
        })
    } else {
        None
    };
    for (e, gt, exempt) in &mut parts {
        let near = frame.is_some_and(|f| {
            let local = f.local(crate::world::bevy_to_game(gt.translation()).to_array());
            local[1].abs() <= 96.0 && local[0].abs() <= f.half_width && local[2] >= -16.0 && local[2] <= f.height + 16.0
        });
        if near && !exempt {
            commands.entity(e).try_insert(NvfApertureExempt);
        } else if !near && exempt {
            commands.entity(e).try_remove::<NvfApertureExempt>();
        }
    }
}

/// Extract the uniform and bind it on the marked views (render world), while
/// [`ApertureOn`]; otherwise take the bindings off.
fn extract_aperture(
    mut commands: Commands,
    (frame, on): (Extract<Res<ApertureUniform>>, Extract<Res<ApertureOn>>),
    views: Extract<Query<RenderEntity, With<ApertureView>>>,
    bound: Query<Entity, With<NvfApertureBindings>>,
    mut gpu: ResMut<ApertureGpu>,
    (device, queue): (Res<RenderDevice>, Res<RenderQueue>),
) {
    for e in &bound {
        if !on.0 || !views.iter().any(|v| v == e) {
            commands.entity(e).try_remove::<NvfApertureBindings>();
        }
    }
    if !on.0 || views.is_empty() {
        return;
    }
    let data = **frame;
    let parts = gpu.buffer.get_or_insert_with(|| {
        let mut buffer = UniformBuffer::from(data);
        buffer.set_label(Some("nvf_aperture"));
        buffer.write_buffer(&device, &queue);
        (buffer, data)
    });
    if parts.1 != data {
        parts.0.set(data);
        parts.0.write_buffer(&device, &queue);
        parts.1 = data;
    }
    let Some(buffer) = parts.0.buffer() else { return };
    for e in &views {
        if !bound.contains(e) {
            commands.entity(e).try_insert(NvfApertureBindings { uniform: buffer.clone() });
        }
    }
}
