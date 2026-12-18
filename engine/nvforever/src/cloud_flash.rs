//! A lightning flash lit inside the cloud it strikes from (Advanced weather): a soft glow about
//! one place in the clouds instead of the same added light everywhere. An engineering choice of
//! NVForever's own for the enhanced look, not a fact about the original game [design].
//!
//! - **The flashes are the weather's own** (weather_fx.rs): when, how bright, in what colour and
//!   the thunder after them stay as they are. Nothing here draws from the lightning's random
//!   numbers: the place comes from a hash of the flash's count and the weather ([`strike_place`]),
//!   chosen when a flash begins and held through its return stroke.
//! - **The place**: [`STRIKE_REACH`] from the camera, in a direction of the hash's, at
//!   [`STRIKE_ABOVE_BASE`] over the base of the clouds drawn (the rain's, rain_haze.rs
//!   `RainField::base`; else the cover's plane; else [`crate::cloud_shadows::PLANE_ABOVE_GROUND`]
//!   over the camera).
//! - **Volumetric clouds** (either lighting): the glow is added to the far image as it is
//!   published, after its history is written (medium_resolve.wesl through
//!   cloud_flash.wesl `nvf_cloud_flash_glow`), so a flash leaves no trace in the history. It
//!   is brightest where the view ray passes nearest the place, weighted by how much cloud the ray
//!   met; clear sky gets none of it. The archetype march then adds no flash of its own
//!   ([`lit_after_history`], cloud_archetype_march.wesl `lab21.w`), except in the far image's
//!   reference mode (`NVF_PLAY_DEBUG_MEDIUM=reference`), which has no resolve: there the march
//!   keeps its flash ([`leaves_flash_to_resolve`]).
//! - **Dome layers** (no volumetric clouds): the layers' flash glow is shaped by a lobe about the
//!   place's direction ([`dome_code`], cloud_flash.wesl `nvf_cloud_flash_dome`), between
//!   [`DOME_FLOOR`] and [`DOME_PEAK`] times the flat glow.
//! - **Over a bolt** (phase 4, bolt.rs): when the flash is drawn as a cloud-to-ground bolt, the
//!   glow's place is [`ABOVE_BOLT`] over the bolt's top ([`flash_place`]), so the cloud lights
//!   about the channel's root; a cloud-to-cloud flash (no bolt) keeps the hashed place. Only the
//!   place moves: when, how bright and for how long stay the flash's own, and the glow is still
//!   added after the history [design; after Weick and Zhou, "Simulating Tropical Weather in Far
//!   Cry 6", GDC 2022, slide 122 / guide section 46: the flash lit in the upsample, not in the
//!   history-producing march; no code or numbers taken].
//! - **Off** with Advanced weather off, indoors and between flashes: [`CloudFlash::on`] is false
//!   and every consumer draws as it did before.
//!
//! Units: Bevy (x, y up, z); 70 units a metre.

use crate::fly::FlyCam;
use crate::sky::SkyState;
use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::RenderApp;
use bevy::shader::Shader;
use std::sync::atomic::{AtomicBool, Ordering};

/// The glow's radius about its place, game units [design: a thunderhead's lit core some
/// hundreds of metres across].
pub const STRIKE_RADIUS: f32 = 34_000.0;
/// How far from the camera a flash is placed, game units [design: mostly beyond the rain about
/// the camera, inside the view's clouds].
pub const STRIKE_REACH: (f32, f32) = (18_000.0, 72_000.0);
/// How far above the cloud base, game units [design: within the lower half of a storm cloud].
pub const STRIKE_ABOVE_BASE: (f32, f32) = (6_000.0, 24_000.0);
/// Below this the flash's light counts as none (the archetype march's own threshold).
pub const FLASH_EPSILON: f32 = 1e-4;
/// How far above a bolt's top (its root at the cloud base) the glow is placed, game units
/// [design: the lower edge of [`STRIKE_ABOVE_BASE`], inside the cloud the channel leaves].
pub const ABOVE_BOLT: f32 = STRIKE_ABOVE_BASE.0;
/// The glow at the place's core and everywhere in a lit cloud, times the flash light
/// (cloud_flash.wesl, compared by a test) [design: by eye against the flat glow the dome had].
pub const CORE_GAIN: f32 = 1.6;
pub const RIM_GAIN: f32 = 0.12;
/// The dome layers' lobe: the flat glow times this much at its least and at the place, and
/// how wide the lobe is (1 - cos of the angle where it has fallen by 1/e) [design].
pub const DOME_FLOOR: f32 = 0.35;
pub const DOME_PEAK: f32 = 2.0;
pub const DOME_SPREAD: f32 = 0.12;
/// The sky's `preset.w` while a flash is on: the place's direction z plus this; 0 off.
pub const DOME_ON: f32 = 4.0;

/// Whether medium_resolve.wesl adds the glow after the history (the resolve uniform carries
/// [`CloudFlash::resolve`]). While it does not, the archetype march keeps its own flash
/// ([`lit_after_history`]); a test holds this and the shader together.
pub const RESOLVE_WIRED: bool = true;

/// Set when the plugin is built: no flash moves out of the march without it.
static READY: AtomicBool = AtomicBool::new(false);

/// Whether the archetype march leaves the flash to the resolve (cloud_archetypes.rs `lab21.w`):
/// with Advanced weather, the plugin and the resolve wired, in the far image's mode that runs the
/// resolve, and not for the lab's forced flash (`lab_forced`), which stays the march's own
/// ([`leaves_flash_to_resolve`]).
pub fn lit_after_history(lab_forced: bool) -> bool {
    leaves_flash_to_resolve(lab_forced, crate::medium::medium_mode(), crate::wind_field::advanced(), READY.load(Ordering::Relaxed))
}

/// [`lit_after_history`] for the given far-image mode (medium.rs `MediumMode`), Advanced
/// weather (`advanced`) and plugin (`ready`): only the default mode resolves the far image
/// through medium_resolve.wesl, where the glow is added; the reference mode
/// (`NVF_PLAY_DEBUG_MEDIUM=reference`) draws the march straight into the far image with no
/// resolve, so there the march keeps its own flash.
pub fn leaves_flash_to_resolve(lab_forced: bool, mode: crate::medium::MediumMode, advanced: bool, ready: bool) -> bool {
    RESOLVE_WIRED && !lab_forced && advanced && ready && mode == crate::medium::MediumMode::Default
}

/// The flash in the clouds this frame. Kept by [`follow_flash`]; the default is no flash.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct CloudFlash {
    /// The flash's light (linear), as `SkyState::flash` has it; zero when off.
    pub light: Vec3,
    /// Where it lights the clouds from (Bevy world).
    pub place: Vec3,
}

impl CloudFlash {
    /// Whether a flash lights the clouds now.
    pub fn on(&self) -> bool {
        self.light.is_finite() && self.light.max_element() > FLASH_EPSILON && self.place.is_finite()
    }

    /// The resolve's two vectors (medium_resolve.wesl `flash`, `flash_at`) for a camera at
    /// `origin`: the light with w 1 while on, and the place from the camera with w the inverse
    /// of [`STRIKE_RADIUS`]; zeros while off. Read by medium.rs once the resolve is wired
    /// ([`RESOLVE_WIRED`]).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn resolve(&self, origin: Vec3) -> (Vec4, Vec4) {
        if !self.on() || !origin.is_finite() {
            return (Vec4::ZERO, Vec4::ZERO);
        }
        (self.light.extend(1.0), (self.place - origin).extend(1.0 / STRIKE_RADIUS))
    }
}

impl ExtractResource<RenderApp> for CloudFlash {
    type Source = CloudFlash;

    fn extract_resource(source: &Self::Source) -> Self {
        *source
    }
}

/// The sky's `preset.zw` for a camera at `cam` (cloud_flash.wesl `nvf_cloud_flash_dome`): the
/// place's direction's x, and its z plus [`DOME_ON`]; (0, 0) while off or when the place is
/// below the camera's horizon (the layers are above it).
pub fn dome_code(flash: Option<&CloudFlash>, cam: Vec3) -> (f32, f32) {
    let Some(f) = flash.filter(|f| f.on()) else { return (0.0, 0.0) };
    match (f.place - cam).try_normalize() {
        Some(d) if d.y > 0.0 => (d.x, d.z + DOME_ON),
        _ => (0.0, 0.0),
    }
}

/// The dome layers' lobe for a view direction `dir` (unit) and the place's direction `to`
/// (unit, above the horizon): between [`DOME_FLOOR`] and [`DOME_PEAK`] (cloud_flash.wesl
/// `nvf_cloud_flash_dome`, the same arithmetic).
#[cfg_attr(not(test), allow(dead_code))]
pub fn dome_gain(dir: Vec3, to: Vec3) -> f32 {
    let c = dir.dot(to).clamp(-1.0, 1.0);
    DOME_FLOOR + (DOME_PEAK - DOME_FLOOR) * ((c - 1.0) / DOME_SPREAD).exp()
}

/// The glow a flash adds to a pixel of the far image (cloud_flash.wesl `nvf_cloud_flash_glow`,
/// the same arithmetic): `alpha` the cloud the ray met (1 - transmittance), `dir` the view ray
/// (unit), `light` and `at` as [`CloudFlash::resolve`] gives them.
#[cfg_attr(not(test), allow(dead_code))]
pub fn glow(alpha: f32, dir: Vec3, light: Vec4, at: Vec4) -> Vec3 {
    let a = alpha.clamp(0.0, 1.0);
    if light.w < 0.5 || a <= 0.0 {
        return Vec3::ZERO;
    }
    let to = at.truncate();
    let along = to.dot(dir).max(0.0);
    let near = (dir * along - to).length();
    let body = a * (0.4 + 0.6 * a);
    light.truncate() * body * (CORE_GAIN * (-near * at.w).exp() + RIM_GAIN)
}

/// A 64-bit mix (SplitMix64's finaliser) of `x`, for a hash with no state (bolt.rs shares it).
pub(crate) fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Three numbers in 0..1 from the flash's count and the weather's form id, with no state.
fn strike_draws(count: u32, weather: u32) -> [f32; 3] {
    let h = mix64(u64::from(count) | (u64::from(weather) << 32));
    let unit = |k: u32| ((h >> (k * 21)) & 0x1f_ffff) as f32 / 0x1f_ffff as f32;
    [unit(0), unit(1), unit(2)]
}

/// Where flash number `count` of weather `weather` lights the clouds, for a camera at `cam` and
/// a cloud base at `base` (Bevy y): the same for the same inputs, and nothing drawn from the
/// lightning's random numbers.
pub fn strike_place(count: u32, weather: u32, cam: Vec3, base: f32) -> Vec3 {
    let [turn, reach, up] = strike_draws(count, weather);
    let angle = turn * std::f32::consts::TAU;
    let d = STRIKE_REACH.0 + (STRIKE_REACH.1 - STRIKE_REACH.0) * reach;
    let y = base + STRIKE_ABOVE_BASE.0 + (STRIKE_ABOVE_BASE.1 - STRIKE_ABOVE_BASE.0) * up;
    Vec3::new(cam.x + angle.cos() * d, y, cam.z + angle.sin() * d)
}

/// Where flash number `count` lights the clouds: [`ABOVE_BOLT`] over the bolt's top while
/// bolt.rs draws one for this flash (`bolt_top`), else [`strike_place`].
pub fn flash_place(count: u32, weather: u32, cam: Vec3, base: f32, bolt_top: Option<Vec3>) -> Vec3 {
    match bolt_top.filter(|t| t.is_finite()) {
        Some(top) => top + Vec3::Y * ABOVE_BOLT,
        None => strike_place(count, weather, cam, base),
    }
}

/// The cloud base a flash stands on: the rain's (while it rains), the cover's plane, else
/// [`crate::cloud_shadows::PLANE_ABOVE_GROUND`] over the camera (bolt.rs stands its bolts on it).
pub(crate) fn strike_base(rain: Option<&crate::rain_haze::RainField>, cover: Option<f32>, cam: Vec3) -> f32 {
    rain.filter(|r| r.intensity > 0.0 && r.base.is_finite())
        .map(|r| r.base)
        .or(cover.filter(|b| b.is_finite()))
        .unwrap_or(cam.y + crate::cloud_shadows::PLANE_ABOVE_GROUND)
}

/// What [`follow_flash`] keeps: the flash count its place was chosen for, and the place.
#[derive(Default)]
pub(crate) struct Held {
    count: Option<u32>,
    /// The bolt's top the place was chosen with (bolt.rs), if any.
    bolt: Option<Vec3>,
    place: Vec3,
}

/// Each frame, after the weather's lightning and bolt.rs: the flash's light and, when a new flash
/// began (`WeatherFx::flashes` moved on) or its bolt appeared, a new place ([`flash_place`]); held
/// through the flash's return stroke.
#[allow(clippy::type_complexity)]
pub(crate) fn follow_flash(
    (sky, fx, bolt): (Option<Res<SkyState>>, Option<Res<crate::weather_fx::WeatherFx>>, Option<Res<crate::bolt::Bolt>>),
    (rain, cover): (Option<Res<crate::rain_haze::RainField>>, Option<Res<crate::cloud_shadows::CloudCoverPublished>>),
    cam: Query<&GlobalTransform, With<FlyCam>>,
    mut flash: ResMut<CloudFlash>,
    mut held: Local<Held>,
) {
    let light = sky.as_deref().filter(|s| s.interior.is_none()).map_or(Vec3::ZERO, |s| Vec3::from_array(s.flash));
    let (Some(sky), Ok(cam)) = (sky, cam.single()) else {
        flash.set_if_neq(CloudFlash::default());
        return;
    };
    if !crate::wind_field::advanced() || !(CloudFlash { light, place: Vec3::ZERO }).on() {
        flash.set_if_neq(CloudFlash::default());
        return;
    }
    let cam = cam.translation();
    let count = fx.as_deref().map_or(0, |f| f.flashes);
    let top = bolt.as_deref().and_then(|b| b.top_for(count));
    // A bolt that ends while the flash still lights (bolt.rs `MAX_LIFE`) leaves the glow where it is.
    if held.count != Some(count) || (top.is_some() && held.bolt != top) {
        let base = strike_base(rain.as_deref(), cover.as_deref().and_then(|c| c.0.as_ref()).map(|c| c.plane_height), cam);
        held.place = flash_place(count, sky.weather.form_id, cam, base, top);
        held.count = Some(count);
        held.bolt = top;
    }
    flash.set_if_neq(CloudFlash { light, place: held.place });
}

const SHADER: Handle<Shader> = uuid_handle!("3b6f0c2e-9a71-4d58-8e14-c2a75d90f6b3");

pub struct CloudFlashPlugin;

impl Plugin for CloudFlashPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "cloud_flash.wesl", |s, _| Shader::from_wesl(s, "embedded://nvforever/cloud_flash.wesl"));
        READY.store(true, Ordering::Relaxed);
        app.init_resource::<CloudFlash>()
            .add_plugins(ExtractResourcePlugin::<CloudFlash>::default())
            .add_systems(Update, follow_flash.after(crate::weather_fx::weather_fx).before(crate::sky::update_sky));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shader's constants as the CPU side has them, and its functions by name.
    #[test]
    fn the_shader_has_the_constants_and_the_functions() {
        let wesl = include_str!("cloud_flash.wesl").replace("\r\n", "\n");
        for (name, v) in [("CLOUD_FLASH_CORE", CORE_GAIN), ("CLOUD_FLASH_RIM", RIM_GAIN), ("CLOUD_FLASH_DOME_FLOOR", DOME_FLOOR), ("CLOUD_FLASH_DOME_PEAK", DOME_PEAK), ("CLOUD_FLASH_DOME_SPREAD", DOME_SPREAD), ("CLOUD_FLASH_DOME_ON", DOME_ON)] {
            let line = wesl.lines().find(|l| l.starts_with(&format!("const {name}: f32 = "))).unwrap_or_else(|| panic!("{name}"));
            let value: f32 = line.rsplit(' ').next().and_then(|t| t.trim_end_matches(';').parse().ok()).unwrap_or_else(|| panic!("{line}"));
            assert_eq!(value, v, "{name}");
        }
        assert!(wesl.contains("fn nvf_cloud_flash_glow(") && wesl.contains("fn nvf_cloud_flash_dome("));
        assert!(!wesl.contains("@group") && !wesl.contains("@binding"), "a helper module: no bindings");
        // The resolve adds it only where this side says it does.
        assert_eq!(include_str!("medium_resolve.wesl").contains("nvf_cloud_flash_glow("), RESOLVE_WIRED);
    }

    /// The helper module is valid WGSL on its own.
    #[test]
    fn the_shader_validates() {
        use wgpu::naga;
        let source = include_str!("cloud_flash.wesl").replace("\r\n", "\n");
        let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&module).unwrap_or_else(|e| panic!("{e:?}"));
    }

    /// The same count and weather give the same place, whatever happened between; the places
    /// stay within their reach and height, and spread all round.
    #[test]
    fn the_place_is_deterministic_and_bounded() {
        let cam = Vec3::new(1_000.0, 300.0, -2_000.0);
        let base = 20_000.0;
        let mut quadrants = [0; 4];
        for count in 1..400 {
            let p = strike_place(count, 0x0001_2345, cam, base);
            assert_eq!(p, strike_place(count, 0x0001_2345, cam, base));
            let d = Vec2::new(p.x - cam.x, p.z - cam.z).length();
            assert!(d >= STRIKE_REACH.0 - 1.0 && d <= STRIKE_REACH.1 + 1.0, "{count}: {d}");
            assert!(p.y >= base + STRIKE_ABOVE_BASE.0 && p.y <= base + STRIKE_ABOVE_BASE.1, "{count}: {}", p.y);
            quadrants[usize::from(p.x > cam.x) + 2 * usize::from(p.z > cam.z)] += 1;
        }
        assert!(quadrants.iter().all(|&q| q > 50), "{quadrants:?}");
        assert_ne!(strike_place(7, 1, cam, base), strike_place(7, 2, cam, base), "another weather, another place");
        assert_ne!(strike_place(7, 1, cam, base), strike_place(8, 1, cam, base));
    }

    /// With a bolt the glow sits over its top; without one (a cloud-to-cloud flash, Advanced
    /// weather off, no bolt module) the place is phase 3's hashed one, exactly.
    #[test]
    fn the_glow_sits_over_the_bolt_and_is_phase_3s_without_one() {
        let cam = Vec3::new(1_000.0, 300.0, -2_000.0);
        let base = 20_000.0;
        for count in 1..50 {
            assert_eq!(flash_place(count, 7, cam, base, None), strike_place(count, 7, cam, base));
        }
        let top = Vec3::new(30_000.0, base, -9_000.0);
        assert_eq!(flash_place(3, 7, cam, base, Some(top)), top + Vec3::Y * ABOVE_BOLT);
        assert_eq!(flash_place(3, 7, cam, base, Some(Vec3::NAN)), strike_place(3, 7, cam, base), "a top that is no number");
        // The dome's lobe follows the bolt's direction.
        let on = CloudFlash { light: Vec3::ONE, place: flash_place(3, 7, cam, base, Some(top)) };
        let (x, w) = dome_code(Some(&on), cam);
        let to = (on.place - cam).normalize();
        assert!((x - to.x).abs() < 1e-6 && (w - DOME_ON - to.z).abs() < 1e-6);
    }

    /// The base: the rain's while it rains, else the cover's, else above the camera.
    #[test]
    fn the_base_falls_back_in_order() {
        let cam = Vec3::new(0.0, 500.0, 0.0);
        let rain = crate::rain_haze::RainField { intensity: 0.5, base: 31_000.0, ..default() };
        assert_eq!(strike_base(Some(&rain), Some(18_000.0), cam), 31_000.0);
        let dry = crate::rain_haze::RainField { intensity: 0.0, ..rain };
        assert_eq!(strike_base(Some(&dry), Some(18_000.0), cam), 18_000.0);
        assert_eq!(strike_base(None, None, cam), 500.0 + crate::cloud_shadows::PLANE_ABOVE_GROUND);
    }

    /// Off: no resolve vectors, no dome code, no glow. On: the glow is strongest along the ray
    /// through the place, falls off away from it, grows with the cloud met and is none in clear
    /// sky; the dome lobe stays within its bounds.
    #[test]
    fn the_glow_is_local_bounded_and_off_without_a_flash() {
        let off = CloudFlash::default();
        assert!(!off.on());
        assert_eq!(off.resolve(Vec3::ZERO), (Vec4::ZERO, Vec4::ZERO));
        assert_eq!(dome_code(Some(&off), Vec3::ZERO), (0.0, 0.0));
        assert_eq!(dome_code(None, Vec3::ZERO), (0.0, 0.0));
        let cam = Vec3::new(10.0, 200.0, -30.0);
        let on = CloudFlash { light: Vec3::new(0.8, 0.85, 1.0), place: cam + Vec3::new(30_000.0, 20_000.0, 0.0) };
        let (light, at) = on.resolve(cam);
        assert_eq!(light.w, 1.0);
        assert_eq!(glow(0.0, Vec3::X, light, at), Vec3::ZERO, "clear sky");
        assert_eq!(glow(1.0, Vec3::X, Vec4::ZERO, Vec4::ZERO), Vec3::ZERO, "no flash");
        let toward = (on.place - cam).normalize();
        let aside = Quat::from_rotation_y(0.6) * toward;
        let behind = -toward;
        let peak = glow(1.0, toward, light, at);
        assert!((peak.z - light.z * (CORE_GAIN + RIM_GAIN)).abs() < 1e-4, "{peak}");
        assert!(glow(1.0, aside, light, at).z < peak.z && glow(1.0, behind, light, at).z < glow(1.0, aside, light, at).z + 1e-6);
        assert!((glow(1.0, behind, light, at).z - light.z * (CORE_GAIN * (-at.truncate().length() * at.w).exp() + RIM_GAIN)).abs() < 1e-4);
        assert!(glow(0.3, toward, light, at).z < glow(0.9, toward, light, at).z);
        let (x, w) = dome_code(Some(&on), cam);
        assert!(w > DOME_ON - 1.0 && (x - toward.x).abs() < 1e-6 && (w - DOME_ON - toward.z).abs() < 1e-6);
        for k in 0..100 {
            let dir = Quat::from_rotation_y(k as f32 * 0.07) * Quat::from_rotation_x(k as f32 * 0.03) * Vec3::X;
            let g = dome_gain(dir, toward);
            assert!((DOME_FLOOR..=DOME_PEAK).contains(&g), "{g}");
        }
        assert!((dome_gain(toward, toward) - DOME_PEAK).abs() < 1e-6);
        // Below the horizon the layers have no lobe.
        let low = CloudFlash { place: cam + Vec3::new(30_000.0, -500.0, 0.0), ..on };
        assert_eq!(dome_code(Some(&low), cam), (0.0, 0.0));
    }

    /// Without the resolve wired, or with Advanced weather off, the march keeps its flash.
    #[test]
    fn the_march_keeps_its_flash_until_the_resolve_has_it() {
        assert!(!lit_after_history(true), "the lab's forced flash stays in the march");
        if !RESOLVE_WIRED || !crate::wind_field::advanced() {
            assert!(!lit_after_history(false));
        }
    }

    /// The far image's mode decides who lights the flash: the default mode's resolve adds the
    /// glow, so the march leaves it; the reference mode has no resolve, so the march keeps its
    /// own. Advanced weather off, the plugin not built or the lab's forced flash: the march's.
    #[test]
    fn the_reference_mode_keeps_the_marchs_flash() {
        use crate::medium::MediumMode;
        assert_eq!(leaves_flash_to_resolve(false, MediumMode::Default, true, true), RESOLVE_WIRED);
        assert!(!leaves_flash_to_resolve(false, MediumMode::Reference, true, true), "no resolve in the reference mode");
        for mode in [MediumMode::Default, MediumMode::Reference] {
            assert!(!leaves_flash_to_resolve(true, mode, true, true), "{mode:?}: the lab's forced flash");
            assert!(!leaves_flash_to_resolve(false, mode, false, true), "{mode:?}: Advanced weather off");
            assert!(!leaves_flash_to_resolve(false, mode, true, false), "{mode:?}: no plugin");
        }
        // The resolve's shader is where the glow is added, as far as it is wired.
        assert_eq!(include_str!("medium_resolve.wesl").contains("nvf_cloud_flash_glow("), RESOLVE_WIRED);
    }
}
