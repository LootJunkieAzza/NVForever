//! Seamless doors: the fade (#5771, docs/design/seamless-doors.md).
//!
//! A crossing ([`Phase::Fading`], begun by activation through [`Staged::begin_crossing`], or
//! by a Walk pair standing open, [`Phase::Open`], until the player walks through in phase 5)
//! fades the screen to black over [`FADE_OUT`], sends the [`PlaceSwap`] at full black (the
//! player lands on the door's XTEL with its heading, standing still, the pitch kept), then
//! fades back in over [`FADE_IN`] in the place entered; the staged place is then
//! [`Phase::Ready`] again (the place left, `swap::apply_swap`).
//!
//! - The black is a full-screen interface node over every menu and under the loading screen
//!   ([`FADE_Z`]). The game clock does not stop for it; while a menu holds the game (its clock
//!   stands still) the node is hidden, so the menu shows.
//! - While it lasts the player cannot move or activate, turn the view, open the Pip-Boy or see
//!   the prompt ([`HELD`]): the groups scripts lock with DisablePlayerControls, held through
//!   `control::ControlLocks` beside the scripts' own from after the scripts' frame
//!   ([`hold_controls`]) and taken off again before the next one compares its locks with them
//!   (`script::sync_locks`; [`release_controls`]), so the scripts' locks, their count and their
//!   log are as without the fade.
//! - A staged place released during the fade (a travel behind a loading screen) ends it at
//!   once.
//!
//! Every rule and constant here is NVForever's own [design, #5771].

use super::{Phase, PlaceSwap, Staged, SwapMode};
use crate::control::ControlLocks;
use crate::{Location, PlaySet, PlayState};
use bevy::prelude::*;

/// Seconds the black takes to come up; the swap goes out at full black [design, #5771].
pub const FADE_OUT: f32 = 0.18;
/// Seconds it takes to clear in the place entered [design, #5771].
pub const FADE_IN: f32 = 0.25;
/// The black's stacking level: over every menu (the pause menu's 110, a form's 180), under
/// the loading screen's 200 [design, #5771].
pub const FADE_Z: i32 = 199;

/// The control groups the fade holds [design, #5771]: moving and activating, turning the view,
/// the Pip-Boy and the prompt. Not fighting, POV or sneaking, whose locks would put the
/// weapon away, go back to first person or stand the player up.
pub const HELD: ControlLocks = ControlLocks { movement: true, pipboy: true, fighting: false, pov: false, looking: true, rollover: true, sneaking: false };

pub(super) fn build(app: &mut App) {
    app.init_resource::<Held>()
        .add_systems(Update, run.in_set(PlaySet::Physics).after(super::stage::stage))
        .add_systems(Update, release_controls.after(PlaySet::Activation).before(PlaySet::Scripts))
        .add_systems(Update, hold_controls.after(PlaySet::Scripts).before(PlaySet::Ui));
}

/// How black the screen is `t` seconds into a crossing: up in a straight line to full over
/// [`FADE_OUT`] (the swap), then down to nothing over [`FADE_IN`].
pub fn alpha(t: f32) -> f32 {
    if t < FADE_OUT {
        (t / FADE_OUT).max(0.0)
    } else {
        (1.0 - (t - FADE_OUT) / FADE_IN).clamp(0.0, 1.0)
    }
}

/// `own` with the fade's groups held too.
fn with_held(own: ControlLocks) -> ControlLocks {
    let (own, held) = (own.flags(), HELD.flags());
    ControlLocks::from_flags(std::array::from_fn(|i| own[i] || held[i]))
}

/// The black node, there while a crossing fades.
#[derive(Component)]
pub struct Black;

/// The scripts' own locks while the fade holds the controls.
#[derive(Resource, Default)]
struct Held(Option<ControlLocks>);

/// The fade's clock: the black, the swap at full black, the end.
pub fn run(
    mut commands: Commands,
    time: Res<Time>,
    state: Res<State<PlayState>>,
    location: Res<Location>,
    mut staged: ResMut<Staged>,
    mut swaps: MessageWriter<PlaceSwap>,
    mut black: Query<(Entity, &mut BackgroundColor, &mut Visibility), With<Black>>,
) {
    // A Walk pair standing open goes through behind the fade, as an Instant pair does when
    // activated, until the player walks through (phase 5) [design, #5771].
    if staged.0.as_ref().is_some_and(|s| s.phase == Phase::Open) {
        staged.begin_crossing(time.elapsed_secs());
    }
    let Some((since, swapped)) = staged.0.as_ref().and_then(|s| match s.phase {
        Phase::Fading { since, swapped } => Some((since, swapped)),
        _ => None,
    }) else {
        for (e, ..) in &black {
            commands.entity(e).despawn();
        }
        return;
    };
    let now = time.elapsed_secs();
    let mut t = now - since;
    let s = staged.0.as_mut().expect("fading");
    if !swapped && t >= FADE_OUT {
        let l = s.link;
        swaps.write(PlaceSwap { from: *location, to: l.dest, door: l.door, partner: l.partner, cell: l.cell, feet: l.arrival.0, heading_deg: l.arrival.1, pitch_deg: None, velocity: [0.0; 3], mode: SwapMode::Faded, map: l.map });
        // The fade in counts from the swap, however long this frame was.
        s.phase = Phase::Fading { since: now - FADE_OUT, swapped: true };
        t = FADE_OUT;
    } else if swapped && t >= FADE_OUT + FADE_IN {
        (s.phase, s.since) = (Phase::Ready, now);
        for (e, ..) in &black {
            commands.entity(e).despawn();
        }
        return;
    }
    let color = Color::BLACK.with_alpha(alpha(t));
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

/// The fade's groups held beside the scripts' own, after the scripts' frame put theirs in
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

    /// #5771: the black is full when the swap goes out and gone after the fade in, never
    /// past full or below none, rising then falling with no jump.
    #[test]
    fn the_black_is_full_at_the_swap_and_gone_after_the_fade_in() {
        assert_eq!(alpha(0.0), 0.0);
        assert!((alpha(FADE_OUT * 0.5) - 0.5).abs() < 1e-5);
        assert_eq!(alpha(FADE_OUT), 1.0);
        assert!((alpha(FADE_OUT + FADE_IN * 0.5) - 0.5).abs() < 1e-5);
        assert_eq!(alpha(FADE_OUT + FADE_IN), 0.0);
        assert_eq!(alpha(5.0), 0.0);
        assert_eq!(alpha(-0.1), 0.0);
        let curve: Vec<f32> = (0..=100).map(|i| alpha(i as f32 * (FADE_OUT + FADE_IN) / 100.0)).collect();
        let top = (0..curve.len()).max_by(|&a, &b| curve[a].total_cmp(&curve[b])).unwrap();
        assert!(curve[top] > 0.97, "the peak sits by the swap: {}", curve[top]);
        assert!(curve[..=top].windows(2).all(|w| w[1] >= w[0]) && curve[top..].windows(2).all(|w| w[1] <= w[0]));
        assert!(curve.windows(2).all(|w| (w[1] - w[0]).abs() < 0.1), "no jump");
    }

    /// #5771: the fade holds moving, looking, the Pip-Boy and the prompt beside whatever a
    /// script locked, and leaves the weapon, the view and sneaking as the scripts have them.
    #[test]
    fn the_fade_holds_its_groups_beside_the_scripts_own() {
        let held = with_held(ControlLocks::default());
        assert_eq!(held, HELD);
        assert!(!held.fighting && !held.pov && !held.sneaking);
        let script = ControlLocks { fighting: true, sneaking: true, ..ControlLocks::default() };
        let both = with_held(script);
        assert!(both.fighting && both.sneaking && both.movement && both.looking && both.pipboy && both.rollover && !both.pov);
        assert_eq!(with_held(ControlLocks::ALL), ControlLocks::ALL);
    }
}
