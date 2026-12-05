//! Seamless doors' backdrop (#5771, docs/design/seamless-doors.md, placed-interior plan rule
//! 6): with the placed view the staged place is drawn by the main camera behind door A, and a
//! staged interior's void (the doorway pixels its meshes leave empty) must show its fog colour,
//! as the interior's own view clears to it, not the current place's clear colour. Everything
//! here is NVForever's own design [design, #5771]: the original shows a loading screen at every
//! load door.
//!
//! - **The backdrop** ([`PlaceBackdrop`]) is a quad under the main camera whose vertex stage
//!   puts it over the whole view at the far end (reverse z: depth 0, behind everything drawn),
//!   with a small unlit material ([`BackdropMaterial`], place_backdrop.wesl): no prepass, no
//!   shadows, never frustum culled. It is on the staged slot's place layer, so the placed view's
//!   mask draws it only where the staged place shows (through the doorway from the current
//!   place; around it once the eye is in the staged room), and only while the view holds the
//!   staged slot (warming or shown, places.rs).
//! - **Its colour** is the staged interior's fog colour (`sky::interior_light`'s clear colour,
//!   from [`StagedCellLighting`]); a staged interior without lighting of its own is lit as
//!   outdoors (sky.rs `staged_sun`), so it takes the outdoor clear colour. Written only when it
//!   changes.
//! - **When.** From when a staged interior's Walk pair is ready (`places::warms`: warming, then
//!   shown) to its release, a crossing that stages an exterior, or the row turned off; none for
//!   a staged exterior (its sky stands behind the doorway, exterior_view.rs).
//!
//! Logs: `seamless: backdrop for door 0x… (slot …)` when it comes, `seamless: backdrop off`
//! when it goes.

use crate::fly::FlyCam;
use crate::place_layers::{PlaceSlots, Slot};
use crate::sky::{SkyState, StagedCellLighting};
use bevy::asset::embedded_asset;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;
use nvf_play::seamless::{SeamlessSettings, Staged, StagedPlace};

const SHADER: &str = "embedded://nvforever/place_backdrop.wesl";

/// The backdrop quad, a child of the main camera.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct PlaceBackdrop;

/// The backdrop's colour (linear rgb; w 1).
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct BackdropParams {
    pub colour: Vec4,
}

/// The backdrop's material: unlit, opaque, at the view's far end whatever the mesh (its vertex
/// stage), drawn on both sides, writing no depth (it is behind everything), no prepass, no
/// shadows.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct BackdropMaterial {
    #[uniform(0)]
    pub params: BackdropParams,
}

impl Material for BackdropMaterial {
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(_: &MaterialPipeline, descriptor: &mut RenderPipelineDescriptor, _: &MeshVertexBufferLayoutRef, _: MaterialPipelineKey<Self>) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// The slot a backdrop is wanted on: the row on and a staged interior's ready Walk pair
/// (`places::warms`) drawn in a slot; none for a staged exterior.
fn wanted(staged: Option<&StagedPlace>, row_on: bool, staged_slot: Option<Slot>) -> Option<Slot> {
    staged.filter(|s| row_on && s.link.dest.interior.is_some() && crate::places::warms(s)).and(staged_slot)
}

/// The colour behind the staged interior: its fog colour (`interior_light`'s clear colour), or
/// without lighting of its own the outdoor clear colour it is lit with.
fn colour(lighting: Option<&fnv_world::lighting::CellLighting>, sky: &SkyState) -> Vec4 {
    let unit = crate::sky::light_unit();
    let clear = match lighting {
        Some(l) => crate::sky::interior_light(l, unit, false).clear,
        None => crate::sky::exterior_light(sky, unit, 1.0, 1.0).clear,
    };
    clear.to_linear().to_vec4().with_w(1.0)
}

/// The staged place, the row, the slots, the staged interior's lighting and the sky.
type KeepRes<'w> = (Option<Res<'w, Staged>>, Option<Res<'w, SeamlessSettings>>, Option<Res<'w, PlaceSlots>>, Option<Res<'w, StagedCellLighting>>, Res<'w, SkyState>);

/// Bring the backdrop up under the main camera while a staged interior warms or shows, keep it
/// on the staged slot's place layer and in the staged interior's fog colour, and take it down
/// when it is no longer wanted (module notes).
fn keep(
    mut commands: Commands,
    (staged, settings, slots, lighting, sky): KeepRes,
    main: Query<Entity, With<FlyCam>>,
    mut backdrops: Query<(Entity, &MeshMaterial3d<BackdropMaterial>, &mut RenderLayers), With<PlaceBackdrop>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<BackdropMaterial>>,
) {
    let place = staged.as_deref().and_then(|s| s.0.as_ref());
    let Some(slot) = wanted(place, settings.is_some_and(|r| r.on), slots.and_then(|s| s.staged)) else {
        let mut gone = false;
        for (e, ..) in &backdrops {
            commands.entity(e).try_despawn();
            gone = true;
        }
        if gone {
            info!("seamless: backdrop off");
        }
        return;
    };
    let want = colour(lighting.as_deref().and_then(|l| l.0.as_ref()), &sky);
    let layer = RenderLayers::layer(slot.place());
    let mut have = false;
    for (_, m, mut layers) in &mut backdrops {
        have = true;
        layers.set_if_neq(layer.clone());
        if materials.get(&m.0).is_some_and(|mat| mat.params.colour != want) {
            if let Some(mut mat) = materials.get_mut(&m.0) {
                mat.params.colour = want;
            }
        }
    }
    let Ok(cam) = main.single() else { return };
    if have {
        return;
    }
    commands.spawn((
        Name::new("Place backdrop"),
        PlaceBackdrop,
        Mesh3d(meshes.add(Rectangle::new(2.0, 2.0))),
        MeshMaterial3d(materials.add(BackdropMaterial { params: BackdropParams { colour: want } })),
        Transform::default(),
        layer,
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
        ChildOf(cam),
    ));
    if let Some(s) = place {
        info!("seamless: backdrop for door 0x{:08X} (slot {slot:?})", s.link.door);
    }
}

/// The backdrop (`--play` only: the staged place is nvf-play's).
pub struct PlaceBackdropPlugin;

impl Plugin for PlaceBackdropPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "place_backdrop.wesl");
        app.add_plugins(MaterialPlugin::<BackdropMaterial>::default())
            // The staged interior's lighting as staged_sun read it this frame.
            .add_systems(Update, keep.after(crate::sky::staged_sun));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_sim::refs::LinkKind;
    use fnv_world::doorway::{DoorFrame, PairClass, PairTransform};
    use fnv_world::lighting::CellLighting;
    use nvf_play::seamless::{DoorLink, PairSwing, Phase};
    use nvf_play::Location;

    const ROOM: Location = Location { world: 0xA, interior: Some(0x11) };
    const OUTSIDE: Location = Location { world: 0xA, interior: None };

    fn place(dest: Location, phase: Phase) -> StagedPlace {
        let frame = DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 45.0, height: 140.0 };
        let link = DoorLink { door: 0x10, partner: 0x20, kind: LinkKind::InteriorInterior, class: PairClass::Walk, near: frame, far: frame, map: PairTransform::between(&frame, &frame), dest, cell: 0x11, arrival: ([0.0, -60.0, 0.0], 0.0) };
        StagedPlace { link, phase, since: 0.0, away_since: None, swing: PairSwing::default() }
    }

    fn clear_of(l: &CellLighting) -> Vec4 {
        crate::sky::interior_light(l, crate::sky::light_unit(), false).clear.to_linear().to_vec4().with_w(1.0)
    }

    /// #5771: a backdrop only for a staged interior's ready Walk pair with the row on, on the
    /// staged slot; none for a staged exterior, while loading, for an Instant pair or undrawn.
    #[test]
    fn backdrop_is_wanted_only_for_a_staged_interior_that_warms_or_shows() {
        assert_eq!(wanted(Some(&place(ROOM, Phase::Ready)), true, Some(Slot::C)), Some(Slot::C), "warming");
        assert_eq!(wanted(Some(&place(ROOM, Phase::Open)), true, Some(Slot::B)), Some(Slot::B), "shown");
        assert_eq!(wanted(Some(&place(OUTSIDE, Phase::Open)), true, Some(Slot::A)), None, "a staged exterior: its sky");
        assert_eq!(wanted(Some(&place(ROOM, Phase::Loading)), true, Some(Slot::C)), None, "loading");
        assert_eq!(wanted(Some(&place(ROOM, Phase::Open)), false, Some(Slot::C)), None, "the row off");
        assert_eq!(wanted(Some(&place(ROOM, Phase::Open)), true, None), None, "not drawn");
        let open = place(ROOM, Phase::Open);
        let instant = StagedPlace { link: DoorLink { class: PairClass::Instant, ..open.link }, ..open };
        assert_eq!(wanted(Some(&instant), true, Some(Slot::C)), None, "an Instant pair");
        assert_eq!(wanted(None, true, Some(Slot::C)), None, "nothing staged");
    }

    /// #5771: the backdrop comes under the main camera on the staged slot's place layer in the
    /// staged interior's fog colour, follows the slot and the colour, and goes when an exterior
    /// is staged instead.
    #[test]
    fn backdrop_follows_the_staged_interior_and_goes_with_it() {
        let lighting = CellLighting { fog_color: [40, 80, 120], ..Default::default() };
        let mut app = App::new();
        app.insert_resource(Assets::<Mesh>::default())
            .insert_resource(Assets::<BackdropMaterial>::default())
            .insert_resource(crate::sky::authored_session_sky())
            .insert_resource(SeamlessSettings { on: true })
            .insert_resource(Staged(Some(place(ROOM, Phase::Ready))))
            .insert_resource(PlaceSlots { current: Slot::A, staged: Some(Slot::C) })
            .insert_resource(StagedCellLighting(Some(lighting)))
            .add_systems(Update, keep);
        let cam = app.world_mut().spawn((Transform::default(), FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 })).id();
        app.update();
        app.update();
        let mut q = app.world_mut().query_filtered::<(&ChildOf, &RenderLayers, &MeshMaterial3d<BackdropMaterial>), With<PlaceBackdrop>>();
        let (parent, layers, m) = q.single(app.world()).expect("one backdrop");
        assert_eq!(parent.parent(), cam);
        assert_eq!(*layers, RenderLayers::layer(Slot::C.place()));
        let m = m.0.clone();
        let shown = |app: &App| app.world().resource::<Assets<BackdropMaterial>>().get(&m).unwrap().params.colour;
        assert_eq!(shown(&app), clear_of(&lighting));
        // A crossing stages the pair the other way round in another slot, with another light.
        let other = CellLighting { fog_color: [200, 10, 10], ..Default::default() };
        app.world_mut().resource_mut::<PlaceSlots>().staged = Some(Slot::B);
        app.world_mut().resource_mut::<StagedCellLighting>().0 = Some(other);
        app.update();
        let (_, layers, _) = q.single(app.world()).expect("still one backdrop");
        assert_eq!(*layers, RenderLayers::layer(Slot::B.place()));
        assert_eq!(shown(&app), clear_of(&other));
        app.world_mut().resource_mut::<Staged>().0 = Some(place(OUTSIDE, Phase::Open));
        app.update();
        assert_eq!(q.iter(app.world()).count(), 0, "none for a staged exterior");
    }
}
