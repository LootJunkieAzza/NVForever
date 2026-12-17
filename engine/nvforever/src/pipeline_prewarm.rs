//! Under a start's or a travel's loading screen, and under a seamless door's black once the
//! place entered is the current one (`nvf_play::seamless::Staged::arrival_black`), every mesh
//! of the loaded cells is drawn whatever the view's frustum, so the pipelines of what is
//! behind the camera are compiled before the screen comes down instead of while the player
//! turns and walks.
//!
//! Bevy specializes a mesh's material pipelines only for the views that see it [documented:
//! bevy_pbr 0.20.1 `material.rs` `specialize_material_meshes`, over each view's visible
//! entities; the shadows' `specialize_shadows` over each light view's], and a draw whose
//! pipeline is not ready is skipped (`pipeline_gate.rs`). So on the first walk after a screen
//! the meshes coming into view asked for theirs: 45 pipelines in the first seconds at Novac
//! 22:00 (the material, prepass, blended and sun shadow variants), each drawn only once it
//! was ready [observed 2026-11-19, NVF_PLAY_TEST_PIPELINE_LOG, before this module].
//!
//! While the screen is up each mesh without `NoFrustumCulling` gets it, with [`Prewarmed`]
//! to say so, and loses both once the screen only settles before coming down (everything in,
//! its pipelines ready: `Loading::settling`), before that frame's culling, so the first
//! frame seen is culled. The camera's own settings make
//! the view's key, so the variants asked for are those its later frames use; the sun's
//! cascades see the meshes too, for the shadow variants. Meshes hidden otherwise (Visibility,
//! a visibility range: the draw distance, LOD) stay hidden, so what lies beyond them is not
//! warmed. The screen waits for these pipelines like the others (`world::loading_gate`).
//! `NVF_PIPELINE_PREWARM=0` turns it off for comparing.
//!
//! What it gave at Novac [observed 2026-11-19, the same walk, NVF_PLAY_TEST_PIPELINE_DEFS=all]:
//! about 4,800 meshes drawn unculled, 6 more pipelines asked under the screen (152 to 158)
//! and 43 instead of 45 after it. Those after it differ from the screen's in what the
//! frustum does not decide: meshes coming within their visibility range as the player walks
//! (the draw distance, the fade-in's dither, `VISIBILITY_RANGE_DITHER`), actors streamed in
//! (`SKINNED`), and those meshes' material flags (`MAY_DISCARD`, `VERTEX_COLORS`). Widening
//! the visibility ranges under the screen would reach them, but the game's own fade-in and
//! draw distance drive those ranges (fade.rs, draw_distance.rs), so it is not done here.
//!
//! An entity given `NoFrustumCulling` by other code while marked would lose it at the end;
//! none is (the game's own users add it when they spawn: particles, effects, the player's
//! body, which this leaves alone).

use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;
use bevy::camera::{Hdr, RenderTarget, visibility::RenderLayers};
use bevy::core_pipeline::{prepass::DepthPrepass, tonemapping::Tonemapping};
use bevy::render::render_resource::TextureFormat;

// Water and projected materials sample linear RGB. The map goes straight to RuntimeImages:
// moving its tone curve after transparent/additive blending changes the picture.
pub(crate) const LINEAR_FORMAT: TextureFormat = TextureFormat::Rgba16Float;
use crate::minimap_render::MAP_FORMAT;

pub(crate) fn linear_view() -> impl Bundle {
    (Hdr, Tonemapping::Linear, Msaa::Off)
}

#[derive(Component)]
pub(crate) struct WarmMirror;

#[derive(Component)]
pub(crate) struct WarmPrewarmView;

// [design] Disposable views keep published images and the mirror visibility hysteresis
// untouched. No water layer (or water feedback), shadow cascades or live camera tags.
// Keep the mirror's reversed winding and depth pass. Giving its outdoor sun and cloud
// bindings to a scope would also change the lighting of projected monitors.
fn warm_views(world: &mut World) {
    use crate::sun_visibility::SunVisibilityView;
    // Range culling still runs for NoFrustumCulling meshes. These views spawn after
    // propagation, so supply the player's global pose on their very first frame.
    let Ok((&tf, &gtf)) = world.query_filtered::<(&Transform, &GlobalTransform), With<crate::fly::FlyCam>>().single(world) else {
        return;
    };
    let mut ids = Vec::new();
    for (map, mirror, order) in [(true, false, -103), (false, true, -102), (false, false, -101)] {
        let source = if map {
            world.query_filtered::<Entity, With<crate::minimap_render::MinimapCamera>>().iter(world).next()
        } else {
            world.query_filtered::<Entity, With<crate::reflection::ReflectionCamera>>().iter(world).next()
        };
        let Some(source) = source else { continue };
        if (map || mirror) && world.get::<Camera>(source).is_some_and(|c| c.is_active) {
            continue;
        }
        let sun = mirror && world.get::<SunVisibilityView>(source).is_some();
        let environment = world.get::<bevy::light::EnvironmentMapLight>(source).filter(|_| mirror).cloned();
        let layers = world.get::<RenderLayers>(source).cloned().unwrap_or_default();
        let format = if map { MAP_FORMAT } else { LINEAR_FORMAT };
        let image = world.resource_mut::<Assets<Image>>().add(Image::new_target_texture(8, 8, format, None));
        let mut view = world.spawn((
            Camera3d::default(),
            WarmPrewarmView,
            crate::place_layers::SlotAware,
            tf,
            gtf,
            Camera { order, invert_culling: mirror, ..default() },
            RenderTarget::Image(image.into()),
            bevy::light::cascade::NoDirectionalLightCascades,
            layers,
        ));
        if map {
            view.insert((Msaa::Off, Projection::Orthographic(OrthographicProjection::default_3d())));
        } else {
            view.insert((linear_view(), crate::sky::initial_fog()));
            if mirror {
                view.insert((DepthPrepass, WarmMirror));
                if let Some(environment) = environment {
                    view.insert(environment);
                }
            }
            if sun {
                view.insert(SunVisibilityView);
            }
        }
        ids.push(view.id());
    }
    world.resource_mut::<PrewarmState>().views = ids;
}
use nvf_play::loading::Loading;
use std::collections::HashSet;

/// Maximum newly-spawned meshes drawn unculled per frame during Android loading prewarm
/// (#7981). Each slice is unculled for a single render frame only (no post-upload hold),
/// keeping main + prepass + shadow draw cost bounded below mobile GPU watchdog limits.
pub(crate) const ANDROID_PREWARM_SLICE: usize = 64;

/// Whether Android's bounded prewarm pass still has unvisited or currently-unculled meshes
/// to drain before Pip-Boy warm-up and loading-screen dismissal [#7981].
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PrewarmPending(pub(crate) bool);

/// A mesh drawn unculled under the loading screen by this module.
#[derive(Component)]
pub struct Prewarmed;

pub struct PipelinePrewarmPlugin;

impl Plugin for PipelinePrewarmPlugin {
    fn build(&self, app: &mut App) {
        if std::env::var("NVF_PIPELINE_PREWARM").is_ok_and(|v| v == "0") {
            info!("pipeline prewarm: off (NVF_PIPELINE_PREWARM=0)");
            return;
        }
        // Before this frame's culling, so the frame the screen comes down on is culled
        // already (the marks' removal is applied at the sync point Bevy puts before it).
        app.init_resource::<PrewarmState>()
            .init_resource::<PrewarmPending>()
            .add_systems(
            PostUpdate,
            screen_up
                .pipe(prewarm)
                .after(crate::sun_visibility::mark_targets)
                .after(crate::place_layers::follow)
                .after(bevy::transform::TransformSystems::Propagate)
                .before(bevy::camera::CameraUpdateSystems)
                .before(bevy::camera::visibility::VisibilitySystems::UpdateFrusta)
                .before(bevy::light::SimulationLightSystems::UpdateDirectionalLightCascades)
                .before(bevy::camera::visibility::VisibilitySystems::CheckVisibility),
        );
    }
}

#[derive(Resource, Default)]
struct PrewarmState {
    views: Vec<Entity>,
    frames: usize,
    /// Meshes marked under the screen now up.
    marked: usize,
    /// The screen now up settled once and its marks came off: none again until it is down.
    released: bool,
    /// Entities already given their 1-frame Android prewarm slice under the current screen
    /// (prevents re-marking or holding `NoFrustumCulling` across frames) [#7981].
    android_visited: HashSet<Entity>,
    /// Entities currently holding `Prewarmed` on Android (cleared on the very next frame).
    android_active: usize,
}

/// The screen as prewarming sees it: whether one that warms is up (a start's or a
/// travel's, not a cover's: a save loading in a new run, the main menu; or a seamless door's
/// black after its swap), and whether it only settles before coming down (`Loading::settling`:
/// everything is in and its pipelines are ready; the door's black: its place drawn).
fn screen_up(loading: Option<Res<Loading>>, staged: Option<Res<nvf_play::seamless::Staged>>) -> (bool, bool) {
    let (screen, settling) = loading.map_or((false, false), |l| (l.starting() || l.travelling(), l.settling()));
    let black = staged.as_deref().and_then(nvf_play::seamless::Staged::arrival_black);
    (screen || black.is_some(), settling || black == Some(true))
}

/// Marks the meshes while a warming screen is up; takes the marks off once it settles,
/// so the frame it comes down on is culled already, and for good: removing them can make
/// the screen wait a frame more (it starts settling again), and marking again then would
/// draw everything unculled once more [observed 2026-11-20: without this, the marks came
/// off and went back on one frame apart at the `GSDocMitchellHouse` start of smoke's
/// pipeline-cache scenarios, two "pipeline prewarm" lines 12 ms apart].
#[allow(clippy::too_many_arguments)]
fn prewarm(
    In((screen, settling)): In<(bool, bool)>,
    commands: Commands,
    state: ResMut<PrewarmState>,
    pending: Option<ResMut<PrewarmPending>>,
    unmarked: Query<Entity, (With<Mesh3d>, Without<NoFrustumCulling>)>,
    marked: Query<Entity, With<Prewarmed>>,
    gate: Option<Res<crate::pipeline_gate::PipelineGate>>,
    streamer: Option<Res<crate::world::Streamer>>,
) {
    prewarm_with_mode(
        (screen, settling),
        commands,
        state,
        pending,
        unmarked,
        marked,
        gate,
        streamer,
        cfg!(target_os = "android"),
    );
}

#[allow(clippy::too_many_arguments)]
fn prewarm_with_mode(
    (screen, settling): (bool, bool),
    mut commands: Commands,
    mut state: ResMut<PrewarmState>,
    mut pending: Option<ResMut<PrewarmPending>>,
    unmarked: Query<Entity, (With<Mesh3d>, Without<NoFrustumCulling>)>,
    marked: Query<Entity, With<Prewarmed>>,
    gate: Option<Res<crate::pipeline_gate::PipelineGate>>,
    streamer: Option<Res<crate::world::Streamer>>,
    is_android: bool,
) {
    if !screen {
        state.released = false;
        state.frames = 0;
        state.android_visited.clear();
        state.android_active = 0;
    }
    if screen && settling {
        state.released = true;
    }
    if is_android {
        // Clear the previous frame's 1-frame slice immediately so no mesh is ever held
        // unculled across frames (#7981).
        if state.android_active > 0 || !screen || state.released {
            for e in &marked {
                commands.entity(e).try_remove::<(NoFrustumCulling, Prewarmed)>();
            }
            state.android_active = 0;
        }
        if screen && !state.released {
            let mut added = 0usize;
            let mut has_more = false;
            for e in &unmarked {
                if state.android_visited.contains(&e) {
                    continue;
                }
                if added < ANDROID_PREWARM_SLICE {
                    commands.entity(e).try_insert((NoFrustumCulling, Prewarmed));
                    state.android_visited.insert(e);
                    state.marked += 1;
                    added += 1;
                } else {
                    has_more = true;
                    break;
                }
            }
            state.android_active = added;
            if let Some(p) = pending.as_deref_mut() {
                p.0 = added > 0 || has_more;
            }
        } else {
            if let Some(p) = pending.as_deref_mut() {
                p.0 = false;
            }
            if state.marked > 0 {
                info!(
                    "pipeline prewarm: {} meshes drawn unculled in 1-frame slices ({}/frame) under the screen; {} pipelines asked by then",
                    state.marked,
                    ANDROID_PREWARM_SLICE,
                    gate.map_or(0, |g| g.asked())
                );
                state.marked = 0;
            }
        }
        return;
    }

    if let Some(p) = pending.as_deref_mut() {
        p.0 = false;
    }
    if screen && !state.released {
        for e in &unmarked {
            // A solid core (solid_cores.rs) may go before this is applied.
            commands.entity(e).try_insert((NoFrustumCulling, Prewarmed));
            state.marked += 1;
        }
    }
    // [design] Allow image upload and extraction, then retire even on a long load.
    let ready = streamer.as_deref().is_none_or(|s| s.settled);
    if screen && !state.released && ready && state.marked > 0 && state.frames < 4 {
        if state.views.is_empty() {
            commands.queue(warm_views);
        }
        state.frames += 1;
    } else if !state.views.is_empty() {
        for view in state.views.drain(..) {
            commands.entity(view).try_despawn();
        }
    }
    if (!screen || state.released) && state.marked > 0 {
        for e in &marked {
            commands.entity(e).try_remove::<(NoFrustumCulling, Prewarmed)>();
        }
        info!(
            "pipeline prewarm: {} meshes drawn unculled under the screen; {} pipelines asked by then",
            state.marked,
            gate.map_or(0, |g| g.asked())
        );
        state.marked = 0;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn marks_meshes_while_the_screen_is_up_and_clears_them_after() {
        let mut app = test_app();
        let mesh = app.world_mut().spawn(Mesh3d::default()).id();
        let own = app.world_mut().spawn((Mesh3d::default(), NoFrustumCulling)).id();
        let not_a_mesh = app.world_mut().spawn(Transform::default()).id();
        app.update();
        assert!(!app.world().entity(mesh).contains::<Prewarmed>(), "no loading screen: nothing");

        app.insert_resource(Screen(true, false));
        app.update();
        assert!(app.world().entity(mesh).contains::<NoFrustumCulling>());
        assert!(app.world().entity(mesh).contains::<Prewarmed>());
        assert!(!app.world().entity(own).contains::<Prewarmed>(), "its own NoFrustumCulling: left alone");
        assert!(!app.world().entity(not_a_mesh).contains::<NoFrustumCulling>());

        app.insert_resource(Screen(false, false));
        app.update();
        assert!(!app.world().entity(mesh).contains::<NoFrustumCulling>(), "the screen is down: culled again");
        assert!(!app.world().entity(mesh).contains::<Prewarmed>());
        assert!(app.world().entity(own).contains::<NoFrustumCulling>(), "another's NoFrustumCulling stays");
    }

    #[derive(Resource)]
    struct Screen(bool, bool);

    pub(crate) fn key(world: &World, entity: Entity) -> (TextureFormat, bevy::pbr::MeshPipelineViewLayoutKey, bevy::pbr::MeshPipelineKey) {
        use bevy::pbr::{MeshPipelineKey as Key, MeshPipelineViewLayoutKey as Layout};
        let view = world.entity(entity);
        let RenderTarget::Image(target) = view.get::<RenderTarget>().unwrap() else { panic!() };
        let format = world.resource::<Assets<Image>>().get(&target.handle).unwrap().texture_descriptor.format;
        let mut key = Key::from_target_format(format) | Key::from_msaa_samples(view.get::<Msaa>().unwrap().samples());
        if view.contains::<Hdr>() {
            assert_eq!(view.get::<Tonemapping>(), Some(&Tonemapping::Linear));
            assert_eq!(format, TextureFormat::Rgba16Float);
        } else {
            assert_eq!(format, TextureFormat::Rgba8UnormSrgb);
            assert!(view.get::<Tonemapping>().unwrap().is_enabled());
            key |= Key::TONEMAP_IN_SHADER;
        }
        if view.contains::<bevy::pbr::DistanceFog>() {
            key |= Key::DISTANCE_FOG;
        }
        if view.contains::<DepthPrepass>() {
            key |= Key::DEPTH_PREPASS;
        }
        if view.contains::<crate::sun_visibility::SunVisibilityView>() {
            // Exercise the volume-enabled outdoor row.
            key |= Key::NVF_SUN_VISIBILITY | Key::NVF_CLOUD_VOLUME_VISIBILITY;
        }
        if view.contains::<bevy::light::EnvironmentMapLight>() {
            key |= Key::ENVIRONMENT_MAP;
        }
        let mut projection = match view.get::<Projection>().unwrap() {
            Projection::Perspective(_) => Key::VIEW_PROJECTION_PERSPECTIVE,
            Projection::Orthographic(_) => Key::VIEW_PROJECTION_ORTHOGRAPHIC,
            Projection::Custom(_) => Key::VIEW_PROJECTION_NONSTANDARD,
        };
        if view.get::<Camera>().unwrap().invert_culling {
            projection |= Key::INVERT_CULLING;
        }
        key |= projection;
        (key.target_format(), Layout::from(key), projection)
    }

    #[test]
    fn secondary_views_match_live_layouts_and_leave_cached_targets_alone() {
        use bevy::pbr::{MeshPipelineKey as Key, MeshPipelineViewLayoutKey as Layout};
        let mut app = test_app();
        app.register_required_components::<Camera3d, Tonemapping>()
            .init_resource::<Assets<Image>>()
            .add_systems(Startup, (crate::minimap_render::setup, crate::reflection::setup_reflection));
        app.world_mut().spawn(Mesh3d::default());
        app.update();
        let w = app.world_mut();
        let map = w.query_filtered::<Entity, With<crate::minimap_render::MinimapCamera>>().single(w).unwrap();
        let mirror = w.query_filtered::<Entity, With<crate::reflection::ReflectionCamera>>().single(w).unwrap();
        let tf = Transform::from_xyz(5000.0, 30.0, -9000.0);
        let gtf = GlobalTransform::from_xyz(5100.0, 40.0, -9100.0);
        w.spawn((crate::fly::FlyCam { yaw: 0.0, pitch: 0.0, speed: 1.0 }, tf, gtf));
        let env = bevy::light::EnvironmentMapLight { intensity: 42.0, ..default() };
        w.entity_mut(mirror).insert((crate::sun_visibility::SunVisibilityView, env));
        let handle = |w: &World, e| {
            let RenderTarget::Image(t) = w.get::<RenderTarget>(e).unwrap() else { panic!() };
            t.handle.clone()
        };
        let cached = [map, mirror].map(|e| handle(w, e));
        assert!(w.resource::<PrewarmState>().views.is_empty());
        app.insert_resource(Screen(true, false));
        app.insert_resource(crate::world::late_mesh_tests::test_streamer(false));
        for _ in 0..6 {
            app.update();
            let state = app.world().resource::<PrewarmState>();
            assert!(state.marked > 0 && state.views.is_empty());
            assert_eq!(state.frames, 0);
        }
        app.world_mut().resource_mut::<crate::world::Streamer>().settled = true;
        app.update();
        let w = app.world();
        let views = w.resource::<PrewarmState>().views.clone();
        assert_eq!(views.len(), 3);
        let base = Layout::from(Key::from_msaa_samples(1));
        assert_eq!(key(w, map), (MAP_FORMAT, base | Layout::TONEMAP_IN_SHADER, Key::VIEW_PROJECTION_ORTHOGRAPHIC));
        assert_eq!(key(w, mirror), (LINEAR_FORMAT, base | Layout::DISTANCE_FOG | Layout::DEPTH_PREPASS
            | Layout::NVF_SUN_VISIBILITY | Layout::NVF_CLOUD_VOLUME | Layout::ENVIRONMENT_MAP, Key::VIEW_PROJECTION_PERSPECTIVE | Key::INVERT_CULLING));
        assert_eq!(w.get::<bevy::light::EnvironmentMapLight>(views[1]).unwrap().intensity, 42.0);
        assert_eq!(key(w, views[0]), key(w, map));
        assert_eq!(key(w, views[1]), key(w, mirror));
        assert_eq!(key(w, views[2]), (LINEAR_FORMAT, base | Layout::DISTANCE_FOG, Key::VIEW_PROJECTION_PERSPECTIVE));
        for &e in &views {
            assert_eq!(w.get::<Transform>(e), Some(&tf));
            assert_eq!(w.get::<GlobalTransform>(e), Some(&gtf));
            assert!(w.entity(e).contains::<crate::place_layers::SlotAware>());
            assert!(w.entity(e).contains::<WarmPrewarmView>());
            assert!(!cached.contains(&handle(w, e)));
            assert!(w.get::<Camera>(e).unwrap().is_active);
        }
        app.insert_resource(Screen(true, true));
        app.update();
        assert!(views.iter().all(|&e| app.world().get_entity(e).is_err()));
        for duration in [1, 5] {
            app.insert_resource(Screen(false, false));
            app.update();
            app.insert_resource(Screen(true, false));
            for _ in 0..duration {
                app.update();
            }
            assert_eq!(app.world().resource::<PrewarmState>().views.is_empty(), duration == 5);
        }
        app.insert_resource(Screen(false, false));
        app.update();
        assert_eq!([map, mirror].map(|e| handle(app.world(), e)), cached);
        for e in [map, mirror] {
            assert!(!app.world().get::<Camera>(e).unwrap().is_active);
        }
    }

    fn test_app() -> App {
        let mut app = App::new();
        app.init_resource::<PrewarmState>()
            .insert_resource(Screen(false, false))
            .add_systems(Update, (|s: Res<Screen>| (s.0, s.1)).pipe(prewarm));
        app
    }

    #[test]
    fn the_marks_come_off_once_the_screen_settles_and_stay_off_until_the_next() {
        let mut app = test_app();
        let mesh = app.world_mut().spawn(Mesh3d::default()).id();
        app.insert_resource(Screen(true, false));
        app.update();
        assert!(app.world().entity(mesh).contains::<Prewarmed>());

        app.insert_resource(Screen(true, true));
        app.update();
        assert!(!app.world().entity(mesh).contains::<NoFrustumCulling>(), "settling: culled before the screen drops");

        app.insert_resource(Screen(true, false));
        app.update();
        assert!(
            !app.world().entity(mesh).contains::<Prewarmed>(),
            "waiting again after it settled once: not marked again"
        );

        app.insert_resource(Screen(false, false));
        app.update();
        app.insert_resource(Screen(true, false));
        app.update();
        assert!(app.world().entity(mesh).contains::<Prewarmed>(), "the next screen warms again");
    }

    /// #5771: a seamless door's black after its swap warms the place entered like a travel's
    /// screen, and settles once that place is drawn; before the swap, or with no crossing,
    /// nothing warms.
    #[test]
    fn a_seamless_doors_black_after_its_swap_warms_like_a_screen() {
        use fnv_world::doorway::DoorFrame;
        use nvf_play::seamless::{DoorLink, Staged};
        #[derive(Resource, Default)]
        struct Seen((bool, bool));
        let mut app = App::new();
        app.init_resource::<Staged>().init_resource::<Seen>().add_systems(Update, screen_up.pipe(|In(s): In<(bool, bool)>, mut seen: ResMut<Seen>| seen.0 = s));
        let frame = DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 50.0, height: 150.0 };
        let dest = nvf_play::Location { world: 0xDA726, interior: Some(0x106185) };
        let link = DoorLink { door: 0x10636F, partner: 0x10618E, kind: fnv_sim::refs::LinkKind::ExteriorInterior, near: frame, far: frame, dest, cell: 0x106185, arrival: ([0.0; 3], 0.0) };
        let look = |app: &mut App| {
            app.update();
            app.world().resource::<Seen>().0
        };
        assert_eq!(look(&mut app), (false, false), "no crossing");
        app.world_mut().resource_mut::<Staged>().cross(link, 0.0);
        assert_eq!(look(&mut app), (false, false), "held, before its swap");
        app.world_mut().resource_mut::<Staged>().crossing.as_mut().expect("crossing").swapped = Some(0.2);
        assert_eq!(look(&mut app), (true, false), "black after the swap: warming");
        app.world_mut().resource_mut::<Staged>().crossing.as_mut().expect("crossing").drawn = Some(1.4);
        assert_eq!(look(&mut app), (true, true), "its place drawn: settling");
    }

    #[test]
    fn android_prewarm_slices_one_frame_without_holding_no_frustum_culling() {
        let mut app = App::new();
        app.init_resource::<PrewarmState>()
            .init_resource::<PrewarmPending>()
            .insert_resource(Screen(true, false))
            .add_systems(
                Update,
                |s: Res<Screen>,
                 commands: Commands,
                 state: ResMut<PrewarmState>,
                 pending: Option<ResMut<PrewarmPending>>,
                 unmarked: Query<Entity, (With<Mesh3d>, Without<NoFrustumCulling>)>,
                 marked: Query<Entity, With<Prewarmed>>,
                 gate: Option<Res<crate::pipeline_gate::PipelineGate>>| {
                    prewarm_with_mode((s.0, s.1), commands, state, pending, unmarked, marked, gate, None, true);
                },
            );

        let total = ANDROID_PREWARM_SLICE * 2 + 10;
        let entities: Vec<Entity> = (0..total).map(|_| app.world_mut().spawn(Mesh3d::default()).id()).collect();

        // Frame 1: at most ANDROID_PREWARM_SLICE marked; pending is true.
        app.update();
        let active1: Vec<Entity> = entities.iter().copied().filter(|&e| app.world().entity(e).contains::<Prewarmed>()).collect();
        assert_eq!(active1.len(), ANDROID_PREWARM_SLICE);
        assert!(app.world().resource::<PrewarmPending>().0);

        // Frame 2: previous slice cleared (zero post-upload hold!), next slice marked.
        app.update();
        assert!(active1.iter().all(|&e| !app.world().entity(e).contains::<NoFrustumCulling>()), "previous slice must be culled immediately");
        let active2: Vec<Entity> = entities.iter().copied().filter(|&e| app.world().entity(e).contains::<Prewarmed>()).collect();
        assert_eq!(active2.len(), ANDROID_PREWARM_SLICE);
        assert!(app.world().resource::<PrewarmPending>().0);

        // Frame 3: final 10 marked.
        app.update();
        let active3: Vec<Entity> = entities.iter().copied().filter(|&e| app.world().entity(e).contains::<Prewarmed>()).collect();
        assert_eq!(active3.len(), 10);
        assert!(app.world().resource::<PrewarmPending>().0);

        // Frame 4: final slice cleared and PrewarmPending self-clears without needing settling=true!
        app.update();
        assert!(entities.iter().all(|&e| !app.world().entity(e).contains::<NoFrustumCulling>()));
        assert!(!app.world().resource::<PrewarmPending>().0, "Android prewarm must self-finish without deadlocking settling");
    }
}
