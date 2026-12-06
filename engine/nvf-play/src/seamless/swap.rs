//! Seamless doors: the swap (#5771, docs/design/seamless-doors.md).
//!
//! [`apply_swap`] applies a [`PlaceSwap`] on the play side, an exclusive system at the end of
//! `PlaySet::Physics`, in this order:
//! 1. physics: the current and staged worlds trade places and the player's character goes
//!    with the player (`PhysState::swap_place`): behind a fade put down on the door's XTEL,
//!    walked through kept where the doorway's map takes it, on the ground set on the floor
//!    there (the two places' floors need not sit alike under their doors), moving on at its
//!    speed (out of the doorway's passage of the world left: `seamless::doorway` gives it the
//!    one of the door arrived at before its next step); furniture holding the player lets
//!    go, as on travel;
//! 2. the player: feet, heading (the pitch kept unless the swap gives one), and `placed`
//!    behind a fade (walked through, nothing put the player there: the movement's springs
//!    go on, turned with the player, `MovementInertia::walked_through`); the camera, the
//!    body's eye and view and the crosshair's line move with the player, so this frame is
//!    drawn from the place entered: walked through, as the doorway's map takes them (the
//!    feet set on the floor there move nothing drawn: the doorway's blend,
//!    `crossing::blend`, eases the drawn height between the two floors); walked through,
//!    the third-person camera keeps in front of the door arrived at for a while
//!    ([`WalkedIn`]);
//! 3. `Location` is the place entered;
//! 4. the simulation's player stands there, in the cell entered; the game completes the
//!    door's deferred activation (`Game::complete_door_crossing`: the door's arrival, the cell
//!    entered and, behind the fade, the teammates and followers brought along), and the script
//!    runtime takes the cell as entered (`Runtime::crossed_into`), so it is not entered twice;
//! 5. [`SwapCount`] counts the crossing: a camera cut for every temporal history;
//! 6. the place left is the staged place now, through the door arrived at back to the door
//!    used ([`DoorLink::reversed`](super::DoorLink::reversed)), loaded already
//!    ([`StageEvent::Restaged`]), each leaf keeping its swing (the pair's sides trade
//!    places); a crossing behind the fade stays [`Phase::Fading`] until the black has
//!    cleared (`fade::run`), a walked one keeps the pair's phase (open behind the player,
//!    `pair::run` closes it).
//!
//! nvforever's readers of the same `PlaceSwap` swap the render side that frame. No `Travel`
//! is sent, no loading screen shows, nothing is reset or despawned. The autosave after it is
//! `crate::save`'s.
//!
//! Every rule here is NVForever's own [design, #5771].

use super::{release, PairSwing, Phase, PlaceSwap, StageEvent, Staged, StagedPlace, SwapCount, SwapMode, WalkedDoor, WalkedIn};
use crate::activate::outcome::heading_deg;
use crate::control::{Crosshair, PlayerControl};
use crate::furniture::PlayerSeat;
use crate::phys::{PhysState, StagedPhys, SwapArrival};
use crate::player::{sim_pitch, Player, MAX_PITCH};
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
    (ResMut<'static, SimState>, Option<ResMut<'static, ScriptState>>, Option<ResMut<'static, crate::doors::Doors>>),
    (ResMut<'static, WalkedIn>, Option<ResMut<'static, crate::inertia::MovementInertia>>),
    Query<'static, 'static, &'static mut Transform, With<PlayerCamera>>,
);

/// The play side of a crossing (module notes).
pub fn apply_swap(world: &mut World, mut seen: Local<MessageCursor<PlaceSwap>>, state: &mut SystemState<Swapping>) {
    let Some(swap) = world.get_resource::<Messages<PlaceSwap>>().and_then(|m| seen.read(m).last().copied()) else { return };
    let Ok((mut events, time, mut staged, mut count, mut phys, mut staged_phys, (mut player, mut control, mut seat, mut location), (mut sim, mut script, mut clock), (mut walked, mut inertia), mut cams)) = state.get_mut(world) else {
        warn!("seamless: the crossing of door 0x{:08X} was not applied: the play resources are missing", swap.door);
        return;
    };
    let Some(link) = staged.0.as_ref().map(|s| s.link).filter(|l| l.door == swap.door) else {
        warn!("seamless: a crossing of door 0x{:08X}, which is not the staged door; nothing moved", swap.door);
        return;
    };
    let Some(other) = staged_phys.as_mut().and_then(|p| p.0.as_deref_mut()) else {
        warn!("seamless: no staged physics for {:?}; the crossing of door 0x{:08X} is dropped", swap.to, swap.door);
        release(&mut staged, &mut events, clock.as_deref_mut(), "no staged physics to cross into");
        return;
    };
    let faded = swap.mode == SwapMode::Faded;
    // 1. Physics.
    if seat.hold.is_some() || seat.on.is_some() {
        info!("seamless: the player was held by furniture ({:08X}); it lets go", seat.on.unwrap_or(0));
        seat.travelled();
    }
    let feet = phys.swap_place(other, SwapArrival { feet: swap.feet, heading_deg: swap.heading_deg, velocity: swap.velocity, faded });
    // 2. The player, and what follows the player's move.
    let heading = swap.heading_deg.to_radians();
    // Walked through, the view goes where the doorway's map takes it, not onto the floor the
    // feet may have been set on: the doorway's blend eases it between the two floors
    // (`crossing::blend`, `PhysState::swap_place`).
    let cut = PairTransform { from: player.feet, to: if faded { feet } else { swap.feet }, yaw: player.heading - heading };
    if let Some(p) = swap.pitch_deg {
        player.pitch = p.to_radians().clamp(-MAX_PITCH, MAX_PITCH);
    }
    let pitch = player.pitch;
    (player.feet, player.placed, player.heading) = (feet, faded.then_some(feet), heading);
    if !faded {
        if let Some(i) = inertia.as_deref_mut() {
            i.walked_through(cut.yaw, feet);
        }
    }
    walked.0 = (!faded).then_some(WalkedDoor { door: link.partner, frame: link.far });
    player.body_eye = player.body_eye.map(|e| cut.point(e));
    player.body_view = player.body_view.map(|q| Quat::from_rotation_z(cut.yaw) * q);
    control.crosshair = control.crosshair.map(|c| carried(&cut, c));
    let mut camera = None;
    for mut t in &mut cams {
        carry_camera(&cut, &mut t);
        camera = Some(t.translation);
    }
    debug!(
        "seamless: the swap of door 0x{:08X} carries the player and the camera from ({:.1}, {:.1}, {:.1}) to ({:.1}, {:.1}, {:.1}) (game), turned {:.1}°; the camera now at {camera:?} (Bevy)",
        swap.door, cut.from[0], cut.from[1], cut.from[2], cut.to[0], cut.to[1], cut.to[2], cut.yaw.to_degrees()
    );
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
            rt.game.complete_door_crossing(FormId(swap.door), Some(FormId(swap.cell)), from, faded);
            rt.crossed_into(FormId(swap.cell));
        });
    }
    // 5. The camera cut.
    count.0 += 1;
    info!("seamless: crossed 0x{:08X} into {:?} ({:?})", swap.door, swap.to, swap.mode);
    // 6. The place left, staged behind the door arrived at. Its XTEL lands in front of the
    // door used, in the cell `teleport_cell` gives it (a mutual link has it).
    let back = sim.refs.get(FormId(link.partner)).and_then(|q| q.teleport).and_then(|tq| Some((sim.refs.teleport_cell(&tq)?.0, (tq.pos, heading_deg(tq.rot)))));
    let Some((cell, arrival)) = back else {
        release(&mut staged, &mut events, clock.as_deref_mut(), "the door arrived at leads nowhere back");
        return;
    };
    let now = time.elapsed_secs();
    let (phase, since, swing) = match staged.0.as_ref() {
        Some(StagedPlace { phase: Phase::Fading { since, .. }, since: began, swing, .. }) if faded => (Phase::Fading { since: *since, swapped: true }, *began, *swing),
        Some(s) if !faded => (s.phase, s.since, s.swing),
        Some(s) => (Phase::Ready, now, s.swing),
        None => (Phase::Ready, now, PairSwing::default()),
    };
    // Each leaf keeps its swing: the door arrived at is the near one now.
    let swing = PairSwing { near: swing.far, far: swing.near, ..swing };
    let back = link.reversed(swap.from, cell, arrival);
    staged.0 = Some(StagedPlace { link: back, phase, since, away_since: None, swing });
    events.write(StageEvent::Restaged(back));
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

    /// #5771: what follows the player through a walked crossing (the camera, the body's eye,
    /// the crosshair's line) moves as the pair's own map moves it: the player's feet and
    /// heading carried by the map give the same move, in game and in Bevy space.
    #[test]
    fn the_view_moves_with_the_player_as_the_pairs_map_does() {
        let map = PairTransform { from: [100.0, 200.0, 10.0], to: [-5000.0, 300.0, -40.0], yaw: 2.3 };
        let (feet, heading) = ([90.0, 230.0, 10.0], 0.7f32);
        let cut = PairTransform { from: feet, to: map.point(feet), yaw: heading - map.heading_deg(heading.to_degrees()).to_radians() };
        for p in [[80.0, 260.0, 120.0], [300.0, -40.0, 0.0]] {
            assert!(close(cut.point(p), map.point(p), 1e-2), "{:?} vs {:?}", cut.point(p), map.point(p));
        }
        let eye = [80.0, 260.0, 120.0];
        let mut t = Transform::from_translation(to_bevy(eye)).with_rotation(look_rotation(heading, -0.2));
        carry_camera(&cut, &mut t);
        assert!(close(to_game(t.translation), map.point(eye), 1e-2));
        assert!(close(to_game(t.rotation * Vec3::NEG_Z), map.dir(look_dir(heading, -0.2)), 1e-4));
        let c = carried(&cut, Crosshair::placed(eye, heading, -0.2, [90.0, 230.0, 100.0]));
        assert!(close(c.dir, map.dir(look_dir(heading, -0.2)), 1e-4) && close(c.camera, map.point(eye), 1e-2));
    }
}
