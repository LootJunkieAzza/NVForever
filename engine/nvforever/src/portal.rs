//! Seamless locations (#8713, docs/design/seamless-locations.md §5): the far
//! world through a seam gate's opening, by portal camera.
//!
//! The main view draws only the near world (the world on the main camera's
//! side of the opening; `place_layers::follow` keeps the SlotAware cameras on
//! the near slot written in [`crate::place_layers::SeamView`]). A second
//! camera, at the main camera's transform with an oblique near plane at the
//! opening, draws only the far world into an HDR texture; a quad standing in
//! the opening (on [`PORTAL_LAYER`], seen by the main camera only) writes
//! depth just behind the opening plane and shows that texture at each
//! fragment's screen position. Near-world geometry in front of the plane
//! (the gate leaves, the fences, a post) therefore occludes the quad, and
//! near-world geometry behind the plane is hidden by it: the far street is
//! seen through the opening, with the gate's own props around it.
//!
//! The template is the water mirror (`reflection.rs`): an `Rgba16Float`
//! image target at the window's physical size, `Hdr` with
//! `Tonemapping::Linear` (the texture holds linear light; the quad applies
//! the main view's tonemapping, as `distant_lights.wesl` does), the main
//! camera's fog copied each frame, its `GlobalTransform` set by hand after
//! propagation, and active only while the opening lies in the main view.
//!
//! Unlike the mirror it is not mirrored, and its clip plane is the opening's
//! own plane (the far side kept), so the far world is drawn exactly as the
//! main camera sees it through the opening: the texture lookup is by screen
//! position, with no distortion to undo.
//!
//! The current place is always the untranslated root in render space: its
//! parent is identity (`world.rs` `setup_root`), the staged seam parent
//! carries the seam offset (`world::seam_parent_transform`), and a
//! walk-through swap (`world.rs` `apply_place_swap`, seam branch) puts the
//! entered root's parent back to identity and the left root's to the reverse
//! offset. [`crate::place_layers::SeamSides`] therefore converts the staged
//! link's `near` frame (the current place's door, game space) straight to
//! Bevy space, and the same conversion is right before and after a swap.
//!
//! Parity: the portal view is a world view like the main one for what Bevy
//! builds per camera (its layers select the far slot, the sky family and the
//! flat clouds). The in-material/per-view bindings the main view carries
//! are the portal view's too: image-based light (`physical_ibl.rs`), sun
//! visibility (`sun_visibility.rs`), the RTGI volume (`rtgi_volume`),
//! skin albedo (`sss/screen.rs`), the physical aerial LUT
//! (`physical_aerial.rs`), ambient occlusion while the main camera carries
//! it (`ssao.rs`, mirrored in `view`; the occlusion and skin passes read the
//! portal's depth through [`depth_distance_terms`], as its oblique near
//! plane changes the projection's depth row), grass in the far world (its cull
//! measures far chunks through the seam offset, `grass.rs`), the main
//! camera's fog and multisampling, and the sun's shadow cascades
//! (`shadow_rate.rs`: shared whenever the portal is active, as the mirror
//! and the extra cameras share theirs on a schedule). Post effects are
//! never added to the portal camera: the quad's pixels go through the main
//! camera's post chain once (bloom, shafts, auto exposure, tonemapping,
//! image-space grade), so they must not be applied twice. The light in the air
//! is the portal view's own while it is on (`medium_air_grid.rs` `follow_portal_air`:
//! its grid on the portal's cascades, composed in this view; the main view passes
//! the opening's pixels through). The volumetric clouds are the main view's volume,
//! composed by the quad over the far view's sky ([`portal_clouds`]: while the volume draws
//! the portal stops drawing the flat cloud layers, the far-depth pass (`far.rs`, run only
//! then) puts the far world's depth into the main prepass at the opening so the medium's
//! trace marches those pixels as sky, and `portal.wesl` adds the far buffer where that
//! depth is sky). What the portal view still lacks [design: known gaps]: far water's
//! mirror reflection (the mirror camera follows the near slot);
//! the far world's terrain shadow heights (the map is made from the current world's
//! heights, `sun_heightfield.rs`); and a captured reflection cube while the
//! reflection-sky row has one (its producer is a one-camera state machine; the portal
//! gets the analytic cube, as the main view does without that row). The staged seam's
//! far world has its own distant trees,
//! imposters, distant objects and distant lights, drawn under the staged root; the
//! view-only seam has none of those layers.
//!
//! With no ready seam the camera stays inactive and the quad hidden, and
//! every layer and pipeline is as before.
//!
//! Parity aid `NVF_PORTAL_PARITY=1` [design]: the portal camera draws the
//! near slot with the main camera's layers instead of the far world, so a
//! frame compares the portal path against the direct path on the same
//! ground in the same instant (any difference across the quad's border is
//! a parity bug in the portal view). Measurement only; never set in play.
//!
//! Full-view aid `NVF_PORTAL_FULL_VIEW=1` [design]: the portal cameras draw
//! over their whole targets (no viewport, no sub-view) instead of only the
//! opening's screen rect, so the two can be compared in picture and frame
//! time. Measurement only; never set in play.
//!
//! Far-depth aid `NVF_PORTAL_FAR_DEPTH` [design]: by default the pass that puts the far world's
//! depth, normals and motion into the main view's prepass at the opening's pixels runs only
//! while the volumetric clouds draw (measured for everyone, left so: seamless-locations.md §5);
//! `0` never, `quads` writes the quads for the light in the air without the pass, `all` runs it
//! whenever a portal is on. Jitter aid `NVF_PORTAL_FOLLOW_JITTER=1` makes the portal views take
//! the main view's jitter and mip bias, scaled (far.rs `follow_jitter`); `NVF_PORTAL_JITTER_LOG=1`
//! logs them. Measurement only; never set in play.

use crate::place_layers::{Opening, PlaceSlots, SeamSides, SeamView, SeamViewSet, Slot};
mod far;
pub(crate) use far::{far_mode, far_wanted, PortalFarFrame, PortalFarOn};
use bevy::asset::{embedded_asset, RenderAssetUsages};
use bevy::camera::primitives::Frustum;
use bevy::camera::visibility::{RenderLayers, VisibilitySystems};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::light::{NotShadowCaster, NotShadowReceiver, SimulationLightSystems};
use bevy::math::Vec3;
use bevy::mesh::{Indices, Mesh, PrimitiveTopology};
use bevy::pbr::{DistanceFog, Material, MaterialPlugin, MeshMaterial3d, MaterialPipeline, MaterialPipelineKey};
use bevy::camera::{CameraProjection, CameraUpdateSystems, Hdr, RenderTarget, SubCameraView, Viewport};
use bevy::render::camera::{MipBias, TemporalJitter};
use bevy::core_pipeline::prepass::{MotionVectorPrepass, NormalPrepass};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages, AsBindGroup};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::render::render_resource::{RenderPipelineDescriptor, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;
use bevy::shape::ViewFrustum;
use bevy::transform::TransformSystems;
use bevy::window::{PrimaryWindow, WindowResized};
use bevy::image::ImageSampler;
use fnv_world::doorway::DoorFrame;
use crate::volumetric_clouds::{CloudVolumeMaterial, CloudVolumeProxy, CloudVolumeShown};

/// Render layer of the portal quad: seen by the main camera only
/// (`main.rs` `setup`), drawn by no other camera.
///
/// Free [design]: every other layer in `engine/` is named or a slot layer at
/// or below 33 (the place slots end at slot C's decal layer 33; the rooms'
/// cull layer is 29; the minigames, overlays, clouds and scope layers are
/// all ≤ 26), and no `RenderLayers::layer(..)` or `from_layers(..)` literal
/// uses 34.
pub const PORTAL_LAYER: usize = 34;

/// The portal cameras' orders: before the main camera's 0, so their textures are
/// drawn before the main view samples them. Free [design]: -1 is the water
/// mirror, -2 the minimap (and the Pip-Boy and terminal cameras), -3 the
/// blackjack, lockpicking, roulette, dialogue Pip-Boy and vigor cameras, -4
/// caravan, poker and the scope lens, -5 the camera overlays' PreUI and the
/// scope reticle, -6 the VATS highlight; -7 (the staged seam) and -8 (the
/// view-only seam, #8713 MultiSeam) are the next free orders below 0
/// (the codemod previews sit at -40 and below, in their own sessions).
const PORTAL_ORDERS: [isize; 2] = [-7, -8];

/// The tunnel beside the opening (game units) in which a camera behind the
/// plane still counts as seeing the staged world as near: past it the far
/// side is simply out of the opening's mouth [design].
const TUNNEL_SIDE: f32 = 128.0;
/// Below the opening's bottom this far, still the tunnel [design].
const TUNNEL_BELOW: f32 = 128.0;
/// Above the opening's top this far, still the tunnel [design].
const TUNNEL_ABOVE: f32 = 512.0;
/// Behind the plane this far, still the tunnel [design].
const TUNNEL_BEHIND: f32 = 1024.0;

/// The quad stands this far (game units) past the opening's sides and top
/// [design]: at a seam gate the opening is the gate model's passage
/// (`nvf_play`'s passage frame, jamb to jamb and leaf top to arch underside),
/// so the margin puts the quad's edges behind the jambs and their top behind
/// the arch, where the near gate's own solid parts hide them; the forcefield
/// rectangle it used before was narrower than the passage and its edges cut
/// visibly through the gate (owner's playtest 2026-12-19).
const QUAD_MARGIN: f32 = 24.0;
/// The quad reaches this far below the opening's bottom [design].
const QUAD_BELOW: f32 = 64.0;
/// The quad lies this far to the far side of the opening plane: the gate's
/// own geometry in the plane stays in front of it, and nothing z-fights
/// [design].
const QUAD_BEHIND: f32 = 8.0;

/// Marks a camera that draws a far world through a seam's opening: 0 the staged
/// seam's, 1 the view-only seam's (#8713 MultiSeam).
#[derive(Component)]
pub(crate) struct PortalCamera(pub u8);

/// One portal slot as [`view`] last decided it: `on` the portal camera's
/// active state, `door` the seam door it draws through (`None` with no job),
/// `rect` the screen rect it draws into (x, y, width, height in target
/// pixels; `None` the whole target).
#[derive(Default, Clone, Copy)]
pub(crate) struct PortalState {
    pub on: bool,
    pub door: Option<u32>,
    pub rect: Option<[u32; 4]>,
}

/// Both portal slots (index: 0 staged seam, 1 view-only seam) and the test
/// aids in effect. Written by [`view`] each frame it runs; read by
/// `state_json.rs` diagnostics.
#[derive(Resource, Default)]
pub(crate) struct PortalStates {
    pub slots: [PortalState; 2],
    pub parity: bool,
    pub full_view: bool,
}

/// Marks the quad that shows its portal camera's texture in the opening (same index).
#[derive(Component)]
struct PortalQuad(pub u8);

/// One portal's texture and quad material.
struct Portal {
    image: Handle<Image>,
    material: Handle<PortalMaterial>,
}

/// Both portals' textures and materials (staged seam, view-only seam), for the run.
#[derive(Resource)]
struct Portals([Portal; 2]);

/// portal.wesl `PortalClouds`: the volumetric clouds' composition over the far sky.
/// `flags`: x the view's tonemapper curve code, y 1 to add nothing, z 1 for bicubic
/// upsampling (volumetric_clouds.rs `compose_uniform`); `sky`: x the distance from which
/// depth is the dome's.
#[derive(Clone, Copy, Debug, PartialEq, bevy::render::render_resource::ShaderType)]
pub struct PortalCloudsUniform {
    pub flags: Vec4,
    pub sky: Vec4,
}

impl Default for PortalCloudsUniform {
    /// Holding: adds nothing.
    fn default() -> Self {
        PortalCloudsUniform { flags: Vec4::new(1.0, 1.0, 0.0, 0.0), sky: Vec4::new(crate::sky::SKY_DEPTH_FROM, 0.0, 0.0, 0.0) }
    }
}

/// The quad's material: the portal camera's texture, sampled by screen
/// position (portal.wesl), and the volumetric clouds' far buffer composed over
/// the far sky pixels while the volume draws ([`portal_clouds`]). Opaque,
/// double-sided, unlit; its transparency and shadow behaviour are the
/// components' (`NotShadowCaster`, `NotShadowReceiver` on the quad).
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
pub struct PortalMaterial {
    #[texture(0)]
    #[sampler(1)]
    pub texture: Option<Handle<Image>>,
    #[uniform(2)]
    pub clouds: PortalCloudsUniform,
    #[texture(3)]
    #[sampler(4)]
    pub far: Option<Handle<Image>>,
}

impl Material for PortalMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://nvforever/portal.wesl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Opaque
    }

    // Drawn in the main view's depth prepass with its depth: a mesh missing
    // from the prepass may fail the depth-equal opaque test and show grey
    // (the main camera has a `DepthPrepass`). The default prepass shaders
    // do this; only the main fragment is ours.
    fn enable_prepass() -> bool {
        true
    }

    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // Seen from either side of the opening.
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

pub struct PortalPlugin;

impl Plugin for PortalPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "portal.wesl");
        embedded_asset!(app, "portal_far.wesl");
        app.add_plugins(MaterialPlugin::<PortalMaterial>::default())
            .add_plugins(far::PortalFarPlugin)
            .init_resource::<PortalFarFrame>()
            .init_resource::<SeamView>()
            .init_resource::<PortalStates>()
            .add_systems(Startup, setup_portal)
            .add_systems(PostUpdate, resize_portal.before(SeamViewSet))
            .add_systems(
                PostUpdate,
                view.in_set(SeamViewSet)
                    .after(TransformSystems::Propagate)
                    .after(crate::underwater::underwater_fog)
                    // Cascades are built only for active cameras: switch on
                    // before that, or the renderer finds an active view
                    // without sun shadow cascades (reflection.rs).
                    .before(SimulationLightSystems::UpdateDirectionalLightCascades)
                    // `camera_system` builds the matrix the portal camera draws with
                    // from the rect and oblique projection written here: after it, this
                    // frame's; before it, a frame old under this frame's viewport.
                    .before(CameraUpdateSystems),
            )
            .add_systems(
                PostUpdate,
                // After Bevy's own, inside its set: whatever waits for the frusta gets these.
                portal_frusta
                    .in_set(VisibilitySystems::UpdateFrusta)
                    .after(bevy::camera::visibility::update_frusta)
                    .after(CameraUpdateSystems),
            )
            .add_systems(
                PostUpdate,
                // With the flat layers' move (volumetric_clouds.rs `hide_flat_layers`) in the
                // same frame, before the layers are read and the materials sent over.
                portal_clouds
                    .after(crate::volumetric_clouds::hide_flat_layers)
                    .before(bevy::asset::AssetEventSystems)
                    .before(VisibilitySystems::VisibilityPropagate),
            );
    }
}

fn texture_size(window: &Window) -> Extent3d {
    Extent3d {
        width: window.physical_width().max(1),
        height: window.physical_height().max(1),
        depth_or_array_layers: 1,
    }
}

/// The layers the portal camera draws in: the far slot's place, water and
/// decal layers, the player's arms and seen body, and the flat clouds (while the
/// volumetric clouds draw, [`portal_clouds`] takes the flat clouds' layer off and the quad
/// composes the volume over the far sky instead).
fn portal_layers(far: Slot) -> RenderLayers {
    crate::place_layers::twin(far, &RenderLayers::from_layers(&[0, 1, 12])).union(&RenderLayers::from_layers(&[
        crate::sky::ARMS_LAYER,
        crate::sky::BODY_LAYER,
        crate::volumetric_clouds::FLAT_CLOUD_LAYER,
    ]))
}

/// The quad's rectangle in its local frame: x along the opening's width,
/// y from the opening's bottom, in the local plane z = 0.
fn rect_mesh(half_width: f32, height: f32) -> Mesh {
    let hw = half_width + QUAD_MARGIN;
    let top = height + QUAD_MARGIN;
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[-hw, -QUAD_BELOW, 0.0], [hw, -QUAD_BELOW, 0.0], [hw, top, 0.0], [-hw, top, 0.0]],
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; 4]);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
    mesh.insert_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]));
    mesh
}

fn setup_portal(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<PortalMaterial>>,
    window: Query<&Window, With<PrimaryWindow>>,
) {
    let size = window.single().map(texture_size).unwrap_or(Extent3d { width: 640, height: 400, depth_or_array_layers: 1 });
    let mut portals = Vec::new();
    for idx in 0..2u8 {
        // Linear HDR, not tonemapped, as the mirror's: the quad applies the main
        // view's tonemapping to it in the main pass.
        let mut image = Image::new_uninit(
            size,
            TextureDimension::D2,
            TextureFormat::Rgba16Float,
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.usage |= TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
        image.sampler = ImageSampler::linear();
        let image = images.add(image);
        let material = materials.add(PortalMaterial { texture: Some(image.clone()), ..default() });
        commands.spawn((
            Name::new(if idx == 0 { "Portal camera" } else { "View portal camera" }),
            PortalCamera(idx),
            Camera3d::default(),
            Camera { order: PORTAL_ORDERS[idx as usize], is_active: false, ..default() },
            RenderTarget::Image(image.clone().into()),
            Hdr,
            Tonemapping::Linear,
            // Copied from the main camera in `view` when it differs; off until then.
            Msaa::Off,
            bevy::core_pipeline::prepass::DepthPrepass,
            Projection::Perspective(PerspectiveProjection::default()),
            crate::sky::initial_fog(),
            // The far slot's layers (rewritten in `view` when the far slot is known);
            // not `SlotAware`: the portal camera never follows a slot, it is given
            // the far one.
            portal_layers(Slot::A),
        ));
        commands.spawn((
            Name::new(if idx == 0 { "Portal quad" } else { "View portal quad" }),
            PortalQuad(idx),
            Mesh3d(meshes.add(rect_mesh(1.0, 1.0))),
            MeshMaterial3d(material.clone()),
            Transform::IDENTITY,
            Visibility::Hidden,
            RenderLayers::layer(PORTAL_LAYER),
            NotShadowCaster,
            NotShadowReceiver,
        ));
        portals.push(Portal { image, material });
    }
    let mut it = portals.into_iter();
    commands.insert_resource(Portals([it.next().expect("two portals"), it.next().expect("two portals")]));
}

/// A new window size makes the portal texture anew at its size; the quad's
/// material is marked changed, or it would keep sampling the old size
/// (`resize_reflection`).
fn resize_portal(
    mut resized: MessageReader<WindowResized>,
    window: Query<&Window, With<PrimaryWindow>>,
    portal: Option<Res<Portals>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<PortalMaterial>>,
) {
    if resized.read().last().is_none() {
        return;
    }
    let (Ok(window), Some(p)) = (window.single(), portal) else { return };
    let size = texture_size(window);
    for p in &p.0 {
        if let Some(mut img) = images.get_mut(&p.image) {
            if img.texture_descriptor.size != size {
                img.resize(size);
                if let Some(mut m) = materials.get_mut(&p.material) {
                    m.texture = Some(p.image.clone());
                }
            }
        }
    }
}

/// The direction away from the camera, into the far side: with the near
/// world the current one, from the opening into the staged world
/// (`-normal`); against it, back into the current world (`+normal`).
/// `normal` points towards the current place's side.
fn far_dir(normal: Vec3, near_is_current: bool) -> Vec3 {
    if near_is_current { -normal } else { normal }
}

/// The seam door's opening (`link.near`, the current place's door, game
/// space) in Bevy space: the current place is the untranslated root (module
/// notes), so the conversion is `game_to_bevy` on the origin and the vectors
/// (the game's xy plane becomes Bevy's xz, turned: `(x, y, 0)` game is
/// `(x, 0, -y)` Bevy).
fn opening_bevy(frame: &DoorFrame) -> Opening {
    let t = crate::world::game_to_bevy();
    Opening {
        origin: t.transform_point(Vec3::new(frame.origin[0], frame.origin[1], frame.origin[2])),
        normal: t.transform_vector(Vec3::new(frame.n[0], frame.n[1], 0.0)),
        right: t.transform_vector(Vec3::new(frame.u()[0], frame.u()[1], 0.0)),
        half_width: frame.half_width,
        height: frame.height,
    }
}

/// Which slot is near the main camera: within the opening's tunnel
/// ([`TUNNEL_SIDE`], [`TUNNEL_BELOW`], [`TUNNEL_ABOVE`], [`TUNNEL_BEHIND`]
/// behind the plane) the camera is on the staged side of the plane, so the
/// staged world is near and the current far; anywhere else the current
/// world is near. Geometric each frame, so a lagging third-person camera
/// and the walk-through swap both come out right [design].
fn sides(opening: &Opening, current: Slot, staged: Slot, cam_pos: Vec3) -> (Slot, Slot) {
    let l = opening.local(cam_pos);
    let tunnel = l.x.abs() <= opening.half_width + TUNNEL_SIDE
        && l.z >= -TUNNEL_BELOW
        && l.z <= opening.height + TUNNEL_ABOVE
        && l.y >= -TUNNEL_BEHIND
        && l.y < 0.0;
    if tunnel { (staged, current) } else { (current, staged) }
}

/// The oblique near clip plane, in view space: the plane through `origin`
/// with the world normal pointing away from the camera into the far side
/// (kept side), `w = -(n · Q)` clamped so the plane never lies through or
/// behind the eye. An exactly forward normal `n_v` of `(0, 0, -1)` is
/// nudged and renormalised: Bevy 0.20.1's
/// `adjust_perspective_matrix_for_clip_plane` returns early for it and no
/// clipping would happen.
fn clip_plane(origin: Vec3, normal_away: Vec3, cam_pos: Vec3, cam_rotation: Quat, near: f32) -> Vec4 {
    let mut n_v = cam_rotation.inverse() * normal_away;
    let w = -normal_away.dot(origin - cam_pos).max(near * 1.01);
    if n_v.x == 0.0 && n_v.y == 0.0 {
        n_v.x = 1e-6;
        n_v = n_v.normalize();
    }
    n_v.extend(w)
}

/// How a view's depth values turn back into view distances (`-z`, game units)
/// at the pixels of its target: `distance = t.w / (depth - t.x px - t.y py - t.z)`
/// at the pixel centred at (px, py) (target pixels, y down), for a perspective
/// `clip_from_view` drawn into `viewport` (x, y, width, height in those
/// pixels). Bevy's reverse-Z projection has the depth row (0, 0, 0, near):
/// `t = (0, 0, 0, near)`, `distance = near / depth`, which the screen-space
/// passes take for granted. A portal camera's oblique near plane
/// ([`clip_plane`]; Bevy 0.20.1 `adjust_perspective_matrix_for_clip_plane`)
/// makes the row `(0, 0, -1, 0) - a c`: its depth is 1 on the gate plane and
/// depends on where on the screen a point lies, so `near / depth` put the
/// whole far street a few units from the eye (ssao.wesl `depth_at`,
/// sss_screen.wesl `view_distance`).
pub(crate) fn depth_distance_terms(clip_from_view: Mat4, viewport: Vec4) -> Vec4 {
    let m = clip_from_view;
    let row = m.row(2);
    if row.x == 0.0 && row.y == 0.0 && row.z == 0.0 {
        return Vec4::new(0.0, 0.0, 0.0, row.w);
    }
    // depth = row · (x, y, -dist, 1) / dist = row.x X + row.y Y - row.z + row.w / dist,
    // with X = x / dist, Y = y / dist on the pixel's ray. A perspective matrix's x and y
    // rows give ndc.x = m00 X - m02 and ndc.y = m11 Y - m12; the viewport gives a pixel's ndc.
    let (m00, m02, m11, m12) = (m.x_axis.x, m.z_axis.x, m.y_axis.y, m.z_axis.y);
    let (ax, bx) = (2.0 / (viewport.z * m00), (m02 - 1.0 - 2.0 * viewport.x / viewport.z) / m00);
    let (ay, by) = (-2.0 / (viewport.w * m11), (m12 + 1.0 + 2.0 * viewport.y / viewport.w) / m11);
    Vec4::new(row.x * ax, row.y * ay, row.x * bx + row.y * by - row.z, row.w)
}

/// The quad's four corners in Bevy space (bottom left, bottom right, top
/// right, top left along the opening's width and up).
fn quad_corners(opening: &Opening, near_is_current: bool) -> [Vec3; 4] {
    let base = opening.origin + far_dir(opening.normal, near_is_current) * QUAD_BEHIND;
    let hw = opening.half_width + QUAD_MARGIN;
    let top = opening.height + QUAD_MARGIN;
    [
        base - opening.right * hw + Vec3::Y * (-QUAD_BELOW),
        base + opening.right * hw + Vec3::Y * (-QUAD_BELOW),
        base + opening.right * hw + Vec3::Y * top,
        base - opening.right * hw + Vec3::Y * top,
    ]
}

/// The pixel rect `(position, size)` of `corners` in a `width` x `height`
/// target, from the main camera's `clip_from_world`: the corners' NDC
/// bounding box clamped to `[-1, 1]^2`, converted top-left-origin and
/// rounded outward (floor the min, ceil the max) so every covered pixel
/// is inside. `None` when any corner lies on or behind the camera plane
/// (`w <= 0`), the projection degenerates (a non-finite NDC), or the
/// clamped box is smaller than a pixel: the caller then leaves the
/// portal camera's viewport unset and renders the full target, rather
/// than clamping garbage into a rect.
fn quad_screen_rect(clip_from_world: Mat4, corners: &[Vec3; 4], width: u32, height: u32) -> Option<(UVec2, UVec2)> {
    if width == 0 || height == 0 {
        return None;
    }
    let mut lo = Vec2::splat(f32::INFINITY);
    let mut hi = Vec2::splat(f32::NEG_INFINITY);
    for corner in corners {
        let clip = clip_from_world * corner.extend(1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if !ndc.is_finite() {
            return None;
        }
        lo = lo.min(ndc.truncate());
        hi = hi.max(ndc.truncate());
    }
    let (w, h) = (width as f32, height as f32);
    let x0 = (((lo.x.clamp(-1.0, 1.0) + 1.0) * 0.5 * w).floor().clamp(0.0, w)) as u32;
    let x1 = (((hi.x.clamp(-1.0, 1.0) + 1.0) * 0.5 * w).ceil().clamp(0.0, w)) as u32;
    // NDC y points up; pixel rows run from the top.
    let y0 = (((1.0 - hi.y.clamp(-1.0, 1.0)) * 0.5 * h).floor().clamp(0.0, h)) as u32;
    let y1 = (((1.0 - lo.y.clamp(-1.0, 1.0)) * 0.5 * h).ceil().clamp(0.0, h)) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some((UVec2::new(x0, y0), UVec2::new(x1 - x0, y1 - y0)))
}

/// The quad's transform: its local x along the opening's width, its local y
/// up, its plane pushed to the far side by [`QUAD_BEHIND`].
fn quad_transform(opening: &Opening, near_is_current: bool) -> Transform {
    let centre = opening.origin + far_dir(opening.normal, near_is_current) * QUAD_BEHIND;
    let z_axis = opening.right.cross(Vec3::Y);
    Transform::from_matrix(Mat4::from_cols(
        opening.right.extend(0.0),
        Vec3::Y.extend(0.0),
        z_axis.extend(0.0),
        centre.extend(1.0),
    ))
}

/// Test aid `NVF_PORTAL_PARITY=1`: the portal camera draws the near world
/// with the main camera's layers (module notes), for measuring the portal
/// path against the direct one in one frame.
fn parity_aid() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("NVF_PORTAL_PARITY").is_ok_and(|v| v == "1"));
    *ON
}

/// Test aid `NVF_PORTAL_FULL_VIEW=1`: the portal cameras draw their whole
/// targets, not only the opening's screen rect (module notes).
fn full_view_aid() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("NVF_PORTAL_FULL_VIEW").is_ok_and(|v| v == "1"));
    *ON
}

/// The portal camera's layers under the parity aid: the main camera's, less
/// the quad's own layer (the texture must not draw the quad that samples
/// it) and the volumetric clouds' layer (that volume is the main view's
/// pass, not a mesh the portal camera could draw).
fn parity_layers(main: &RenderLayers) -> RenderLayers {
    main.iter()
        .filter(|&l| l != PORTAL_LAYER && l != crate::volumetric_clouds::VOLUME_LAYER)
        .collect()
}

/// Whether `door` is a member of a seam pair.
fn is_seam_door(door: u32) -> bool {
    nvf_play::seamless::seam::SEAM_DOORS.iter().any(|&(a, b)| door == a || door == b)
}

/// The portal each frame (module notes): write [`SeamView`], place the quad,
/// and switch the portal camera at the main camera's transform with the
/// opening's oblique clip while the opening is in the main view.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn view(
    mut commands: Commands,
    staged: Option<Res<nvf_play::seamless::Staged>>,
    slots: Res<PlaceSlots>,
    mut seam_view: ResMut<SeamView>,
    mut portal_states: ResMut<PortalStates>,
    mut far_frame: ResMut<PortalFarFrame>,
    script: Option<Res<nvf_play::script::ScriptState>>,
    staged_view: Option<Res<crate::world::StagedView>>,
    (view_streamer, staged_streamer, volume_shown): (Option<Res<crate::world::ViewStreamer>>, Option<Res<crate::world::StagedStreamer>>, Option<Res<CloudVolumeShown>>),
    main: Query<(Entity, &Camera, &GlobalTransform, &Projection, &DistanceFog, &Msaa, Option<&RenderLayers>, Option<&crate::ssao::AmbientOcclusion>, Option<&TemporalJitter>, Option<&MipBias>, Has<NormalPrepass>, Has<MotionVectorPrepass>), (crate::fly::WorldCamera, Without<PortalCamera>, Without<PortalQuad>)>,
    mut portal: Query<
        (Entity, &PortalCamera, &mut Camera, &mut Transform, &mut GlobalTransform, &mut Projection, &mut DistanceFog, &mut RenderLayers, &mut Msaa, Option<&mut crate::ssao::AmbientOcclusion>, Option<&mut TemporalJitter>, Option<&mut MipBias>, Has<NormalPrepass>, Has<MotionVectorPrepass>),
        (With<PortalCamera>, Without<PortalQuad>),
    >,
    mut quad: Query<(&PortalQuad, &mut Visibility, &mut Transform, &mut GlobalTransform, &mut Mesh3d), (With<PortalQuad>, Without<PortalCamera>)>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut meshes: ResMut<Assets<Mesh>>,
    (mut mesh_keys, mut parity_logged, mut full_view_logged, mut far_logged): (Local<[Option<(u32, u32, u32)>; 2]>, Local<bool>, Local<bool>, Local<bool>),
) {
    let _span = info_span!("portal::view").entered();
    let main_entity = main.iter().next().map(|(e, ..)| e);
    let main = main.single().ok().map(|(e, c, gt, p, fog, msaa, layers, ao, jitter, bias, normal, motion)| {
        let _ = e;
        let persp = match p {
            Projection::Perspective(p) => Some(p.clone()),
            _ => None,
        };
        let clip_from_world = persp.as_ref().map(|p| p.get_clip_from_view() * gt.to_matrix().inverse());
        (c.is_active, *gt, persp, fog.clone(), *msaa, clip_from_world, layers.cloned(), ao.copied(), jitter.is_some(), bias.is_some(), normal, motion)
    });
    // Last frame's `CloudVolumeShown` (this system runs before the volume's own decision): by default
    // the quads whenever a portal is on (the light in the air's openings) and the pass only while
    // the volumetric clouds draw.
    let (far_quads, far_pass) = far_wanted(far_mode(), volume_shown.as_deref().is_some_and(|s| s.0));
    far_frame.main = main_entity;
    far_frame.pass = far_pass;
    far_frame.quads = [None, None];
    far_frame.views = [None, None];
    far_frame.normals = main.as_ref().is_some_and(|m| m.10);
    far_frame.motion = main.as_ref().is_some_and(|m| m.11);
    let cam_pos = main.as_ref().map_or(Vec3::ZERO, |m| m.1.translation());
    // The portal target's physical size (`texture_size`, as at setup/resize):
    // the space the quad's screen rect is computed in.
    let target_size = window.single().ok().map(texture_size);

    // The staged seam drawable, as in `nvf_play::seamless::seam::walk_through` less its
    // physics wait: the staged place through a seam door, both slots live, and the row
    // in effect (`Game::seams.active`, written by staging from the row and Seamless
    // doors). Ready (render and physics in), or already drawn: a seam handed over from
    // the view-only copy (`world::promote_view`) stands settled while nvf-play stages
    // its physics anew, and its gate must show the far world through that wait too,
    // not the near world's terrain beyond the wall [design, #8713 MultiSeam].
    let seams_active = script.as_deref().and_then(|s| s.rt.as_ref()).is_some_and(|rt| rt.game.seams.active);
    let ready = staged.as_deref().and_then(|s| s.place.as_ref()).filter(|p| {
        let drawn = staged_streamer.as_deref().is_some_and(|s| s.0.settled && s.0.world == p.link.dest.world);
        (p.phase == nvf_play::seamless::Phase::Ready || drawn) && is_seam_door(p.link.door) && slots.seam && slots.staged.is_some() && seams_active
    });
    let sides_primary = ready.map(|p| {
        let opening = opening_bevy(&p.link.near);
        let (near, far) = sides(&opening, slots.current, slots.staged.unwrap(), cam_pos);
        SeamSides { opening, near, far }
    });
    // [`SeamView`] stays the staged seam's (the cameras that go with the player and the
    // straddle band follow it); the view-only seam has no such following [design, #8713].
    if seam_view.0 != sides_primary {
        seam_view.0 = sides_primary;
    }

    // Active iff the main camera is active with a perspective projection and the
    // quad's corners lie in its view.
    let active_of = |s: &SeamSides| -> (bool, &'static str) {
        match &main {
            Some(m) if m.0 && m.2.is_some() => {
                let corners = quad_corners(&s.opening, s.near == slots.current);
                if m.5.is_some_and(|clip| crate::reflection::polygon_in_view(clip, &corners)) { (true, "") } else { (false, "opening out of view") }
            }
            Some(m) if !m.0 => (false, "main camera inactive"),
            Some(_) => (false, "main camera has no perspective projection"),
            None => (false, "main camera inactive"),
        }
    };
    let mut jobs: Vec<(u8, u32, SeamSides, bool, &'static str)> = Vec::new();
    if let (Some(p), Some(s)) = (ready, &sides_primary) {
        let (a, r) = active_of(s);
        jobs.push((0, p.link.door, *s, a, r));
    }
    // The view-only seam (#8713 MultiSeam): its copy settled, drawn through its own
    // opening by the second portal. While the staged seam for the same door is ready
    // the first portal has it and this one stands down (the hand-over's seam).
    if slots.seam && seams_active {
        if let (Some(vs), Some(vstream), Some(view_slot)) = (staged_view.as_deref(), view_streamer.as_deref(), slots.view) {
            if let Some(link) = vs.link.filter(|l| is_seam_door(l.door)) {
                if vstream.0.settled && ready.map(|p| p.link.door) != Some(link.door) {
                    let opening = opening_bevy(&link.near);
                    let (near, far) = sides(&opening, slots.current, view_slot, cam_pos);
                    let s = SeamSides { opening, near, far };
                    let (a, r) = active_of(&s);
                    jobs.push((1, link.door, s, a, r));
                }
            }
        }
    }
    portal_states.parity = parity_aid();
    portal_states.full_view = full_view_aid();
    // `rect` is filled by the camera loop below, which decides it.
    portal_states.slots = [0, 1].map(|idx| {
        jobs.iter()
            .find(|(i, _, _, _, _)| *i == idx)
            .map_or_else(PortalState::default, |(_, door, _, active, _)| PortalState { on: *active, door: Some(*door), rect: None })
    });

    for (qidx, mut vis, mut qt, mut qgt, mut qmesh) in &mut quad {
        let job = jobs.iter().find(|(i, _, _, _, _)| *i == qidx.0);
        if let Some((_, door, s, _, _)) = job {
            let tf = quad_transform(&s.opening, s.near == slots.current);
            *qt = tf;
            *qgt = GlobalTransform::from(tf);
            let key = (*door, s.opening.half_width.to_bits(), s.opening.height.to_bits());
            let slot = &mut mesh_keys[qidx.0 as usize];
            if *slot != Some(key) {
                *slot = Some(key);
                qmesh.0 = meshes.add(rect_mesh(s.opening.half_width, s.opening.height));
            }
        }
        let want_vis = if job.is_some_and(|j| j.3) { Visibility::Visible } else { Visibility::Hidden };
        if *vis != want_vis {
            *vis = want_vis;
        }
    }

    for (pentity, pidx, mut pcamera, mut ptransform, mut pgt, mut pproj, mut pfog, mut players, mut pmsaa, mut pao, mut pjitter, mut pbias, pnormal, pmotion) in &mut portal {
        let job = jobs.iter().find(|(i, _, _, _, _)| *i == pidx.0).copied();
        if job.is_some() && full_view_aid() && !*full_view_logged {
            *full_view_logged = true;
            info!("portal: full-view aid on (NVF_PORTAL_FULL_VIEW=1): drawing the whole target, not the opening's screen rect");
        }
        if let Some((_, _, s, _, _)) = job {
            let want = if pidx.0 == 0 && parity_aid() {
                if !*parity_logged {
                    *parity_logged = true;
                    info!("portal: parity aid on (NVF_PORTAL_PARITY=1): drawing the near world with the main camera's layers");
                }
                main.as_ref().and_then(|m| m.6.as_ref()).map(parity_layers).unwrap_or_else(|| portal_layers(s.near))
            } else {
                portal_layers(s.far)
            };
            // The flat clouds' layer is [`portal_clouds`]'s to give and take, in step with the
            // volume; kept as it stands here.
            let flat = RenderLayers::layer(crate::volumetric_clouds::FLAT_CLOUD_LAYER);
            let want = if players.intersects(&flat) { want } else { want.without(crate::volumetric_clouds::FLAT_CLOUD_LAYER) };
            if *players != want {
                *players = want;
            }
        }
        if let Some(m) = &main {
            if *pmsaa != m.4 {
                *pmsaa = m.4;
            }
        }
        // The main view's temporal jitter and mip bias, as with its ambient occlusion:
        // the render world scales them to the portal target each frame (far.rs).
        match (main.as_ref().is_some_and(|m| m.8), pjitter.as_deref_mut()) {
            (true, None) => { commands.entity(pentity).insert(TemporalJitter::default()); }
            (false, Some(_)) => { commands.entity(pentity).remove::<TemporalJitter>(); }
            _ => {}
        }
        match (main.as_ref().is_some_and(|m| m.9), pbias.as_deref_mut()) {
            (true, None) => { commands.entity(pentity).insert(MipBias(0.0)); }
            (false, Some(_)) => { commands.entity(pentity).remove::<MipBias>(); }
            _ => {}
        }
        match (main.as_ref().is_some_and(|m| m.10), pnormal) {
            (true, false) => { commands.entity(pentity).insert(NormalPrepass); }
            (false, true) => { commands.entity(pentity).remove::<NormalPrepass>(); }
            _ => {}
        }
        match (main.as_ref().is_some_and(|m| m.11), pmotion) {
            (true, false) => { commands.entity(pentity).insert(MotionVectorPrepass); }
            (false, true) => { commands.entity(pentity).remove::<MotionVectorPrepass>(); }
            _ => {}
        }
        // The main view's ambient occlusion (see the module notes): each portal
        // camera carries the same component while the main camera does.
        match (main.as_ref().and_then(|m| m.7), pao.as_deref_mut()) {
            (Some(ao), None) => {
                commands.entity(pentity).insert(ao);
            }
            (Some(ao), Some(p)) if p.level() != ao.level() => {
                *p = ao;
            }
            (None, Some(_)) => {
                commands.entity(pentity).remove::<crate::ssao::AmbientOcclusion>();
            }
            _ => {}
        }
        let (active, reason) = job.map_or((false, "no ready seam"), |j| (j.3, j.4));
        if pcamera.is_active != active {
            pcamera.is_active = active;
            if active {
                if let Some((_, door, s, _, _)) = job {
                    info!("portal: on (door 0x{door:08X}, far slot {:?})", s.far);
                }
            } else {
                info!("portal: off ({reason})");
            }
        }
        // Render only into the opening's screen rect: the quad's corners
        // projected by the main camera's `clip_from_world` (captured above)
        // give the rect in the portal target's physical size. `sub_camera_view`
        // carries the same rect as a sub-view of the full target: Bevy's camera
        // system recomputes the projection aspect from the viewport size, and
        // the sub-view's clip (from the full size, oblique plane included)
        // keeps each pixel holding the far world the main camera sees at that
        // screen position, so `portal.wesl`'s sampling is unchanged. Inactive,
        // under the full-view aid, or a corner behind the camera
        // (`quad_screen_rect`'s guard): both stay `None` and the camera
        // renders the full target.
        let rect = if active && !full_view_aid() {
            match (job, &main, target_size) {
                (Some((_, _, s, _, _)), Some(m), Some(size)) => m.5.and_then(|clip| {
                    let corners = quad_corners(&s.opening, s.near == slots.current);
                    quad_screen_rect(clip, &corners, size.width, size.height)
                }),
                _ => None,
            }
        } else {
            None
        };
        portal_states.slots[usize::from(pidx.0)].rect = rect.map(|(pos, size)| [pos.x, pos.y, size.x, size.y]);
        // With no rect (a corner behind the camera: it stands at the opening) the portal draws its whole
        // target and the far pass clips the quad to the near plane, so the walk-through's last frames
        // before the portal goes off keep the far world's depth.
        if active {
            far_frame.views[usize::from(pidx.0)] = Some(pentity);
        }
        if active && far_quads {
            if far_pass && !*far_logged {
                *far_logged = true;
                info!("portal: far depth on ({:?}): the near road's prepass carries the far world's depth at the opening", far_mode());
            }
            if let (Some((_, _, s, _, _)), Some(m)) = (job, &main) {
                let rot_inv = m.1.compute_transform().rotation.inverse();
                let corners = quad_corners(&s.opening, s.near == slots.current).map(|c| rot_inv * (c - m.1.translation()));
                far_frame.quads[usize::from(pidx.0)] = Some((pentity, corners));
            }
        }
        match (rect, target_size) {
            (Some((pos, size)), Some(target)) => {
                let same_viewport = pcamera.viewport.as_ref().is_some_and(|v| v.physical_position == pos && v.physical_size == size && v.depth.start == 0.0 && v.depth.end == 1.0);
                if !same_viewport {
                    pcamera.viewport = Some(Viewport { physical_position: pos, physical_size: size, ..default() });
                }
                let sub = SubCameraView { full_size: UVec2::new(target.width, target.height), offset: pos.as_vec2(), size };
                if pcamera.sub_camera_view != Some(sub) {
                    pcamera.sub_camera_view = Some(sub);
                }
            }
            _ => {
                if pcamera.viewport.is_some() {
                    pcamera.viewport = None;
                }
                if pcamera.sub_camera_view.is_some() {
                    pcamera.sub_camera_view = None;
                }
            }
        }
        let (Some((_, _, s, _, _)), Some(m)) = (job, &main) else { continue };
        if !active {
            continue;
        }
        let Some(p) = &m.2 else { continue };
        let cam_rotation = m.1.compute_transform().rotation;
        *ptransform = m.1.compute_transform();
        *pgt = GlobalTransform::from(*ptransform);
        let normal_away = far_dir(s.opening.normal, s.near == slots.current);
        *pproj = Projection::Perspective(PerspectiveProjection {
            near_clip_plane: clip_plane(s.opening.origin, normal_away, m.1.translation(), cam_rotation, p.near),
            ..p.clone()
        });
        *pfog = m.3.clone();
    }
}

/// The volumetric clouds through the opening (module notes). While the volume draws in the
/// main view ([`CloudVolumeShown`]) and a portal's far depth is in the main prepass at its
/// opening (this frame's quad, and the far pass drew it in the last frame it ran), the portal
/// camera stops drawing the flat cloud layers and the quad composes the far buffer over the far
/// sky; otherwise the camera keeps them and the quad adds nothing. One decision per portal,
/// made after `hide_flat_layers` has moved the flat layers for the main view, so the opening
/// never shows both clouds or neither in a frame [design].
#[allow(clippy::type_complexity)]
fn portal_clouds(
    shown: Option<Res<CloudVolumeShown>>,
    frame: Res<PortalFarFrame>,
    proxy: Query<&MeshMaterial3d<CloudVolumeMaterial>, With<CloudVolumeProxy>>,
    volume: Option<Res<Assets<CloudVolumeMaterial>>>,
    portals: Option<Res<Portals>>,
    mut materials: ResMut<Assets<PortalMaterial>>,
    mut cameras: Query<(&PortalCamera, &mut RenderLayers)>,
) {
    let source = proxy.single().ok().and_then(|m| volume.as_deref()?.get(&m.0));
    let drawing = shown.is_some_and(|s| s.0);
    let flat = RenderLayers::layer(crate::volumetric_clouds::FLAT_CLOUD_LAYER);
    for (camera, mut layers) in &mut cameras {
        let i = usize::from(camera.0);
        let compose = drawing
            && source.is_some()
            && frame.quads[i].is_some()
            && frame.ran[i].load(std::sync::atomic::Ordering::Relaxed);
        if compose == layers.intersects(&flat) {
            *layers = if compose {
                layers.clone().without(crate::volumetric_clouds::FLAT_CLOUD_LAYER)
            } else {
                layers.clone().with(crate::volumetric_clouds::FLAT_CLOUD_LAYER)
            };
        }
        let Some(portals) = portals.as_deref() else { continue };
        let (want, far) = match source {
            Some(s) if compose => (
                PortalCloudsUniform { flags: Vec4::new(s.params.flags.x, 0.0, s.params.flags.z, 0.0), ..default() },
                s.far.clone(),
            ),
            Some(s) => (PortalCloudsUniform::default(), s.far.clone()),
            None => (PortalCloudsUniform::default(), None),
        };
        let id = &portals.0[i].material;
        if materials.get(id).is_some_and(|m| m.clouds != want || m.far != far) {
            if let Some(mut m) = materials.get_mut(id) {
                m.clouds = want;
                m.far = far;
            }
        }
    }
}

/// The frustum of what `clip_from_view` draws from `camera`, built as Bevy's
/// `compute_frustum` builds one from a projection.
fn drawn_frustum(clip_from_view: Mat4, camera: &GlobalTransform, far: f32) -> Frustum {
    Frustum(ViewFrustum::from_clip_from_world_custom_far(
        &(clip_from_view * camera.affine().inverse()),
        &camera.translation(),
        &camera.back(),
        far,
    ))
}

/// Bevy's `update_frusta` builds a camera's [`Frustum`] from the centred
/// `get_clip_from_view` at the viewport's aspect, not from the sub-view: under
/// an off-centre screen rect it culls the wrong volume (what is seen only
/// through the rect dropped, its lights left out of the clusters). Rebuild each
/// portal camera's from the sub-view matrix it draws with; without a sub-view
/// Bevy's is already right.
fn portal_frusta(mut cameras: Query<(&Camera, &GlobalTransform, &Projection, &mut Frustum), With<PortalCamera>>) {
    for (camera, transform, projection, mut frustum) in &mut cameras {
        if camera.sub_camera_view.is_some() {
            *frustum = drawn_frustum(camera.clip_from_view(), transform, projection.far());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opening() -> Opening {
        Opening {
            origin: Vec3::ZERO,
            normal: Vec3::Z,
            right: Vec3::X,
            half_width: 241.0,
            height: 321.0,
        }
    }

    #[test]
    fn near_is_current_in_front_of_the_plane() {
        // Camera on the current side (s > 0), centred under the top.
        let (near, far) = sides(&opening(), Slot::B, Slot::A, Vec3::new(0.0, 100.0, 500.0));
        assert_eq!((near, far), (Slot::B, Slot::A));
    }

    #[test]
    fn near_is_staged_behind_the_plane_in_the_tunnel() {
        // Behind the plane (s < 0), within the opening's width and height
        // reach and the behind reach: the staged world is near.
        for cam in [
            Vec3::new(0.0, 100.0, -100.0),
            Vec3::new(241.0 + TUNNEL_SIDE, 100.0, -100.0),
            Vec3::new(0.0, -TUNNEL_BELOW, -100.0),
            Vec3::new(0.0, 321.0 + TUNNEL_ABOVE, -100.0),
            Vec3::new(0.0, 100.0, -TUNNEL_BEHIND),
        ] {
            let (near, far) = sides(&opening(), Slot::B, Slot::A, cam);
            assert_eq!((near, far), (Slot::A, Slot::B), "cam {cam}");
        }
    }

    #[test]
    fn near_is_current_behind_the_plane_but_beside_the_opening() {
        for cam in [
            Vec3::new(241.0 + TUNNEL_SIDE + 1.0, 100.0, -100.0),
            Vec3::new(0.0, 100.0, -TUNNEL_BEHIND - 1.0),
            Vec3::new(0.0, 321.0 + TUNNEL_ABOVE + 1.0, -100.0),
            Vec3::new(0.0, -TUNNEL_BELOW - 1.0, -100.0),
        ] {
            let (near, far) = sides(&opening(), Slot::B, Slot::A, cam);
            assert_eq!((near, far), (Slot::B, Slot::A), "cam {cam}");
        }
    }

    #[test]
    fn clip_plane_points_away_from_the_camera_into_the_far_side() {
        let o = opening();
        // Near is current: the far side is -normal (away from a camera on
        // the +normal side, looking down -Z with no rotation).
        let c = clip_plane(o.origin, far_dir(o.normal, true), Vec3::new(0.0, 100.0, 500.0), Quat::IDENTITY, 5.0);
        assert_eq!(far_dir(o.normal, true), -Vec3::Z);
        assert!(c.z < -0.99, "view normal away: {c}");
        assert_eq!(c.w, -500.0);
        // Near is staged (camera behind the plane): the far side is +normal.
        let c = clip_plane(o.origin, far_dir(o.normal, false), Vec3::new(0.0, 100.0, -100.0), Quat::IDENTITY, 5.0);
        assert_eq!(far_dir(o.normal, false), Vec3::Z);
        assert!(c.z > 0.99, "view normal towards +Z view: {c}");
        assert_eq!(c.w, -100.0);
    }

    #[test]
    fn clip_plane_clamps_w_and_nudges_a_forward_normal() {
        // The plane 1 unit ahead with a near plane of 5: w is the clamped
        // -near * 1.01, never through the eye.
        let c = clip_plane(Vec3::ZERO, Vec3::NEG_Z, Vec3::new(0.0, 0.0, 1.0), Quat::IDENTITY, 5.0);
        assert_eq!(c.w, -(5.0 * 1.01));
        // (0, 0, -1) exactly would make Bevy skip the oblique clip: nudged
        // off 0 and renormalised.
        assert!(c.x > 0.0 && c.x < 1e-3, "nudged x: {c}");
        assert!(c.y == 0.0 && c.z < -0.99, "renormalised: {c}");
        assert!((c.xyz().length() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn quad_corners_span_the_opening_behind_the_plane() {
        let o = opening();
        let corners = quad_corners(&o, true);
        let hw = 241.0 + QUAD_MARGIN;
        assert_eq!(
            corners,
            [
                Vec3::new(-hw, -QUAD_BELOW, -QUAD_BEHIND),
                Vec3::new(hw, -QUAD_BELOW, -QUAD_BEHIND),
                Vec3::new(hw, 321.0 + QUAD_MARGIN, -QUAD_BEHIND),
                Vec3::new(-hw, 321.0 + QUAD_MARGIN, -QUAD_BEHIND),
            ]
        );
        // Against the staged side the quad stands on the other side of the
        // plane, at the same span.
        let corners = quad_corners(&o, false);
        assert!(corners.iter().all(|c| (c.z - QUAD_BEHIND).abs() < 1e-6));
        assert!(corners.iter().all(|c| c.x.abs() == hw));
    }

    /// The flat clouds leave the portal camera in the frame the far pass has drawn the opening and
    /// the volume shows, and come back in the frame either stops, never one without the other
    /// (the opening never shows both clouds or neither).
    #[test]
    fn the_portal_trades_its_flat_clouds_for_the_volume_in_step() {
        let mut app = App::new();
        app.init_resource::<Assets<CloudVolumeMaterial>>()
            .init_resource::<Assets<PortalMaterial>>()
            .init_resource::<CloudVolumeShown>()
            .init_resource::<PortalFarFrame>()
            .add_systems(Update, portal_clouds);
        let handle = app.world_mut().resource_mut::<Assets<CloudVolumeMaterial>>().add(CloudVolumeMaterial::default());
        app.world_mut().spawn((CloudVolumeProxy, MeshMaterial3d(handle)));
        let flat = crate::volumetric_clouds::FLAT_CLOUD_LAYER;
        let camera = app.world_mut().spawn((PortalCamera(0), RenderLayers::from_layers(&[0, flat]))).id();
        let has_flat = |app: &App| app.world().get::<RenderLayers>(camera).unwrap().intersects(&RenderLayers::layer(flat));
        let set = |app: &mut App, shown: bool, quad: bool, ran: bool| {
            app.world_mut().resource_mut::<CloudVolumeShown>().0 = shown;
            let mut f = app.world_mut().resource_mut::<PortalFarFrame>();
            f.quads[0] = quad.then_some((Entity::PLACEHOLDER, [Vec3::ZERO; 4]));
            f.ran[0].store(ran, std::sync::atomic::Ordering::Relaxed);
            app.update();
        };
        set(&mut app, true, true, false);
        assert!(has_flat(&app), "the volume shows but the opening's depth is not there yet: flat clouds stay");
        set(&mut app, true, true, true);
        assert!(!has_flat(&app), "both there: the quad composes the volume, the flat clouds go");
        set(&mut app, true, false, true);
        assert!(has_flat(&app), "the portal is off or lost its quad: flat clouds back");
        set(&mut app, false, true, true);
        assert!(has_flat(&app), "the volume stopped: flat clouds back");
    }

    #[test]
    fn what_shows_only_through_an_off_centre_rect_is_in_the_frustum() {
        use bevy::camera::primitives::Sphere;
        // A 200 x 400 rect right of centre in a 1600 x 900 target, under the
        // portal's oblique clip 300 units ahead.
        let projection = PerspectiveProjection {
            fov: 75f32.to_radians(),
            // What `camera_system` leaves on a camera with that viewport.
            aspect_ratio: 200.0 / 400.0,
            near: 5.0,
            far: 10_000.0,
            near_clip_plane: clip_plane(Vec3::new(0.0, 0.0, -300.0), Vec3::NEG_Z, Vec3::ZERO, Quat::IDENTITY, 5.0),
        };
        let sub = SubCameraView { full_size: UVec2::new(1600, 900), offset: Vec2::new(1200.0, 200.0), size: UVec2::new(200, 400) };
        let camera = GlobalTransform::from(Transform::from_xyz(10.0, 20.0, 30.0).looking_to(Vec3::X, Vec3::Y));
        // The world point 500 ahead that the whole target shows at these NDC.
        let at = |x: f32, y: f32| {
            let (depth, t) = (500.0, (projection.fov * 0.5).tan());
            camera.transform_point(Vec3::new(x * depth * t * 1600.0 / 900.0, y * depth * t, -depth))
        };
        let ball = |p: Vec3| Sphere { center: p.into(), radius: 1.0 };
        // The rect's middle: x = 1300 of 1600, y = 400 of 900.
        let through_rect = ball(at(0.625, 1.0 - 2.0 * 400.0 / 900.0));
        let rebuilt = drawn_frustum(projection.get_clip_from_view_for_sub(&sub), &camera, projection.far);
        assert!(rebuilt.intersects_sphere(&through_rect, true));
        assert!(!rebuilt.intersects_sphere(&ball(at(0.0, 0.0)), true), "the screen's middle is outside the rect");
        // Bevy's own, centred at the rect's aspect, misses what the rect shows.
        assert!(!projection.compute_frustum(&camera).intersects_sphere(&through_rect, true));
    }

    #[test]
    fn far_depth_rebuilt_in_the_main_view_equals_projecting_the_point() {
        // The shader's chain (portal_far.wesl): a far point's depth in the portal camera's
        // oblique sub-view, back through its view-from-clip, then the main camera's clip.
        let rotation = Quat::from_axis_angle(Vec3::Z, 0.4) * Quat::from_axis_angle(Vec3::X, -0.3);
        let point = Vec3::new(180.0, -40.0, -900.0);
        let main_lens = PerspectiveProjection { fov: 75f32.to_radians(), aspect_ratio: 16.0 / 9.0, near: 5.0, far: 10_000.0, ..default() };
        let mut portal_lens = main_lens.clone();
        portal_lens.aspect_ratio = 200.0 / 400.0;
        portal_lens.near_clip_plane = clip_plane(rotation * Vec3::new(0.0, 0.0, -300.0), rotation * Vec3::NEG_Z, Vec3::ZERO, rotation, 5.0);
        let sub = SubCameraView { full_size: UVec2::new(1600, 900), offset: Vec2::new(1200.0, 200.0), size: UVec2::new(200, 400) };
        let portal_clip = portal_lens.get_clip_from_view_for_sub(&sub);
        let sampled = portal_clip * point.extend(1.0);
        let sampled_depth = sampled.z / sampled.w;
        let back = portal_clip.inverse() * Vec4::new(sampled.x / sampled.w, sampled.y / sampled.w, sampled_depth, 1.0);
        let rebuilt_point = back.truncate() / back.w;
        assert!(rebuilt_point.abs_diff_eq(point, 1.0), "{rebuilt_point} {point}");
        let main_clip = main_lens.get_clip_from_view();
        let from_sample = main_clip * rebuilt_point.extend(1.0);
        let direct = main_clip * point.extend(1.0);
        assert!((from_sample.z / from_sample.w - direct.z / direct.w).abs() < 1e-5);
    }

    #[test]
    fn depth_distance_terms_give_the_distance_through_the_oblique_lens() {
        // The portal's lens as `view` sets it: the main lens, the opening 300 ahead, drawn
        // into a rect right of centre (`camera_system` gives the camera the rect's aspect).
        let rotation = Quat::from_axis_angle(Vec3::Z, 0.4) * Quat::from_axis_angle(Vec3::X, -0.3);
        let main_lens = PerspectiveProjection { fov: 75f32.to_radians(), aspect_ratio: 16.0 / 9.0, near: 5.0, far: 10_000.0, ..default() };
        let mut full_lens = main_lens.clone();
        full_lens.near_clip_plane = clip_plane(rotation * Vec3::new(0.0, 0.0, -300.0), rotation * Vec3::NEG_Z, Vec3::ZERO, rotation, 5.0);
        let mut rect_lens = full_lens.clone();
        rect_lens.aspect_ratio = 200.0 / 400.0;
        let sub = SubCameraView { full_size: UVec2::new(1600, 900), offset: Vec2::new(1200.0, 200.0), size: UVec2::new(200, 400) };
        let main_clip = main_lens.get_clip_from_view();
        // The rect's own sub-view, and the whole target (the full-view aid, or a corner behind
        // the eye).
        for (clip, viewport) in [
            (rect_lens.get_clip_from_view_for_sub(&sub), Vec4::new(1200.0, 200.0, 200.0, 400.0)),
            (full_lens.get_clip_from_view(), Vec4::new(0.0, 0.0, 1600.0, 900.0)),
        ] {
            let t = depth_distance_terms(clip, viewport);
            for (px, py) in [(1210.5, 215.5), (1300.5, 400.5), (1390.5, 590.5)] {
                for dist in [900.0, 2500.0, 9000.0] {
                    // The point the main camera sees at that pixel, `dist` ahead.
                    let ndc = Vec2::new(px / 1600.0 * 2.0 - 1.0, 1.0 - py / 900.0 * 2.0);
                    let point = Vec3::new(ndc.x / main_clip.x_axis.x * dist, ndc.y / main_clip.y_axis.y * dist, -dist);
                    let c = clip * point.extend(1.0);
                    let depth = c.z / c.w;
                    assert!(depth > 0.0 && depth < 1.0, "drawn beyond the gate plane: {depth}");
                    let got = t.w / (depth - t.x * px - t.y * py - t.z);
                    assert!((got - dist).abs() < dist * 1e-3, "{viewport} ({px}, {py}) at {dist}: {got}");
                    assert!((5.0 / depth - dist).abs() > dist * 0.5, "near / depth is far off here: {}", 5.0 / depth);
                }
            }
        }
        // The main camera's lens: near / depth, unchanged.
        assert_eq!(depth_distance_terms(main_clip, Vec4::new(0.0, 0.0, 1600.0, 900.0)), Vec4::new(0.0, 0.0, 0.0, 5.0));
    }
}
