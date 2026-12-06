//! Bevy's two-phase GPU occlusion culling on the main camera: the Graphics row Occlusion
//! culling (off by default; graphics pass 2026-11-23, row #3783).
//!
//! **The run's state is fixed at the start** ([`wanted`]): the test aid
//! `NVF_OCCLUSION_CULLING` (`1` on, `0` off) when set, else the row's saved value in
//! `NVForever.ini`, else off. The row keeps the next start's choice ([`OcclusionCullingRow`]),
//! as Authored materials does: the camera's culling and its depth pyramid are set up once,
//! so a change takes effect at the next start.
//!
//! **Where it pays** [observed 2026-11-24, docs/design/frame-rate-audit.md §13]: it skips
//! meshes hidden behind nearer ones before they are drawn (Novac's GPU time 4.96 → 4.31 ms
//! at 4K), but its second culling phase costs render-thread time (Novac's frame 6.96 → 7.18
//! ms on a 9950X3D + RTX 5090, a machine the CPU holds). So it helps where the GPU limits
//! the frame rate (high resolutions, slower GPUs, dense towns) and costs a little where the
//! CPU does.
//!
//! The camera already has a depth prepass, which is all Bevy asks for. What it needs here:
//! first-person shapes (the arms, the held weapon, the seen body) write a depth squeezed
//! into [63/64, 1] that their bounding boxes do not describe (docs/design/first-person-depth.md),
//! so one whose box lies behind a wall would be culled though it is drawn in front of it.
//! Those shapes keep `NoFrustumCulling`, which the vendored mesh_preprocess.wesl also reads
//! as "never occlusion culled" (engine/vendor/README.md).

use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::prelude::*;
use std::sync::OnceLock;

/// The settings key of the Occlusion culling row.
pub const KEY: &str = "occlusion-culling";

/// The row's label.
pub const LABEL: &str = "Occlusion culling";

/// The row's note (at most 200 characters, settings-page.md §0 rule 7).
pub const NOTE: &str = "On: hidden objects are skipped before drawing. Helps when the GPU limits the frame rate; costs some CPU. Takes effect at the next start.";

/// The test aid that overrides the saved row for a run (`1` on, `0` off).
pub const ENV: &str = "NVF_OCCLUSION_CULLING";

/// The run's state (module notes), decided once.
static RUN: OnceLock<bool> = OnceLock::new();

/// Whether this run culls by occlusion: the test aid when set, else the saved row (only for
/// a `--play` run, `read_ini`: without one there is no settings page and the INI is not
/// read, as for Authored materials), else off. Decided at the first call.
pub fn wanted(read_ini: bool) -> bool {
    *RUN.get_or_init(|| {
        let stored = if read_ini { crate::settings::stored_at_start(KEY).and_then(|v| nvf_play::settings::parse_switch(&v)) } else { None };
        decide(std::env::var(ENV).ok().as_deref(), stored)
    })
}

/// [`wanted`]'s rule: the test aid's `1`/`0` first, then the saved row, then off.
fn decide(aid: Option<&str>, stored: Option<bool>) -> bool {
    match aid {
        Some("1") => true,
        Some("0") => false,
        _ => stored.unwrap_or(false),
    }
}

/// The row's value: the next start's choice (module notes).
#[derive(Resource, Default)]
pub struct OcclusionCullingRow(pub bool);

/// Registers the Occlusion culling row (Graphics; nvf-settings-layout places it). Its value
/// before the INI is read is the default (off, or the test aid's): what Defaults puts back
/// (nvf_play::settings `StartStates`). The INI's saved value replaces it at PostStartup.
pub fn add_row(app: &mut App, group: &'static str) {
    app.insert_resource(OcclusionCullingRow(decide(std::env::var(ENV).ok().as_deref(), None)));
    nvf_play::settings::add_setting(
        app,
        nvf_play::settings::Setting {
            key: KEY,
            group,
            label: LABEL,
            note: NOTE,
            switches: "",
            get: |w| w.resource::<OcclusionCullingRow>().0,
            set: |w, on| w.resource_mut::<OcclusionCullingRow>().0 = on,
            slider: None,
        },
    );
    // Read once at the start ([`wanted`]): the row keeps the next start's choice.
    nvf_play::settings::set_applies_at_start(app, KEY);
}

/// The plugin; `read_ini`: a `--play` run, whose saved row counts ([`wanted`]).
pub struct GpuOcclusionPlugin {
    pub read_ini: bool,
}

impl Plugin for GpuOcclusionPlugin {
    fn build(&self, app: &mut App) {
        let on = wanted(self.read_ini);
        app.add_systems(Startup, move || {
            info!("occlusion culling: {}", if on { "on for the main camera" } else { "off" })
        });
        if on {
            app.add_systems(PostUpdate, (add_to_main_camera, keep_first_person_unculled));
        }
    }
}

/// The main camera (the fly camera) and planar water reflection camera (both have depth prepasses)
/// without occlusion culling yet.
type UnculledCamera = (
    Or<(With<crate::fly::FlyCam>, With<crate::reflection::ReflectionCamera>)>,
    With<Camera3d>,
    Without<bevy::render::occlusion_culling::OcclusionCulling>,
);

/// Meshes that can still be frustum (and so occlusion) culled.
type CulledMesh = (With<Mesh3d>, Without<NoFrustumCulling>);

/// The main camera gets the culling once.
fn add_to_main_camera(mut commands: Commands, cams: Query<Entity, UnculledCamera>) {
    for e in &cams {
        commands.entity(e).insert(bevy::render::occlusion_culling::OcclusionCulling);
    }
}

/// Every mesh on the first-person layers keeps `NoFrustumCulling` (re-added when the
/// warm-pose code takes its own off, player_body.rs `WarmUnculled`).
fn keep_first_person_unculled(mut commands: Commands, meshes: Query<(Entity, &RenderLayers), CulledMesh>) {
    let first_person = RenderLayers::from_layers(&[crate::sky::ARMS_LAYER, crate::sky::BODY_LAYER]);
    for (e, layers) in &meshes {
        if layers.intersects(&first_person) {
            commands.entity(e).try_insert(NoFrustumCulling);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_aid_wins_then_the_saved_row_then_off() {
        assert!(decide(Some("1"), Some(false)));
        assert!(!decide(Some("0"), Some(true)));
        assert!(decide(None, Some(true)));
        assert!(!decide(None, Some(false)));
        assert!(!decide(None, None), "off by default");
        assert!(decide(Some("yes"), Some(true)), "an aid value other than 1 or 0 leaves the row's");
    }

    #[test]
    fn the_note_fits_and_says_when_it_applies() {
        assert!(NOTE.chars().count() <= 200, "{} characters", NOTE.chars().count());
        assert!(NOTE.ends_with("Takes effect at the next start."));
    }

    #[test]
    fn attaches_occlusion_culling_to_fly_and_reflection_cameras_only() {
        let mut world = World::new();
        let fly_cam = world
            .spawn((
                Camera3d::default(),
                crate::fly::FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 },
            ))
            .id();
        let refl_cam = world.spawn((Camera3d::default(), crate::reflection::ReflectionCamera)).id();
        let other_cam = world.spawn(Camera3d::default()).id();

        let mut schedule = Schedule::default();
        schedule.add_systems(add_to_main_camera);
        schedule.run(&mut world);

        assert!(world.entity(fly_cam).contains::<bevy::render::occlusion_culling::OcclusionCulling>());
        assert!(world.entity(refl_cam).contains::<bevy::render::occlusion_culling::OcclusionCulling>());
        assert!(!world.entity(other_cam).contains::<bevy::render::occlusion_culling::OcclusionCulling>());
    }

    /// Mirrors the reverse-Z depth bias in `mesh_preprocess.wesl`.
    fn bias_reverse_z(depth: f32) -> f32 {
        if depth < 0.0 {
            return depth;
        }
        let bits = if depth > 0.0 { depth.to_bits() } else { 0 };
        f32::from_bits(bits + 6).min(1.0)
    }

    /// Mirrors `mesh_preprocess.wesl`'s conservative reverse-Z depth upper bound for an OBB.
    fn conservative_obb_reverse_z(clip_from_world: Mat4, center: Vec3, half_extents: Vec3) -> Option<f32> {
        let mut max_depth_ndc = f32::NEG_INFINITY;
        for i in 0u32..8 {
            let corner = center
                + Vec3::new(
                    if i & 1 != 0 { 1.0 } else { -1.0 },
                    if i & 2 != 0 { 1.0 } else { -1.0 },
                    if i & 4 != 0 { 1.0 } else { -1.0 },
                ) * half_extents;
            let clip = clip_from_world * corner.extend(1.0);
            if clip.w <= 0.0 || clip.z >= clip.w {
                return None;
            }
            let ndc_z = clip.z / clip.w;
            max_depth_ndc = max_depth_ndc.max(ndc_z);
        }
        Some(bias_reverse_z(max_depth_ndc))
    }

    #[test]
    fn coplanar_equal_depth_is_never_falsely_occluded() {
        // Demonstrates why `z * (1.0 / w)` is unsafe under float32 rounding (`z=2.5, w=12.3`
        // rounds 1 ULP below the correctly rounded z / w). The conservative depth
        // bias covers the allowed division error.
        let z = 2.5_f32;
        let w = 12.3_f32;
        let exact_div = z / w;
        let mul_rcp = z * (1.0_f32 / w);
        assert!(mul_rcp < exact_div, "regression witness: mul-by-reciprocal rounds below z/w");

        assert!(bias_reverse_z(exact_div) >= exact_div);
        assert!(bias_reverse_z(f32::from_bits(exact_div.to_bits() - 2)) >= exact_div);

        for zero in [-0.0, 0.0] {
            assert!(bias_reverse_z(zero) > 0.0);
        }
        assert_eq!(bias_reverse_z(1.0), 1.0);
    }

    #[test]
    fn coplanar_equal_depth_is_never_falsely_occluded_across_an_exponent_boundary() {
        let z = 8.0_f32;
        let w = f32::from_bits(16.0_f32.to_bits() - 1); // 15.9999990463
        let boundary = 0.5_f32;
        let boundary_bits = boundary.to_bits();
        let equal_depth = z / w;
        assert_eq!(equal_depth.to_bits(), boundary_bits + 1);

        // The exact quotient is above 0.5, so the division tolerance uses
        // the wider spacing. Three steps below 0.5 are within that tolerance.
        let approximate_depth = f32::from_bits(boundary_bits - 3);
        let exact_depth = f64::from(z) / f64::from(w);
        let ulp = f64::from(equal_depth) - f64::from(boundary);
        assert!(exact_depth - f64::from(approximate_depth) <= 2.5 * ulp);
        assert!(f32::from_bits(approximate_depth.to_bits() + 3) < equal_depth);
        assert!(bias_reverse_z(approximate_depth) >= equal_depth);
    }

    #[test]
    fn oblique_water_reflection_projection_preserves_near_crossing_and_orders_depth() {
        // Matches `reflection.rs`'s exact mirrored camera and oblique near-clip-plane setup.
        let water_y = 0.0_f32;
        let main_cam = Transform::from_translation(Vec3::new(0.0, 40.0, 0.0))
            .with_rotation(Quat::from_rotation_x(-15_f32.to_radians()));
        let mirror = Mat4::from_translation(Vec3::Y * water_y)
            * Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0))
            * Mat4::from_translation(Vec3::NEG_Y * water_y);
        let refl_world_from_view = mirror * main_cam.to_matrix();
        let view_from_world = refl_world_from_view.inverse();
        let normal = (main_cam.rotation.inverse() * Vec3::NEG_Y).normalize();
        let near_clip_plane = normal.extend(water_y - main_cam.translation.y);
        let proj = Projection::Perspective(PerspectiveProjection {
            fov: 75_f32.to_radians(),
            aspect_ratio: 16.0 / 9.0,
            near: 5.0,
            near_clip_plane,
            ..default()
        });
        let clip_from_world = proj.get_clip_from_view() * view_from_world;

        // An OBB straddling the oblique water plane must be treated as crossing near (never culled).
        let crossing = conservative_obb_reverse_z(
            clip_from_world,
            Vec3::new(0.0, water_y, -200.0),
            Vec3::new(10.0, 20.0, 10.0),
        );
        assert!(crossing.is_none(), "OBB crossing oblique water plane must not be occluded");

        // Two OBBs along the same reflected sightline above the water plane (eye at (0, -40, 0),
        // ray direction (0, 0.35, -1)): the nearer occluder must have larger reverse-Z NDC depth.
        let refl_eye = Vec3::new(0.0, -40.0, 0.0);
        let ray = Vec3::new(0.0, 0.35, -1.0);
        let near_depth = conservative_obb_reverse_z(
            clip_from_world,
            refl_eye + ray * 250.0,
            Vec3::splat(10.0),
        )
        .expect("near OBB above water plane");
        let far_depth = conservative_obb_reverse_z(
            clip_from_world,
            refl_eye + ray * 900.0,
            Vec3::splat(10.0),
        )
        .expect("far OBB above water plane");
        assert!(
            far_depth < near_depth,
            "farther reflected OBB ({far_depth}) should be behind nearer occluder ({near_depth})"
        );
    }
}
