//! JohnnyGuitar NVSE 3D camera overlay renderer (`JG_CameraOverlayRef_PreIS` and
//! `JG_CameraOverlayRef_PreUI`; `docs/spec-notes/ext-jg-nif-camera.md`).
//!
//! - **Vanilla fast-path [design]:** when no script has watched either built-in camera
//!   overlay reference (`CAMERA_OVERLAY_PRE_IS` / `CAMERA_OVERLAY_PRE_UI`), this module
//!   spawns no entities, cameras, render targets or UI nodes (`O(1)` set check per frame).
//! - **`PreIS` (`OVERLAY_PRE_IS_LAYER`) [design]:** a camera-attached holder under the main
//!   `WorldCamera` rotated by `world::game_to_bevy()` (so game `+Y` looks straight ahead
//!   along Bevy `-Z`, `+X` right, `+Z` up). The main camera renders `OVERLAY_PRE_IS_LAYER`
//!   before tonemapping and `ImageSpaceGrade`; sun/reflection/scope/extra cameras exclude it.
//! - **`PreUI` (`OVERLAY_PRE_UI_LAYER`) [design]:** a lazily spawned offscreen `Camera3d`
//!   (`order: -5`, transparent clear) synced to the main camera's perspective FOV/aspect,
//!   composited full-screen via `ImageNode` at `GlobalZIndex(PRE_UI_Z_INDEX)` (`-2`, after
//!   `ImageSpaceGrade` and strictly under HUD/UI tiles and loading screens). The offscreen
//!   pass runs only with visible mesh or live particle geometry and no loading cover. Its camera,
//!   target image and composite node are reclaimed after 120 consecutive idle frames.
//! - **Loading screen suppression [documented: JohnnyGuitar NVSE 5.28 release notes,
//!   "Don't render camera overlays during loading screen"]:** while `Loading::active()` is
//!   true, both stages are hidden and the `PreUI` offscreen camera is deactivated.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{CameraUpdateSystems, ImageRenderTarget, RenderTarget};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::light::AmbientLight;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy::ui::UiSystems;
use bevy::window::PrimaryWindow;
use fnv_game::nvse_jg_nif::{CAMERA_OVERLAY_PRE_IS, CAMERA_OVERLAY_PRE_UI};
use nvf_play::loading::Loading;
use nvf_play::script::ScriptState;
use nvf_play::RefVisual;
use std::sync::Arc;

/// Render layer of 3D camera overlays drawn before image-space post-processing
/// (`JG_CameraOverlayRef_PreIS`) [design].
pub const OVERLAY_PRE_IS_LAYER: usize = 18;

/// Render layer of 3D camera overlays drawn after image-space post-processing and
/// before HUD/UI (`JG_CameraOverlayRef_PreUI`) [design].
pub const OVERLAY_PRE_UI_LAYER: usize = 19;

/// UI Z-index of the `PreUI` full-screen composite (`ImageNode`), strictly under
/// HUD/menu tiles (`>= 0`) and under the 2D scope mask (`-1`) [design].
pub const PRE_UI_Z_INDEX: i32 = -2;

/// Near/far clip planes of the `PreUI` offscreen overlay camera [design: allows close
/// camera-space overlay planes placed nearer than the world camera's 5.0 near plane].
const PRE_UI_NEAR: f32 = 0.1;
const PRE_UI_FAR: f32 = 10_000.0;

/// Consecutive frames without visible overlay geometry or with loading cover [design].
pub(crate) const PRE_UI_IDLE_RECLAIM_FRAMES: u32 = 120;

/// Which JohnnyGuitar camera overlay stage a root belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverlayStage {
    PreIs,
    PreUi,
}

/// Marker on a spawned camera overlay holder (`RefVisual(CAMERA_OVERLAY_*)`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraOverlayRoot {
    pub stage: OverlayStage,
}

/// Marker on the built-in `"Scene Root"` child under a [`CameraOverlayRoot`].
#[derive(Component, Debug, Clone, Copy)]
pub struct CameraOverlaySceneRoot;

/// Marker on the lazily spawned offscreen `Camera3d` rendering [`OVERLAY_PRE_UI_LAYER`].
#[derive(Component, Debug, Clone, Copy)]
pub struct CameraOverlayPreUiCamera;

/// Marker on the full-screen `ImageNode` compositing [`OVERLAY_PRE_UI_LAYER`] under HUD/UI.
#[derive(Component, Debug, Clone, Copy)]
pub struct CameraOverlayPreUiNode;

struct PreIsStage {
    camera: Entity,
    root: Entity,
    scene_root: Entity,
}

struct PreUiTarget {
    image: Handle<Image>,
    ui_node: Entity,
    size: UVec2,
}

struct PreUiStage {
    camera: Option<Entity>,
    root: Entity,
    scene_root: Entity,
    target: Option<PreUiTarget>,
    idle_frames: u32,
}

/// Runtime state of the camera overlay roots and lazy `PreUI` offscreen pass.
#[derive(Resource, Default)]
pub(crate) struct CameraOverlayState {
    session: Option<Arc<()>>,
    pre_is: Option<PreIsStage>,
    pre_ui: Option<PreUiStage>,
}

impl CameraOverlayState {
    fn is_empty(&self) -> bool {
        self.pre_is.is_none() && self.pre_ui.is_none()
    }
}

pub(crate) fn install(app: &mut App) {
    app.init_resource::<CameraOverlayState>().add_systems(
        PostUpdate,
        // These ordering edges flush the mirror's deferred hierarchy and visibility edits
        // before the gate, then flush the gate's new camera and node before Bevy sees them.
        sync_pre_ui_pass
            .after(crate::nif_mirror::MirrorSystems)
            .before(TransformSystems::Propagate)
            .before(CameraUpdateSystems)
            .before(UiSystems::Prepare),
    );
}

fn new_target_image(images: &mut Assets<Image>, size: UVec2) -> Handle<Image> {
    let mut image = Image::new_fill(
        Extent3d {
            width: size.x.max(1),
            height: size.y.max(1),
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0, 0, 0, 0],
        TextureFormat::Bgra8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
    images.add(image)
}

fn overlay_projection(main: Option<&Projection>) -> Projection {
    let (fov, aspect_ratio) = match main {
        Some(Projection::Perspective(p)) => (p.fov, p.aspect_ratio),
        _ => (PerspectiveProjection::default().fov, PerspectiveProjection::default().aspect_ratio),
    };
    Projection::Perspective(PerspectiveProjection {
        fov,
        aspect_ratio,
        near: PRE_UI_NEAR,
        far: PRE_UI_FAR,
        ..default()
    })
}

fn teardown_pre_is(commands: &mut Commands, stage: PreIsStage) {
    commands.entity(stage.root).try_despawn();
}

fn reclaim_pre_ui_pass(
    commands: &mut Commands,
    stage: &mut PreUiStage,
    images: Option<&mut Assets<Image>>,
) {
    if let Some(target) = stage.target.take() {
        commands.entity(target.ui_node).try_despawn();
        if let Some(images) = images {
            images.remove(&target.image);
        }
    }
    if let Some(camera) = stage.camera.take() {
        commands.entity(camera).try_despawn();
    }
}

fn teardown_pre_ui(
    commands: &mut Commands,
    mut stage: PreUiStage,
    images: Option<&mut Assets<Image>>,
) {
    reclaim_pre_ui_pass(commands, &mut stage, images);
    commands.entity(stage.root).try_despawn();
}

fn teardown_all(
    commands: &mut Commands,
    state: &mut CameraOverlayState,
    images: Option<&mut Assets<Image>>,
) {
    if let Some(stage) = state.pre_is.take() {
        teardown_pre_is(commands, stage);
    }
    if let Some(stage) = state.pre_ui.take() {
        teardown_pre_ui(commands, stage, images);
    }
}

type PreUiCams<'w, 's> = Query<
    'w,
    's,
    (&'static mut Camera, &'static mut Projection, &'static mut RenderTarget),
    (With<CameraOverlayPreUiCamera>, Without<crate::fly::FlyCam>),
>;

type HolderVisibility<'w, 's> = Query<
    'w,
    's,
    &'static mut Visibility,
    Or<(With<CameraOverlayRoot>, With<CameraOverlaySceneRoot>)>,
>;

type OverlayNodes<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static Visibility>,
        Option<&'static Children>,
        Has<Mesh3d>,
        Option<&'static crate::particles::PreUiParticleMesh>,
    ),
    (
        Without<CameraOverlayPreUiNode>,
        Without<CameraOverlayPreUiCamera>,
    ),
>;

pub(crate) type EmitterVisibility<'w, 's> = Query<
    'w,
    's,
    (Option<&'static Visibility>, &'static ChildOf),
    Without<CameraOverlayPreUiNode>,
>;

/// Particle meshes are placed directly under the holder in camera space. Their
/// emitters still belong to the attachment hierarchy and can be hidden or removed.
/// Loading controls the holder's visibility separately.
pub(crate) fn pre_ui_emitter_visible(
    root: Entity,
    mut emitter: Entity,
    emitters: &EmitterVisibility,
) -> bool {
    while emitter != root {
        let Ok((visibility, parent)) = emitters.get(emitter) else {
            return false;
        };
        if visibility == Some(&Visibility::Hidden) {
            return false;
        }
        emitter = parent.parent();
    }
    true
}

/// The holder's loading visibility is handled separately. Only descendants can
/// hide a mesh, and particle draw culling does not determine pass eligibility.
fn has_visible_mesh_descendant(
    root: Entity,
    overlay_nodes: &OverlayNodes,
    emitters: &EmitterVisibility,
) -> bool {
    let Ok((_, Some(children), _, _)) = overlay_nodes.get(root) else {
        return false;
    };
    // Save only unvisited siblings, so a single chain needs no heap allocation.
    let mut pending = Vec::new();
    let mut children = children.iter();
    loop {
        let Some(entity) = children.next() else {
            let Some(next) = pending.pop() else {
                return false;
            };
            children = next;
            continue;
        };
        let Ok((visibility, nested, has_mesh, particle)) = overlay_nodes.get(entity) else {
            continue;
        };
        if let Some(particle) = particle {
            if has_mesh && particle.has_geometry && pre_ui_emitter_visible(root, particle.emitter, emitters) {
                return true;
            }
            continue;
        }
        if visibility == Some(&Visibility::Hidden) {
            continue;
        }
        if has_mesh {
            return true;
        }
        if let Some(nested) = nested {
            if children.len() != 0 {
                pending.push(children);
            }
            children = nested.iter();
        }
    }
}

fn spawn_pre_ui_camera(
    commands: &mut Commands,
    projection: Projection,
    image: Handle<Image>,
) -> Entity {
    commands
        .spawn((
            Name::new("JG Camera Overlay PreUI Camera"),
            CameraOverlayPreUiCamera,
            Camera3d::default(),
            Camera {
                order: -5,
                clear_color: ClearColorConfig::Custom(Color::NONE),
                ..default()
            },
            RenderTarget::Image(ImageRenderTarget::from(image)),
            projection,
            Tonemapping::Linear,
            Msaa::Off,
            AmbientLight {
                color: Color::WHITE,
                brightness: 500.0,
                ..default()
            },
            Transform::IDENTITY,
            RenderLayers::layer(OVERLAY_PRE_UI_LAYER),
        ))
        .id()
}

fn spawn_pre_ui_node(commands: &mut Commands, image: Handle<Image>) -> Entity {
    commands
        .spawn((
            Name::new("JG Camera Overlay PreUI Picture"),
            CameraOverlayPreUiNode,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            ImageNode::new(image),
            GlobalZIndex(PRE_UI_Z_INDEX),
            Pickable::IGNORE,
            Visibility::Inherited,
        ))
        .id()
}

type PreUiUiNodes<'w, 's> =
    Query<'w, 's, (&'static mut Visibility, &'static mut ImageNode), With<CameraOverlayPreUiNode>>;

pub(crate) fn sync_holders(
    script: Option<Res<ScriptState>>,
    mut state: ResMut<CameraOverlayState>,
    mut commands: Commands,
    main_cam: Query<Entity, crate::fly::WorldCamera>,
    mut holders: HolderVisibility,
    mut images: Option<ResMut<Assets<Image>>>,
    loading: Option<Res<Loading>>,
) {
    let state = &mut *state;
    let game = script
        .as_deref()
        .and_then(|s| s.rt.as_ref())
        .map(|rt| &rt.game);
    let Some(game) = game else {
        if !state.is_empty() || state.session.is_some() {
            teardown_all(&mut commands, state, images.as_deref_mut());
            state.session = None;
        }
        return;
    };

    let session = game.scene.attachment_session();
    if state
        .session
        .as_ref()
        .is_none_or(|old| !Arc::ptr_eq(old, &session))
    {
        teardown_all(&mut commands, state, images.as_deref_mut());
        state.session = Some(session);
    }

    // O(1) vanilla empty fast-path: do nothing until a script actually touches an overlay ref.
    let want_pre_is = game.scene.is_watched(CAMERA_OVERLAY_PRE_IS);
    let want_pre_ui = game.scene.is_watched(CAMERA_OVERLAY_PRE_UI);
    if !want_pre_is && !want_pre_ui && state.is_empty() {
        return;
    }

    let desired_vis = if loading.as_deref().is_some_and(Loading::active) {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };

    // ---- Stage 1: JG_CameraOverlayRef_PreIS (drawn by main camera before ImageSpaceGrade) ----
    if want_pre_is {
        let main = main_cam.iter().next();
        let alive = state.pre_is.as_ref().is_some_and(|s| {
            main == Some(s.camera) && holders.contains(s.root) && holders.contains(s.scene_root)
        });
        if !alive {
            if let Some(old) = state.pre_is.take() {
                teardown_pre_is(&mut commands, old);
            }
            if let Some(cam_entity) = main {
                let layer = RenderLayers::layer(OVERLAY_PRE_IS_LAYER);
                let root = commands
                    .spawn((
                        Name::new("JG Camera Overlay PreIS"),
                        CameraOverlayRoot {
                            stage: OverlayStage::PreIs,
                        },
                        RefVisual(CAMERA_OVERLAY_PRE_IS.0),
                        crate::world::game_to_bevy(),
                        desired_vis,
                        layer.clone(),
                        ChildOf(cam_entity),
                    ))
                    .id();
                let scene_root = commands
                    .spawn((
                        Name::new("Scene Root"),
                        CameraOverlaySceneRoot,
                        Transform::IDENTITY,
                        Visibility::Inherited,
                        layer,
                        ChildOf(root),
                    ))
                    .id();
                state.pre_is = Some(PreIsStage {
                    camera: cam_entity,
                    root,
                    scene_root,
                });
            }
        } else if let Some(stage) = &state.pre_is {
            if let Ok(mut vis) = holders.get_mut(stage.root) {
                vis.set_if_neq(desired_vis);
            }
        }
    } else if let Some(old) = state.pre_is.take() {
        teardown_pre_is(&mut commands, old);
    }

    // ---- Stage 2: JG_CameraOverlayRef_PreUI (offscreen Camera3d composited under HUD/UI) ----
    if !want_pre_ui {
        if let Some(old) = state.pre_ui.take() {
            teardown_pre_ui(&mut commands, old, images.as_deref_mut());
        }
        return;
    }

    let holders_alive = state.pre_ui.as_ref().is_some_and(|stage| {
        holders.contains(stage.root) && holders.contains(stage.scene_root)
    });
    if !holders_alive {
        if let Some(old) = state.pre_ui.take() {
            teardown_pre_ui(&mut commands, old, images.as_deref_mut());
        }
        let layer = RenderLayers::layer(OVERLAY_PRE_UI_LAYER);
        // The holders outlive the pass. Both the root and the offscreen camera use
        // world space, so reclaiming the camera leaves all attachments in place.
        let root = commands
            .spawn((
                Name::new("JG Camera Overlay PreUI"),
                CameraOverlayRoot {
                    stage: OverlayStage::PreUi,
                },
                RefVisual(CAMERA_OVERLAY_PRE_UI.0),
                crate::world::game_to_bevy(),
                desired_vis,
                layer.clone(),
            ))
            .id();
        let scene_root = commands
            .spawn((
                Name::new("Scene Root"),
                CameraOverlaySceneRoot,
                Transform::IDENTITY,
                Visibility::Inherited,
                layer,
                ChildOf(root),
            ))
            .id();
        state.pre_ui = Some(PreUiStage {
            camera: None,
            root,
            scene_root,
            target: None,
            idle_frames: 0,
        });
    } else if let Some(stage) = &state.pre_ui {
        // Uncovered emitters must be able to start birthing while the pass is idle.
        if let Ok(mut vis) = holders.get_mut(stage.root) {
            vis.set_if_neq(desired_vis);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_pre_ui_pass(
    mut state: ResMut<CameraOverlayState>,
    mut commands: Commands,
    main_cam: Query<&Projection, crate::fly::WorldCamera>,
    mut pre_ui_cams: PreUiCams,
    overlay_nodes: OverlayNodes,
    emitters: EmitterVisibility,
    mut pre_ui_ui: PreUiUiNodes,
    window: Query<&Window, With<PrimaryWindow>>,
    mut images: Option<ResMut<Assets<Image>>>,
    loading: Option<Res<Loading>>,
) {
    let Some(stage) = state.pre_ui.as_mut() else {
        return;
    };
    let active = !loading.as_deref().is_some_and(Loading::active)
        && has_visible_mesh_descendant(stage.root, &overlay_nodes, &emitters);

    if !active {
        let Some(camera) = stage.camera else {
            return;
        };
        stage.idle_frames += 1;
        if stage.idle_frames >= PRE_UI_IDLE_RECLAIM_FRAMES {
            reclaim_pre_ui_pass(&mut commands, stage, images.as_deref_mut());
            return;
        }
        if let Ok((mut cam, _, _)) = pre_ui_cams.get_mut(camera) {
            if cam.is_active {
                cam.is_active = false;
            }
        }
        if let Some(target) = &stage.target {
            if let Ok((mut vis, _)) = pre_ui_ui.get_mut(target.ui_node) {
                vis.set_if_neq(Visibility::Hidden);
            }
        }
        return;
    }

    stage.idle_frames = 0;
    let Some(images) = images.as_deref_mut() else {
        return;
    };
    let proj = overlay_projection(main_cam.iter().next());
    let size = window
        .iter()
        .next()
        .map(|w| UVec2::new(w.physical_width().max(1), w.physical_height().max(1)))
        .unwrap_or(UVec2::new(1280, 720));

    if let Some(camera) = stage.camera {
        if let Ok((mut cam, mut cam_proj, _)) = pre_ui_cams.get_mut(camera) {
            if !cam.is_active {
                cam.is_active = true;
            }
            if let (Projection::Perspective(cur), Projection::Perspective(want)) =
                (&*cam_proj, &proj)
            {
                if (cur.fov - want.fov).abs() > 1e-5
                    || (cur.aspect_ratio - want.aspect_ratio).abs() > 1e-5
                {
                    *cam_proj = proj.clone();
                }
            }
        } else {
            reclaim_pre_ui_pass(&mut commands, stage, Some(images));
        }
    }

    if let Some(target) = &stage.target {
        if target.size == size && images.contains(&target.image) {
            if let Ok((mut vis, _)) = pre_ui_ui.get_mut(target.ui_node) {
                vis.set_if_neq(Visibility::Inherited);
                return;
            }
        }
    }

    let image = new_target_image(images, size);
    let ui_node = if let Some(old) = stage.target.take() {
        images.remove(&old.image);
        if let Ok((mut vis, mut node)) = pre_ui_ui.get_mut(old.ui_node) {
            node.image = image.clone();
            *vis = Visibility::Inherited;
            old.ui_node
        } else {
            commands.entity(old.ui_node).try_despawn();
            spawn_pre_ui_node(&mut commands, image.clone())
        }
    } else {
        spawn_pre_ui_node(&mut commands, image.clone())
    };
    if let Some((_, mut projection, mut target)) =
        stage.camera.and_then(|camera| pre_ui_cams.get_mut(camera).ok())
    {
        *target = RenderTarget::Image(ImageRenderTarget::from(image.clone()));
        // Bevy refreshes the computed target size on a projection change even
        // when the new image has the same aspect ratio and its event is pending.
        projection.set_changed();
    } else {
        stage.camera = Some(spawn_pre_ui_camera(&mut commands, proj, image.clone()));
    }
    stage.target = Some(PreUiTarget {
        image,
        ui_node,
        size,
    });
}
