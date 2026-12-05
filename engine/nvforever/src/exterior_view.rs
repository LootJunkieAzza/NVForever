//! Where the exterior is seen from (seamless doors, #5771, docs/design/seamless-doors.md,
//! placed-interior plan phase 4): indoors, with the exterior staged behind a door, the
//! exterior is drawn by the main camera at its place behind the doorway (its root placed by
//! the door pair's map, world.rs) and seen through the open doorway (places.rs, the mask), so
//! what streams the exterior's distant content follows the main camera carried into the
//! exterior's own coordinates, and the sky turns with the placement. Every rule here is
//! NVForever's own [design, #5771].
//!
//! - [`ExteriorView`]: the eye the exterior's distant content streams around: the main
//!   camera while the current place is outdoors; indoors with the exterior staged, the main
//!   camera carried through the pair into the exterior's coordinates while the doorway shows
//!   it, else where the door's arrivals stand, at eye height. The systems that stream
//!   exterior content (the distant LOD, its trees and water, the full-detail ring, the
//!   distant objects and lights, imposters, grass) take the exterior's streamer, root and eye
//!   through [`Exterior`]; render effects keep the main camera. So the doorway shows the
//!   distant land, and stepping out pops nothing in: the carried eye is where the main camera
//!   arrives.
//! - [`SkyAnchor`]: where the dome, clouds, stars and moon are centred (always the main
//!   camera: the sky is around the eye whichever place it lies in), how they are turned (the
//!   exterior's placement: none while it is the current place, the staged root's turn while it
//!   is staged), and whether a camera sees the exterior at all (the sky is hidden indoors only
//!   while the doorway does not show it). The sky parts are on slot A's place layer, the
//!   exterior's, so the mask draws them only through the doorway from indoors.
//! - [`keep_lod`]: the distant LOD is on while an exterior is current or staged (unless the
//!   distant-land row is off), and off again when the staged exterior goes while indoors. A
//!   crossing leaves it alone: the current and staged places are the same two either side.
//!
//! With the `seamless-doors` row off nothing is staged: [`ExteriorView`] and [`SkyAnchor`]
//! are the main camera's (the sky unturned), [`Exterior`] gives the current streamer, the
//! world root and the main camera as each system read them before, and [`keep_lod`] does
//! nothing.

use crate::fly::{FlyCam, WorldCamera};
use crate::lod::LodState;
use crate::place_layers::{PlaceSlots, Slot};
use crate::sky::SkyState;
use crate::world::{bevy_to_game, game_to_bevy, StagedRoot, StagedStreamer, Streamer, WorldRoot};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use fnv_world::doorway::PairTransform;
use nvf_play::doors::Doors;
use nvf_play::seamless::{DoorLink, SeamlessSettings, Staged, StagedPlace, SwapCount};

/// The eye the exterior's distant content streams around (module notes), Bevy space;
/// whether the exterior is the staged place (indoors: its cells in [`StagedStreamer`], its
/// content under [`StagedRoot`]); and whether a crossing carried the main camera this frame
/// (`nvf_play::seamless::swap`), when its `GlobalTransform` is still the place left's until
/// propagation and its `Transform`, the new place's, gives the eye instead. Written by
/// [`update`] every frame.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct ExteriorView {
    pub pos: Vec3,
    pub staged: bool,
    pub carried: bool,
}

/// Where the sky's dome, clouds, stars and moon are centred (Bevy space: the main camera),
/// how they are turned, and whether a camera sees the exterior (the current place lit as
/// outdoors, or the staged exterior through the open doorway). `turn` is the exterior's
/// placement's rotation (rule 6): identity while the exterior is the current place, the
/// staged root's turn ([`crate::world::bevy_map`] of the link turned round) while it is
/// staged, so the sun, the moon and the clouds' drift keep their places in the exterior's
/// own axes. Written by [`update`] every frame; read by the sky (`sky::update_sky`,
/// `update_clouds`, `update_night_sky`).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct SkyAnchor {
    pub pos: Vec3,
    pub turn: Quat,
    pub outdoors: bool,
}

/// The staged place when it is the exterior drawn ahead while indoors: staged outdoors,
/// the current place an interior, drawn under the staged root in slot A (an exterior of
/// another worldspace is not drawn ahead, world.rs `stage_events`).
fn staged_exterior(staged: Option<&StagedPlace>, current_interior: bool, staged_slot: Option<Slot>) -> Option<&StagedPlace> {
    staged.filter(|s| current_interior && s.link.dest.interior.is_none() && staged_slot == Some(Slot::A))
}

/// Whether the doorway shows the staged place now: the row on and the pair showing its far
/// side ([`crate::places::shows`]: a Walk pair opening or open, or door A not yet back at
/// rest closed).
fn through_doorway(place: &StagedPlace, row_on: bool, doors: Option<&Doors>) -> bool {
    row_on && crate::places::shows(place, doors)
}

/// `p` (Bevy space) carried into the staged place by the pair's map (game space): where a
/// main camera at `p` stands in the staged place's own coordinates.
fn carried(map: &PairTransform, p: Vec3) -> Vec3 {
    game_to_bevy().transform_point(Vec3::from_array(map.point(bevy_to_game(p).to_array())))
}

/// The staged exterior's eye: while the doorway shows it, the main camera's `eye` carried
/// through the pair into the exterior's coordinates, else where the door's arrivals stand, at
/// the player's eye height.
fn staged_eye(link: &DoorLink, through: bool, eye: Option<Vec3>) -> Vec3 {
    match eye.filter(|_| through) {
        Some(e) => carried(&link.map, e),
        None => {
            let [x, y, z] = link.arrival.0;
            game_to_bevy().transform_point(Vec3::new(x, y, z + nvf_play::player::EYE_HEIGHT))
        }
    }
}

/// The turn of the staged root's placement for the staged link's `map` (current place →
/// staged place): `bevy_map(map⁻¹)`'s rotation, a turn about Bevy's up (world.rs
/// `place_roots`, plan rule 1).
pub(crate) fn placement_turn(map: &PairTransform) -> Quat {
    Quat::from_mat3a(&crate::world::bevy_map(&map.inverse()).matrix3)
}

/// The sky's anchor for a main camera at `cam`: centred on it, turned by the staged
/// exterior's placement (`staged`: its link's map, while the exterior is staged), outdoors
/// when the current place is lit as outdoors (`lit_outdoors`) or the doorway shows the
/// staged exterior (`through`).
fn anchor_of(cam: Vec3, lit_outdoors: bool, staged: Option<&PairTransform>, through: bool) -> SkyAnchor {
    SkyAnchor { pos: cam, turn: staged.map_or(Quat::IDENTITY, placement_turn), outdoors: lit_outdoors || through }
}

/// This frame's [`ExteriorView`] and [`SkyAnchor`] (module notes): after the frame's
/// crossing, staging and placing (world.rs) and the camera's placing, before the sky and the
/// exterior's streaming read them. The main camera as the streaming systems read it (its
/// `GlobalTransform`, or its `Transform` in the frame a crossing carried it: a jump back to
/// the place left for one frame would make the distant content around it go and come back)
/// and as the sky reads it (the `FlyCam`'s `Transform`). The anchor's turn is worked out
/// from the staged link of this frame, as `place_roots` places the staged root.
#[allow(clippy::type_complexity)]
pub fn update(
    (mut view, mut anchor): (ResMut<ExteriorView>, ResMut<SkyAnchor>),
    (sky, streamer): (Res<SkyState>, Res<Streamer>),
    (staged, settings, slots, swaps, doors): (Option<Res<Staged>>, Option<Res<SeamlessSettings>>, Option<Res<PlaceSlots>>, Option<Res<SwapCount>>, Option<Res<Doors>>),
    eye: Query<(&Transform, &GlobalTransform), WorldCamera>,
    fly: Query<&Transform, With<FlyCam>>,
    mut swaps_seen: Local<u32>,
) {
    let exterior = staged_exterior(staged.as_deref().and_then(|s| s.0.as_ref()), streamer.interior.is_some(), slots.as_deref().and_then(|s| s.staged));
    let through = exterior.is_some_and(|s| through_doorway(s, settings.is_some_and(|r| r.on), doors.as_deref()));
    let count = swaps.map_or(0, |s| s.0);
    let carried = std::mem::replace(&mut *swaps_seen, count) != count;
    let eye = eye.single().ok().map(|(t, g)| if carried { t.translation } else { g.translation() });
    let now = match exterior {
        Some(s) => ExteriorView { pos: staged_eye(&s.link, through, eye), staged: true, carried },
        None => ExteriorView { pos: eye.unwrap_or(view.pos), staged: false, carried },
    };
    view.set_if_neq(now);
    if let Ok(t) = fly.single() {
        anchor.set_if_neq(anchor_of(t.translation, sky.interior.is_none(), exterior.map(|s| &s.link.map), through));
    }
}

/// [design, #5771] The distant LOD follows the exterior drawn ahead: on while the exterior
/// is staged indoors (unless the distant-land row, `--no-lod`, is off), off again when it
/// goes while indoors (released: walked away, the row off). Only the staged exterior's
/// coming and going: a crossing leaves the LOD as it is (the exterior is current or staged
/// on both sides), `world::travel` and the settings page decide the rest as before, and
/// with the row off nothing is ever staged.
pub fn keep_lod(mut commands: Commands, view: Res<ExteriorView>, streamer: Res<Streamer>, args: Res<crate::Args>, mut lod: ResMut<LodState>, mut was: Local<bool>) {
    let was = std::mem::replace(&mut *was, view.staged);
    if view.staged {
        if !lod.enabled && !args.no_lod {
            lod.set_enabled(&mut commands, true);
            info!("seamless: distant LOD on for the exterior drawn ahead");
        }
    } else if was && streamer.interior.is_some() && lod.enabled {
        lod.set_enabled(&mut commands, false);
        info!("seamless: distant LOD off, the exterior drawn ahead is gone");
    }
}

/// [design, #5771] The exterior's place for the systems that stream its distant content
/// (module notes): its streamer, the root its content hangs under, its eye, and its door
/// travels. Indoors with the exterior staged, the staged place's; otherwise the current
/// streamer, [`WorldRoot`] and the main camera, as those systems read them before.
#[derive(SystemParam)]
pub struct Exterior<'w, 's> {
    view: Option<Res<'w, ExteriorView>>,
    staged: Option<Res<'w, StagedStreamer>>,
    swaps: Option<Res<'w, SwapCount>>,
    camera: Query<'w, 's, &'static GlobalTransform, WorldCamera>,
    current_root: Query<'w, 's, Entity, With<WorldRoot>>,
    staged_root: Query<'w, 's, Entity, With<StagedRoot>>,
}

impl Exterior<'_, '_> {
    /// The staged place's streamer while it is the exterior drawn ahead.
    fn staged(&self) -> Option<&Streamer> {
        self.staged.as_deref().filter(|_| self.view.as_ref().is_some_and(|v| v.staged)).map(|s| &s.0)
    }

    /// The exterior's streamer: the staged place's while it is the exterior, else
    /// `current` (the current place's, outdoors or indoors).
    pub fn streamer<'a>(&'a self, current: &'a Streamer) -> &'a Streamer {
        self.staged().unwrap_or(current)
    }

    /// The root the exterior's content hangs under.
    pub fn root(&self) -> Option<Entity> {
        match self.staged() {
            Some(_) => self.staged_root.single().ok(),
            None => self.current_root.single().ok(),
        }
    }

    /// The exterior's eye, Bevy space ([`ExteriorView`] while the exterior is staged or a
    /// crossing carried the main camera; the main camera's otherwise).
    pub fn eye(&self) -> Option<Vec3> {
        match &self.view {
            Some(v) if v.carried || self.staged().is_some() => Some(v.pos),
            _ => self.camera.single().ok().map(GlobalTransform::translation),
        }
    }

    /// Door travels behind a loading screen so far: `current`'s count without the seamless
    /// crossings (each place keeps its coordinates, so the exterior is the same place either
    /// side of one). What drew the exterior goes when it changes (the full-detail ring, the
    /// distant objects); with the row off it is `current`'s count.
    pub fn travels(&self, current: &Streamer) -> u64 {
        current.travels.wrapping_sub(self.swaps.as_ref().map_or(0, |s| u64::from(s.0)))
    }
}

/// [`ExteriorView`], [`SkyAnchor`] and the LOD's keeper, after the frame's crossing and
/// staging and before the sky and the exterior's streaming; the staged place's light
/// (`sky::staged_sun`, with the staged interior's [`crate::sky::StagedCellLighting`]) once
/// the sky worked out this frame's.
pub struct ExteriorViewPlugin;

impl Plugin for ExteriorViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ExteriorView>()
            .init_resource::<SkyAnchor>()
            .init_resource::<crate::sky::StagedCellLighting>()
            .add_systems(Update, (update, keep_lod).chain().after(crate::sky::weather_region).after(crate::world::stage_events).before(crate::sky::update_sky))
            .add_systems(Update, crate::sky::staged_sun.after(crate::sky::update_sky));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_sim::refs::LinkKind;
    use fnv_world::doorway::{DoorFrame, PairClass};
    use nvf_play::doors::DoorTiming;
    use nvf_play::seamless::{PairSwing, Phase};
    use nvf_play::Location;

    fn close(a: Vec3, b: Vec3) -> bool {
        a.abs_diff_eq(b, 1e-2)
    }

    /// A Walk pair from a room's door (front towards game +y, where the room's arrivals stand)
    /// to the house's door outside, 5,000 units away and turned a quarter (front towards +x),
    /// staged in `phase`; `dest` the staged place.
    fn place(dest: Location, phase: Phase) -> StagedPlace {
        let near = DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 45.0, height: 140.0 };
        let far = DoorFrame { origin: [5000.0, -2000.0, 300.0], n: [1.0, 0.0], half_width: 45.0, height: 140.0 };
        let map = PairTransform { from: near.origin, to: far.origin, yaw: std::f32::consts::FRAC_PI_2 };
        let link = DoorLink { door: 0x10, partner: 0x20, kind: LinkKind::InteriorExterior, class: PairClass::Walk, near, far, map, dest, cell: 0x30, arrival: ([5040.0, -2000.0, 300.0], 90.0) };
        StagedPlace { link, phase, since: 0.0, away_since: None, swing: PairSwing::default() }
    }

    const OUTSIDE: Location = Location { world: 0xA, interior: None };
    const ROOM: Location = Location { world: 0xA, interior: Some(0x11) };

    /// #5771: only an exterior staged while indoors and drawn ahead (slot A) moves the
    /// exterior's view off the main camera: outdoors (the row off too), an interior staged, or
    /// an exterior not drawn (another worldspace's: no slot) leave it the main camera's.
    #[test]
    fn exterior_view_leaves_the_main_camera_only_for_an_exterior_drawn_ahead_indoors() {
        let out = place(OUTSIDE, Phase::Ready);
        assert!(staged_exterior(None, true, None).is_none(), "nothing staged");
        assert!(staged_exterior(Some(&out), false, Some(Slot::A)).is_none(), "outdoors: the main camera");
        assert!(staged_exterior(Some(&place(ROOM, Phase::Ready)), true, Some(Slot::C)).is_none(), "an interior staged");
        assert!(staged_exterior(Some(&out), true, None).is_none(), "not drawn ahead");
        assert!(staged_exterior(Some(&out), true, Some(Slot::A)).is_some());
    }

    /// #5771: the doorway shows the staged place while a Walk pair opens or stands open, and
    /// after that while door A is not back at rest closed (swinging shut behind the player);
    /// never with the row off or for an Instant pair.
    #[test]
    fn exterior_view_through_doorway_follows_what_the_pair_shows() {
        for (phase, shows) in [(Phase::Loading, false), (Phase::Ready, false), (Phase::Opening, true), (Phase::Open, true), (Phase::Fading { since: 0.0, swapped: false }, false)] {
            assert_eq!(through_doorway(&place(OUTSIDE, phase), true, None), shows, "{phase:?}");
        }
        let mut doors = Doors::default();
        doors.register(0x10, true, DoorTiming { open_end: 1.0, close_end: 1.0, open_sounds: Vec::new(), close_sounds: Vec::new() });
        assert!(through_doorway(&place(OUTSIDE, Phase::Ready), true, Some(&doors)), "door A still open: the closing swing");
        let open = place(OUTSIDE, Phase::Open);
        assert!(!through_doorway(&open, false, Some(&doors)), "the row off");
        let instant = StagedPlace { link: DoorLink { class: PairClass::Instant, ..open.link }, ..open };
        assert!(!through_doorway(&instant, true, Some(&doors)), "an Instant pair shows nothing");
    }

    /// #5771: while the doorway shows the staged exterior its eye is the main camera carried
    /// through the pair into the exterior's coordinates (50 units in front of the near door at
    /// eye height lands 50 units behind the far one, turned a quarter, looking out through it);
    /// with the doors shut, the door's arrival (in front of the far door) at eye height. Both
    /// in Bevy space.
    #[test]
    fn exterior_view_is_the_carried_camera_or_the_arrival_at_eye_height() {
        let link = place(OUTSIDE, Phase::Open).link;
        let eye = game_to_bevy().transform_point(Vec3::new(0.0, 50.0, 112.0));
        assert!(close(bevy_to_game(staged_eye(&link, true, Some(eye))), Vec3::new(4950.0, -2000.0, 412.0)));
        let arrival = Vec3::new(5040.0, -2000.0, 300.0 + nvf_play::player::EYE_HEIGHT);
        assert!(close(bevy_to_game(staged_eye(&link, false, Some(eye))), arrival), "doors shut");
        assert!(close(bevy_to_game(staged_eye(&link, true, None)), arrival), "no main camera");
    }

    /// #5771 (rule 6): the sky stays centred on the main camera; it is shown indoors only while
    /// the doorway shows the staged exterior; while the exterior is staged it turns by the staged
    /// root's placement (its rotation is the placement's, so door B's front, the exterior's own
    /// axes, turns onto door A's back), unturned while the exterior is current.
    #[test]
    fn sky_anchor_is_the_main_camera_turned_by_the_exterior_placement() {
        let cam = Vec3::new(10.0, 120.0, -30.0);
        assert_eq!(anchor_of(cam, true, None, false), SkyAnchor { pos: cam, turn: Quat::IDENTITY, outdoors: true });
        assert_eq!(anchor_of(cam, false, None, false), SkyAnchor { pos: cam, turn: Quat::IDENTITY, outdoors: false });
        let link = place(OUTSIDE, Phase::Open).link;
        let through = anchor_of(cam, false, Some(&link.map), true);
        assert!(through.outdoors && through.pos == cam);
        let placed = crate::world::staged_placement(&link.map).rotation * game_to_bevy().rotation.inverse();
        assert!(through.turn.abs_diff_eq(placed, 1e-5), "{:?} vs the placement's {placed:?}", through.turn);
        let front = |f: &DoorFrame| game_to_bevy().rotation * Vec3::new(f.n[0], f.n[1], 0.0);
        assert!(close(through.turn * front(&link.far), -front(&link.near)), "door B's front onto door A's back");
        assert!(!anchor_of(cam, false, Some(&link.map), false).outdoors, "staged, doors shut: hidden");
    }

    /// #5771: what streams the exterior takes the staged place's streamer, root and eye while
    /// the exterior is staged, the current place's and the main camera's otherwise; its door
    /// travels leave the seamless crossings out.
    #[test]
    fn exterior_view_gives_the_staged_streamer_root_and_eye_only_while_staged() {
        type SeenTuple = (Option<u32>, Option<Entity>, Option<Vec3>, u64);
        #[derive(Resource, Default)]
        struct Seen(Option<SeenTuple>);
        fn look(exterior: Exterior, current: Res<Streamer>, mut seen: ResMut<Seen>) {
            seen.0 = Some((exterior.streamer(&current).interior, exterior.root(), exterior.eye(), exterior.travels(&current)));
        }
        let mut current = crate::sky::cartographer_live_tests::test_streamer(Some(0x11));
        current.travels = 5;
        let pos = Vec3::new(1.0, 2.0, 3.0);
        let mut app = App::new();
        app.insert_resource(current)
            .insert_resource(StagedStreamer(crate::sky::cartographer_live_tests::test_streamer(None)))
            .insert_resource(SwapCount(2))
            .insert_resource(ExteriorView { pos, staged: true, carried: false })
            .init_resource::<Seen>()
            .add_systems(Update, look);
        let here = app.world_mut().spawn(WorldRoot).id();
        let there = app.world_mut().spawn(StagedRoot).id();
        let cam = Vec3::new(-7.0, 8.0, 9.0);
        app.world_mut().spawn((Camera3d::default(), FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 }, GlobalTransform::from_translation(cam)));
        app.update();
        assert_eq!(app.world().resource::<Seen>().0, Some((None, Some(there), Some(pos), 3)), "the staged exterior");
        app.world_mut().resource_mut::<ExteriorView>().staged = false;
        app.update();
        assert_eq!(app.world().resource::<Seen>().0, Some((Some(0x11), Some(here), Some(cam), 3)), "the current place");
    }
}
