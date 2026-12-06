//! Seamless doors: the crossing, a cut or a held black (#5771, docs/design/seamless-doors.md).
//!
//! A crossing ([`Staged::crossing`], begun by activation through [`Staged::cross`]) goes one
//! of two ways:
//! - [`SwapMode::Cut`], the door's far side staged and ready at E: [`run`] sends the
//!   [`PlaceSwap`] in its first frame, the frame after E, before that frame is drawn, with no
//!   black. The camera moves with the player (`swap::apply_swap`), so that frame is drawn in
//!   the place entered, and every temporal history is cut (`SwapCount`).
//! - [`SwapMode::Held`], not ready: the screen goes black over [`FADE_OUT`] and stays black
//!   until the far side, staged at once (`stage::stage`), is ready, however long that takes:
//!   no cap, no loading screen. The swap goes out at full black (the player lands on the
//!   door's XTEL with its heading, standing still, the pitch kept) and the black clears over
//!   [`FADE_IN`] in the place entered. Once the black has lasted [`WATCH_SECS`], and again
//!   every [`WATCH_SECS`], a watchdog says what it still waits for; it changes nothing.
//!
//! - The black is a full-screen interface node over every menu and under the loading screen
//!   ([`FADE_Z`]). The game clock does not stop for it; while a menu holds the game (its clock
//!   stands still) the node is hidden, so the menu shows.
//! - While a crossing lasts the player cannot move or activate, turn the view, open the
//!   Pip-Boy or see the prompt ([`HELD`]): the groups scripts lock with DisablePlayerControls,
//!   held through `control::ControlLocks` beside the scripts' own from after the scripts'
//!   frame ([`hold_controls`]) and taken off again before the next one compares its locks with
//!   them (`script::sync_locks`; [`release_controls`]), so the scripts' locks, their count and
//!   their log are as without the crossing.
//! - A staged place released during the crossing (any travel) ends it at once.
//!
//! Every rule and constant here is NVForever's own [design, #5771].

use super::stage::not_ready;
use super::{Phase, PlaceSwap, Staged, StagedRender, SwapMode};
use crate::control::ControlLocks;
use crate::phys::StagedPhys;
use crate::{Location, PlaySet, PlayState};
use bevy::prelude::*;

/// Seconds a held black takes to come up; the swap goes out at full black, at the earliest
/// [design, #5771].
pub const FADE_OUT: f32 = 0.18;
/// Seconds it takes to clear in the place entered [design, #5771].
pub const FADE_IN: f32 = 0.25;
/// The black's stacking level: over every menu (the pause menu's 110, a form's 180), under
/// the loading screen's 200 [design, #5771].
pub const FADE_Z: i32 = 199;
/// Seconds a held black lasts before the watchdog says what it still waits for, and between
/// its lines after that [design, #5771; the owner, 2026-12-05: no cap, a line in the log].
pub const WATCH_SECS: f32 = 15.0;

/// The control groups a crossing holds [design, #5771]: moving and activating, turning the
/// view, the Pip-Boy and the prompt. Not fighting, POV or sneaking, whose locks would put the
/// weapon away, go back to first person or stand the player up.
pub const HELD: ControlLocks = ControlLocks { movement: true, pipboy: true, fighting: false, pov: false, looking: true, rollover: true, sneaking: false };

pub(super) fn build(app: &mut App) {
    app.init_resource::<Held>()
        .add_systems(Update, run.in_set(PlaySet::Physics).after(super::stage::stage))
        .add_systems(Update, release_controls.after(PlaySet::Activation).before(PlaySet::Scripts))
        .add_systems(Update, hold_controls.after(PlaySet::Scripts).before(PlaySet::Ui));
}

/// How black a held crossing's screen is `t` seconds after E, before the swap: up in a
/// straight line to full over [`FADE_OUT`], then full.
pub fn black_before(t: f32) -> f32 {
    (t / FADE_OUT).clamp(0.0, 1.0)
}

/// How black it is `t` seconds after the swap: down in a straight line to nothing over
/// [`FADE_IN`].
pub fn black_after(t: f32) -> f32 {
    (1.0 - t / FADE_IN).clamp(0.0, 1.0)
}

/// Whether the watchdog speaks `waited` seconds into a held black, having last spoken `told`
/// seconds into it (0: not yet).
pub fn watchdog_due(waited: f32, told: f32) -> bool {
    waited >= told + WATCH_SECS
}

/// `own` with the crossing's groups held too.
fn with_held(own: ControlLocks) -> ControlLocks {
    let (own, held) = (own.flags(), HELD.flags());
    ControlLocks::from_flags(std::array::from_fn(|i| own[i] || held[i]))
}

/// The black node, there while a held crossing's black is up.
#[derive(Component)]
pub struct Black;

/// The scripts' own locks while a crossing holds the controls.
#[derive(Resource, Default)]
struct Held(Option<ControlLocks>);

/// The crossing's clock (module notes): the cut, or the held black, its swap and its clearing.
#[allow(clippy::too_many_arguments)] // a Bevy system: its parameters
pub fn run(
    mut commands: Commands,
    time: Res<Time>,
    state: Res<State<PlayState>>,
    location: Res<Location>,
    (render, staged_phys): (Res<StagedRender>, Option<Res<StagedPhys>>),
    mut staged: ResMut<Staged>,
    mut swaps: MessageWriter<PlaceSwap>,
    mut black: Query<(Entity, &mut BackgroundColor, &mut Visibility), With<Black>>,
) {
    let now = time.elapsed_secs();
    let Staged { place, crossing, .. } = &mut *staged;
    let Some(c) = crossing.as_mut() else {
        for (e, ..) in &black {
            commands.entity(e).despawn();
        }
        return;
    };
    c.frames += 1;
    let alpha = match c.swapped {
        // A cut is over once its swap is applied; a held black once it has cleared.
        Some(at) if c.mode == SwapMode::Cut || now - at >= FADE_IN => {
            *crossing = None;
            for (e, ..) in &black {
                commands.entity(e).despawn();
            }
            return;
        }
        Some(at) => black_after(now - at),
        None => {
            let (t, l) = (now - c.began, c.link);
            let ready = place.as_ref().is_some_and(|p| p.link.door == l.door && p.phase == Phase::Ready);
            if ready && (c.mode == SwapMode::Cut || t >= FADE_OUT) {
                swaps.write(PlaceSwap { from: *location, to: l.dest, door: l.door, partner: l.partner, cell: l.cell, feet: l.arrival.0, heading_deg: l.arrival.1, mode: c.mode });
                c.swapped = Some(now);
                if c.mode == SwapMode::Cut {
                    return;
                }
                1.0
            } else {
                if watchdog_due(t, c.told) {
                    c.told = t;
                    let physics = staged_phys.as_deref().is_some_and(|p| crate::phys::staged_ready(p, l.arrival.0));
                    let waits: Vec<&str> = match place.as_ref().filter(|p| p.link.door == l.door) {
                        Some(_) => not_ready(&l, &render, physics).collect(),
                        None => vec!["its staging to begin"],
                    };
                    info!("seamless: still black for door 0x{:08X} after {t:.0} s, waiting for {}", l.door, waits.join(" and "));
                }
                black_before(t)
            }
        }
    };
    let color = Color::BLACK.with_alpha(alpha);
    let shown = if *state.get() == PlayState::Playing { Visibility::Inherited } else { Visibility::Hidden };
    match black.single_mut() {
        Ok((_, mut bg, mut vis)) => {
            bg.0 = color;
            vis.set_if_neq(shown);
        }
        Err(_) => {
            let full = Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() };
            commands.spawn((Black, full, BackgroundColor(color), GlobalZIndex(FADE_Z), shown));
        }
    }
}

/// The crossing's groups held beside the scripts' own, after the scripts' frame put theirs in
/// `ControlLocks`: what the next frame's input, activation and the menus read.
fn hold_controls(staged: Res<Staged>, mut held: ResMut<Held>, mut locks: ResMut<ControlLocks>) {
    if !staged.crossing() {
        return;
    }
    let own = *locks;
    held.0 = Some(own);
    let both = with_held(own);
    if both != own {
        *locks = both;
    }
}

/// The scripts' own locks back before the scripts' frame compares its own with them.
fn release_controls(mut held: ResMut<Held>, mut locks: ResMut<ControlLocks>) {
    let Some(own) = held.0 else { return };
    held.0 = None;
    if *locks != own {
        *locks = own;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seamless::tests::link;
    use crate::seamless::StagedPlace;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;

    const OUTSIDE: Location = Location { world: 0xDA726, interior: None };
    const SALOON: Location = Location { world: 0xDA726, interior: Some(0x10618C) };
    /// The Prospector Saloon's outside door.
    const DOOR: u32 = 0x0010636F;

    /// The crossing's clock alone, each frame `step` long on the game's clock.
    fn app(step: Duration) -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(step))
            .insert_resource(State::new(PlayState::Playing))
            .insert_resource(OUTSIDE)
            .init_resource::<Staged>()
            .init_resource::<StagedRender>()
            .add_message::<PlaceSwap>()
            .add_systems(Update, run);
        app.world_mut().resource_mut::<Time<Virtual>>().set_max_delta(Duration::from_secs(60));
        app.update();
        app
    }

    /// E on the saloon's door, its far side staged in `phase`: the mode the crossing takes.
    fn press_e(app: &mut App, phase: Phase) -> SwapMode {
        let saloon = link(DOOR, SALOON);
        let now = app.world().resource::<Time>().elapsed_secs();
        let mut s = app.world_mut().resource_mut::<Staged>();
        s.place = Some(StagedPlace { link: saloon, phase, since: 0.0, away_since: None });
        s.cross(saloon, now)
    }

    fn swaps(app: &mut App) -> Vec<PlaceSwap> {
        app.world_mut().resource_mut::<Messages<PlaceSwap>>().drain().collect()
    }

    /// How black the screen is: `None` without the black node.
    fn black(app: &mut App) -> Option<f32> {
        app.world_mut().query_filtered::<&BackgroundColor, With<Black>>().iter(app.world()).next().map(|b| b.0.alpha())
    }

    /// #5771: E on a door whose far side is staged and ready swaps in the crossing's first
    /// frame, to the door's arrival, with no black at all; the crossing is over the frame
    /// after, and nothing swaps again.
    #[test]
    fn a_ready_door_cuts_in_the_crossings_first_frame_with_no_black() {
        let mut app = app(Duration::from_millis(16));
        assert_eq!(press_e(&mut app, Phase::Ready), SwapMode::Cut);
        app.update();
        let sent = swaps(&mut app);
        let arrival = link(DOOR, SALOON).arrival;
        assert_eq!(sent.iter().map(|w| (w.door, w.from, w.to, w.mode, w.feet, w.heading_deg)).collect::<Vec<_>>(), [(DOOR, OUTSIDE, SALOON, SwapMode::Cut, arrival.0, arrival.1)]);
        assert_eq!(app.world().resource::<Staged>().crossing.map(|c| c.frames), Some(1), "the first frame after E");
        assert_eq!(black(&mut app), None, "no black");
        app.update();
        assert!(swaps(&mut app).is_empty() && black(&mut app).is_none());
        assert!(!app.world().resource::<Staged>().crossing(), "over");
    }

    /// #5771: E on a door whose far side is not in yet brings the black up over the fade out
    /// and holds it, minutes if need be, with no swap and no cap, the watchdog speaking every
    /// 15 s; once the far side is ready the swap goes out at full black that frame, and the
    /// black clears over the fade in.
    #[test]
    fn a_door_not_ready_holds_the_black_until_it_is_then_swaps_and_clears() {
        let mut app = app(Duration::from_millis(50));
        assert_eq!(press_e(&mut app, Phase::Loading), SwapMode::Held);
        app.update();
        let first = black(&mut app).expect("the black comes up");
        assert!(first > 0.0 && first < 1.0, "{first}");
        for _ in 0..4 {
            app.update();
        }
        assert_eq!(black(&mut app), Some(1.0), "full black after the fade out");
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(5)));
        for _ in 0..40 {
            app.update();
        }
        assert!(swaps(&mut app).is_empty(), "no swap while the far side loads");
        assert_eq!(black(&mut app), Some(1.0), "still black 200 s on: no cap");
        let told = app.world().resource::<Staged>().crossing.expect("still crossing").told;
        assert!(told > 180.0, "the watchdog kept speaking: last at {told} s");
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(50)));
        app.world_mut().resource_mut::<Staged>().place.as_mut().expect("staged").phase = Phase::Ready;
        app.update();
        assert_eq!(swaps(&mut app).iter().map(|w| (w.door, w.mode)).collect::<Vec<_>>(), [(DOOR, SwapMode::Held)], "the swap the frame it is ready");
        assert_eq!(black(&mut app), Some(1.0), "at full black");
        app.update();
        let clearing = black(&mut app).expect("clearing");
        assert!(clearing > 0.0 && clearing < 1.0, "{clearing}");
        for _ in 0..6 {
            app.update();
        }
        assert_eq!(black(&mut app), None, "cleared");
        assert!(!app.world().resource::<Staged>().crossing() && swaps(&mut app).is_empty());
    }

    /// #5771: a held black ready before it is full swaps at full black, not before.
    #[test]
    fn a_held_black_swaps_at_full_black_at_the_earliest() {
        let mut app = app(Duration::from_millis(50));
        assert_eq!(press_e(&mut app, Phase::Loading), SwapMode::Held);
        app.world_mut().resource_mut::<Staged>().place.as_mut().expect("staged").phase = Phase::Ready;
        app.update();
        app.update();
        assert!(swaps(&mut app).is_empty(), "0.1 s in: still coming up");
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(swaps(&mut app).len(), 1, "at full black");
    }

    /// #5771: the black comes up in a straight line to full over the fade out and clears in
    /// one over the fade in, never past full or below none; the watchdog speaks every 15 s.
    #[test]
    fn the_black_comes_up_full_and_clears_and_the_watchdog_speaks_every_fifteen_seconds() {
        assert_eq!(black_before(0.0), 0.0);
        assert!((black_before(FADE_OUT * 0.5) - 0.5).abs() < 1e-5);
        assert_eq!((black_before(FADE_OUT), black_before(600.0), black_before(-0.1)), (1.0, 1.0, 0.0));
        assert_eq!(black_after(0.0), 1.0);
        assert!((black_after(FADE_IN * 0.5) - 0.5).abs() < 1e-5);
        assert_eq!((black_after(FADE_IN), black_after(5.0)), (0.0, 0.0));
        assert!(!watchdog_due(14.9, 0.0) && watchdog_due(15.0, 0.0));
        assert!(!watchdog_due(29.0, 15.0) && watchdog_due(30.1, 15.0));
    }

    /// #5771: a crossing holds moving, looking, the Pip-Boy and the prompt beside whatever a
    /// script locked, and leaves the weapon, the view and sneaking as the scripts have them.
    #[test]
    fn a_crossing_holds_its_groups_beside_the_scripts_own() {
        let held = with_held(ControlLocks::default());
        assert_eq!(held, HELD);
        assert!(!held.fighting && !held.pov && !held.sneaking);
        let script = ControlLocks { fighting: true, sneaking: true, ..ControlLocks::default() };
        let both = with_held(script);
        assert!(both.fighting && both.sneaking && both.movement && both.looking && both.pipboy && both.rollover && !both.pov);
        assert_eq!(with_held(ControlLocks::ALL), ControlLocks::ALL);
    }
}
