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
//! its own too (kept until delivered: a give-back made while no guest is in is sent with
//! the next frame that has one); a member that leaves on its own gets them at the door out: its
//! game's place is outdoors again after being in (`fnv_game::Game::coop_checked` held
//! something), also when the hand-over came while it was still outdoors. A player that
//! really leaves a host's game (it left the lobby, or the link is gone) gets everything back
//! at once, Dead Money's strip too, before its leaving save ([`check_out_on_leave`]); a run
//! that was never in a host's game (a solo load of a guest's save) gets back its weapons, and
//! Dead Money's strip too unless shared progression left its own world at that quest state,
//! and one whose join is not answered yet nothing ([`not_guest_back`]). What a save holds is
//! held again after loading ([`settle`], [`adopt`]).
//!
//! **Weapon checks and strips.** A typed hand-over (`RemoveAllTypedItems` with a weapon type
//! code) makes a party of every guest in the host's place. A whole-gear strip
//! (`RemoveAllItems`: the Hidden Valley bunker's, Dead Money's) is the host's story, so its
//! party is only the guests there that share quest progress with the host ([`answers`]),
//! counted where the host's player stood before the frame ([`party_place`]); each gets its
//! own back with the host's: when the strip's container gives the host's back, or, for the
//! Hidden Valley footlocker the player loots, when the host's player opens it
//! ([`strip_opened`]). A player opening a strip container that holds its own gets it back
//! there too [design, owner 2026-12-11: with shared progression the guest is stripped with
//! the host and gets the gear back with the host's]. A guest entering a place with a check on its own game is disarmed only while the
//! host's player is not in that place ([`entry_check_applies`]): with the host there, the
//! host's check (or none: it was not asked) decides.

use super::{Coop, Place};
use bevy::prelude::*;
use fnv_sim::FormId;
use nvf_coop::repl::Effect;
use nvf_play::{script::ScriptState, Location};
use std::collections::{BTreeMap, BTreeSet};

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
    /// A whole-gear strip (`RemoveAllItems`) takes only the guests that share quest
    /// progress with the host (`sharing`); a weapon check every guest there.
    pub fn check(&mut self, now: f32, place: Place, container: u32, code: i32, except: u32, (guests, sharing): (&[(u8, Place)], &[u8])) -> Vec<(u8, Effect)> {
        if !fnv_game::coop::is_typed_weapon_check(code) && !fnv_game::coop::is_whole_gear_strip(code) {
            return Vec::new();
        }
        let members: BTreeSet<u8> = guests.iter().filter(|&&(id, p)| p == place && answers(code, id, sharing)).map(|(id, _)| *id).collect();
        let out = members.iter().map(|&id| (id, Effect::Checkpoint { container, code, except, back: false })).collect();
        self.0.retain(|p| !(p.container == container && p.code == code && p.except == except && p.members.is_empty()));
        self.0.push(Party { container, code, except, at: now, place, members });
        out
    }

    /// Guests that came into a party's place while its greeting still plays: they answer
    /// with it. The effects to send them.
    pub fn late(&mut self, now: f32, guests: &[(u8, Place)], sharing: &[u8]) -> Vec<(u8, Effect)> {
        let mut out = Vec::new();
        for party in &mut self.0 {
            if now - party.at > PARTY_WINDOW {
                continue;
            }
            for &(id, place) in guests {
                if place == party.place && answers(party.code, id, sharing) && party.members.insert(id) {
                    out.push((id, Effect::Checkpoint { container: party.container, code: party.code, except: party.except, back: false }));
                }
            }
        }
        out
    }

    /// Drop the members that are not in the game any more (`known`: the ids of every player
    /// the host has), and the parties nobody is in and whose greeting is over.
    pub fn prune(&mut self, now: f32, known: &[u8]) {
        for p in &mut self.0 {
            p.members.retain(|id| known.contains(id));
        }
        self.0.retain(|p| !p.members.is_empty() || now - p.at <= PARTY_WINDOW);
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

/// Whether guest `id` answers a check of type `code` with the host: a weapon check every
/// guest there, a whole-gear strip only a guest that shares quest progress with the host
/// (`sharing`): the strip is the host's story, which a guest playing its own does not
/// share [design, owner 2026-12-11: with shared progression the guest is stripped with the
/// host and gets the gear back with the host's].
pub(super) fn answers(code: i32, id: u8, sharing: &[u8]) -> bool {
    !fnv_game::coop::is_whole_gear_strip(code) || sharing.contains(&id)
}

/// The place a check counts the party in: a whole-gear strip's is where the host's player
/// stood before the frame (`was`; Hidden Valley's escort box takes the gear and moves the
/// player to another cell in one script run), a weapon check's where it stands now. `None`
/// outdoors: there "the host's place" would be the whole worldspace.
pub(super) fn party_place(code: i32, now: Option<Place>, was: Option<Place>) -> Option<Place> {
    let was = was.filter(|p| matches!(p, Place::Interior(_)));
    if fnv_game::coop::is_whole_gear_strip(code) {
        was.or(now)
    } else {
        now
    }
}

/// The give-backs a host keeps when no guest is in (to send with the next frame that has one);
/// the rest of the frame's checks are dropped (nobody to tell).
pub(super) fn keep_backs(checkpoints: &mut Vec<(FormId, i32, Option<FormId>, bool)>) {
    checkpoints.retain(|c| c.3);
}

/// A guest's held containers after this frame: those handed over outdoors that the game has
/// since been indoors with become indoors; a fresh one takes where the game is. The containers
/// whose door out this is (outdoors after being in), removed.
pub(super) fn settle(held: &mut BTreeMap<u32, Held>, indoors: bool) -> Vec<u32> {
    for h in held.values_mut() {
        match *h {
            Held::Fresh => *h = if indoors { Held::Indoors } else { Held::Outdoors },
            Held::Outdoors if indoors => *h = Held::Indoors,
            _ => {}
        }
    }
    if indoors {
        return Vec::new();
    }
    let out: Vec<u32> = held.iter().filter(|(_, h)| **h == Held::Indoors).map(|(c, _)| *c).collect();
    for c in &out {
        held.remove(c);
    }
    out
}

/// Bring the held containers in line with what the game (and its save) holds: a container
/// held but not known (a loaded save, a reset) counts as handed over indoors: no host give-back
/// will come after a reload, so the next time this game is outdoors (at once, when it loaded
/// outdoors) it comes back; one no longer held is forgotten.
pub(super) fn adopt(held: &mut BTreeMap<u32, Held>, checked: &[u32]) {
    held.retain(|c, _| checked.contains(c));
    for &c in checked {
        held.entry(c).or_insert(Held::Indoors);
    }
}

/// Whether a guest entering a place with a weapon check hands over its own: only while the
/// host's player is known to be elsewhere (not in that place, `cell`; not unknown, just
/// joined); with the host there, its check decides.
pub(super) fn entry_check_applies(host: Option<Place>, cell: u32) -> bool {
    host.is_some_and(|h| h != Place::Interior(cell))
}

/// Whether the host's hand-over for a container the game holds from its own entry
/// (`guest_casino`) is skipped: its own Sneak list stands. A container held from the host's
/// earlier part (another type) is not: each part of a check applies.
pub(super) fn skip_host_part(held: bool, from_host: bool) -> bool {
    held && !from_host
}

/// What a game that is not a guest this frame gets back of what the checkpoints hold of its.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NotGuestBack {
    /// Nothing: this run handed its lobby to the run a load starts, or a join is on its way.
    Nothing,
    /// A run that was never in a host's game, as a solo load of a guest's save: the weapon
    /// holds (a casino's) come back. Dead Money's strip stays, collar and all, for the way out
    /// only with shared progression at that quest state
    /// (`fnv_game::Game::coop_strip_kept_on_solo_load`); otherwise everything comes back, so
    /// nobody is soft-locked [design, owner 2026-12-09: strip kept on a solo load only with shared progression at that quest state, so nobody is soft-locked].
    Weapons,
    /// Everything ([`fnv_game::Game::coop_check_out_all`]): a real leave from a host's game.
    All,
}

/// [`NotGuestBack`] of a game that is not a guest this frame: `handed_off`, this run handed
/// its lobby to the run a load starts; `join_pending`, a join (a load's carried one among
/// them) has not been answered yet; `was_in_hosts_game`, the host welcomed this run (its own
/// game is kept apart, `nvf_play::save::SoloBase`), so it is a guest that left.
pub(super) fn not_guest_back(handed_off: bool, join_pending: bool, was_in_hosts_game: bool) -> NotGuestBack {
    if handed_off || join_pending {
        NotGuestBack::Nothing
    } else if was_in_hosts_game {
        NotGuestBack::All
    } else {
        NotGuestBack::Weapons
    }
}

/// A real leave from a host's game: every checkpoint gives this player its own back (the
/// add-on's gear the host's story handed it goes first), before anything saves the character
/// ([`super::leave::guest_leaves`]) or the game plays on without the host.
pub(super) fn check_out_on_leave(coop: &mut Coop, rt: &mut nvf_play::script::Runtime, sim: &mut nvf_play::sim::SimState) {
    coop.repl.held_typed.clear();
    coop.repl.host_held.clear();
    if rt.game.coop_checked.is_empty() && rt.game.coop_checkpoint_gear.is_empty() {
        return;
    }
    let n = nvf_play::script::with_world(rt, sim, |rt| rt.game.coop_check_out_all());
    info!("co-op: this player leaves the host's game: every checkpoint gives its own back: {n} item(s)");
}

/// A guest: the weapons its game handed over at a casino's container come back at the door
/// out, when its game is outdoors again after being in (a member who leaves before the host
/// does); all of them when this player left a host's game ([`not_guest_back`]).
pub(super) fn guest_checkout(
    mut coop: ResMut<Coop>,
    loc: Option<Res<Location>>,
    mut script: Option<ResMut<ScriptState>>,
    sim: Option<ResMut<nvf_play::sim::SimState>>,
    solo: Option<Res<nvf_play::save::SoloBase>>,
    loading: Option<Res<nvf_play::save::PendingEngine>>,
) {
    let (Some(loc), Some(rt), Some(mut sim)) = (loc, script.as_deref_mut().and_then(|s| s.rt.as_mut()), sim) else { return };
    if !coop.is_guest() {
        let join_pending = matches!(coop.joining, nvf_play::lobby::Joining::Finding | nvf_play::lobby::Joining::Found);
        let was_in_hosts_game = solo.as_deref().is_some_and(|s| s.0.is_some());
        match not_guest_back(coop.handed_off, join_pending, was_in_hosts_game) {
            NotGuestBack::Nothing => {}
            NotGuestBack::All => check_out_on_leave(&mut coop, rt, &mut sim),
            NotGuestBack::Weapons => {
                // A save still being put back: its claimed stages replay with the engine's
                // part (`nvf_play::save`), and whether a strip is kept reads them.
                if loading.is_some() {
                    return;
                }
                coop.repl.held_typed.clear();
                coop.repl.host_held.clear();
                if rt.game.coop_checked.is_empty() {
                    return;
                }
                let weapons = rt.game.coop_weapon_holds();
                // The strips this world cannot play the way out of (no shared progression at
                // that quest state): given back now, so nobody is soft-locked.
                let lost: Vec<FormId> = rt.game.coop_checked.keys().copied().filter(|c| !weapons.contains(c) && !rt.game.coop_strip_held_on_solo_load(*c)).collect();
                if lost.iter().any(|c| c.0 >> 24 != 0) {
                    let n = nvf_play::script::with_world(rt, &mut sim, |rt| rt.game.coop_check_out_all());
                    info!("co-op: a guest's save from inside an add-on's strip, loaded with no shared progression at that quest state: every checkpoint gives its own back: {n} item(s)");
                    return;
                }
                for container in lost {
                    let n = nvf_play::script::with_world(rt, &mut sim, |rt| rt.game.coop_check_out(container));
                    info!("co-op: a guest's save from after a strip ({container}), loaded with no shared progression at that quest state: it gives its own back: {n} item(s)");
                }
                for container in weapons {
                    let n = nvf_play::script::with_world(rt, &mut sim, |rt| rt.game.coop_check_out(container));
                    info!("co-op: this game is no guest in a host's game: the weapon check {container} gives its own back: {n} item(s)");
                }
            }
        }
        return;
    }
    // Only weapon holds: Dead Money's strip containers give their own back (their story's).
    let checked: Vec<u32> = rt.game.coop_weapon_holds().into_iter().map(|c| c.0).collect();
    if checked.is_empty() && coop.repl.held_typed.is_empty() {
        return;
    }
    adopt(&mut coop.repl.held_typed, &checked);
    // Outdoors again after a hand-over made indoors: the door out.
    for container in settle(&mut coop.repl.held_typed, loc.interior.is_some()) {
        coop.repl.host_held.remove(&container);
        let n = nvf_play::script::with_world(rt, &mut sim, |rt| rt.game.coop_check_out(FormId(container)));
        info!("co-op: this player is outdoors again: the checkpoint {} gives its own back: {n} item(s)", FormId(container));
    }
}

/// A strip container opened in this game (the Hidden Valley footlocker, as the player loots
/// its gear from it in the base game): what it holds of this player's own comes back (a guest
/// stripped with the host, or a solo load that kept the strip, `NotGuestBack::Weapons`); on
/// the host, the host's player getting its gear there gives every member of the strip's party
/// its own back ([`Parties::give_back`], through `fnv_game::Game::coop_checkpoints`) [design,
/// owner 2026-12-11: with shared progression the guest gets the gear back with the host's].
pub(super) fn strip_opened(coop: Res<Coop>, mut opened: MessageReader<nvf_play::OpenContainer>, mut script: Option<ResMut<ScriptState>>, sim: Option<ResMut<nvf_play::sim::SimState>>) {
    let opened: Vec<FormId> = opened.read().map(|o| FormId(o.container)).collect();
    let (Some(rt), Some(mut sim)) = (script.as_deref_mut().and_then(|s| s.rt.as_mut()), sim) else { return };
    for c in opened {
        if !rt.game.is_strip_container(c) {
            continue;
        }
        if !coop.is_guest() && rt.game.coop_checkpoint_holds.remove(&c) {
            info!("co-op: the host's player opens the strip container {c}: the guests stripped with it get their own back");
            rt.game.coop_checkpoints.push((c, -1, None, true));
        }
        if rt.game.coop_checked.contains_key(&c) {
            let n = nvf_play::script::with_world(rt, &mut sim, |rt| rt.game.coop_check_out(c));
            info!("co-op: this player opens the strip container {c}: its own come back: {n} item(s)");
        }
    }
}

/// What [`guest_casino`] keeps between frames: the load order's weapon checks with the interior
/// each applies in, and the interior this game was in last frame.
#[derive(Default)]
pub(super) struct Casinos {
    checks: Option<Vec<(fnv_game::coop::WeaponCheck, u32)>>,
    was: Option<u32>,
}

/// A guest entering a place with a weapon check on its own (the host's player elsewhere:
/// [`entry_check_applies`]): its own game runs the check's hand-over on its own inventory, as the guard's
/// result does for the host's player, and it gets them back at the door out ([`guest_checkout`]).
/// The place is the interior the check's container stands in (the guard's, in the data). Each
/// player that enters is checked, the first through or not; a hand-over already made (the host's
/// check reached it first) is not made twice. With the host's player in the place, the guest is
/// not disarmed for entering: the host's check, if it comes, hands over its own (the party).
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
    if !entry_check_applies(coop.host_place.map(|(p, _)| p), cell) {
        return;
    }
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

    const CASINO: Place = Place::Interior(0x10);
    const STREET: Place = Place::Exterior(0x20);
    const BOX: u32 = 0x30;

    fn ids(v: &[(u8, Effect)]) -> Vec<u8> {
        v.iter().map(|(i, _)| *i).collect()
    }

    #[test]
    fn a_load_whose_carried_join_is_not_answered_yet_gives_nothing_back() {
        // The run a guest's load starts: its join is on its way, the host has not welcomed it.
        assert_eq!(not_guest_back(false, true, false), NotGuestBack::Nothing);
        // The run that handed its lobby to that one.
        assert_eq!(not_guest_back(true, false, true), NotGuestBack::Nothing);
    }

    #[test]
    fn a_solo_load_of_a_save_made_inside_the_sierra_madre_keeps_the_strip_and_the_collar() {
        // No lobby, no join: a casino's weapons come back; Dead Money's strip and the add-on's
        // gear stay for the way out only with shared progression at that quest state
        // (`Game::coop_strip_kept_on_solo_load`, tested in fnv-game), else all comes back.
        assert_eq!(not_guest_back(false, false, false), NotGuestBack::Weapons);
    }

    #[test]
    fn only_a_real_leave_from_a_hosts_game_gives_everything_back() {
        assert_eq!(not_guest_back(false, false, true), NotGuestBack::All);
    }

    #[test]
    fn the_guests_with_the_host_answer_with_it_and_a_guest_elsewhere_does_not() {
        let mut p = Parties::default();
        let sent = p.check(100.0, CASINO, BOX, 40, 0x40, (&[(1, CASINO), (2, STREET), (3, CASINO)], &[]));
        assert_eq!(ids(&sent), vec![1, 3], "the two in the casino, the one outside not");
        assert!(sent.iter().all(|(_, e)| matches!(e, Effect::Checkpoint { container: BOX, code: 40, back: false, .. })));
    }

    #[test]
    fn a_guest_coming_in_during_the_greeting_answers_with_the_party_once() {
        let mut p = Parties::default();
        p.check(100.0, CASINO, BOX, 40, 0, (&[(1, CASINO)], &[]));
        // Player 2 walks in 5 s later: handed over, once.
        let guests = [(1, CASINO), (2, CASINO)];
        assert_eq!(ids(&p.late(105.0, &guests, &[])), vec![2]);
        assert!(p.late(106.0, &guests, &[]).is_empty(), "no second dialogue, no second hand-over");
    }

    #[test]
    fn a_guest_coming_in_after_the_greeting_is_not_in_the_party() {
        let mut p = Parties::default();
        p.check(100.0, CASINO, BOX, 40, 0, (&[(1, CASINO)], &[]));
        assert!(p.late(100.0 + PARTY_WINDOW + 1.0, &[(2, CASINO)], &[]).is_empty());
    }

    #[test]
    fn the_container_giving_back_gives_each_member_its_own_back_and_ends_the_party() {
        let mut p = Parties::default();
        p.check(100.0, CASINO, BOX, 40, 0, (&[(1, CASINO), (3, CASINO)], &[]));
        let back = p.give_back(BOX);
        assert_eq!(ids(&back), vec![1, 3]);
        assert!(back.iter().all(|(_, e)| matches!(e, Effect::Checkpoint { back: true, .. })));
        assert!(p.give_back(BOX).is_empty(), "once");
        assert!(p.0.is_empty());
    }

    #[test]
    fn a_give_back_with_no_guest_in_is_kept_the_checks_are_not() {
        let mut v = vec![(FormId(BOX), 40, None, false), (FormId(BOX), -1, None, true)];
        keep_backs(&mut v);
        assert_eq!(v, vec![(FormId(BOX), -1, None, true)]);
    }

    #[test]
    fn a_party_whose_members_are_gone_goes_after_its_greeting() {
        let mut p = Parties::default();
        p.check(100.0, CASINO, BOX, 40, 0, (&[(1, CASINO), (3, CASINO)], &[]));
        assert!(p.check(100.0, CASINO, BOX + 1, 47, 0, (&[(1, CASINO)], &[])).is_empty(), "ammo is no weapon check");
        p.prune(105.0, &[1]);
        assert_eq!(p.0[0].members.iter().copied().collect::<Vec<_>>(), vec![1]);
        p.prune(106.0, &[]);
        assert_eq!(p.0.len(), 1, "an empty party stays while a late guest may still come");
        p.prune(100.0 + PARTY_WINDOW + 1.0, &[]);
        assert!(p.0.is_empty());
        // A member whose give-back was dropped is cleaned up with it.
        p.check(200.0, CASINO, BOX, 40, 0, (&[(1, CASINO)], &[]));
        p.give_back(BOX);
        assert!(p.0.is_empty());
    }

    #[test]
    fn the_whole_gear_strip_takes_only_the_guests_sharing_progress_with_the_host() {
        let mut p = Parties::default();
        // Players 1 and 3 with the host in the bunker, 1 sharing quest progress; 2 elsewhere.
        let sent = p.check(100.0, CASINO, BOX, -1, 0, (&[(1, CASINO), (2, STREET), (3, CASINO)], &[1, 2]));
        assert_eq!(ids(&sent), vec![1], "3 plays its own story, 2 is not there");
        assert!(sent.iter().all(|(_, e)| matches!(e, Effect::Checkpoint { container: BOX, code: -1, back: false, .. })));
        // A sharing guest coming in at once answers with it; one that does not share, not.
        assert_eq!(ids(&p.late(105.0, &[(2, CASINO), (4, CASINO)], &[2])), vec![2]);
        // The host's gear given back: each member's comes back with it.
        assert_eq!(ids(&p.give_back(BOX)), vec![1, 2]);
    }

    #[test]
    fn with_nobody_sharing_the_whole_gear_strip_takes_no_guest() {
        let mut p = Parties::default();
        assert!(p.check(100.0, CASINO, BOX, -1, 0, (&[(1, CASINO)], &[])).is_empty());
    }

    #[test]
    fn a_weapon_check_takes_every_guest_there_sharing_or_not() {
        let mut p = Parties::default();
        assert_eq!(ids(&p.check(100.0, CASINO, BOX, 40, 0, (&[(1, CASINO), (3, CASINO)], &[3]))), vec![1, 3]);
    }

    #[test]
    fn the_strip_counts_the_party_where_the_host_stood_before_the_script_moved_it() {
        let bunker = Place::Interior(0x50);
        let below = Place::Interior(0x51);
        assert_eq!(party_place(-1, Some(below), Some(bunker)), Some(bunker), "the escort's box strips and moves the host in one run");
        assert_eq!(party_place(40, Some(below), Some(bunker)), Some(below), "a casino's check: where the host is");
        assert_eq!(party_place(-1, Some(below), Some(STREET)), Some(below), "came in from outdoors: where it is now");
        assert_eq!(party_place(-1, Some(below), None), Some(below));
        assert_eq!(party_place(-1, None, Some(STREET)), None, "outdoors: no party");
    }

    #[test]
    fn a_hand_over_made_outdoors_is_returned_at_the_door_out_too() {
        let mut held = BTreeMap::from([(BOX, Held::Fresh)]);
        assert!(settle(&mut held, false).is_empty(), "handed over outdoors: nothing yet");
        assert_eq!(held[&BOX], Held::Outdoors);
        assert!(settle(&mut held, true).is_empty());
        assert_eq!(held[&BOX], Held::Indoors, "in now");
        assert_eq!(settle(&mut held, false), vec![BOX], "out again: back");
        assert!(held.is_empty());
    }

    #[test]
    fn held_weapons_are_held_again_after_a_load_and_forgotten_once_returned() {
        let mut held = BTreeMap::new();
        adopt(&mut held, &[BOX]);
        assert_eq!(held[&BOX], Held::Indoors);
        assert_eq!(settle(&mut held, false), vec![BOX], "loaded outdoors: back at once, no host give-back will come");
        adopt(&mut held, &[BOX]);
        adopt(&mut held, &[]);
        assert!(held.is_empty());
    }

    #[test]
    fn the_guest_is_not_disarmed_for_entering_with_the_host_there() {
        let cell = 0x10;
        assert!(entry_check_applies(Some(STREET), cell));
        assert!(!entry_check_applies(None, cell), "just joined: the host's place is not known yet");
        assert!(!entry_check_applies(Some(CASINO), cell));
    }

    #[test]
    fn each_part_of_the_hosts_check_applies_only_its_own_entry_is_skipped() {
        assert!(skip_host_part(true, false), "this game's own entry took them");
        assert!(!skip_host_part(true, true), "the host's first part: the second applies too");
        assert!(!skip_host_part(false, false));
    }
}
