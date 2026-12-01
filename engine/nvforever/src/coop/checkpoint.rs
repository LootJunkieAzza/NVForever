//! Co-op: a casino's weapon check for every player, a party answering together
//! [design, 2026-11-30].
//!
//! The check is the casino's own: the greeter's conversation on the host's world runs the
//! host's scripts, which put the player's weapons into the casino's container
//! (`RemoveAllTypedItems`, a [`fnv_game::Game::coop_checkpoints`] entry) and give them back at the
//! door out. A guest's own game runs no world script, so the host tells each guest that is
//! with the host's player to do the same with its own weapons ([`nvf_coop::repl::Effect::Checkpoint`],
//! applied by `fnv_game::Game::coop_check_in` and `coop_check_out`): each player's own
//! weapons go into the casino's container for that player, and come back to the same player.
//!
//! **The party rule.** The host's answer is the party's: the guests in the host's place
//! when the check happens answer with it, and so do those who come in while the greeting
//! is still playing ([`PARTY_WINDOW`] seconds from the check), with no second dialogue; one
//! who comes in after it has ended is not part of this party (a check of its own is a
//! guest-side greeting, not built: it walks in as it did).
//!
//! **Back.** The container giving the host's weapons back at the door gives each member
//! its own too; a member that leaves on its own gets them at the door out: its game's
//! place is outdoors again (`fnv_game::Game::coop_checked` held something).

use super::{Coop, Place};
use bevy::prelude::*;
use fnv_sim::FormId;
use nvf_coop::repl::Effect;
use nvf_play::{script::ScriptState, Location};
use std::collections::BTreeSet;

/// How long after the host's check a player coming in still answers with the party
/// (seconds): the greeting's length [design: the greeter's lines play about this long].
pub(super) const PARTY_WINDOW: f32 = 20.0;

/// One check the host's player went through: what was taken, when, and who answered with it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Party {
    pub container: u32,
    pub code: i32,
    pub except: u32,
    pub at: f32,
    /// The place of the check (the casino's interior).
    pub place: Place,
    pub members: BTreeSet<u8>,
}

/// A guest's held container: whether the hand-over was made indoors and the game has been
/// indoors since (the door out then returns it), or was made outdoors (the host's give-back
/// returns it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// Just handed over: the next frame says where.
    Fresh,
    /// Handed over indoors.
    Indoors,
    /// Handed over outdoors: only the host's give-back returns it.
    Outdoors,
}

/// The checks of the casinos, kept while their members hold something.
#[derive(Debug, Default)]
pub(super) struct Parties(pub Vec<Party>);

impl Parties {
    /// The host's player was checked at `place` (`now`): a party of the guests in `place`.
    /// The effect to send each member.
    pub fn check(&mut self, now: f32, place: Place, container: u32, code: i32, except: u32, guests: &[(u8, Place)]) -> Vec<(u8, Effect)> {
        let members: BTreeSet<u8> = guests.iter().filter(|(_, p)| *p == place).map(|(id, _)| *id).collect();
        let out = members.iter().map(|&id| (id, Effect::Checkpoint { container, code, except, back: false })).collect();
        self.0.retain(|p| !(p.container == container && p.code == code && p.except == except && p.members.is_empty()));
        self.0.push(Party { container, code, except, at: now, place, members });
        out
    }

    /// Guests that came into a party's place while its greeting still plays: they answer
    /// with it. The effects to send them.
    pub fn late(&mut self, now: f32, guests: &[(u8, Place)]) -> Vec<(u8, Effect)> {
        let mut out = Vec::new();
        for party in &mut self.0 {
            if now - party.at > PARTY_WINDOW {
                continue;
            }
            for &(id, place) in guests {
                if place == party.place && party.members.insert(id) {
                    out.push((id, Effect::Checkpoint { container: party.container, code: party.code, except: party.except, back: false }));
                }
            }
        }
        out
    }

    /// The container gave the host's player's things back: each member gets its own back.
    pub fn give_back(&mut self, container: u32) -> Vec<(u8, Effect)> {
        let mut out = Vec::new();
        self.0.retain(|p| {
            if p.container != container {
                return true;
            }
            out.extend(p.members.iter().map(|&id| (id, Effect::Checkpoint { container, code: -1, except: 0, back: true })));
            false
        });
        out
    }
}

/// A guest: the weapons its game handed over at a casino's container come back at the door
/// out, when its game is outdoors again after being in (a member who leaves before the host
/// does).
pub(super) fn guest_checkout(mut coop: ResMut<Coop>, loc: Option<Res<Location>>, mut script: Option<ResMut<ScriptState>>, sim: Option<ResMut<nvf_play::sim::SimState>>) {
    if coop.repl.held_typed.is_empty() || !coop.is_guest() {
        return;
    }
    let (Some(loc), Some(rt), Some(mut sim)) = (loc, script.as_deref_mut().and_then(|s| s.rt.as_mut()), sim) else { return };
    for held in coop.repl.held_typed.values_mut().filter(|h| **h == Held::Fresh) {
        *held = if loc.interior.is_some() { Held::Indoors } else { Held::Outdoors };
    }
    if loc.interior.is_some() {
        return;
    }
    // Outdoors again after a hand-over made indoors: the door out.
    let out: Vec<u32> = coop.repl.held_typed.iter().filter(|(_, h)| **h == Held::Indoors).map(|(c, _)| *c).collect();
    for container in out {
        coop.repl.held_typed.remove(&container);
        let n = nvf_play::script::with_world(rt, &mut sim, |rt| rt.game.coop_check_out(FormId(container)));
        info!("co-op: this player is outdoors again: the checkpoint {} gives its own back: {n} item(s)", FormId(container));
    }
}

/// What [`guest_casino`] keeps between frames: the load order's weapon checks with the interior
/// each applies in, and the interior this game was in last frame.
#[derive(Default)]
pub(super) struct Casinos {
    checks: Option<Vec<(fnv_game::coop::WeaponCheck, u32)>>,
    was: Option<u32>,
}

/// A guest entering a place with a weapon check on its own (the host elsewhere, or not yet
/// through): its own game runs the check's hand-over on its own inventory, as the guard's
/// result does for the host's player, and it gets them back at the door out ([`guest_checkout`]).
/// The place is the interior the check's container stands in (the guard's, in the data). Each
/// player that enters is checked, the first through or not; a hand-over already made (the host's
/// check reached it first) is not made twice.
pub(super) fn guest_casino(
    mut coop: ResMut<Coop>,
    loc: Option<Res<Location>>,
    mut script: Option<ResMut<ScriptState>>,
    sim: Option<ResMut<nvf_play::sim::SimState>>,
    mut st: Local<Casinos>,
    mut corner: Option<ResMut<nvf_play::corner_messages::CornerMessages>>,
) {
    if !coop.is_guest() {
        return;
    }
    let (Some(loc), Some(rt), Some(mut sim)) = (loc, script.as_deref_mut().and_then(|s| s.rt.as_mut()), sim) else { return };
    if st.was == loc.interior {
        return;
    }
    st.was = loc.interior;
    let Some(cell) = loc.interior else { return };
    let checks = st.checks.get_or_insert_with(|| {
        let found: Vec<(fnv_game::coop::WeaponCheck, u32)> = fnv_game::coop::weapon_checks_of(rt.game.data)
            .into_iter()
            .filter_map(|c| {
                let cell = sim.refs.get(c.container)?.cell?;
                (!sim.refs.cell_world.contains_key(&cell)).then_some((c, cell.0))
            })
            .collect();
        info!("co-op: {} weapon check(s) in interiors found in the data", found.len());
        found
    });
    for (check, _) in checks.iter().filter(|(_, c)| *c == cell) {
        if rt.game.coop_checked.contains_key(&check.container) {
            continue;
        }
        let n = nvf_play::script::with_world(rt, &mut sim, |rt| rt.game.coop_weapon_check_in(check));
        info!("co-op: this player enters a place with a weapon check ({}): {n} item(s) handed over, kept for it", check.container);
        coop.repl.held_typed.insert(check.container.0, Held::Indoors);
        if let Some(c) = corner.as_mut() {
            c.push(fnv_util::words::tr("Your weapons are held until you leave.").into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASINO: Place = Place::Interior(0x0012_7931);
    const STREET: Place = Place::Exterior(0x000D_A726);
    const BOX: u32 = 0x0012_795C;

    fn ids(v: &[(u8, Effect)]) -> Vec<u8> {
        v.iter().map(|(i, _)| *i).collect()
    }

    #[test]
    fn the_guests_with_the_host_answer_with_it_and_a_guest_elsewhere_does_not() {
        let mut p = Parties::default();
        let sent = p.check(100.0, CASINO, BOX, 40, 0x12_9876, &[(1, CASINO), (2, STREET), (3, CASINO)]);
        assert_eq!(ids(&sent), vec![1, 3], "the two in the casino, the one outside not");
        assert!(sent.iter().all(|(_, e)| matches!(e, Effect::Checkpoint { container: BOX, code: 40, back: false, .. })));
    }

    #[test]
    fn a_guest_coming_in_during_the_greeting_answers_with_the_party_once() {
        let mut p = Parties::default();
        p.check(100.0, CASINO, BOX, 40, 0, &[(1, CASINO)]);
        // Player 2 walks in 5 s later: handed over, once.
        let guests = [(1, CASINO), (2, CASINO)];
        assert_eq!(ids(&p.late(105.0, &guests)), vec![2]);
        assert!(p.late(106.0, &guests).is_empty(), "no second dialogue, no second hand-over");
    }

    #[test]
    fn a_guest_coming_in_after_the_greeting_is_not_in_the_party() {
        let mut p = Parties::default();
        p.check(100.0, CASINO, BOX, 40, 0, &[(1, CASINO)]);
        assert!(p.late(100.0 + PARTY_WINDOW + 1.0, &[(2, CASINO)]).is_empty());
    }

    #[test]
    fn the_container_giving_back_gives_each_member_its_own_back_and_ends_the_party() {
        let mut p = Parties::default();
        p.check(100.0, CASINO, BOX, 40, 0, &[(1, CASINO), (3, CASINO)]);
        let back = p.give_back(BOX);
        assert_eq!(ids(&back), vec![1, 3]);
        assert!(back.iter().all(|(_, e)| matches!(e, Effect::Checkpoint { back: true, .. })));
        assert!(p.give_back(BOX).is_empty(), "once");
        assert!(p.0.is_empty());
    }
}
