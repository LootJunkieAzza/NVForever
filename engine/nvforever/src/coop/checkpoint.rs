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
//! **Back.** As in the original, the casino keeps a player's weapons until that player walks
//! out of its door: each player gets its own back at its own door out, when its game's place
//! is outdoors again after being in (`fnv_game::Game::coop_checked` held something), with
//! the host, before it or after it. The container giving the host's weapons back at the door
//! ends the party and tells each member (kept until delivered: a give-back made while no
//! guest is in is sent with the next frame that has one); a member still inside stays
//! disarmed until it leaves itself, and only one whose hand-over came while it was outdoors
//! and that has not been in since gets its own back from that ([`host_back_returns`]: it has
//! no door out to pass). Nothing is lost: a player that stops being a guest (it left co-op,
//! or the link is gone) gets everything back at once, and what a save holds is held again
//! after loading ([`back_due`], [`settle`], [`adopt`]).
//!
//! **Only weapon checks.** The party is for typed hand-overs (`RemoveAllTypedItems` with a
//! type code); Dead Money's whole-gear strip (`RemoveAllItems`) is no weapon check and
//! makes none. A guest entering a place with a check on its own game is disarmed only while the
//! host's player is not in that place ([`entry_check_applies`]): with the host there, the
//! host's check (or none: it was not asked) decides. So it does for a guest the host's own
//! travel brought in ([`entry`]): the host's state still says the place it left while its
//! loading screen is up, and the guest's game is in first.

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

/// A guest's held container: whether the hand-over was made indoors or the game has been
/// indoors since (only its own door out then returns it), or was made outdoors (the host's
/// give-back returns it while it has not been in).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// Just handed over: the next frame says where.
    Fresh,
    /// Handed over indoors.
    Indoors,
    /// Handed over outdoors, not in since: the host's give-back returns it.
    Outdoors,
}

/// The checks of the casinos, kept while their members hold something.
#[derive(Debug, Default)]
pub(super) struct Parties(pub Vec<Party>);

impl Parties {
    /// The host's player was checked at `place` (`now`): a party of the guests in `place`.
    /// The effect to send each member.
    pub fn check(&mut self, now: f32, place: Place, container: u32, code: i32, except: u32, guests: &[(u8, Place)]) -> Vec<(u8, Effect)> {
        if !fnv_game::coop::is_typed_weapon_check(code) {
            return Vec::new();
        }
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

    /// Drop the members that are not in the game any more (`known`: the ids of every player
    /// the host has), and the parties nobody is in and whose greeting is over.
    pub fn prune(&mut self, now: f32, known: &[u8]) {
        for p in &mut self.0 {
            p.members.retain(|id| known.contains(id));
        }
        self.0.retain(|p| !p.members.is_empty() || now - p.at <= PARTY_WINDOW);
    }

    /// The container gave the host's player's things back: the party is over and each member is
    /// told (its own game returns its own at its door out, [`host_back_returns`]).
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

/// Whether the host's give-back returns what a guest's game holds in that container (`held`,
/// None: no weapon hold of this game's, as Dead Money's strip) at once: not while this game is
/// in the place with it ([`Held::Indoors`]), where the casino keeps a player's weapons until
/// that player walks out itself ([`back_due`] returns them then); a hand-over that came
/// outdoors, or with this very frame, has no door out to wait for.
pub(super) fn host_back_returns(held: Option<Held>) -> bool {
    held != Some(Held::Indoors)
}

/// What comes back to this player this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Back {
    /// Not a guest any more (it left co-op, or the link is gone): everything, nothing stays held.
    All,
    /// A guest: the containers whose door out this is.
    Doors(Vec<u32>),
}

/// What a frame returns of the held containers: everything once this player is no guest (`guest`);
/// for a guest, those in line with what its game holds (`checked`, [`adopt`]) whose door out
/// this is ([`settle`]; `indoors`: its game is in an interior).
pub(super) fn back_due(held: &mut BTreeMap<u32, Held>, guest: bool, checked: &[u32], indoors: bool) -> Back {
    if !guest {
        held.clear();
        return Back::All;
    }
    adopt(held, checked);
    Back::Doors(settle(held, indoors))
}

/// Whether a guest entering a place with a weapon check hands over its own: only while the
/// host's player is known to be elsewhere (not in that place, `cell`; not unknown, just
/// joined); with the host there, its check decides.
pub(super) fn entry_check_applies(host: Option<Place>, cell: u32) -> bool {
    host.is_some_and(|h| h != Place::Interior(cell))
}

/// How a guest comes into a place with a weapon check ([`entry`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Entry {
    /// The host's own travel took this player along to this place: the host's check decides.
    CameWithHost,
    /// The host's player is in this place: its check decides.
    HostHere,
    /// The host's place is not known (just joined): no check.
    HostUnknown,
    /// On its own, the host's player elsewhere: its own game runs the check at the door.
    Alone,
}

/// How this game comes into the interior `cell`. `host`: the host's place as last heard and
/// since when; `followed`: the place the host's travel last took this player to, and when.
/// A host that travels says its old place until its loading screen is down, so a guest taken
/// along arrives before the host is heard there: the place followed stands for the host's
/// while no newer host place has been heard since that trip began. One heard since is where
/// the host is now, and decides ([`entry_check_applies`]).
pub(super) fn entry(host: Option<(Place, f32)>, followed: Option<(Place, f32)>, cell: u32) -> Entry {
    let Some((at, since)) = host else { return Entry::HostUnknown };
    if !entry_check_applies(Some(at), cell) {
        return Entry::HostHere;
    }
    if followed.is_some_and(|(to, when)| to == Place::Interior(cell) && since <= when) {
        return Entry::CameWithHost;
    }
    Entry::Alone
}

/// Whether the host's hand-over for a container the game holds from its own entry
/// (`guest_casino`) is skipped: its own Sneak list stands. A container held from the host's
/// earlier part (another type) is not: each part of a check applies.
pub(super) fn skip_host_part(held: bool, from_host: bool) -> bool {
    held && !from_host
}

/// A guest: the weapons its game handed over at a casino's container come back at the door
/// out, when its game is outdoors again after being in (a member who leaves before the host
/// does); all of them when this player is not a guest any more.
pub(super) fn guest_checkout(mut coop: ResMut<Coop>, loc: Option<Res<Location>>, mut script: Option<ResMut<ScriptState>>, sim: Option<ResMut<nvf_play::sim::SimState>>) {
    let (Some(loc), Some(rt), Some(mut sim)) = (loc, script.as_deref_mut().and_then(|s| s.rt.as_mut()), sim) else { return };
    let guest = coop.is_guest();
    // Only weapon holds: Dead Money's strip containers give their own back (their story's).
    let checked: Vec<u32> = if guest { rt.game.coop_weapon_holds().into_iter().map(|c| c.0).collect() } else { Vec::new() };
    if guest && checked.is_empty() && coop.repl.held_typed.is_empty() {
        return;
    }
    match back_due(&mut coop.repl.held_typed, guest, &checked, loc.interior.is_some()) {
        Back::All => {
            coop.repl.host_held.clear();
            if !rt.game.coop_checked.is_empty() {
                let n = nvf_play::script::with_world(rt, &mut sim, |rt| rt.game.coop_check_out_all());
                info!("co-op: this player is not a guest any more: every checkpoint gives its own back: {n} item(s)");
            }
        }
        // Outdoors again after being in with a hand-over: the door out.
        Back::Doors(out) => {
            for container in out {
                coop.repl.host_held.remove(&container);
                let n = nvf_play::script::with_world(rt, &mut sim, |rt| rt.game.coop_check_out(FormId(container)));
                info!("co-op: this player is outdoors again: the checkpoint {} gives its own back: {n} item(s)", FormId(container));
            }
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

/// A guest entering a place with a weapon check on its own (the host's player elsewhere, and
/// not brought in by the host's travel: [`entry`]): its own game runs the check's hand-over on its own inventory, as the guard's
/// result does for the host's player, and it gets them back at the door out ([`guest_checkout`]).
/// The place is the interior the check's container stands in (the guard's, in the data). Each
/// player that enters is checked, the first through or not; a hand-over already made (the host's
/// check reached it first) is not made twice. With the host's player in the place, the guest is
/// not disarmed for entering: the host's check, if it comes, hands over its own (the party);
/// the same for a guest the host's travel took along, the host on its way in.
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
    // The trip that followed the host ends with this change of place, here or not.
    let followed = coop.came_with_host.take();
    let Some(cell) = loc.interior else { return };
    let how = entry(coop.host_place, followed, cell);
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
        match how {
            Entry::Alone => {}
            Entry::CameWithHost => {
                info!("co-op: this player came in with the host (weapon check {}): the host's check decides", check.container);
                continue;
            }
            Entry::HostHere => {
                info!("co-op: this player comes in where the host is (weapon check {}): the host's check decides", check.container);
                continue;
            }
            Entry::HostUnknown => {
                info!("co-op: this player comes into a place with a weapon check ({}), the host's place not heard yet: no check at the door", check.container);
                continue;
            }
        }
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
    fn the_guests_with_the_host_answer_with_it_and_a_guest_elsewhere_does_not() {
        let mut p = Parties::default();
        let sent = p.check(100.0, CASINO, BOX, 40, 0x40, &[(1, CASINO), (2, STREET), (3, CASINO)]);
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

    #[test]
    fn a_give_back_with_no_guest_in_is_kept_the_checks_are_not() {
        let mut v = vec![(FormId(BOX), 40, None, false), (FormId(BOX), -1, None, true)];
        keep_backs(&mut v);
        assert_eq!(v, vec![(FormId(BOX), -1, None, true)]);
    }

    #[test]
    fn a_party_whose_members_are_gone_goes_after_its_greeting() {
        let mut p = Parties::default();
        p.check(100.0, CASINO, BOX, 40, 0, &[(1, CASINO), (3, CASINO)]);
        assert!(p.check(100.0, CASINO, BOX + 1, 47, 0, &[(1, CASINO)]).is_empty(), "ammo is no weapon check");
        p.prune(105.0, &[1]);
        assert_eq!(p.0[0].members.iter().copied().collect::<Vec<_>>(), vec![1]);
        p.prune(106.0, &[]);
        assert_eq!(p.0.len(), 1, "an empty party stays while a late guest may still come");
        p.prune(100.0 + PARTY_WINDOW + 1.0, &[]);
        assert!(p.0.is_empty());
        // A member whose give-back was dropped is cleaned up with it.
        p.check(200.0, CASINO, BOX, 40, 0, &[(1, CASINO)]);
        p.give_back(BOX);
        assert!(p.0.is_empty());
    }

    #[test]
    fn the_whole_gear_strip_makes_no_party() {
        let mut p = Parties::default();
        assert!(p.check(100.0, CASINO, BOX, -1, 0, &[(1, CASINO)]).is_empty());
        assert!(p.0.is_empty());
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
    fn the_host_leaving_does_not_arm_a_guest_still_inside_its_own_door_out_does() {
        // Handed over with the party, in the casino.
        let mut held = BTreeMap::from([(BOX, Held::Fresh)]);
        assert_eq!(back_due(&mut held, true, &[BOX], true), Back::Doors(vec![]));
        assert_eq!(held[&BOX], Held::Indoors);
        // The host walks out: its give-back reaches this game, still inside.
        assert!(!host_back_returns(held.get(&BOX).copied()), "the casino keeps them until this player leaves");
        assert_eq!(back_due(&mut held, true, &[BOX], true), Back::Doors(vec![]), "still inside: still held");
        assert_eq!(held[&BOX], Held::Indoors);
        // This player walks out: back, once.
        assert_eq!(back_due(&mut held, true, &[BOX], false), Back::Doors(vec![BOX]));
        assert!(held.is_empty());
        assert_eq!(back_due(&mut held, true, &[], false), Back::Doors(vec![]), "once");
    }

    #[test]
    fn a_guest_leaving_with_the_host_gets_its_own_at_the_door_out_once() {
        // The host's give-back comes while this game still travels out (its place still the
        // casino): not returned by it, then by the door out.
        let mut held = BTreeMap::from([(BOX, Held::Indoors)]);
        assert!(!host_back_returns(held.get(&BOX).copied()));
        assert_eq!(back_due(&mut held, true, &[BOX], false), Back::Doors(vec![BOX]));
        assert_eq!(back_due(&mut held, true, &[], false), Back::Doors(vec![]), "not twice");
        // The other order: out first (the door out returned them), the give-back after it finds
        // no hold of this game's and returns what the game still holds there: nothing.
        let mut held = BTreeMap::from([(BOX, Held::Indoors)]);
        assert_eq!(back_due(&mut held, true, &[BOX], false), Back::Doors(vec![BOX]));
        assert!(host_back_returns(held.get(&BOX).copied()));
        assert!(held.is_empty());
    }

    #[test]
    fn a_hand_over_that_came_outdoors_comes_back_with_the_hosts_give_back() {
        let mut held = BTreeMap::from([(BOX, Held::Fresh)]);
        assert!(host_back_returns(held.get(&BOX).copied()), "check and give-back in one frame");
        assert_eq!(back_due(&mut held, true, &[BOX], false), Back::Doors(vec![]));
        assert!(host_back_returns(held.get(&BOX).copied()), "never in: no door out to pass");
        assert!(host_back_returns(None), "no weapon hold of this game's (Dead Money's strip): its story's give-back");
    }

    #[test]
    fn a_player_that_is_no_guest_any_more_gets_everything_back_at_once() {
        // Inside, the host gone or the link lost: nothing waits for a door.
        let mut held = BTreeMap::from([(BOX, Held::Indoors), (BOX + 1, Held::Outdoors), (BOX + 2, Held::Fresh)]);
        assert_eq!(back_due(&mut held, false, &[], true), Back::All);
        assert!(held.is_empty(), "nothing stays held");
        assert_eq!(back_due(&mut held, false, &[], false), Back::All);
    }

    #[test]
    fn a_guest_the_hosts_travel_brought_in_is_not_disarmed_at_the_door() {
        let cell = 0x10;
        // The host stood in the street since 5 s; its script moved it into the casino at 10 s and
        // this player went along. Its state still says the street (its loading screen is up).
        assert_eq!(entry(Some((STREET, 5.0)), Some((CASINO, 10.0)), cell), Entry::CameWithHost);
        // A host place heard in the frame of the trip is no newer than it.
        assert_eq!(entry(Some((STREET, 10.0)), Some((CASINO, 10.0)), cell), Entry::CameWithHost);
        // The host is heard in the casino: there.
        assert_eq!(entry(Some((CASINO, 16.0)), Some((CASINO, 10.0)), cell), Entry::HostHere);
    }

    #[test]
    fn a_guest_entering_alone_is_checked_at_the_door_at_once() {
        let cell = 0x10;
        assert_eq!(entry(Some((STREET, 5.0)), None, cell), Entry::Alone, "the host elsewhere, standing still");
        assert_eq!(entry(Some((CASINO, 5.0)), None, cell), Entry::HostHere);
        assert_eq!(entry(None, None, cell), Entry::HostUnknown, "just joined");
        assert_eq!(entry(None, Some((CASINO, 10.0)), cell), Entry::HostUnknown);
        // Taken along to another place, then in here on its own.
        assert_eq!(entry(Some((STREET, 5.0)), Some((Place::Interior(0x11), 10.0)), cell), Entry::Alone);
    }

    #[test]
    fn a_trip_with_the_host_does_not_outlast_the_hosts_next_place() {
        let cell = 0x10;
        // The host was moved on from the casino (heard in the street at 60 s, after the trip
        // of 10 s): this player coming in now is on its own.
        assert_eq!(entry(Some((STREET, 60.0)), Some((CASINO, 10.0)), cell), Entry::Alone);
    }

    #[test]
    fn each_part_of_the_hosts_check_applies_only_its_own_entry_is_skipped() {
        assert!(skip_host_part(true, false), "this game's own entry took them");
        assert!(!skip_host_part(true, true), "the host's first part: the second applies too");
        assert!(!skip_host_part(false, false));
    }
}
