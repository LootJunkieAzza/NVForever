//! Seamless doors: the swap (#5771, docs/design/seamless-doors.md).
//!
//! [`apply_swap`] applies a [`PlaceSwap`] on the play side, an exclusive system at the end of
//! `PlaySet::Physics`, in this order:
//! 1. physics: the current and staged worlds trade places and the player's character goes
//!    with the player, put down at the door's XTEL by door travel's arrival rule
//!    (`PhysState::swap_place`); furniture holding the player lets go, as on travel;
//! 2. the player: feet, `placed` and heading (the pitch kept); the camera, the body's eye and
//!    view and the crosshair's line move with the player, so this frame is drawn from the
//!    place entered;
//! 3. `Location` is the place entered;
//! 4. the simulation's player stands there, in the cell entered; the game completes the
//!    door's deferred activation (`Game::complete_door_crossing`: the door's arrival, the cell
//!    entered, the teammates and followers brought along), and the script runtime takes the
//!    cell as entered (`Runtime::crossed_into`), so it is not entered twice;
//! 5. [`SwapCount`] counts the crossing: a camera cut for every temporal history;
//! 6. the place left is the staged place now, through the door arrived at back to the door
//!    used ([`DoorLink::reversed`](super::DoorLink::reversed)), loaded already and ready
//!    ([`StageEvent::Restaged`]): E on that door cuts straight back.
//!
//! nvforever's readers of the same `PlaceSwap` swap the render side that frame. No `Travel`
//! is sent, no loading screen shows, nothing is reset or despawned. The autosave after it is
//! `crate::save`'s.
//!
//! Every rule here is NVForever's own [design, #5771].

use super::{Phase, PlaceSwap, StageEvent, Staged, StagedPlace, SwapCount};
use crate::activate::outcome::heading_deg;
use crate::control::{Crosshair, PlayerControl};
use crate::furniture::PlayerSeat;
use crate::phys::{PhysState, StagedPhys, SwapArrival};
use crate::player::{sim_pitch, Player};
use crate::script::{with_world, ScriptState};
use crate::sim::SimState;
use crate::space::{to_bevy, to_game};
use crate::{Location, PlaySet, PlayerCamera};
use bevy::ecs::message::MessageCursor;
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use fnv_sim::FormId;
use fnv_world::doorway::PairTransform;

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, apply_swap.in_set(PlaySet::Physics).after(crate::control::place_camera).after(super::stage::stage).after(super::fade::run));
}

/// What [`apply_swap`] changes.
type Swapping = (
    MessageWriter<'static, StageEvent>,
    Res<'static, Time>,
    ResMut<'static, Staged>,
    ResMut<'static, SwapCount>,
    ResMut<'static, PhysState>,
    Option<ResMut<'static, StagedPhys>>,
    (ResMut<'static, Player>, ResMut<'static, PlayerControl>, ResMut<'static, PlayerSeat>, ResMut<'static, Location>),
    (ResMut<'static, SimState>, Option<ResMut<'static, ScriptState>>),
    Query<'static, 'static, &'static mut Transform, With<PlayerCamera>>,
);

/// The play side of a crossing (module notes).
pub fn apply_swap(world: &mut World, mut seen: Local<MessageCursor<PlaceSwap>>, state: &mut SystemState<Swapping>) {
    let Some(swap) = world.get_resource::<Messages<PlaceSwap>>().and_then(|m| seen.read(m).last().copied()) else { return };
    let Ok((mut events, time, mut staged, mut count, mut phys, mut staged_phys, (mut player, mut control, mut seat, mut location), (mut sim, mut script), mut cams)) = state.get_mut(world) else {
        warn!("seamless: the crossing of door 0x{:08X} was not applied: the play resources are missing", swap.door);
        return;
    };
    let mut send = |e| {
        events.write(e);
    };
    let Some(link) = staged.place.as_ref().map(|s| s.link).filter(|l| l.door == swap.door) else {
        warn!("seamless: a crossing of door 0x{:08X}, which is not the staged door; nothing moved", swap.door);
        return;
    };
    let Some(other) = staged_phys.as_mut().and_then(|p| p.0.as_deref_mut()) else {
        warn!("seamless: no staged physics for {:?}; the crossing of door 0x{:08X} is dropped", swap.to, swap.door);
        staged.release("no staged physics to cross into", &mut send);
        return;
    };
    // 1. Physics.
    if seat.hold.is_some() || seat.on.is_some() {
        info!("seamless: the player was held by furniture ({:08X}); it lets go", seat.on.unwrap_or(0));
        seat.travelled();
    }
    let feet = phys.swap_place(other, SwapArrival { feet: swap.feet, heading_deg: swap.heading_deg });
    // 2. The player, and what follows the player's move.
    let heading = swap.heading_deg.to_radians();
    let cut = PairTransform { from: player.feet, to: feet, yaw: player.heading - heading };
    let pitch = player.pitch;
    (player.feet, player.placed, player.heading) = (feet, Some(feet), heading);
    player.body_eye = player.body_eye.map(|e| cut.point(e));
    player.body_view = player.body_view.map(|q| Quat::from_rotation_z(cut.yaw) * q);
    control.crosshair = control.crosshair.map(|c| carried(&cut, c));
    for mut t in &mut cams {
        carry_camera(&cut, &mut t);
    }
    // 3. The place.
    *location = swap.to;
    // 4. The simulation's player, then the door's activation completed.
    let from = sim.world.peek(FormId::PLAYER_REF).map(|p| (p.cell, p.pos));
    match sim.world.get(FormId::PLAYER_REF) {
        Ok(s) => {
            (s.pos, s.cell) = (feet, Some(FormId(swap.cell)));
            (s.rot[2], s.rot[0]) = (heading, sim_pitch(pitch));
        }
        Err(e) => warn!("seamless: the simulation's player reference: {e}"),
    }
    if let Some(rt) = script.as_mut().and_then(|s| s.rt.as_mut()) {
        with_world(rt, &mut sim, |rt| {
            rt.game.complete_door_crossing(FormId(swap.door), Some(FormId(swap.cell)), from);
            rt.crossed_into(FormId(swap.cell));
        });
    }
    // 5. The camera cut.
    count.0 += 1;
    let now = time.elapsed_secs();
    let (frames, secs) = staged.crossing.map_or((0, 0.0), |c| (c.frames, now - c.began));
    info!("seamless: crossed 0x{:08X} into {:?} ({:?}, {frames} frames and {secs:.2} s from E)", swap.door, swap.to, swap.mode);
    // 6. The place left, staged behind the door arrived at. Its XTEL lands in front of the
    // door used, in the cell `teleport_cell` gives it (a mutual link has it).
    let back = sim.refs.get(FormId(link.partner)).and_then(|q| q.teleport).and_then(|tq| Some((sim.refs.teleport_cell(&tq)?.0, (tq.pos, heading_deg(tq.rot)))));
    let Some((cell, arrival)) = back else {
        // The place left goes; a held crossing's black still clears (`fade::run`).
        staged.drop_place("the door arrived at leads nowhere back", &mut send);
        return;
    };
    let back = link.reversed(swap.from, cell, arrival);
    staged.place = Some(StagedPlace { link: back, phase: Phase::Ready, since: now, away_since: None });
    send(StageEvent::Restaged(back));
}

/// The crosshair's line moved by `cut` (game space).
fn carried(cut: &PairTransform, c: Crosshair) -> Crosshair {
    Crosshair { camera: cut.point(c.camera), dir: cut.dir(c.dir), pivot: cut.point(c.pivot), shoulder: c.shoulder }
}

/// The camera's pose (Bevy space) moved by `cut` (game space; a turn about game +Z is one
/// about Bevy +Y).
fn carry_camera(cut: &PairTransform, t: &mut Transform) {
    t.translation = to_bevy(cut.point(to_game(t.translation)));
    t.rotation = Quat::from_rotation_y(cut.yaw) * t.rotation;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::{look_dir, look_rotation};

    fn close(a: [f32; 3], b: [f32; 3], eps: f32) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < eps)
    }

    /// #5771: what follows the player through a crossing (the camera, the crosshair's line)
    /// moves as the player does: the eye where the cut puts it, the view turned as the
    /// player's heading is, in game and in Bevy space alike.
    #[test]
    fn the_view_moves_with_the_player_through_the_cut() {
        // The player stood at `feet` facing 40° and arrives at the door's XTEL facing 160°.
        let (feet, heading, arrived, arrival_heading) = ([90.0, 230.0, 10.0], 40f32.to_radians(), [-5000.0, 300.0, -40.0], 160f32.to_radians());
        let cut = PairTransform { from: feet, to: arrived, yaw: heading - arrival_heading };
        assert!(close(cut.point(feet), arrived, 1e-3));
        let eye = [80.0, 260.0, 120.0];
        let mut t = Transform::from_translation(to_bevy(eye)).with_rotation(look_rotation(heading, -0.2));
        carry_camera(&cut, &mut t);
        assert!(close(to_game(t.translation), cut.point(eye), 1e-2));
        // The view looks the way the player now faces, at the same pitch.
        assert!(close(to_game(t.rotation * Vec3::NEG_Z), look_dir(arrival_heading, -0.2), 1e-4), "{:?}", to_game(t.rotation * Vec3::NEG_Z));
        let c = carried(&cut, Crosshair::placed(eye, heading, -0.2, [90.0, 230.0, 100.0]));
        assert!(close(c.dir, look_dir(arrival_heading, -0.2), 1e-4) && close(c.camera, cut.point(eye), 1e-2));
    }
}
