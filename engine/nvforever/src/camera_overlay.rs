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
//!   camera stays inactive whenever `PreUI` has no attached children or a loading screen is up.
//! - **Loading screen suppression [documented: JohnnyGuitar NVSE 5.28 release notes,
//!   "Don't render camera overlays during loading screen"]:** while `Loading::active()` is
//!   true, both stages are hidden and the `PreUI` offscreen camera is deactivated.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::RenderTarget;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::light::AmbientLight;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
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
/// Consecutive idle frames before releasing the offscreen view and composite image.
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
    idle_frames: u32,
    root: Entity,
    scene_root: Entity,
    target: Option<PreUiTarget>,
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
    app.init_resource::<CameraOverlayState>();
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

fn release_pre_ui_view(commands: &mut Commands, stage: &mut PreUiStage, images: Option<&mut Assets<Image>>) {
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

fn teardown_pre_ui(commands: &mut Commands, mut stage: PreUiStage, images: Option<&mut Assets<Image>>) {
    release_pre_ui_view(commands, &mut stage, images);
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

pub(crate) type PreUiCams<'w, 's> = Query<
    'w,
    's,
    (&'static mut Camera, &'static mut Projection),
    (With<CameraOverlayPreUiCamera>, Without<crate::fly::FlyCam>),
>;

pub(crate) type OverlayNodes<'w, 's> = Query<
    'w,
    's,
    (Option<&'static mut Visibility>, Option<&'static Children>, Has<Mesh3d>),
    (Without<CameraOverlayPreUiNode>, Without<CameraOverlayPreUiCamera>),
>;

pub(crate) type PreUiUiNodes<'w, 's> = Query<
    'w,
    's,
    (&'static mut Visibility, &'static mut ImageNode),
    With<CameraOverlayPreUiNode>,
>;

#[allow(clippy::too_many_arguments)]
pub(crate) fn sync(
    mut script: Option<ResMut<ScriptState>>,
    mut state: ResMut<CameraOverlayState>,
    commands: Commands,
    main_cam: Query<(Entity, &Projection), crate::fly::WorldCamera>,
    overlay_nodes: OverlayNodes,
    window: Query<&Window, With<PrimaryWindow>>,
    images: Option<ResMut<Assets<Image>>>,
    loading: Option<Res<Loading>>,
) {
    let game = script
        .as_deref_mut()
        .and_then(|s| s.rt.as_mut())
        .map(|rt| &rt.game);
    sync_game(
        game,
        &mut state,
        commands,
        main_cam,
        overlay_nodes,
        window,
        images,
        loading.as_deref().is_some_and(Loading::active),
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_pre_ui_view(
    mut state: ResMut<CameraOverlayState>,
    commands: Commands,
    main_cam: Query<(Entity, &Projection), crate::fly::WorldCamera>,
    pre_ui_cams: PreUiCams,
    overlay_nodes: OverlayNodes,
    pre_ui_ui: PreUiUiNodes,
    window: Query<&Window, With<PrimaryWindow>>,
    images: Option<ResMut<Assets<Image>>>,
    loading: Option<Res<Loading>>,
) {
    sync_pre_ui_view_game(
        &mut state,
        commands,
        main_cam,
        pre_ui_cams,
        overlay_nodes,
        pre_ui_ui,
        window,
        images,
        loading.as_deref().is_some_and(Loading::active),
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_game(
    game: Option<&fnv_game::Game<'_>>,
    state: &mut CameraOverlayState,
    mut commands: Commands,
    main_cam: Query<(Entity, &Projection), crate::fly::WorldCamera>,
    mut overlay_nodes: OverlayNodes,
    window: Query<&Window, With<PrimaryWindow>>,
    mut images: Option<ResMut<Assets<Image>>>,
    loading_active: bool,
) {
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

    let main = main_cam.iter().next();

    // ---- Stage 1: JG_CameraOverlayRef_PreIS (drawn by main camera before ImageSpaceGrade) ----
    if want_pre_is {
        let desired_vis = if loading_active {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        let alive = state.pre_is.as_ref().is_some_and(|s| {
            main.is_some_and(|(cam, _)| cam == s.camera)
                && overlay_nodes.get(s.root).is_ok()
                && overlay_nodes.get(s.scene_root).is_ok()
        });
        if !alive {
            if let Some(old) = state.pre_is.take() {
                teardown_pre_is(&mut commands, old);
            }
            if let Some((cam_entity, _)) = main {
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
            if let Ok((Some(mut vis), _, _)) = overlay_nodes.get_mut(stage.root) {
                if *vis != desired_vis {
                    *vis = desired_vis;
                }
            }
        }
    } else if let Some(old) = state.pre_is.take() {
        teardown_pre_is(&mut commands, old);
    }

    // ---- Stage 2: JG_CameraOverlayRef_PreUI root setup (before attachment production & mirror) ----
    if want_pre_ui {
        let proj = overlay_projection(main.map(|(_, p)| p));
        let size = window
            .iter()
            .next()
            .map(|w| UVec2::new(w.physical_width().max(1), w.physical_height().max(1)))
            .unwrap_or(UVec2::new(1280, 720));

        let alive = state.pre_ui.as_ref().is_some_and(|s| {
            overlay_nodes.get(s.root).is_ok() && overlay_nodes.get(s.scene_root).is_ok()
        });
        if !alive {
            if let Some(old) = state.pre_ui.take() {
                teardown_pre_ui(&mut commands, old, images.as_deref_mut());
            }
            let layer = RenderLayers::layer(OVERLAY_PRE_UI_LAYER);
            let root = commands
                .spawn((
                    Name::new("JG Camera Overlay PreUI"),
                    CameraOverlayRoot {
                        stage: OverlayStage::PreUi,
                    },
                    RefVisual(CAMERA_OVERLAY_PRE_UI.0),
                    crate::world::game_to_bevy(),
                    Visibility::Hidden,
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
            let target = images.as_deref_mut().map(|images| {
                spawn_pre_ui_target(&mut commands, images, size, Visibility::Hidden)
            });
            state.pre_ui = Some(PreUiStage {
                camera: Some(spawn_pre_ui_camera(&mut commands, proj, false, target.as_ref())),
                idle_frames: 0,
                root,
                scene_root,
                target,
            });
        }
    } else if let Some(old) = state.pre_ui.take() {
        teardown_pre_ui(&mut commands, old, images.as_deref_mut());
    }
}

/// Evaluates `PreUI` visibility, idle reclamation, camera/target recreation and target resize
/// after attachment production (`nif_attachments::produce`) and scripted NIF edits (`mirror`),
/// and strictly before camera setup (`CameraUpdateSystems`), visibility propagation and UI layout.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_pre_ui_view_game(
    state: &mut CameraOverlayState,
    mut commands: Commands,
    main_cam: Query<(Entity, &Projection), crate::fly::WorldCamera>,
    mut pre_ui_cams: PreUiCams,
    mut overlay_nodes: OverlayNodes,
    mut pre_ui_ui: PreUiUiNodes,
    window: Query<&Window, With<PrimaryWindow>>,
    mut images: Option<ResMut<Assets<Image>>>,
    loading_active: bool,
) {
    let Some(stage) = state.pre_ui.as_mut() else {
        return;
    };

    let main = main_cam.iter().next();
    let proj = overlay_projection(main.map(|(_, p)| p));
    let size = window
        .iter()
        .next()
        .map(|w| UVec2::new(w.physical_width().max(1), w.physical_height().max(1)))
        .unwrap_or(UVec2::new(1280, 720));

    let active = !loading_active && has_visible_pre_ui_mesh(stage.root, &overlay_nodes);
    let desired_vis = if active {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };

    if let Ok((Some(mut vis), _, _)) = overlay_nodes.get_mut(stage.root) {
        if *vis != desired_vis {
            *vis = desired_vis;
        }
    }
    if active {
        stage.idle_frames = 0;
    } else {
        stage.idle_frames = stage.idle_frames.saturating_add(1);
        if stage.idle_frames >= PRE_UI_IDLE_RECLAIM_FRAMES {
            release_pre_ui_view(&mut commands, stage, images.as_deref_mut());
            return;
        }
    }

    if stage.camera.is_none_or(|camera| pre_ui_cams.get(camera).is_err()) {
        release_pre_ui_view(&mut commands, stage, images.as_deref_mut());
        if active {
            stage.target = images.as_deref_mut().map(|images| {
                spawn_pre_ui_target(&mut commands, images, size, desired_vis)
            });
            stage.camera = Some(spawn_pre_ui_camera(&mut commands, proj, true, stage.target.as_ref()));
        }
        return;
    }
    let camera = stage.camera.expect("live PreUI camera");
    if let Ok((mut cam, mut cam_proj)) = pre_ui_cams.get_mut(camera) {
        let camera_active = active && (stage.target.is_some() || images.is_some());
        if cam.is_active != camera_active {
            cam.is_active = camera_active;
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
    }

    if let Some(target) = &stage.target {
        if let Ok((mut vis, _)) = pre_ui_ui.get_mut(target.ui_node) {
            if *vis != desired_vis {
                *vis = desired_vis;
            }
        }
    }
    if active {
        if let Some(imgs) = images.as_deref_mut() {
            let needs_target = stage.target.as_ref().is_none_or(|target| {
                target.size != size || imgs.get(&target.image).is_none() || pre_ui_ui.get(target.ui_node).is_err()
            });
            if needs_target {
                if let Some(old) = stage.target.take() {
                    commands.entity(old.ui_node).try_despawn();
                    imgs.remove(&old.image);
                }
                let target = spawn_pre_ui_target(&mut commands, imgs, size, desired_vis);
                commands.entity(camera).insert(RenderTarget::Image(target.image.clone().into()));
                // `AssetEventSystems` emits `AssetEvent::Added` after `CameraUpdateSystems`;
                // flag `Projection` changed so `camera_system` refreshes `computed.target_info`
                // to the resized image on this frame even when aspect ratio is unchanged.
                if let Ok((_, mut cam_proj)) = pre_ui_cams.get_mut(camera) {
                    cam_proj.set_changed();
                }
                stage.target = Some(target);
            }
        }
    }
}


fn has_visible_pre_ui_mesh(root: Entity, nodes: &OverlayNodes) -> bool {
    let Ok((_, Some(children), _)) = nodes.get(root) else {
        return false;
    };
    // The root's visibility is controlled by this system. Evaluate descendant
    // intent independently, including Visible overrides below a hidden holder.
    let mut stack: Vec<_> = children.iter().map(|entity| (entity, true)).collect();
    while let Some((entity, inherited)) = stack.pop() {
        let Ok((visibility, children, mesh)) = nodes.get(entity) else {
            continue;
        };
        let visible = match visibility {
            Some(&Visibility::Hidden) => false,
            Some(&Visibility::Visible) => true,
            _ => inherited,
        };
        if mesh && visible {
            return true;
        }
        if let Some(children) = children {
            stack.extend(children.iter().map(|entity| (entity, visible)));
        }
    }
    false
}

fn spawn_pre_ui_target(commands: &mut Commands, images: &mut Assets<Image>, size: UVec2, visibility: Visibility) -> PreUiTarget {
    let image = new_target_image(images, size);
    let ui_node = commands.spawn((
        Name::new("JG Camera Overlay PreUI Picture"),
        CameraOverlayPreUiNode,
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        ImageNode::new(image.clone()),
        GlobalZIndex(PRE_UI_Z_INDEX),
        Pickable::IGNORE,
        visibility,
    )).id();
    PreUiTarget { image, ui_node, size }
}

fn spawn_pre_ui_camera(commands: &mut Commands, projection: Projection, active: bool, target: Option<&PreUiTarget>) -> Entity {
    let mut camera = commands.spawn((
        Name::new("JG Camera Overlay PreUI Camera"),
        CameraOverlayPreUiCamera,
        Camera3d::default(),
        Camera {
            order: -5,
            is_active: active && target.is_some(),
            clear_color: ClearColorConfig::Custom(Color::NONE),
            ..default()
        },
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
    ));
    if let Some(target) = target {
        camera.insert(RenderTarget::Image(target.image.clone().into()));
    }
    camera.id()
}
