//! Seamless doors: light spilling through an open doorway (#5771,
//! docs/design/seamless-doors.md §10). Each place keeps its own lights, so without this the
//! lamps of a lit building lit nothing outside its open door at night.
//!
//! While the staged pair's doors stand open (or are opening or closing; by their clock,
//! `nvf_play::doors::Doors`), the light at the far opening comes out of the near one: one
//! point light in the current place ([`SpillLight`]), [`SPILL_BACK`] behind the near
//! opening's centre ([`placement`]), where the facade faces away from it and the ground in
//! front of the door faces it. Its intensity is the sum of what each lamp of the staged place
//! brings to the far opening and of that place's own light there (the room's ambient and
//! directional light, [`room_light`]; outdoors the daylight, [`daylight`]); its colour the
//! lamps' when any reaches ([`spill`]); times [`SPILL_GAIN`] and the pair's openness
//! ([`openness`]). Outdoors it is scaled by how dark it is ([`night_share`]).
//!
//! The light hangs under the current world root, so `place_layers::tag` gives it the current
//! place's layer slot; it casts lamp shadows when the ALC shadows row chooses it
//! (`light_shadows::ShadowSource`, ranked with the placed lights). It goes when the doors
//! close, the staged place is released or the player crosses; after a crossing the arrived
//! door's pair, still open, gets its own.
//!
//! Every rule and constant here is NVForever's own [design, #5771]: the original shows a
//! loading screen at every load door. With the `seamless-doors` row off nothing is staged,
//! so nothing here runs.
//!
//! Log: `seamless: light spill 0x…: <n> lights, intensity <x> (brightness <b>)` (once per
//! spill; `, with daylight` or `, with the room's light` when the far place's own light is
//! in it) and `seamless: light spill 0x… off: <why>`.

use crate::light_shadows::{ShadowSource, SourceKind};
use crate::world::{bevy_to_game, StagedRoot, WorldRoot};
use bevy::prelude::*;
use fnv_collide::anim::{DoorMotion, DoorPhase};
use fnv_sim::refs::LinkKind;
use fnv_world::doorway::DoorFrame;
use fnv_world::sky::{smoothstep, ColorType};
use nvf_play::doors::Doors;
use nvf_play::seamless::{PlaceSwap, Staged};

/// The spill light stands this far behind the near opening's plane, on its centre (game
/// units): behind the facade, so the wall around the door faces away from it and is not lit,
/// while the ground, the porch and whoever stands in front of the door face it
/// [design, #5771]. A point light: a spot light here, its cone through the opening's
/// corners, lit nothing in the game (the run of 2026-12-04, Prospector Saloon; a point light
/// at the same place lit the porch), and the facade's own facing does what the cone did.
pub const SPILL_BACK: f32 = 24.0;
/// What the light at the far opening is multiplied by as it comes out of the near one.
/// The game's lamps and room light, faithfully carried, gave a lit saloon's porch at night
/// a brightness of about 0.03 (the run of 2026-12-04: one lamp at the door), which showed
/// nothing; a gain of 4 washed the porch evenly and 8 lit it half again as bright without
/// a pool reading against the night's ambient; the owner wants the light seen coming out
/// of a lit building [design, #5771].
pub const SPILL_GAIN: f32 = 12.0;
/// The spill's brightest (display units, as a placed light's fade): a room full of lamps
/// near its door does not flood the porch; its short range holds the light to the ground
/// by the door [design, #5771].
pub const SPILL_MAX_BRIGHTNESS: f32 = 5.0;
/// The spill's reach (its range, game units) is held to this: short — at 256 the game's
/// flat `1 − (d/R)²` falloff still lit the whole porch and road evenly, and no pool
/// showed — so the light pools by the door and fades before the road [design, #5771].
pub const RANGE_MIN: f32 = 160.0;
pub const RANGE_MAX: f32 = 384.0;
/// The spill light stands this far above the near opening's bottom (game units): low, so
/// the ground by the threshold is lit far brighter than the road, as light out of a
/// doorway is [design, #5771].
pub const SPILL_HEIGHT: f32 = 40.0;
/// How far the far place's own light (the daylight, the room's light) reaches past the
/// opening (game units) [design, #5771].
pub const GLOW_REACH: f32 = 512.0;
/// The share of the sky an upright opening sees (half of it) [design, #5771].
pub const SKY_VIEW: f32 = 0.5;
/// The share of a room's directional light (XCLL) its doorway passes on: the room's
/// surfaces it lights face the doorway about half the time [design, #5771].
pub const ROOM_DIRECTIONAL: f32 = 0.5;
/// Outdoors, the room's light shows in full with the sun this far under the horizon
/// (degrees), and only [`DAY_SHARE`] of it with the sun [`DAY_ABOVE`] up and higher: by day
/// it is lost in the daylight [design, #5771].
pub const NIGHT_BELOW: f32 = -6.0;
pub const DAY_ABOVE: f32 = 10.0;
pub const DAY_SHARE: f32 = 0.2;

/// How far a door is open by its clock: 0 shut, 1 standing open, the share of its sequence
/// between.
pub fn openness(m: &DoorMotion) -> f32 {
    let share = |t: f32, end: f32| if end > 0.0 { (t / end).clamp(0.0, 1.0) } else { 1.0 };
    match m.phase {
        DoorPhase::Closed => 0.0,
        DoorPhase::Open => 1.0,
        DoorPhase::Opening => share(m.time, m.open_end),
        DoorPhase::Closing => 1.0 - share(m.time, m.close_end),
    }
}

/// How far a pair is open: the less open of its two doors (light passes both); a door with
/// no clock (drawn without a rig) counts as shut.
pub fn pair_openness(doors: &Doors, a: u32, b: u32) -> f32 {
    let of = |id: u32| doors.get(id).map_or(0.0, |d| openness(&d.motion));
    of(a).min(of(b))
}

/// A spot light's cone: its direction and the cosines of its half angles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cone {
    pub dir: [f32; 3],
    pub cos_outer: f32,
    pub cos_inner: f32,
}

/// A lamp of the staged place as the spill reads it, in game space: its colour (display
/// values), intensity (Bevy lumens, as `lights::spawn_light` gives it) and range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Source {
    pub at: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    pub range: f32,
    pub cone: Option<Cone>,
}

/// The light that comes out of the near opening, at full openness.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spill {
    /// Its colour, the strongest channel 1.
    pub color: [f32; 3],
    /// Bevy lumens: the strongest channel of the light the lamps (and the daylight) bring
    /// to the far opening.
    pub intensity: f32,
    pub range: f32,
    /// The lamps that bring some.
    pub lights: usize,
    /// The far place's own light (the daylight or the room's) is in it.
    pub glow: bool,
}

/// The lights' attenuation at `d` of range `r`: the game's `1 − (d/r)²`, or under the
/// Physical lighting row its windowed inverse square (lights/display_shader.rs
/// `GAME_ATTENUATION`, `PHYSICAL_ATTENUATION`).
pub fn attenuation(d: f32, r: f32, physical: bool) -> f32 {
    let u = (d / r).powi(2);
    if physical {
        let w = (1.0 - u * u).clamp(0.0, 1.0);
        w * w * (0.22 / (u + 0.09))
    } else {
        (1.0 - u).clamp(0.0, 1.0)
    }
}

/// The share of lamp `s` that reaches the centre of the far opening `far` from the room in
/// front of it, and its distance: the attenuation, the cosine to the opening's normal (a
/// lamp beside the doorway sends little through it, one behind its plane none) and a spot
/// light's cone (Bevy's spot falloff). `None` when nothing reaches.
fn reaching(far: &DoorFrame, s: &Source, physical: bool) -> Option<(f32, f32)> {
    let c = far.centre();
    let v = [s.at[0] - c[0], s.at[1] - c[1], s.at[2] - c[2]];
    let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if d.is_nan() || d >= s.range {
        return None;
    }
    let facing = if d > 1e-3 { (far.n[0] * v[0] + far.n[1] * v[1]) / d } else { 1.0 };
    let cone = s.cone.map_or(1.0, |k| {
        let cd = if d > 1e-3 { -(k.dir[0] * v[0] + k.dir[1] * v[1] + k.dir[2] * v[2]) / d } else { 1.0 };
        ((cd - k.cos_outer) / (k.cos_inner - k.cos_outer).max(1e-4)).clamp(0.0, 1.0).powi(2)
    });
    let share = attenuation(d, s.range, physical) * facing.max(0.0) * cone;
    (share > 0.0).then_some((share, d))
}

fn peak(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2])
}

/// `c` over its strongest channel.
fn normalized(c: [f32; 3]) -> [f32; 3] {
    let top = peak(c);
    c.map(|v| v / top)
}

/// The light that comes out of the near opening: what each lamp brings to the far opening
/// ([`reaching`]: colour × intensity × share), plus the far place's own light there (`glow`,
/// lumens per channel: [`room_light`] or [`daylight`]). Its intensity is the sum's strongest
/// channel; its colour the lamps' (their sum over its strongest channel) when any lamp
/// reaches, else the glow's: a room's XCLL light is often a cool blue the lamps' warm light
/// stands for, and the light coming out of a lit building is the lamps' [design, #5771].
/// Its range is the reach left to the lamps past the opening (the glow's [`GLOW_REACH`]),
/// weighted by what each brings, plus [`SPILL_BACK`], held to [`RANGE_MIN`]..[`RANGE_MAX`].
/// `None` when nothing reaches [design, #5771].
pub fn spill(far: &DoorFrame, sources: impl IntoIterator<Item = Source>, glow: Option<[f32; 3]>, physical: bool) -> Option<Spill> {
    let (mut sum, mut lights, mut lamps) = ([0.0f32; 3], 0usize, [0.0f32; 3]);
    let (mut reach, mut weight) = (0.0f32, 0.0f32);
    let mut add = |c: [f32; 3], far_reach: f32| {
        let w = peak(c);
        if !(w.is_finite() && w > 0.0) {
            return false;
        }
        for (s, v) in sum.iter_mut().zip(c) {
            *s += v.max(0.0);
        }
        reach += w * far_reach;
        weight += w;
        true
    };
    for s in sources {
        let Some((share, d)) = reaching(far, &s, physical) else { continue };
        let c = s.color.map(|c| c * s.intensity * share);
        if add(c, s.range - d) {
            lights += 1;
            for (l, v) in lamps.iter_mut().zip(c) {
                *l += v.max(0.0);
            }
        }
    }
    let glow = glow.is_some_and(|g| add(g, GLOW_REACH));
    let top = peak(sum);
    (top > 0.0 && weight > 0.0).then(|| Spill {
        color: normalized(if peak(lamps) > 0.0 { lamps } else { sum }),
        intensity: top,
        range: (reach / weight + SPILL_BACK).clamp(RANGE_MIN, RANGE_MAX),
        lights,
        glow,
    })
}

/// The spill light's intensity at full openness: `intensity` (lumens) times [`SPILL_GAIN`]
/// and `share` ([`night_share`] outdoors), held to `cap` (lumens of
/// [`SPILL_MAX_BRIGHTNESS`]).
pub fn full_intensity(intensity: f32, share: f32, cap: f32) -> f32 {
    (intensity * SPILL_GAIN * share).min(cap)
}

/// Outdoors, the share of the room's light that shows by the sun's elevation (degrees):
/// 1 at night, [`DAY_SHARE`] by day, smooth between [design, #5771].
pub fn night_share(sun_elevation_deg: f32) -> f32 {
    1.0 - smoothstep(NIGHT_BELOW, DAY_ABOVE, sun_elevation_deg) * (1.0 - DAY_SHARE)
}

/// A room's own light at its doorway, in display brightness per channel: its XCLL ambient
/// (at `sky::INTERIOR_AMBIENT_SHARE`, as the room is lit) and [`ROOM_DIRECTIONAL`] of its
/// directional light at its fade (`sky::INTERIOR_DIRECTIONAL_SHARE`) [design, #5771].
pub fn room_light(l: &fnv_world::lighting::CellLighting) -> [f32; 3] {
    let fade = l.directional_fade.clamp(0.0, 1.0) * crate::sky::INTERIOR_DIRECTIONAL_SHARE * ROOM_DIRECTIONAL;
    std::array::from_fn(|i| l.ambient[i] as f32 / 255.0 * crate::sky::INTERIOR_AMBIENT_SHARE + l.directional[i] as f32 / 255.0 * fade)
}

/// The exterior's daylight at a doorway whose front `n` (horizontal, game space) faces out,
/// in display brightness per channel: the sky's ambient colour (display values) at its
/// share of the light (`sky::AMBIENT_SHARE`) over the half of the sky an opening sees
/// ([`SKY_VIEW`]), and the sun's colour at `sun_brightness` by how squarely it faces the
/// opening (`to_sun`, a unit vector towards it, game space) [design, #5771].
pub fn daylight(n: [f32; 2], ambient: [f32; 3], sun: [f32; 3], to_sun: [f32; 3], sun_brightness: f32) -> [f32; 3] {
    let facing = (n[0] * to_sun[0] + n[1] * to_sun[1]).max(0.0);
    std::array::from_fn(|i| ambient[i] * crate::sky::AMBIENT_SHARE * SKY_VIEW + sun[i] * sun_brightness * facing)
}

/// [`daylight`] from the sky as it is now, at the far opening `far` of an exterior: its
/// ambient and sunlight colours, the sun (below the horizon the moon, from the other side,
/// as `sky::aim_sun` aims it) at its display strength (`sky::sun_illuminance`).
fn daylight_of(sky: &crate::sky::SkyState, far: &DoorFrame) -> [f32; 3] {
    let shown = |c: [f32; 3]| c.map(crate::lights::linear_to_display);
    let dir = sky.sun_light_dir();
    let from = if dir.y >= 0.0 { dir } else { -dir };
    let strength = crate::sky::sun_illuminance(dir.y, sky.sun_scale(), sky.moon_brightness_multiplier(), false);
    daylight(far.n, shown(sky.color(ColorType::Ambient)), shown(sky.color(ColorType::Sunlight)), bevy_to_game(from).to_array(), strength)
}

/// Where the spill light stands behind `near` (game space): [`SPILL_BACK`] behind its
/// opening's plane, [`SPILL_HEIGHT`] above the opening's bottom.
pub fn placement(near: &DoorFrame) -> [f32; 3] {
    [near.origin[0] - near.n[0] * SPILL_BACK, near.origin[1] - near.n[1] * SPILL_BACK, near.origin[2] + SPILL_HEIGHT]
}

/// On the spill light (which door it shines out of is kept by [`spill_light`]).
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct SpillLight;

/// The spill light drawn now.
#[derive(Debug, Clone, Copy)]
struct Shown {
    entity: Entity,
    door: u32,
}

/// A lamp: its place, whether it is shown, and its light.
type Lamp<'a> = (Entity, &'a GlobalTransform, &'a InheritedVisibility, Option<&'a PointLight>, Option<&'a SpotLight>);
type LampFilter = (Or<(With<PointLight>, With<SpotLight>)>, Without<SpillLight>);
/// The current and the staged world roots.
type Roots<'w, 's> = (Query<'w, 's, Entity, With<WorldRoot>>, Query<'w, 's, Entity, With<StagedRoot>>);

/// A lamp as [`spill`] reads it: in game space, if it is shown, lights, and its range
/// reaches `far`'s centre (`c`); `None` otherwise. Whether it is the staged place's is
/// asked after (`staged`), of the few that pass.
fn source_of(c: [f32; 3], (e, place, shown, point, spot): Lamp, staged: impl Fn(Entity) -> bool) -> Option<Source> {
    if !shown.get() {
        return None;
    }
    let (color, intensity, range) = match (point, spot) {
        (Some(p), _) => (p.color, p.intensity, p.range),
        (None, Some(s)) => (s.color, s.intensity, s.range),
        _ => return None,
    };
    let at = bevy_to_game(place.translation());
    if intensity <= 0.0 || at.distance_squared(Vec3::from(c)) >= range * range || !staged(e) {
        return None;
    }
    let color = color.to_linear();
    let cone = spot.filter(|_| point.is_none()).map(|s| Cone { dir: bevy_to_game(*place.forward()).to_array(), cos_outer: s.outer_angle.cos(), cos_inner: s.inner_angle.cos() });
    Some(Source { at: at.to_array(), color: [color.red, color.green, color.blue], intensity, range, cone })
}

/// Whether two light values differ enough to write (a hundredth).
fn differs(a: f32, b: f32) -> bool {
    (a - b).abs() > 0.01 * a.abs().max(b.abs())
}

/// Keep the spill light of the staged pair's open doorway (module notes): drawn while the
/// pair is open and some light reaches it, its intensity following the doors' clock and the
/// lamps' flicker; gone when the doors close, the staged place is released or the player
/// crosses. After the frame's crossing (the roots traded, `world::apply_place_swap`).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn spill_light(
    mut commands: Commands,
    staged: Option<Res<Staged>>,
    doors: Option<Res<Doors>>,
    (sky, world, script): (Option<Res<crate::sky::SkyState>>, Option<Res<crate::world::WorldData>>, Option<Res<nvf_play::script::ScriptState>>),
    mut swaps: MessageReader<PlaceSwap>,
    (current, staged_root): Roots,
    lamps: Query<Lamp, LampFilter>,
    parents: Query<&ChildOf>,
    mut lights: Query<&mut PointLight, With<SpillLight>>,
    mut shown: Local<Option<Shown>>,
    mut rooms: Local<Option<(u32, Option<fnv_world::lighting::CellLighting>)>>,
) {
    let crossed = swaps.read().count() > 0;
    let link = staged.as_deref().and_then(|s| s.0.as_ref()).map(|s| s.link);
    let open = match (link, doors.as_deref()) {
        (Some(l), Some(d)) => pair_openness(d, l.door, l.partner),
        _ => 0.0,
    };
    if let Some(s) = *shown {
        let why = match link {
            None => Some("the staged place was released"),
            Some(l) if l.door != s.door && crossed => Some("the player crossed"),
            Some(l) if l.door != s.door => Some("another door's place is staged"),
            Some(_) if open <= 0.0 => Some("the doors closed"),
            Some(_) => None,
        };
        if let Some(why) = why {
            commands.entity(s.entity).try_despawn();
            info!("seamless: light spill 0x{:08X} off: {why}", s.door);
            *shown = None;
        }
    }
    let Some(link) = link.filter(|_| open > 0.0) else { return };
    let (Ok(current), Ok(staged_root)) = (current.single(), staged_root.single()) else { return };
    let c = link.far.centre();
    let physical = nvf_assets::authored::physical_pbr();
    let per_brightness = crate::lights::lumens(1.0, crate::sky::light_unit());
    let in_staged = |e: Entity| parents.iter_ancestors(e).any(|a| a == staged_root);
    let sources = lamps.iter().filter_map(|l| source_of(c, l, in_staged));
    // The far place's own light at its opening: indoors with the exterior staged the
    // daylight; with an interior staged its room's light (read once a room).
    let glow = match (link.kind, link.dest.interior) {
        (LinkKind::InteriorExterior, _) => sky.as_deref().map(|sky| daylight_of(sky, &link.far)),
        (_, Some(room)) => {
            if rooms.is_none_or(|(id, _)| id != room) {
                let game = script.as_deref().and_then(|s| s.rt.as_ref()).map(|rt| &rt.game);
                *rooms = Some((room, world.as_deref().and_then(|w| crate::world::effective_cell_lighting(w, game, room))));
            }
            rooms.and_then(|(_, l)| l).map(|l| room_light(&l))
        }
        _ => None,
    };
    let spilled = spill(&link.far, sources, glow.map(|g| g.map(|v| v * per_brightness)), physical);
    // Outdoors, how dark it is.
    let share = match (link.kind, sky.as_deref()) {
        (LinkKind::ExteriorInterior, Some(sky)) => night_share(sky.sun_elevation()),
        _ => 1.0,
    };
    let full = spilled.map_or(0.0, |s| full_intensity(s.intensity, share, SPILL_MAX_BRIGHTNESS * per_brightness));
    let intensity = full * open;
    match *shown {
        None => {
            let Some(s) = spilled else { return };
            let at = placement(&link.near);
            let entity = commands
                .spawn((
                    Name::new("Seamless light spill"),
                    SpillLight,
                    PointLight { color: crate::lights::display_color(s.color), intensity, range: s.range, shadow_maps_enabled: false, ..default() },
                    Transform::from_translation(Vec3::from(at)),
                    // Under the current place's root: `place_layers::tag` gives it the place's
                    // layer slot, as the place's own lamps have.
                    ChildOf(current),
                    // ALC shadows (`crate::light_shadows`): ranked with the placed lights.
                    ShadowSource(SourceKind::Attached),
                ))
                .id();
            info!(
                "seamless: light spill 0x{:08X}: {} lights, intensity {:.0} (brightness {:.2}){}",
                link.door,
                s.lights,
                full,
                full / per_brightness,
                match (s.glow, link.kind) {
                    (false, _) => "",
                    (true, LinkKind::InteriorExterior) => ", with daylight",
                    (true, _) => ", with the room's light",
                }
            );
            *shown = Some(Shown { entity, door: link.door });
        }
        Some(sh) => {
            let Ok(mut l) = lights.get_mut(sh.entity) else { return };
            let (color, range) = spilled.map_or((l.color, l.range), |s| (crate::lights::display_color(s.color), s.range));
            let (was, now) = (l.color.to_linear(), color.to_linear());
            if differs(l.intensity, intensity) || differs(l.range, range) || [(was.red, now.red), (was.green, now.green), (was.blue, now.blue)].iter().any(|&(a, b)| differs(a, b)) {
                l.intensity = intensity;
                l.range = range;
                l.color = color;
            }
        }
    }
}

/// The spill light of seamless doors (`--play`: the staged place is nvf-play's).
pub struct LightSpillPlugin;

impl Plugin for LightSpillPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, spill_light.after(crate::world::stage_events));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An opening 90 wide and 140 high at the origin, its front (the room) towards +y.
    fn far() -> DoorFrame {
        DoorFrame { origin: [0.0, 0.0, 0.0], n: [0.0, 1.0], half_width: 45.0, height: 140.0 }
    }

    /// A white point light of `intensity` and range 300, `ahead` in front of the opening's
    /// centre.
    fn lamp(ahead: f32, intensity: f32) -> Source {
        Source { at: [0.0, ahead, 70.0], color: [1.0; 3], intensity, range: 300.0, cone: None }
    }

    #[test]
    fn no_lamp_that_reaches_the_opening_spills_nothing() {
        assert_eq!(spill(&far(), std::iter::empty(), None, false), None, "no lamps");
        assert_eq!(spill(&far(), [lamp(300.0, 1000.0)], None, false), None, "at its range");
        assert_eq!(spill(&far(), [lamp(-100.0, 1000.0)], None, false), None, "behind the opening's plane");
        assert_eq!(spill(&far(), [lamp(100.0, 0.0)], None, false), None, "dark");
        let aside = Source { cone: Some(Cone { dir: [0.0, 1.0, 0.0], cos_outer: 0.5, cos_inner: 0.8 }), ..lamp(100.0, 1000.0) };
        assert_eq!(spill(&far(), [aside], None, false), None, "a spot light shining away from the doorway");
    }

    #[test]
    fn a_lamp_brings_less_the_farther_it_is_by_the_lights_attenuation() {
        let near = spill(&far(), [lamp(100.0, 1000.0)], None, false).unwrap();
        let farther = spill(&far(), [lamp(200.0, 1000.0)], None, false).unwrap();
        assert!((near.intensity - 1000.0 * (1.0 - (100.0f32 / 300.0).powi(2))).abs() < 1e-2, "the game's 1 - (d/R)²: {}", near.intensity);
        assert!((farther.intensity - 1000.0 * (1.0 - (200.0f32 / 300.0).powi(2))).abs() < 1e-2);
        assert_eq!((near.lights, farther.lights), (1, 1));
        // Its reach past the opening shrinks too: R − d plus the spill's place behind it.
        let long = |ahead: f32| spill(&far(), [Source { range: 300.0, ..lamp(ahead, 1000.0) }], None, false).unwrap().range;
        assert!((long(100.0) - 200.0 - SPILL_BACK).abs() < 1e-2 && (long(200.0) - RANGE_MIN).abs() < 1e-6, "held up to the least reach");
        assert_eq!((near.range, farther.range), (200.0 + SPILL_BACK, RANGE_MIN), "the nearer lamp reaches farther, the farther held to the least");
        // A lamp off to the side sends less through the doorway than one straight ahead.
        let beside = spill(&far(), [Source { at: [100.0, 30.0, 70.0], ..lamp(0.0, 1000.0) }], None, false).unwrap();
        let ahead = spill(&far(), [lamp(104.4, 1000.0)], None, false).unwrap();
        assert!(beside.intensity < 0.5 * ahead.intensity, "{} vs {}", beside.intensity, ahead.intensity);
        // The Physical lighting row's curve is brighter near a lamp and still 0 at its range.
        assert!(attenuation(10.0, 300.0, true) > attenuation(10.0, 300.0, false));
        assert_eq!(attenuation(300.0, 300.0, true), 0.0);
    }

    #[test]
    fn lamps_mix_by_what_each_brings() {
        let red = Source { color: [1.0, 0.2, 0.0], ..lamp(100.0, 1000.0) };
        let blue = Source { color: [0.0, 0.0, 1.0], ..lamp(200.0, 1000.0) };
        let s = spill(&far(), [red, blue], None, false).unwrap();
        assert_eq!(s.lights, 2);
        assert_eq!(peak(s.color), 1.0);
        assert!(s.color[0] == 1.0 && s.color[2] > 0.0 && s.color[2] < 1.0, "the nearer red lamp leads: {:?}", s.color);
        // The far place's own light alone, with no lamp: it spills, and says so.
        let day = spill(&far(), std::iter::empty(), Some([300.0, 300.0, 280.0]), false).unwrap();
        assert!(day.glow && day.lights == 0 && day.intensity == 300.0);
        assert_eq!(day.range, (GLOW_REACH + SPILL_BACK).clamp(RANGE_MIN, RANGE_MAX));
        // A room's own light: its ambient, and half its directional at its fade.
        let room = fnv_world::lighting::CellLighting { ambient: [51, 51, 102], directional: [255, 0, 0], directional_fade: 0.5, ..Default::default() };
        let lit = room_light(&room);
        assert!((lit[0] - (0.2 + 0.25)).abs() < 1e-5 && (lit[2] - 0.4).abs() < 1e-5, "{lit:?}");
        // A warm lamp and a brighter cool room light: as bright as both, coloured as the lamp.
        let warm = Source { color: [1.0, 0.7, 0.4], ..lamp(100.0, 100.0) };
        let both = spill(&far(), [warm], Some([300.0, 300.0, 600.0]), false).unwrap();
        assert!(both.glow && both.lights == 1);
        assert!((both.intensity - (600.0 + 0.4 * 100.0 * 8.0 / 9.0)).abs() < 1e-2, "{}", both.intensity);
        assert!((both.color[0] - 1.0).abs() < 1e-6 && (both.color[2] - 0.4).abs() < 1e-6, "{:?}", both.color);
    }

    #[test]
    fn the_spill_follows_the_doors_openness() {
        let mut m = DoorMotion::new(false, 2.0, 1.0);
        assert_eq!(openness(&m), 0.0);
        m.set_open(true);
        m.update(0.5);
        assert_eq!(openness(&m), 0.25, "a quarter into its 2-s Open");
        m.update(2.0);
        assert_eq!(openness(&m), 1.0);
        m.set_open(false);
        m.update(0.25);
        assert_eq!(openness(&m), 0.75, "a quarter into its 1-s Close");
        // The light shown is the full light times the gain and the openness, held to the cap
        // first.
        let full = full_intensity(1000.0, 1.0, 1.0e9);
        assert_eq!((full * 0.25, full), (250.0 * SPILL_GAIN, 1000.0 * SPILL_GAIN));
        assert_eq!(full_intensity(9000.0, 1.0, 5000.0), 5000.0, "a room full of lamps is held to the cap");
        // The less open door of a pair: the light passes both; a door without a clock is shut.
        let mut doors = Doors::default();
        doors.register(1, true, nvf_play::doors::DoorTiming::leaf());
        doors.register(2, false, nvf_play::doors::DoorTiming::leaf());
        assert_eq!((pair_openness(&doors, 1, 1), pair_openness(&doors, 1, 2), pair_openness(&doors, 1, 3)), (1.0, 0.0, 0.0));
    }

    #[test]
    fn outdoors_the_room_shows_at_night_and_little_by_day() {
        assert_eq!(night_share(-30.0), 1.0);
        assert!((night_share(45.0) - DAY_SHARE).abs() < 1e-6);
        assert!(night_share(-3.0) > night_share(5.0) && night_share(5.0) > DAY_SHARE);
        // Daylight in through a doorway facing +y: the sun in front adds to the sky's ambient,
        // the sun behind the building does not.
        let (ambient, sun) = ([0.4, 0.4, 0.4], [1.0, 0.9, 0.8]);
        let in_front = daylight([0.0, 1.0], ambient, sun, [0.0, 0.6, 0.8], 0.75);
        let behind = daylight([0.0, 1.0], ambient, sun, [0.0, -0.6, 0.8], 0.75);
        assert!((behind[0] - 0.4 * crate::sky::AMBIENT_SHARE * SKY_VIEW).abs() < 1e-6);
        assert!((in_front[0] - behind[0] - 0.75 * 0.6).abs() < 1e-6);
    }

    #[test]
    fn the_spill_stands_behind_the_near_opening() {
        let near = DoorFrame { origin: [100.0, 50.0, 10.0], n: [1.0, 0.0], half_width: 45.0, height: 140.0 };
        let l = near.local(placement(&near));
        assert!(l[0].abs() < 1e-4 && (l[1] + SPILL_BACK).abs() < 1e-4 && (l[2] - SPILL_HEIGHT).abs() < 1e-4, "behind the opening, low: {l:?}");
    }
}
