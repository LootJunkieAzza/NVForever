//! Seamless doors: openings, the load doors whose model draws nothing but darkness (#5771,
//! docs/design/seamless-doors.md §13; `fnv_world::opening`).
//!
//! A pair of two openings (`DoorKind::Opening`: an invisible door in a cave mouth or a tunnel's
//! end, a force field's door, a black curtain) has nothing to swing: once its far side is
//! ready it stands open while the player is near ([`Phase::Open`], [`SHOWN_AWAY`]: the placed
//! view shows the far side through it), and the player walks in (`super::crossing`). E on its
//! door goes through behind the fade at once (`Staged::ready_door`, `Staged::begin_opening`).
//! While it stands open, and while a crossing through it fades, neither door's collision is
//! solid: the invisible wall the door stands for is the doorway; otherwise it is solid again.
//! Each door is framed at the front face of its drawn box, so what it draws lies behind the
//! doorway's plane, where the placed view cuts it.
//!
//! An opening beside a door that swings or plays its own sequences goes through behind the
//! fade (`fnv_world::opening::opening_pair_class`).
//!
//! Every rule here is NVForever's own [design, #5771].

use super::stage::{distance, STAGE_NEAR};
use super::{DoorLink, FarModel, PairSwing, Phase, Staged};
use crate::doors::Doors;
use crate::phys::{PhysState, StagedPhys};
use crate::player::Player;
use crate::PlaySet;
use bevy::prelude::*;
use fnv_world::doorway::{DoorInputs, DoorKind, PairClass};
use fnv_world::opening::{classify_opening, fitted, opening_frame, opening_pair_class};

/// A ready opening pair stands open while the eye is within [`STAGE_NEAR`] of its near
/// opening (where staging a door begins: the far side shows as soon as it can), and is ready
/// again, its far side hidden and its doors solid, once the eye is further than this: within
/// `stage::STAGE_FAR`, so that the pair can then be released as any other (game units)
/// [design, #5771].
pub const SHOWN_AWAY: f32 = 1000.0;

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, run.in_set(PlaySet::Physics).after(super::stage::stage).before(super::fade::run));
}

/// A door's placement as framing reads it: position, rotation (radians), scale.
pub type Placed = Option<([f32; 3], [f32; 3], f32)>;

/// `record` framed as an opening when the door's drawn shapes show nothing (`model.opening`):
/// at the front face of its drawn box (`fnv_world::opening::opening_frame`, placed as `placed`
/// says), facing its arrivals (`record.marker`), logged. Without a frame when no axis of its
/// box stands upright or it lies (it fades: [`kind`]); any other door keeps `record`'s.
pub fn framed(door: u32, record: DoorInputs, model: FarModel, placed: Placed) -> DoorInputs {
    if !model.opening {
        return record;
    }
    let framed = match (model.bounds.filter(|&b| fnv_world::door_shape::spans(b)), placed, record.marker) {
        (Some(bounds), Some((pos, rot, scale)), Some(marker)) => opening_frame(pos, rot, scale, bounds, marker),
        _ => Err("no bounds"),
    };
    match framed {
        Ok(f) => {
            info!("seamless: door 0x{door:08X} draws nothing but darkness: an opening, framed at its front face, {:.0} wide, {:.0} high", 2.0 * f.half_width, f.height);
            DoorInputs { frame: Some(f), ..record }
        }
        Err(why) => {
            info!("seamless: door 0x{door:08X} draws nothing but darkness but is no opening ({why}): it fades");
            DoorInputs { frame: None, ..record }
        }
    }
}

/// Both doors of a pair framed ([`framed`]: `(door, record, model, placement)` each), two
/// openings then fitted to each other (`fnv_world::opening::fitted`: the narrower width and
/// the lower height), logged when that narrows either.
pub fn framed_pair(near: (u32, DoorInputs, FarModel, Placed), far: (u32, DoorInputs, FarModel, Placed)) -> (DoorInputs, DoorInputs) {
    let (a, b) = (framed(near.0, near.1, near.2, near.3), framed(far.0, far.1, far.2, far.3));
    let (Some(fa), Some(fb), true) = (a.frame, b.frame, near.2.opening && far.2.opening) else { return (a, b) };
    let (na, nb) = fitted(fa, fb);
    if (na, nb) != (fa, fb) {
        info!("seamless: openings 0x{:08X} and 0x{:08X} fitted to each other: {:.0} wide, {:.0} high", near.0, far.0, 2.0 * na.half_width, na.height);
    }
    (DoorInputs { frame: Some(na), ..a }, DoorInputs { frame: Some(nb), ..b })
}

/// The kind of a door whose drawn shapes show nothing ([`framed`]'s `record`): an opening when
/// its frame and arrivals make one (`fnv_world::opening::classify_opening`), else Instant.
pub fn kind(record: &DoorInputs) -> DoorKind {
    record.frame.map_or(DoorKind::Instant, |f| classify_opening(&f, record.marker).0)
}

/// The pair's swing when an opening is among its doors, `near` and `far` (`choose_swing`'s
/// first say, logged): two openings stand open with nothing swinging
/// ([`PairSwing::opening`]); an opening beside any other door goes through behind the fade
/// (`Some(None)`). `None` when neither door is an opening.
pub fn swing(link: &DoorLink, near: DoorKind, far: DoorKind) -> Option<Option<PairSwing>> {
    match opening_pair_class(near, far)? {
        PairClass::Walk => {
            info!("seamless: doors 0x{:08X} and 0x{:08X} are openings: the pair stands open while its far side is ready", link.door, link.partner);
            Some(Some(PairSwing { opening: true, ..PairSwing::default() }))
        }
        PairClass::Instant => {
            let (opening, other) = if near == DoorKind::Opening { (link.door, link.partner) } else { (link.partner, link.door) };
            info!("seamless: door 0x{opening:08X} is an opening and 0x{other:08X} a door that moves: through the fade");
            Some(None)
        }
    }
}

/// An opening pair on its way (module notes): ready with the eye near ([`SHOWN_AWAY`]), it
/// stands open, both doors open at rest on the door clock (`Doors::register_opening`: what
/// walks, lights and sounds through a doorway reads the clock); open with the eye away, it is
/// ready again. Standing open or fading through, neither door's collision is solid (`off`: the
/// pair made so, as an unordered pair: a crossing turns the link round); otherwise it is solid
/// again.
#[allow(clippy::type_complexity)] // a Bevy system: its parameters
fn run(
    time: Res<Time>,
    player: Option<Res<Player>>,
    (mut staged, mut doors): (ResMut<Staged>, Option<ResMut<Doors>>),
    (mut phys, mut staged_phys): (ResMut<PhysState>, Option<ResMut<StagedPhys>>),
    mut off: Local<Option<(u32, u32)>>,
) {
    let now = time.elapsed_secs();
    let eye = player.as_deref().map(Player::eye);
    if let (Some(s), Some(eye)) = (staged.0.as_mut().filter(|s| s.swing.opening), eye) {
        let near = distance(&s.link.near, eye);
        match s.phase {
            Phase::Ready if near <= STAGE_NEAR => {
                (s.phase, s.since) = (Phase::Open, now);
                info!("seamless: openings 0x{:08X} and 0x{:08X} stand open", s.link.door, s.link.partner);
            }
            Phase::Open if near > SHOWN_AWAY => {
                (s.phase, s.since) = (Phase::Ready, now);
                info!("seamless: openings 0x{:08X} and 0x{:08X} stand ready: the player went away", s.link.door, s.link.partner);
            }
            _ => {}
        }
    }
    let open = staged.0.as_ref().filter(|s| s.swing.opening && matches!(s.phase, Phase::Open | Phase::Fading { .. })).map(|s| (s.link.door, s.link.partner));
    if let (Some((door, partner)), Some(doors)) = (open, doors.as_deref_mut()) {
        for id in [door, partner] {
            if doors.is_open(id) != Some(true) {
                doors.register_opening(id);
            }
        }
    }
    let want = open.map(|(a, b)| (a.min(b), a.max(b)));
    let mut solid = |id: u32, on: bool| {
        let here = phys.world.set_ref_solid(id, on);
        here + staged_phys.as_deref_mut().and_then(|p| p.0.as_deref_mut()).map_or(0, |p| p.world.set_ref_solid(id, on))
    };
    if let Some((a, b)) = off.filter(|_| *off != want) {
        solid(a, true);
        solid(b, true);
        info!("seamless: openings 0x{a:08X} and 0x{b:08X} are solid again");
        *off = None;
    }
    if let Some((a, b)) = want {
        let made = solid(a, false) + solid(b, false);
        if off.is_none() {
            info!("seamless: openings 0x{a:08X} and 0x{b:08X} are no wall while they stand open ({made} colliders)");
        }
        *off = want;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Location;
    use fnv_sim::refs::LinkKind;
    use fnv_world::doorway::{DoorFrame, PairTransform};

    /// An invisible door's drawn box: 64 deep (x), 512 wide (y), 480 high (z).
    const BOX: ([f32; 3], [f32; 3]) = ([-32.0, -256.0, 0.0], [32.0, 256.0, 480.0]);

    fn record(marker: [f32; 3]) -> DoorInputs {
        DoorInputs { frame: None, flags: 0, open_close: false, other_sequences: false, thickness: 0.0, marker: Some(marker), two_leaves: false, model_fade: None }
    }

    /// #5771: two doors whose models show nothing are framed at their boxes' front faces and
    /// fitted to the narrower one, and are openings; a door whose model shows something keeps its
    /// record's frame.
    #[test]
    fn openings_are_framed_at_their_front_faces_fitted_to_each_other() {
        let model = FarModel { opening: true, bounds: Some(BOX), ..FarModel::default() };
        // A wide cave mouth facing -x (arrivals at -x) and a narrower one, scaled 0.5, facing +x.
        let near = (1, record([-300.0, 0.0, 20.0]), model, Some(([0.0; 3], [0.0; 3], 1.0)));
        let far = (2, record([5300.0, 0.0, 20.0]), model, Some(([5000.0, 0.0, 0.0], [0.0; 3], 0.5)));
        let (a, b) = framed_pair(near, far);
        let (fa, fb) = (a.frame.expect("framed"), b.frame.expect("framed"));
        assert_eq!((fa.n, fb.n), ([-1.0, 0.0], [1.0, 0.0]), "facing the arrivals");
        assert!((fa.origin[0] + 32.0).abs() < 1e-3 && (fb.origin[0] - 5016.0).abs() < 1e-3, "at the front faces: {fa:?} {fb:?}");
        assert_eq!((fa.half_width, fa.height, fb.half_width, fb.height), (128.0, 240.0, 128.0, 240.0), "fitted to the narrower");
        assert_eq!((kind(&a), kind(&b)), (DoorKind::Opening, DoorKind::Opening));
        let shown = FarModel { opening: false, ..model };
        let (c, _) = framed_pair((1, record([-300.0, 0.0, 20.0]), shown, near.3), far);
        assert_eq!(c.frame, None, "a door that shows something keeps its record's frame");
        let lying = framed(3, record([0.0, 0.0, 300.0]), FarModel { bounds: Some(([-256.0, -256.0, 0.0], [256.0, 256.0, 8.0])), ..model }, near.3);
        assert_eq!((lying.frame, kind(&lying)), (None, DoorKind::Instant), "a black hole in a floor fades");
    }

    /// #5771: two openings stand open with nothing swinging; an opening beside a door that
    /// moves goes through behind the fade; with no opening, the swing is chosen as for any
    /// pair.
    #[test]
    fn two_openings_stand_open_and_one_beside_a_door_fades() {
        let f = DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 128.0, height: 240.0 };
        let link = DoorLink { door: 1, partner: 2, kind: LinkKind::ExteriorInterior, class: PairClass::Walk, near: f, far: f, map: PairTransform::between(&f, &f), dest: Location { world: 1, interior: Some(2) }, cell: 2, arrival: ([0.0, 60.0, 0.0], 0.0) };
        assert_eq!(swing(&link, DoorKind::Opening, DoorKind::Opening), Some(Some(PairSwing { opening: true, ..PairSwing::default() })));
        assert_eq!(swing(&link, DoorKind::Opening, DoorKind::Leaf), Some(None));
        assert_eq!(swing(&link, DoorKind::Played, DoorKind::Opening), Some(None));
        assert_eq!(swing(&link, DoorKind::Leaf, DoorKind::Sequenced), None);
    }
}
