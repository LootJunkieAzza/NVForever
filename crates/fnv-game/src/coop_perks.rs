//! Co-op and perks [design]: what the other players' companions and perks give this
//! player.
//!
//! The engine adds no perk of its own. Healing Hands and Quack Surgeon, once PERK
//! records made here, are a code mod's now (owner ruling 2026-12-23, #6540: the "NVForever
//! Extras" mod registers them through the content registry and acts through
//! `coop-revive-v04`); a perk a mod registers as "only in co-op" is kept off a single
//! player game's level-up list by `GameData::perk_coop_only`.
//!
//! - **The others' companion perks** ([`FromOthers`]): each player is the others'
//!   companion. Its Companion Nerve comes from the others' Charisma (the highest of the
//!   others in the session, wherever they are: one leader's, as a companion has one)
//!   [design], 5 % per point as
//!   the player's companions get it (`Game::companion_nerve`); and while another player
//!   with Ferocious Loyalty is below half health, this one gets that perk's Damage
//!   Resistance [observed: FalloutNV.esm's FerociousLoyaltyQuest gives each hired
//!   companion the actor effect FerociousLoyaltyEffect, Damage Resistance +50, while the
//!   player's health is below 0.5, and takes it back at 0.5 and over]. Two others with it
//!   give it once [hypothesis: the same actor effect added twice counts once]. A
//!   player's own perks never act on itself this way, and it all ends with the session
//!   (nvf-play `coop_companions`). Spray and Pray and Animal Friend name no teammates in
//!   their data (they act on factions and creatures) [observed]; Lonesome Road's own
//!   perk counts teammates (GetPlayerTeammateCount), and the other players are not
//!   counted there [design: left as it is].

use crate::data::GameData;
use crate::Game;
use fnv_sim::FormId;

/// Whether the player has `perk`.
pub fn has(g: &Game, perk: FormId) -> bool {
    g.player.perks.get(&perk).is_some_and(|&r| r > 0)
}

/// What the other players' companion perks give this player (see the module notes).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FromOthers {
    /// Companion Nerve: the share this player's damage and armour go up by.
    pub nerve: f64,
    /// Damage Resistance added (Ferocious Loyalty).
    pub dr: f64,
}

/// What this player tells the others: its Charisma (1 to 10) and whether its Ferocious
/// Loyalty acts now (it has the perk and is below half health).
pub fn my_side(g: &mut Game) -> (u8, bool) {
    use crate::actor_values::{CHARISMA, HEALTH};
    let charisma = crate::functions::actor_value_capped(g, FormId::PLAYER_REF, CHARISMA).clamp(0.0, 10.0) as u8;
    let loyal = g.data.by_edid("FerociousLoyalty").is_some_and(|p| g.player.perks.get(&p).is_some_and(|&r| r > 0));
    let low = loyal && {
        let base = crate::functions::actor::actor_value_parts(g, FormId::PLAYER_REF, HEALTH).map_or(0.0, |p| p[0] + p[1]);
        let now = crate::functions::actor::actor_value(g, FormId::PLAYER_REF, HEALTH).unwrap_or(0.0);
        base > 0.0 && now / base < 0.5
    };
    (charisma, low)
}

/// Ferocious Loyalty's Damage Resistance: its actor effect's magnitude [observed:
/// FerociousLoyaltyEffect, IncreaseDamageResistance 50], 50 without it.
pub fn loyalty_dr(data: &GameData) -> f64 {
    data.by_edid("FerociousLoyaltyEffect").and_then(|s| data.effect_items.get(&s)).and_then(|e| e.first()).map_or(50.0, |e| f64::from(e.magnitude))
}

/// What the others here give: from each one's Charisma and Ferocious Loyalty.
pub fn from_others(others: impl IntoIterator<Item = (u8, bool)>, loyalty_dr: f64) -> FromOthers {
    let mut out = FromOthers::default();
    for (charisma, loyal) in others {
        out.nerve = out.nerve.max(crate::followers::COMPANION_NERVE_PER_CHARISMA * f64::from(charisma.min(10)));
        if loyal {
            out.dr = loyalty_dr;
        }
    }
    out
}

/// The perks the original's companions give the player [observed: FalloutNV.esm
/// VNPCFollowersQuestSCRIPT (SCPT 0x001209D1) and P04CompanionFireQuestSCRIPT
/// (0x0017B777) take each back from the player when its companion leaves: Boone
/// Spotting, Arcade BetterHealing, Cass WhiskeyRose, Lily StealthGirl, Veronica
/// ScribeAssistant, Raul RegularMaintenance and FullMaintenance, Rex SearchAndMark,
/// ED-E EnhancedSensors; LonesomeRoad.esm NVDLC04EDEHireTriggerSCRIPT (0x0100CD49)
/// gives NVDLC04EnhancedSensors and NVDLC04EDENoMines with its ED-E].
///
/// [`lent_perks`] finds a companion's perks in the load order's scripts, a mod's too, and
/// these are counted besides, whatever it finds. In the base game and its four story
/// add-ons it finds ten of these eleven, all but NVDLC04EDENoMines, and six more
/// [observed: `tests/coop_lent_perks_data.rs` run on the game data, 2026-12-24 (#9809);
/// the scripts read with `fnvtool script decompile`]:
/// - Dead Money: NVDLC01SignalInterference, NVDLC01UncleanLiving and NVDLC01InMyFootsteps,
///   given by the hire script SCPT 0x01005D0F and taken back by the dismissal script
///   0x01005D11;
/// - Honest Hearts: NVDLC02WayOfTheCanaanite, NVDLC02WellStackedCairns and
///   NVDLC02QuietAsTheWaters, given by 0x01009F71 and taken back by 0x01009FE4.
///
/// It finds none in Old World Blues, whose scripts were not read beyond that.
pub const COMPANION_PERKS: [&str; 11] = [
    "Spotting",
    "BetterHealing",
    "WhiskeyRose",
    "StealthGirl",
    "ScribeAssistant",
    "RegularMaintenance",
    "FullMaintenance",
    "SearchAndMark",
    "EnhancedSensors",
    "NVDLC04EnhancedSensors",
    "NVDLC04EDENoMines",
];

/// The perks a companion lends the player while it follows, read from the load order's
/// scripts [design]: a perk that a script which makes an actor the player's teammate
/// (`SetPlayerTeammate 1`) gives the player (`player.AddPerk`), and that a script which
/// lets one go (`SetPlayerTeammate 0`) takes back (`player.RemovePerk`). A perk given for
/// good is taken back by no such script, and one for the teammates (the calls' second
/// argument) is not the player's. A perk named through a `ref` variable and extended
/// expressions are not seen.
pub fn lent_by_scripts(data: &GameData) -> std::collections::BTreeSet<FormId> {
    use fnv_script::ir::{Arg, Stmt};
    use fnv_script::unit::RefSlot;
    use std::collections::BTreeSet;
    let opcode = |name: &str| data.table.by_name(name);
    let (Some(teammate), Some(add), Some(remove)) = (opcode("SetPlayerTeammate"), opcode("AddPerk"), opcode("RemovePerk")) else { return BTreeSet::new() };
    let (mut given, mut taken) = (BTreeSet::new(), BTreeSet::new());
    for (c, counts) in data.units.iter().zip(crate::coop_uniques::units_that_count(data)) {
        if !counts {
            continue;
        }
        let form = |r| match c.unit.slot(r) {
            Some(RefSlot::Form(f)) => Some(FormId(f)),
            _ => None,
        };
        let (mut hires, mut fires) = (false, false);
        let (mut adds, mut removes) = (Vec::new(), Vec::new());
        c.program.walk(&mut |s| {
            let Stmt::Call { call } = s else { return };
            if call.opcode == teammate {
                match call.args.first() {
                    Some(Arg::Int(0)) => fires = true,
                    _ => hires = true,
                }
            } else if (call.opcode == add || call.opcode == remove) && call.on.and_then(form) == Some(FormId::PLAYER_REF) && matches!(call.args.get(1), None | Some(Arg::Int(0))) {
                if let Some(p) = call.args.first().and_then(|a| if let Arg::Ref(r) = a { form(*r) } else { None }) {
                    if call.opcode == add { &mut adds } else { &mut removes }.push(p);
                }
            }
        });
        if hires {
            given.extend(adds);
        }
        if fires {
            taken.extend(removes);
        }
    }
    given.intersection(&taken).copied().filter(|p| data.perks.contains_key(p)).collect()
}

/// Every perk a companion of this load order lends: [`COMPANION_PERKS`], then the others
/// [`lent_by_scripts`] finds.
pub fn lent_perks(data: &GameData) -> Vec<FormId> {
    let mut out: Vec<FormId> = COMPANION_PERKS.iter().filter_map(|e| data.by_edid(e)).collect();
    let more: Vec<FormId> = lent_by_scripts(data).into_iter().filter(|p| !out.contains(p)).collect();
    out.extend(more);
    out
}

/// The companion perks the player has now (every player's go to every other).
pub fn companion_perks(g: &Game) -> Vec<FormId> {
    let lent = g.coop_lent_perks_cache.get_or_init(|| {
        let lent = lent_perks(g.data);
        tracing::info!("co-op: {} perks a companion lends while it follows: {}", lent.len(), lent.iter().map(|p| g.data.name(*p)).collect::<Vec<_>>().join(", "));
        lent
    });
    lent.iter().copied().filter(|p| has(g, *p)).collect()
}

/// What this player tells the others: the follow perks its own companions give
/// it now, not the ones it has from another player's companion (`mirrored`), so a perk
/// never comes back to the player whose companion gave it.
pub fn own_companion_perks(g: &Game, mirrored: &[FormId]) -> Vec<FormId> {
    companion_perks(g).into_iter().filter(|p| !mirrored.contains(p)).collect()
}

/// The follow perks this player gets from the others [design: while a companion is in the party, all players get the perk]: every perk any other
/// player's companion gives now, whoever hired it, once each.
pub fn party_perks<'a>(others: impl IntoIterator<Item = &'a [FormId]>) -> Vec<FormId> {
    let mut want: Vec<FormId> = Vec::new();
    for p in others.into_iter().flatten() {
        if !want.contains(p) {
            want.push(*p);
        }
    }
    want
}

/// Bring the perks this player has from the others' companions (`mirrored`) to `want`:
/// give the new ones ([`mirror_perk`]) and take back each one no other player's companion
/// gives any more ([`unmirror_perk`]). A perk the player had of its own is not touched.
/// Returns the perks given and the perks taken back.
pub fn sync_party_perks(g: &mut Game, mirrored: &mut Vec<FormId>, want: &[FormId]) -> (Vec<FormId>, Vec<FormId>) {
    let mut given = Vec::new();
    for &p in want {
        if !mirrored.contains(&p) && g.data.is_perk(p) && mirror_perk(g, p) {
            mirrored.push(p);
            given.push(p);
        }
    }
    let taken: Vec<FormId> = mirrored.iter().copied().filter(|p| !want.contains(p)).collect();
    for &p in &taken {
        unmirror_perk(g, p);
    }
    mirrored.retain(|p| !taken.contains(p));
    (given, taken)
}

/// Give the player `perk` as another player's companion gives it, recorded as
/// the session's story so the player's own save never keeps it (`crate::coop_story`). False when
/// the player had it already (then it is not this game's to take back).
pub fn mirror_perk(g: &mut Game, perk: FormId) -> bool {
    if has(g, perk) {
        return false;
    }
    g.coop_story.record_perk(perk, 0);
    crate::perks::gain_rank(g, perk);
    (crate::ext_calls::EXTENDER.perk_event)(g, perk, true, 0, 1);
    g.sync_perk_abilities_of(FormId::PLAYER_REF);
    true
}

/// Take back a perk [`mirror_perk`] gave.
pub fn unmirror_perk(g: &mut Game, perk: FormId) {
    g.player.perk_order.retain(|&held| held != perk);
    if g.player.perks.remove(&perk).is_some() {
        (crate::ext_calls::EXTENDER.perk_event)(g, perk, false, 0, 0);
        g.sync_perk_abilities_of(FormId::PLAYER_REF);
    }
    if g.coop_story.perks.get(&perk) == Some(&0) {
        g.coop_story.perks.remove(&perk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_others_lead_as_one_companion_leader() {
        assert_eq!(from_others([], 50.0), FromOthers::default());
        let f = from_others([(5, false), (8, false)], 50.0);
        assert!((f.nerve - 0.4).abs() < 1e-9 && f.dr == 0.0);
        // Two others with Ferocious Loyalty below half health: once.
        assert_eq!(from_others([(6, true), (6, true)], 50.0).dr, 50.0);
    }
}
