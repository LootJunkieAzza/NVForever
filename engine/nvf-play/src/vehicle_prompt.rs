//! Label the nearest available seat or trunk. The mod handles the key press.

use bevy::prelude::*;
use fnv_codemod::phase2d::SeatRole;

use crate::activate::{Target, Targeted, outcome::Action, pick::Source};
use crate::codemod_p2d::{Phase2dBridge, VehicleSeatSnapshot};
use crate::furniture::PlayerSeat;
use crate::player::Player;

/// How close to a vehicle's chassis box (game units) the player must stand to use it.
const USE_RANGE: f32 = 150.0;
/// How far behind the chassis box the trunk point sits (game units, 0.25 m).
const TRUNK_BEHIND: f32 = 17.5;

/// What E does to a vehicle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VehicleUse {
    Driver,
    Passenger,
    BackSeat,
    Trunk,
}

impl VehicleUse {
    fn verb(self) -> &'static str {
        match self {
            VehicleUse::Driver => "Drive",
            VehicleUse::Passenger => "Passenger Seat",
            VehicleUse::BackSeat => "Back Seat",
            VehicleUse::Trunk => "Open Trunk",
        }
    }
}

fn local_point(v: &VehicleSeatSnapshot, world: Vec3) -> Vec3 {
    let rot = Quat::from_array(v.rot).normalize();
    rot.inverse() * (world - Vec3::from_array(v.pos))
}

/// Distance from the local player position to the vehicle's chassis box (0 inside it).
fn chassis_distance(v: &VehicleSeatSnapshot, p: Vec3) -> f32 {
    let he = Vec3::from_array(v.half_extents);
    (p - p.clamp(-he, he)).length()
}

/// The use E takes on `v` for a player standing at `player`, and the chassis distance;
/// `None` when it is out of range or has no free seat and no trunk.
fn choose_use(v: &VehicleSeatSnapshot, player: Vec3) -> Option<(VehicleUse, f32)> {
    let p = local_point(v, player);
    let d = chassis_distance(v, p);
    if !d.is_finite() || d > USE_RANGE {
        return None;
    }
    let mut best: Option<(VehicleUse, f32)> = None;
    let mut consider = |u: VehicleUse, at: Vec3| {
        let dist = p.distance(at);
        if best.is_none_or(|(_, b)| dist < b) {
            best = Some((u, dist));
        }
    };
    for (index, s) in v.seats.iter().enumerate() {
        if s.occupant.is_some() {
            continue;
        }
        let usage = match s.role {
            SeatRole::Driver => VehicleUse::Driver,
            SeatRole::Passenger if index > 1 => VehicleUse::BackSeat,
            SeatRole::Passenger => VehicleUse::Passenger,
            SeatRole::Gunner => continue,
        };
        consider(usage, Vec3::from_array(s.local_pos));
    }
    if v.has_trunk {
        consider(
            VehicleUse::Trunk,
            Vec3::new(0.0, -(v.half_extents[1] + TRUNK_BEHIND), 0.0),
        );
    }
    best.map(|(u, _)| (u, d))
}

fn prompt_for(v: &VehicleSeatSnapshot, u: VehicleUse, distance: f32) -> Targeted {
    let name = match u {
        VehicleUse::Trunk => format!("{} Trunk", v.name),
        _ => v.name.clone(),
    };
    Targeted {
        form_id: u32::default(),
        name,
        action: Action::Custom(u.verb().into()),
        distance,
        source: Source::Bounds,
        crime: false,
        empty: false,
        through: None,
    }
}

/// Shows the vehicle prompt when nothing else is targeted.
fn show_vehicle_prompt(
    bridge: Option<Res<Phase2dBridge>>,
    player: Option<Res<Player>>,
    seat: Option<Res<PlayerSeat>>,
    mut target: ResMut<Target>,
) {
    if target.0.is_some() {
        return;
    }
    let (Some(bridge), Some(player)) = (bridge, player) else {
        return;
    };
    if seat.is_some_and(|s| s.hold.is_some() || s.on.is_some()) {
        return;
    }
    let feet = Vec3::from_array(player.feet);
    let vehicles = bridge.vehicles_snapshot();
    if vehicles.iter().any(|v| {
        v.seats
            .iter()
            .any(|s| s.occupant == Some(fnv_sim::FormId::PLAYER_REF.0))
    }) {
        return;
    }
    let best = vehicles
        .iter()
        .filter_map(|v| choose_use(v, feet).map(|(u, d)| (v, u, d)))
        .min_by(|a, b| a.2.total_cmp(&b.2));
    if let Some((v, u, d)) = best {
        target.0 = Some(prompt_for(v, u, d));
    }
}

pub(crate) struct VehiclePromptPlugin;

impl Plugin for VehiclePromptPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            show_vehicle_prompt
                .in_set(crate::PlaySet::Activation)
                .after(crate::activate::find_target)
                .before(crate::quick_loot::follow)
                .run_if(in_state(crate::PlayState::Playing)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codemod_p2d::SeatSnapshot;

    fn car() -> VehicleSeatSnapshot {
        let seat = |role, x, y| SeatSnapshot {
            role,
            local_pos: [x, y, 60.0],
            occupant: None,
        };
        VehicleSeatSnapshot {
            name: "Test Car".into(),
            pos: [1000.0, 2000.0, 0.0],
            rot: Quat::IDENTITY.to_array(),
            half_extents: [75.0, 180.0, 30.0],
            has_trunk: true,
            seats: vec![
                seat(SeatRole::Driver, -34.0, 24.0),
                seat(SeatRole::Passenger, 34.0, 24.0),
                seat(SeatRole::Passenger, -30.0, -36.0),
            ],
        }
    }

    #[test]
    fn prompt_names_the_vehicle_and_nearest_use() {
        let v = car();
        for (x, y, verb, name) in [
            (880., 2024., "Drive", "Test Car"),
            (1120., 2024., "Passenger Seat", "Test Car"),
            (880., 1964., "Back Seat", "Test Car"),
            (1000., 1760., "Open Trunk", "Test Car Trunk"),
        ] {
            let (usage, distance) = choose_use(&v, Vec3::new(x, y, 0.)).unwrap();
            let prompt = prompt_for(&v, usage, distance);
            assert_eq!(prompt.action, Action::Custom(verb.into()));
            assert_eq!(prompt.name, name);
        }
    }

    #[test]
    fn skips_taken_seats_and_missing_trunk() {
        let mut v = car();
        v.has_trunk = false;
        v.seats[0].occupant = Some(fnv_sim::FormId::PLAYER_REF.0);
        let feet = Vec3::new(880., 2024., 0.);
        assert_eq!(choose_use(&v, feet).unwrap().0, VehicleUse::BackSeat);
        v.seats.truncate(1);
        assert!(choose_use(&v, feet).is_none());
    }

    #[test]
    fn rotated_chassis_controls_range_and_trunk_position() {
        let mut v = car();
        v.rot = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2).to_array();
        let (usage, distance) = choose_use(&v, Vec3::new(1240., 2000., 0.)).unwrap();
        assert_eq!(usage, VehicleUse::Trunk);
        assert!((distance - 60.).abs() < 0.01);
        assert!(choose_use(&v, Vec3::new(1340., 2000., 0.)).is_none());
    }
}
