//! The loading screen's frames after a change of place (`Runtime::frozen_this_frame`) and a
//! seam walk-through's exemption from them (`Runtime::crossed_seam_into`, #8713): the clock
//! the scripts run on stops for a door's travel and goes on through a walk-through.
use super::*;

const WASTE: Location = Location { world: 0xA, interior: None };
const TOWN: Location = Location { world: 0xB, interior: None };
const SALOON: Location = Location { world: 0xA, interior: Some(0x11) };
const DT: f64 = 0.1;

/// One scripts' frame as `run_scripts` takes it: the place noted, then the game's frame with
/// the loading flag that gave. Whether the frame was a loading screen's.
fn frame(rt: &mut Runtime, at: Location) -> bool {
    let loading = rt.frozen_this_frame(at);
    rt.game.loading = loading;
    rt.game.cfg.frame_seconds = DT;
    rt.game.tick();
    loading
}

/// A runtime whose first frame was in `at`.
fn runtime_at(at: Location) -> Runtime {
    let mut rt = ScriptState::over_no_plugins().rt.unwrap();
    assert!(!frame(&mut rt, at), "the first frame notes the place and freezes nothing");
    rt
}

fn passed(rt: &Runtime, since: f64, frames: u32) -> bool {
    (rt.game.time - since - DT * f64::from(frames)).abs() < 1e-9
}

/// A door's travel: the two frames after the place changed are the loading screen's, and
/// game time does not count in them.
#[test]
fn a_door_travel_stops_the_clock_for_the_two_loading_frames() {
    let mut rt = runtime_at(WASTE);
    let before = rt.game.time;
    for n in 1..=2 {
        assert!(frame(&mut rt, SALOON), "frame {n} after the move");
        assert_eq!(rt.game.time, before, "no game time in frame {n}");
    }
    assert!(!frame(&mut rt, SALOON), "the third frame is the game's again");
    assert!(passed(&rt, before, 1));
}

/// A seam walk-through: `apply_swap` told the runtime the place, so no frame after it is a
/// loading screen's and the clock counts every one, the frame of the crossing included.
#[test]
fn a_seam_walk_through_does_not_stop_the_clock() {
    let mut rt = runtime_at(WASTE);
    let before = rt.game.time;
    rt.crossed_seam_into(FormId(0x1234), TOWN);
    for n in 1..=3 {
        assert!(!frame(&mut rt, TOWN), "frame {n} after the walk-through");
        assert!(passed(&rt, before, n), "game time counted frame {n}: {} from {before}", rt.game.time);
    }
}

/// The exemption is for the walk-through alone: a door travel after one freezes as ever, and
/// a freeze already running when a walk-through comes is left to end.
#[test]
fn a_door_travel_after_a_walk_through_still_freezes_and_a_running_freeze_ends() {
    let mut rt = runtime_at(WASTE);
    rt.crossed_seam_into(FormId(0x1234), TOWN);
    assert!(!frame(&mut rt, TOWN));
    let before = rt.game.time;
    assert!(frame(&mut rt, SALOON), "the door travel after the walk-through");
    // A walk-through in the freeze's second frame: the freeze is not cut short.
    rt.crossed_seam_into(FormId(0x1235), WASTE);
    assert!(frame(&mut rt, WASTE), "the second frame of the door's freeze");
    assert_eq!(rt.game.time, before);
    assert!(!frame(&mut rt, WASTE));
    assert!(passed(&rt, before, 1));
}
