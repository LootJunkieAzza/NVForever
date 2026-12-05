//! Seamless doors' portal (#5771, docs/design/seamless-doors.md, plan phase 4): while a
//! Walk pair is open, a second camera draws the staged place through the doorway and the
//! main pass composites it inside the opening. Everything here is NVForever's own design
//! [design, #5771]: the original shows a loading screen at every load door.
//!
//! - **The portal camera** ([`PortalCamera`]) is the main camera carried through the pair,
//!   door A's place onto door B's ([`portal_pose`]), so every pixel through the doorway is
//!   drawn at its true depth from where the eye would stand. It draws the staged place's slot
//!   (its place, water and decal layers, and outdoors the weather's flat clouds) into an image
//!   of its own at the main view's render size ([`render_size`]), only inside the doorway's
//!   rectangle on screen ([`screen_rect`]; the whole view while the eye stands in the doorway,
//!   [`DOORWAY_DEPTH`]), with the main view's projection over the whole view (a sub view), so
//!   its pixel is the main view's pixel. Its near plane is B's plane ([`portal_clip`]): B's
//!   wall and what lies behind it are not drawn. The staged place's own lighting on it (ambient,
//!   fog, clear colour, far plane, its sun) is sky.rs's `staged_lighting`.
//! - **The composite** ([`PortalMaterial`], portal.wesl) is a quad over the whole main view on
//!   [`PORTAL_COMPOSITE_LAYER`], drawn first in its transparent phase ([`DRAWN_FIRST`]): where
//!   the pixel's ray goes through A's opening ([`OPENING_MARGIN`] wider) from its front and
//!   nothing opaque of the current place stands before it (the depth prepass), it shows the
//!   portal camera's pixel and writes the depth where the ray meets A's plane. Door A's leaf
//!   swings behind its plane, so the composite replaces it; B's swings into the room beyond and
//!   the portal camera draws it. The blended things of the current place (in no depth prepass)
//!   are all drawn after it and tested against that depth: nearer glass is drawn over the
//!   doorway, and what lies behind A's plane is not drawn in it — sorted among them by
//!   distance, as it was, the composite was drawn before a blended mesh behind the plane whose
//!   centre sorted nearer, which then lay over the room: the stain decal NVStain02
//!   (0x0010A168) on the Prospector Saloon's facade, 3 units behind door 0x0010636F's plane,
//!   showed as a mottled translucent panel over the right of the doorway seen from the right
//!   (owner report 2026-12-04).
//! - **When.** The camera and the quad exist from when a Walk pair is ready (its class final)
//!   until the staged place is released or the row is turned off; they draw while the pair
//!   shows its far side ([`shows`]), the eye is in front of the opening and some of it is on
//!   screen, the main view draws the place and the main menu does not hold the view.
//! - **Warming.** Bevy specializes a mesh's pipelines only for the views that see it, so the
//!   first frames through a newly opened door would wait for the portal view's pipelines (its
//!   own key: no multisampling, linear tonemapping, its prepass) and the composite's. From the
//!   pair's readiness the camera therefore draws, while the pair does not show its far side,
//!   the staged place from where the door's arrivals stand, looking into it, with the whole
//!   view's frustum squeezed into the picture's corner pixel, and the composite is a speck
//!   whose fragments all discard (zero opening): every mesh in that view and the quad ask for
//!   their pipelines, and almost nothing is shaded. It stops after [`WARM_MIN_FRAMES`] once no
//!   pipeline is still compiling (`pipeline_gate.rs`), or after [`WARM_CAP_SECS`]; once per
//!   staged pair (a crossing stages the pair the other way round, and warms it).
//!
//! Known limits (docs/design/seamless-doors.md): water seen through the portal shows the
//! current place's mirror image; the portal view has no haze, volumetric clouds or room
//! culling; TAA, DLSS and SGSR2 may ghost the doorway when moving fast.
//!
//! Log: `seamless: portal up for door 0x… (<dest>)`, `seamless: portal warmed for door 0x… in
//! <n> frames (<m> pipelines asked meanwhile)`, `seamless: portal down`.

use crate::fly::WorldCamera;
use crate::menu_view::holds_view;
use crate::pipeline_gate::PipelineGate;
use crate::place_layers::{PlaceSlots, Slot, PORTAL_COMPOSITE_LAYER};
use crate::world::{bevy_to_game, game_to_bevy};
use crate::upscaler::{DrawnUpscale, UpscaleDrawn};
use crate::volumetric_clouds::FLAT_CLOUD_LAYER;
use bevy::asset::{embedded_asset, RenderAssetUsages};
use bevy::camera::primitives::Frustum;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers, VisibilitySystems};
use bevy::camera::{CameraProjection, CameraUpdateSystems, Hdr, RenderTarget, SubCameraView, Viewport};
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::image::ImageSampler;
use bevy::light::SimulationLightSystems;
use bevy::math::{Affine3A, URect};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, CompareFunction, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, TextureDimension, TextureFormat, TextureUsages,
};
use bevy::shader::ShaderRef;
use bevy::transform::TransformSystems;
use fnv_world::doorway::{DoorFrame, PairClass, PairTransform};
use nvf_play::doors::Doors;
use nvf_play::main_menu::MainMenu;
use nvf_play::seamless::{Phase, SeamlessSettings, Staged, StagedPlace};

/// The camera that draws the staged place seen through the open doorway. Never a
/// `FlyCam`, `PlayerCamera` or `ReflectionCamera`.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct PortalCamera;

/// The composite quad, a child of the main camera.
#[derive(Component)]
struct PortalComposite;

/// The portal camera draws first: before the water's mirror (-1) and the main camera (0).
const ORDER: isize = -7;
/// The opening is grown by this much (game units) at its sides, top and bottom for the
/// composite and for the rectangle the portal camera draws, so its edge never shows a seam
/// [design, #5771].
pub const OPENING_MARGIN: f32 = 2.0;
/// Pixels added round the doorway's rectangle on screen [design, #5771].
pub const RECT_PAD: f32 = 2.0;
/// Less than this far in front of door A's plane (game units) and within its width, the eye
/// stands in the doorway: the portal camera draws the whole view [design, #5771].
pub const DOORWAY_DEPTH: f32 = 64.0;
/// The portal camera's near plane is B's plane while the camera is at least this far behind
/// it (game units). Nearer, the oblique projection degenerates, and only B's own wall lies
/// that close: the plain near plane is kept [design, #5771].
pub const CLIP_MIN: f32 = 2.0;
/// B's plane as the near plane is moved this far towards the camera, so B's frame is drawn
/// [design, #5771].
pub const CLIP_PULL: f32 = 1.0;
/// The composite quad stands this far beyond the main camera's near plane (game units) and
/// covers its view with this share to spare (the upscalers' sub-pixel jitter) [design, #5771].
const QUAD_BEYOND_NEAR: f32 = 1.0;
const QUAD_COVER: f32 = 1.1;
/// The composite's transparent sort bias: Bevy draws blended things in ascending order of
/// their view-space z plus the bias (farther first), so with this it is drawn before every
/// one of them, whatever the view distance (module notes) [design, #5771].
pub const DRAWN_FIRST: f32 = -1.0e9;
/// Warming (module notes) lasts at least this many frames (the render world's answers reach
/// the main world a frame or two late) and at most this long (real seconds) [design, #5771].
pub const WARM_MIN_FRAMES: u32 = 4;
pub const WARM_CAP_SECS: f32 = 3.0;
/// The composite's half size while warming (game units, before the eye): under a pixel
/// [design, #5771].
const WARM_SPECK: f32 = 1e-3;

const SHADER: &str = "embedded://nvforever/portal.wesl";

/// The `PortalParams` uniform of portal.wesl: door A's opening in Bevy space.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct PortalParams {
    /// xyz: the opening's bottom centre; w: its half width with [`OPENING_MARGIN`].
    pub origin: Vec4,
    /// xyz: the door's front normal (horizontal, towards the side the eye stands on); w: the
    /// opening's height with [`OPENING_MARGIN`].
    pub normal: Vec4,
    /// xyz: the opening's width axis; w: [`OPENING_MARGIN`] (below its bottom).
    pub across: Vec4,
}

impl PortalParams {
    fn of(f: &DoorFrame) -> PortalParams {
        let (origin, normal, across) = bevy_frame(f);
        PortalParams { origin: origin.extend(f.half_width + OPENING_MARGIN), normal: normal.extend(f.height + OPENING_MARGIN), across: across.extend(OPENING_MARGIN) }
    }
}

/// The composite's material: unlit, blended with alpha 1 (FSR's reactive mask counts its
/// pixels), drawn first among the blended things ([`DRAWN_FIRST`]), no depth test (its
/// fragment tests the depth prepass itself), writing the opening's depth where it shows, no
/// prepass, no shadows.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct PortalMaterial {
    #[uniform(0)]
    pub params: PortalParams,
    /// The portal camera's picture.
    #[texture(1)]
    #[sampler(2)]
    pub image: Handle<Image>,
}

impl Material for PortalMaterial {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
    fn depth_bias(&self) -> f32 {
        DRAWN_FIRST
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
            depth.depth_compare = Some(CompareFunction::Always);
            depth.depth_write_enabled = Some(true);
        }
        Ok(())
    }
}


/// The portal's camera, composite quad, picture and material while they exist.
#[derive(Resource, Default)]
struct Portal(Option<Parts>);

struct Parts {
    camera: Entity,
    composite: Entity,
    image: Handle<Image>,
    material: Handle<PortalMaterial>,
    warm: Warm,
}

/// The warming of the portal's pipelines for the staged pair `pair` (door, partner).
struct Warm {
    pair: (u32, u32),
    /// When it began (real seconds), and the pipelines asked for in all by then.
    began: Option<(f32, u32)>,
    /// Frames drawn warming.
    frames: u32,
    done: bool,
}

impl Warm {
    fn new(pair: (u32, u32)) -> Warm {
        Warm { pair, began: None, frames: 0, done: false }
    }
}

/// The main camera (the player's view).
type MainCamera = (WorldCamera, Without<PortalCamera>);

/// What the portal camera writes on itself each frame. `Projection::far`, `Camera::clear_color`,
/// `AmbientLight` and `DistanceFog` are the staged place's lighting's (sky.rs).
type PortalView<'a> = (&'a mut Camera, &'a mut Transform, &'a mut GlobalTransform, &'a mut Projection, &'a mut RenderLayers);

/// Whether the staged pair is a ready Walk pair: its class final (not while loading), so the
/// portal can show it and is warmed for it [design, #5771].
pub fn warms(s: &StagedPlace) -> bool {
    s.link.class == PairClass::Walk && s.phase != Phase::Loading
}

/// Whether the staged pair shows its far side through door A: a ready Walk pair ([`warms`])
/// opening or open, or with door A not back at rest closed (swinging shut behind the player,
/// or left open by a crossing; else the doorway would show what lies behind A until it shuts)
/// [design, #5771].
pub fn shows(s: &StagedPlace, doors: Option<&Doors>) -> bool {
    warms(s) && (matches!(s.phase, Phase::Opening | Phase::Open) || doors.and_then(|d| d.get(s.link.door)).is_some_and(|d| !d.motion.closed()))
}

/// The pair's map in Bevy space, `game_to_bevy ∘ map ∘ game_to_bevy⁻¹`: the game's turn about
/// +z is a turn about Bevy's +y [design, #5771].
pub fn bevy_map(map: &PairTransform) -> Affine3A {
    let shift = game_to_bevy().transform_point(Vec3::from(map.point([0.0; 3])));
    Affine3A::from_rotation_translation(Quat::from_rotation_y(map.yaw), shift)
}

/// The portal camera's pose: the main camera's, carried from door A's place to door B's.
pub fn portal_pose(main: &GlobalTransform, map: &PairTransform) -> Transform {
    Transform::from_matrix(Mat4::from(bevy_map(map)) * main.to_matrix())
}

/// The portal camera's near distance and clip plane for a camera at `pose`, `near` the main
/// camera's near distance: door B's plane (`origin`, front `normal`, Bevy space) as Bevy takes
/// a clip plane (`PerspectiveProjection::near_clip_plane`: the view-space normal pointing away
/// from the camera, then the negated distance), moved [`CLIP_PULL`] towards the camera. Bevy
/// takes a plane square to the view axis for its plain near plane and ignores its distance
/// (bevy_camera `adjust_perspective_matrix_for_clip_plane`): such a plane is the near plane at
/// that distance. While the camera is less than [`CLIP_MIN`] behind B's plane, the plain near
/// plane [design, #5771].
pub fn portal_clip(pose: &Transform, origin: Vec3, normal: Vec3, near: f32) -> (f32, Vec4) {
    let plain = |near: f32| (near, Vec4::new(0.0, 0.0, -1.0, -near));
    let to_plane = origin - pose.translation;
    if normal.dot(to_plane) < CLIP_MIN {
        return plain(near);
    }
    let to_view = pose.rotation.inverse();
    let (n, p) = (to_view * normal, to_view * to_plane);
    let w = -n.dot(p) + CLIP_PULL;
    if n.x == 0.0 && n.y == 0.0 {
        // Ahead (n.z is -1), or behind a camera looking away from it.
        return plain(if n.z < 0.0 { -w } else { near });
    }
    (near, n.extend(w))
}

/// The rectangle of a view `size` pixels large (y down) that holds the polygon `corners` (world
/// space) as `clip_from_world` projects it, `pad` pixels wider and clamped to the view: the
/// part in front of the near plane only (reverse z: depth at most 1), so corners behind the eye
/// cut it at the plane. `None` when nothing of it is on screen.
pub fn screen_rect(clip_from_world: Mat4, corners: &[Vec3; 4], size: UVec2, pad: f32) -> Option<URect> {
    let clip = corners.map(|c| clip_from_world * c.extend(1.0));
    let ahead = |v: Vec4| v.w - v.z;
    let full = size.as_vec2();
    let (mut lo, mut hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    let mut take = |v: Vec4| {
        let ndc = v.truncate().truncate() / v.w;
        let px = Vec2::new(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * full;
        (lo, hi) = (lo.min(px), hi.max(px));
    };
    for (i, &a) in clip.iter().enumerate() {
        let b = clip[(i + 1) % clip.len()];
        let (da, db) = (ahead(a), ahead(b));
        if da >= 0.0 {
            take(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            take(a + (b - a) * (da / (da - db)));
        }
    }
    let lo = (lo - pad).max(Vec2::ZERO).floor();
    let hi = (hi + pad).min(full).ceil();
    (hi.x > lo.x && hi.y > lo.y).then(|| URect::new(lo.x as u32, lo.y as u32, hi.x as u32, hi.y as u32))
}

/// The main view's render size: the upscaler's when one drew it, else the main camera's own
/// view (as last drawn: one frame late after a change).
fn render_size(drawn: Option<DrawnUpscale>, main: &Camera) -> Option<UVec2> {
    match drawn {
        Some(DrawnUpscale::Upscaled { render, .. }) => Some(render),
        Some(DrawnUpscale::Native { output, .. }) => Some(output),
        None => main.physical_viewport_size(),
    }
    .filter(|s| s.x > 0 && s.y > 0)
}

/// Door frame `f` in Bevy space: its opening's bottom centre, front normal and width axis.
fn bevy_frame(f: &DoorFrame) -> (Vec3, Vec3, Vec3) {
    let g = game_to_bevy();
    let u = f.u();
    (g.transform_point(Vec3::from(f.origin)), g.rotation * Vec3::new(f.n[0], f.n[1], 0.0), g.rotation * Vec3::new(u[0], u[1], 0.0))
}

/// The corners of `f`'s opening grown by `margin` at its sides, top and bottom (Bevy space).
fn opening_corners(f: &DoorFrame, margin: f32) -> [Vec3; 4] {
    let (w, h, g) = (f.half_width + margin, f.height + margin, game_to_bevy());
    [[w, 0.0, -margin], [-w, 0.0, -margin], [-w, 0.0, h], [w, 0.0, h]].map(|l| g.transform_point(Vec3::from(f.world(l))))
}

/// A picture for the portal camera: linear HDR, not tonemapped (the main view's post
/// processing takes the composite with the rest of its frame).
fn portal_image(size: UVec2) -> Image {
    let size = Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 };
    let mut image = Image::new_uninit(size, TextureDimension::D2, TextureFormat::Rgba16Float, RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD);
    image.texture_descriptor.usage |= TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
    image.sampler = ImageSampler::linear();
    image
}

/// What the portal draws this frame.
struct Draw {
    /// The main view's render size, the picture's.
    size: UVec2,
    /// The part of the picture the portal camera draws into.
    viewport: URect,
    /// The part of the main view's frustum it draws there (a sub view of the whole).
    view: URect,
    pose: Transform,
    near_clip_plane: Vec4,
    fov: f32,
    near: f32,
    layers: RenderLayers,
    params: PortalParams,
    /// The composite quad under the main camera.
    quad: Transform,
    /// Warming the pipelines (module notes), not drawing the doorway.
    warm: bool,
}

/// The staged place's layers on `slot`: its place, water and decal layers, and outdoors the
/// weather's flat clouds (as the water's mirror and the scope's lens draw them).
fn slot_layers(s: &StagedPlace, slot: Slot) -> RenderLayers {
    let (place, water, decal) = slot.layers();
    let layers = RenderLayers::from_layers(&[place, water, decal]);
    if s.link.dest.interior.is_none() { layers.with(FLAT_CLOUD_LAYER) } else { layers }
}

/// What the portal draws for staged place `s` on `slot` seen from the main camera (`main_gt`,
/// `p`; render size `size`); `None` while nothing of door A's opening is seen from its front.
fn plan(s: &StagedPlace, slot: Slot, main_gt: &GlobalTransform, p: &PerspectiveProjection, size: UVec2) -> Option<Draw> {
    let (near, link) = (&s.link.near, &s.link);
    let eye = main_gt.translation();
    let [across, ahead, _] = near.local(bevy_to_game(eye).to_array());
    if ahead <= 0.0 {
        return None;
    }
    let rect = if across.abs() <= near.half_width && ahead < DOORWAY_DEPTH {
        URect::new(0, 0, size.x, size.y)
    } else {
        let clip_from_world = CameraProjection::get_clip_from_view(p) * main_gt.to_matrix().inverse();
        screen_rect(clip_from_world, &opening_corners(near, OPENING_MARGIN), size, RECT_PAD)?
    };
    let pose = portal_pose(main_gt, &link.map);
    let (far_origin, far_normal, _) = bevy_frame(&link.far);
    let (portal_near, near_clip_plane) = portal_clip(&pose, far_origin, far_normal, p.near);
    let quad_at = p.near + QUAD_BEYOND_NEAR;
    let half = quad_at * (p.fov * 0.5).tan() * QUAD_COVER;
    let quad = Transform::from_xyz(0.0, 0.0, -quad_at).with_scale(Vec3::new(half * p.aspect_ratio, half, 1.0));
    let params = PortalParams::of(near);
    Some(Draw { size, viewport: rect, view: rect, pose, near_clip_plane, fov: p.fov, near: portal_near, layers: slot_layers(s, slot), params, quad, warm: false })
}

/// What the portal draws while warming (module notes): the staged place from where those
/// coming through door A arrive (its XTEL, before door B, at eye height), looking into it
/// along B's front, the whole view's frustum (the main camera's `p`, render size `size`)
/// squeezed into the picture's bottom-right pixel; the composite a speck before the eye with
/// a zero opening, so each of its fragments discards.
fn warm_plan(s: &StagedPlace, slot: Slot, p: &PerspectiveProjection, size: UVec2) -> Draw {
    let [x, y, z] = s.link.arrival.0;
    let eye = game_to_bevy().transform_point(Vec3::new(x, y, z + nvf_play::player::EYE_HEIGHT));
    let (far_origin, far_normal, _) = bevy_frame(&s.link.far);
    let pose = Transform::from_translation(eye).looking_to(far_normal, Vec3::Y);
    let (near, near_clip_plane) = portal_clip(&pose, far_origin, far_normal, p.near);
    let quad = Transform::from_xyz(0.0, 0.0, -(p.near + QUAD_BEYOND_NEAR)).with_scale(Vec3::new(WARM_SPECK, WARM_SPECK, 1.0));
    let corner = size - UVec2::ONE;
    let viewport = URect::from_corners(corner, size);
    let view = URect::new(0, 0, size.x, size.y);
    Draw { size, viewport, view, pose, near_clip_plane, fov: p.fov, near, layers: slot_layers(s, slot), params: PortalParams::default(), quad, warm: true }
}

/// Whether the main view composites the portal: its layers hold the composite's (place_layers
/// `follow`, while the row is on and it draws the place).
fn composited(layers: Option<&RenderLayers>) -> bool {
    layers.is_some_and(|l| l.intersects(&RenderLayers::layer(PORTAL_COMPOSITE_LAYER)))
}

/// The staged place and the settings row.
type KeepRes<'w> = (Option<Res<'w, Staged>>, Option<Res<'w, SeamlessSettings>>);

/// Bring the portal up (camera, picture, composite quad, material) when a Walk pair is ready
/// ([`warms`]), so it is warmed before the doors open; take it down when the staged place is
/// released or the row turned off.
#[allow(clippy::too_many_arguments)]
fn keep(
    mut commands: Commands,
    mut portal: ResMut<Portal>,
    (staged, settings): KeepRes,
    drawn: Option<Res<UpscaleDrawn>>,
    main: Query<(Entity, &Camera, &Projection), MainCamera>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<PortalMaterial>>,
) {
    let row = settings.is_some_and(|s| s.on);
    let Some(s) = staged.as_deref().and_then(|s| s.0.as_ref()).filter(|_| row) else {
        if let Some(parts) = portal.0.take() {
            commands.entity(parts.camera).try_despawn();
            commands.entity(parts.composite).try_despawn();
            info!("seamless: portal down");
        }
        return;
    };
    if portal.0.is_some() || !warms(s) {
        return;
    }
    let Ok((main_e, main_cam, Projection::Perspective(p))) = main.single() else { return };
    let size = render_size(drawn.as_deref().and_then(UpscaleDrawn::get), main_cam).unwrap_or(UVec2::ONE);
    let image = images.add(portal_image(size));
    let camera = commands
        .spawn((
            Name::new("Portal camera"),
            PortalCamera,
            Camera3d::default(),
            Camera { order: ORDER, is_active: false, ..default() },
            RenderTarget::Image(image.clone().into()),
            Hdr,
            Tonemapping::Linear,
            Msaa::Off,
            // The staged place's impact decals need the camera's depth prepass (decals.rs), as
            // the scope's lens has it.
            DepthPrepass,
            Projection::Perspective(PerspectiveProjection { fov: p.fov, near: p.near, far: p.far, ..default() }),
            crate::sky::initial_fog(),
            // The staged place's slot, from the first frame it draws (`update`).
            RenderLayers::none(),
        ))
        .id();
    let material = materials.add(PortalMaterial { params: PortalParams::of(&s.link.near), image: image.clone() });
    let composite = commands
        .spawn((
            Name::new("Portal composite"),
            PortalComposite,
            Mesh3d(meshes.add(Rectangle::new(2.0, 2.0))),
            MeshMaterial3d(material.clone()),
            Transform::default(),
            Visibility::Hidden,
            RenderLayers::layer(PORTAL_COMPOSITE_LAYER),
            // Before the eye wherever it turns.
            NoFrustumCulling,
            ChildOf(main_e),
        ))
        .id();
    portal.0 = Some(Parts { camera, composite, image, material, warm: Warm::new((s.link.door, s.link.partner)) });
    info!("seamless: portal up for door 0x{:08X} ({:?})", s.link.door, s.link.dest);
}

/// The frame's real clock and the render world's pipeline counts, for the warming.
type WarmRes<'w> = (Res<'w, Time<Real>>, Option<Res<'w, PipelineGate>>);

/// Pose, frame and switch the portal camera and the composite for this frame: drawing the
/// doorway, warming the pipelines, or off (module notes).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update(
    mut portal: ResMut<Portal>,
    (staged, settings, doors, slots): (Option<Res<Staged>>, Option<Res<SeamlessSettings>>, Option<Res<Doors>>, Res<PlaceSlots>),
    (menu, drawn): (Option<Res<MainMenu>>, Option<Res<UpscaleDrawn>>),
    (time, gate): WarmRes,
    main: Query<(&Camera, &GlobalTransform, &Projection, Option<&RenderLayers>), MainCamera>,
    mut cameras: Query<PortalView, With<PortalCamera>>,
    mut quads: Query<(&mut Transform, &mut GlobalTransform, &mut Visibility), (With<PortalComposite>, Without<PortalCamera>, Without<Camera3d>)>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<PortalMaterial>>,
) {
    let Some(parts) = portal.0.as_mut() else { return };
    let (Ok((mut camera, mut t, mut gt, mut proj, mut layers)), Ok((mut qt, mut qgt, mut shown))) = (cameras.get_mut(parts.camera), quads.get_mut(parts.composite)) else { return };
    let row = settings.is_some_and(|s| s.on) && !holds_view(menu.as_deref());
    // A ready Walk pair, the main view drawing the place and compositing, and its render size.
    let ready = match (staged.as_deref().and_then(|s| s.0.as_ref()), slots.staged, main.single()) {
        (Some(s), Some(slot), Ok((main_cam, main_gt, Projection::Perspective(p), main_layers))) if row && warms(s) && main_cam.is_active && composited(main_layers) => {
            render_size(drawn.as_deref().and_then(UpscaleDrawn::get), main_cam).map(|size| (s, slot, main_gt, p, size))
        }
        _ => None,
    };
    if let Some((s, ..)) = ready {
        let pair = (s.link.door, s.link.partner);
        if parts.warm.pair != pair {
            parts.warm = Warm::new(pair);
        }
    }
    let warming = !parts.warm.done;
    let draw = ready.and_then(|(s, slot, main_gt, p, size)| {
        let doorway = if shows(s, doors.as_deref()) { plan(s, slot, main_gt, p, size) } else { None };
        doorway.or_else(|| warming.then(|| warm_plan(s, slot, p, size))).map(|d| (d, main_gt))
    });
    let Some((d, main_gt)) = draw else {
        if camera.is_active {
            camera.is_active = false;
        }
        shown.set_if_neq(Visibility::Hidden);
        return;
    };
    if d.warm {
        let w = &mut parts.warm;
        let now = time.elapsed_secs();
        let asked = gate.as_deref().map_or(0, PipelineGate::asked);
        let (began, asked_then) = *w.began.get_or_insert((now, asked));
        w.frames += 1;
        if w.frames >= WARM_MIN_FRAMES && (gate.as_deref().map_or(0, PipelineGate::busy) == 0 || now - began >= WARM_CAP_SECS) {
            w.done = true;
            info!("seamless: portal warmed for door 0x{:08X} in {} frames ({} pipelines asked meanwhile)", w.pair.0, w.frames, asked.saturating_sub(asked_then));
        }
    }
    // The picture at the main view's render size.
    let extent = Extent3d { width: d.size.x, height: d.size.y, depth_or_array_layers: 1 };
    let resized = images.get(&parts.image).is_some_and(|i| i.texture_descriptor.size != extent);
    if resized {
        if let Some(mut image) = images.get_mut(&parts.image) {
            image.resize(extent);
        }
    }
    // Its pixel is the main view's: the doorway's rectangle of the whole view (warming, the
    // whole view in one pixel).
    if !camera.is_active {
        camera.is_active = true;
    }
    if camera.viewport.as_ref().is_none_or(|v| v.physical_position != d.viewport.min || v.physical_size != d.viewport.size()) {
        camera.viewport = Some(Viewport { physical_position: d.viewport.min, physical_size: d.viewport.size(), ..default() });
    }
    let sub = Some(SubCameraView { full_size: d.size, offset: d.view.min.as_vec2(), size: d.view.size() });
    if camera.sub_camera_view != sub {
        camera.sub_camera_view = sub;
    }
    // Written as reflection.rs writes its camera: after the transforms were propagated.
    *t = d.pose;
    *gt = GlobalTransform::from(d.pose);
    if let Projection::Perspective(p) = &mut *proj {
        (p.fov, p.near, p.near_clip_plane) = (d.fov, d.near, d.near_clip_plane);
    }
    if *layers != d.layers {
        *layers = d.layers;
    }
    if *qt != d.quad {
        *qt = d.quad;
        *qgt = main_gt.mul_transform(d.quad);
    }
    shown.set_if_neq(Visibility::Visible);
    let stale = materials.get(&parts.material).is_some_and(|m| m.params != d.params);
    // A new picture is bound again too.
    if stale || resized {
        if let Some(mut m) = materials.get_mut(&parts.material) {
            m.params = d.params;
        }
    }
}

/// The portal camera's culling frustum keeps the whole view's, not the doorway rectangle's
/// or the oblique near plane's. Two things narrow what Bevy's `update_frusta` builds from
/// the projection, and both cull meshes of the staged place the doorway shows, which draws
/// patches of the clear colour across the room (owner report 2026-12-04; with culling off
/// for the portal camera the patches went):
/// the camera update sets the projection's aspect from the camera's viewport — the
/// doorway's rectangle, a fraction of the view — so the frustum's side planes close on a
/// centred rectangle narrower than the sub view that actually draws; and the oblique near
/// plane folded into the projection leaves the near half-space a slanted plane of the
/// oblique hack's own algebra. Built again from the same projection with the whole view's
/// aspect (the sub view's full size, whose pixels the picture's are) and a plain near
/// plane, the side planes are the whole view's (a superset of the sub view's) and the near
/// half-space culls nothing in front, as it does for every camera; the oblique plane
/// itself still clips at raster time, where it is exact [design, #5771].
fn plain_frustum(mut cameras: Query<(&GlobalTransform, &Projection, &mut Frustum, &Camera), With<PortalCamera>>) {
    for (gt, projection, mut frustum, camera) in &mut cameras {
        let Projection::Perspective(p) = projection else { continue };
        let aspect = camera.sub_camera_view.as_ref().map_or(p.aspect_ratio, |s| s.full_size.x as f32 / s.full_size.y as f32);
        let whole = PerspectiveProjection { aspect_ratio: aspect, near_clip_plane: Vec4::new(0.0, 0.0, -1.0, -p.near), ..p.clone() };
        *frustum = whole.compute_frustum(gt);
    }
}

/// The portal camera and the composite (`--play` only: the staged place is nvf-play's).
pub struct PortalPlugin;

impl Plugin for PortalPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "portal.wesl");
        app.add_plugins(MaterialPlugin::<PortalMaterial>::default()).init_resource::<Portal>().add_systems(
            PostUpdate,
            (keep, update)
                .chain()
                // The main camera where it is drawn from (reflection.rs's order).
                .after(TransformSystems::Propagate)
                .before(VisibilitySystems::UpdateFrusta)
                .before(VisibilitySystems::VisibilityPropagate)
                // Cascades are built only for active cameras, and the camera's projection from
                // its viewport and sub view: switched on and set before both.
                .before(SimulationLightSystems::UpdateDirectionalLightCascades)
                .before(CameraUpdateSystems),
        );
        app.add_systems(
            PostUpdate,
            plain_frustum
                // What UpdateFrusta built from the doorway-narrowed, obliqued projection,
                // replaced before culling reads it (this frame's: after `update` set it).
                .after(update)
                .after(VisibilitySystems::UpdateFrusta)
                .before(VisibilitySystems::CheckVisibility),
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use fnv_sim::refs::LinkKind;
    use nvf_play::seamless::{DoorLink, PairSwing};
    use nvf_play::Location;


    /// The portal camera's culling frustum keeps the whole view's: Bevy's `update_frusta`
    /// builds it from the projection, whose aspect the camera update has set from the
    /// doorway's viewport (a fraction of the view) and whose oblique near plane folds a
    /// slanted half-space of its own in — both cull meshes of the staged place that the
    /// doorway shows, the clear-colour patches across the room of the owner's report
    /// (2026-12-04). [`plain_frustum`] rebuilds it from the whole view's aspect and a plain
    /// near plane.
    #[test]
    fn the_culling_frustum_keeps_the_whole_view() {
        use bevy::camera::primitives::Sphere;
        let gt = GlobalTransform::IDENTITY;
        let lens = |aspect: f32, clip: Vec4| PerspectiveProjection { fov: 75f32.to_radians(), aspect_ratio: aspect, near: 5.0, far: 100_000.0, near_clip_plane: clip };
        // A mesh at the left of the whole view, well inside the sub view that draws it.
        let seen = Sphere { center: Vec3::new(-850.0, 0.0, -1000.0).into(), radius: 5.0 };
        let whole = lens(16.0 / 9.0, Vec4::new(0.0, 0.0, -1.0, -5.0)).compute_frustum(&gt);
        assert!(whole.intersects_sphere(&seen, false), "kept by the whole view's frustum");
        // The doorway's rectangle aspect narrows what `update_frusta` builds: culled.
        let narrowed = lens(840.0 / 800.0, Vec4::new(0.0, 0.0, -1.0, -5.0)).compute_frustum(&gt);
        assert!(!narrowed.intersects_sphere(&seen, false), "culled by the doorway rectangle's aspect");
        // The oblique near plane folds its own slanted half-space in.
        let oblique = lens(16.0 / 9.0, Vec4::new(-0.68, 0.0, -0.73, -72.53));
        assert_ne!(oblique.compute_frustum(&gt).0.half_spaces[4].normal_d(), whole.0.half_spaces[4].normal_d(), "the oblique near plane leaks into the culling frustum");
    }
    fn frame(origin: [f32; 3], n: [f32; 2]) -> DoorFrame {
        DoorFrame { origin, n, half_width: 45.0, height: 210.0 }
    }

    fn to_bevy(p: [f32; 3]) -> Vec3 {
        game_to_bevy().transform_point(Vec3::from(p))
    }

    /// The main camera's projection: the game's 75° view, 16:9, near plane 5.
    fn lens() -> PerspectiveProjection {
        PerspectiveProjection { fov: 75f32.to_radians(), aspect_ratio: 16.0 / 9.0, near: 5.0, ..default() }
    }

    /// Warming squeezes the whole view into the picture's corner pixel (a pixel's sliver of the
    /// view would cull nearly everything and warm nothing), seen from the arrival before door B
    /// looking into the staged room, and the composite opens on nothing.
    #[test]
    fn warming_draws_the_whole_view_into_a_corner_pixel() {
        let (near, far) = (frame([0.0, 0.0, 0.0], [0.0, 1.0]), frame([5000.0, -2000.0, 300.0], [1.0, 0.0]));
        let room = Location { world: 0xA, interior: Some(0x11) };
        let link = DoorLink { door: 0x10, partner: 0x20, kind: LinkKind::InteriorInterior, class: PairClass::Walk, near, far, map: PairTransform::between(&near, &far), dest: room, cell: 0x11, arrival: ([5040.0, -2000.0, 300.0], 90.0) };
        let s = StagedPlace { link, phase: Phase::Ready, since: 0.0, away_since: None, swing: PairSwing::default() };
        assert!(warms(&s) && !shows(&s, None), "ready and shut: warmed, not shown");
        assert!(!warms(&StagedPlace { phase: Phase::Loading, ..s }), "not while loading");
        let d = warm_plan(&s, Slot::B, &lens(), UVec2::new(1600, 900));
        assert_eq!((d.viewport, d.view), (URect::new(1599, 899, 1600, 900), URect::new(0, 0, 1600, 900)));
        assert!(d.pose.translation.abs_diff_eq(to_bevy([5040.0, -2000.0, 300.0 + nvf_play::player::EYE_HEIGHT]), 1e-3));
        assert!(d.pose.forward().as_vec3().abs_diff_eq(Vec3::X, 1e-5), "into the room along B's front");
        // A point near the whole view's corner, 500 ahead, lies inside the camera's frustum.
        let sub = SubCameraView { full_size: UVec2::new(1600, 900), offset: d.view.min.as_vec2(), size: d.view.size() };
        let clip = CameraProjection::get_clip_from_view_for_sub(&PerspectiveProjection { near: d.near, near_clip_plane: d.near_clip_plane, ..lens() }, &sub) * Vec4::new(-600.0, 350.0, -500.0, 1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0 && (0.0..=1.0).contains(&ndc.z), "{ndc}");
        // A zero opening: the shader's first test (met from the front) fails for every pixel.
        assert_eq!(d.params.normal.truncate(), Vec3::ZERO);
    }

    /// The pair's Bevy map takes door A's opening onto B's and any point and direction as the
    /// game-space map does; a camera in front of A looking at its centre ends behind B looking
    /// at B's centre.
    #[test]
    fn the_portal_camera_follows_the_eye_through_the_pair() {
        let a = frame([1000.0, 2000.0, 50.0], [0.0, 1.0]);
        let b = frame([-300.0, 400.0, -1000.0], [0.6, -0.8]);
        let map = PairTransform::between(&a, &b);
        let m = bevy_map(&map);
        assert!(m.transform_point3(to_bevy(a.origin)).abs_diff_eq(to_bevy(b.origin), 1e-2));
        assert!(m.transform_point3(to_bevy(a.centre())).abs_diff_eq(to_bevy(b.centre()), 1e-2));
        for p in [[1050.0, 2100.0, 120.0], [900.0, 1950.0, 60.0], [0.0, 0.0, 0.0]] {
            assert!(m.transform_point3(to_bevy(p)).abs_diff_eq(to_bevy(map.point(p)), 1e-2), "{p:?}");
        }
        let v = [0.3, -0.9, 0.2];
        assert!(m.transform_vector3(game_to_bevy().rotation * Vec3::from(v)).abs_diff_eq(game_to_bevy().rotation * Vec3::from(map.dir(v)), 1e-5));
        // 100 in front of A, eye height, looking at A's centre.
        let eye = to_bevy(a.world([10.0, 100.0, 150.0]));
        let main = GlobalTransform::from(Transform::from_translation(eye).looking_at(to_bevy(a.centre()), Vec3::Y));
        let pose = portal_pose(&main, &map);
        assert!(pose.translation.abs_diff_eq(to_bevy(b.world([-10.0, -100.0, 150.0])), 1e-2), "behind B: {}", pose.translation);
        let towards = (to_bevy(b.centre()) - pose.translation).normalize();
        assert!(pose.forward().as_vec3().abs_diff_eq(towards, 1e-4), "{} against {towards}", pose.forward().as_vec3());
        assert!((pose.scale - Vec3::ONE).abs().max_element() < 1e-4);
    }

    /// The doorway's rectangle on screen: round the projected opening straight ahead; cut at
    /// the near plane and run to the screen's edge when it reaches past the eye; none behind
    /// the eye or off to the side.
    #[test]
    fn the_doorway_rectangle_holds_the_projected_opening() {
        let size = UVec2::new(1600, 900);
        let clip_from_world = CameraProjection::get_clip_from_view(&lens());
        let ahead = [Vec3::new(50.0, -100.0, -500.0), Vec3::new(-50.0, -100.0, -500.0), Vec3::new(-50.0, 100.0, -500.0), Vec3::new(50.0, 100.0, -500.0)];
        let r = screen_rect(clip_from_world, &ahead, size, RECT_PAD).expect("in view");
        for c in ahead {
            let ndc = clip_from_world.project_point3(c);
            let px = Vec2::new((ndc.x * 0.5 + 0.5) * 1600.0, (0.5 - ndc.y * 0.5) * 900.0);
            assert!(px.x - r.min.x as f32 >= RECT_PAD && r.max.x as f32 - px.x >= RECT_PAD, "{px} in {r:?}");
            assert!(px.y - r.min.y as f32 >= RECT_PAD && r.max.y as f32 - px.y >= RECT_PAD, "{px} in {r:?}");
            assert!(px.x - r.min.x as f32 <= RECT_PAD + 1.0 || r.max.x as f32 - px.x <= RECT_PAD + 1.0);
        }
        assert_eq!((r.min.x + r.max.x) / 2, 800);
        assert_eq!((r.min.y + r.max.y) / 2, 450);
        // An opening in the plane x = 30 from 500 ahead to 500 behind: the part ahead reaches
        // the screen's right edge, top and bottom.
        let past = [Vec3::new(30.0, -100.0, -500.0), Vec3::new(30.0, -100.0, 500.0), Vec3::new(30.0, 100.0, 500.0), Vec3::new(30.0, 100.0, -500.0)];
        let r = screen_rect(clip_from_world, &past, size, RECT_PAD).expect("in view");
        assert_eq!((r.max.x, r.min.y, r.max.y), (1600, 0, 900));
        let edge = (clip_from_world.project_point3(Vec3::new(30.0, 0.0, -500.0)).x * 0.5 + 0.5) * 1600.0;
        assert!((r.min.x as f32 - (edge - RECT_PAD)).abs() <= 1.0, "{} against {edge}", r.min.x);
        // Behind the eye, and off to the side.
        assert_eq!(screen_rect(clip_from_world, &ahead.map(|c| c * Vec3::new(1.0, 1.0, -1.0)), size, RECT_PAD), None);
        assert_eq!(screen_rect(clip_from_world, &ahead.map(|c| c + Vec3::X * 5000.0), size, RECT_PAD), None);
    }

    /// B's plane as the near plane: Bevy's projection with it keeps what lies beyond B's plane
    /// (and the pull's unit before it) and clips what lies between the camera and the plane,
    /// looking straight through it (a plane square to the view axis) or askew; a camera nearer
    /// the plane than `CLIP_MIN`, or in front of it, keeps the plain near plane.
    #[test]
    fn the_portal_camera_clips_at_b_s_plane() {
        // B at the origin facing Bevy's -z: the room beyond lies at z < 0.
        let b = frame([0.0, 0.0, 0.0], [0.0, 1.0]);
        let (origin, normal, _) = bevy_frame(&b);
        assert!(normal.abs_diff_eq(Vec3::NEG_Z, 1e-6));
        let at = |z: f32, turn: f32| Transform::from_xyz(0.0, 100.0, z).with_rotation(Quat::from_rotation_y(turn.to_radians()));
        for turn in [0.0, 25.0] {
            let pose = at(100.0, turn);
            let (near, plane) = portal_clip(&pose, origin, normal, 5.0);
            let clip_from_view = CameraProjection::get_clip_from_view(&PerspectiveProjection { near, near_clip_plane: plane, ..lens() });
            let drawn = |z: f32| {
                let c = clip_from_view * (pose.to_matrix().inverse() * Vec4::new(5.0, 100.0, z, 1.0));
                c.w > 0.0 && (0.0..=1.0).contains(&(c.z / c.w))
            };
            assert!(drawn(-50.0) && drawn(-2000.0), "turned {turn}: the room beyond B");
            assert!(drawn(0.5), "turned {turn}: B's frame, within the pull");
            assert!(!drawn(50.0) && !drawn(95.0), "turned {turn}: between the camera and B's plane");
        }
        let plain = (5.0, Vec4::new(0.0, 0.0, -1.0, -5.0));
        assert_eq!(portal_clip(&at(1.5, 0.0), origin, normal, 5.0), plain);
        assert_eq!(portal_clip(&at(-10.0, 0.0), origin, normal, 5.0), plain);
    }
}
