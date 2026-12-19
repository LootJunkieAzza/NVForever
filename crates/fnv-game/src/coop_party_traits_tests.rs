//! #8660: a result script run for a guest in Party mode (`AddReputation`, `RewardKarma`,
//! `AddPerk`) changes the guest's character, and not the host's. The host's `party_swap` stands
//! the guest's perks and reputations in for the player's, runs the script, puts the host's own
//! back and reports what changed ([`crate::coop_party::TraitChange`]); the guest's game applies
//! it ([`Game::party_apply_traits`]).

use crate::actor_values::KARMA;
use crate::coop_party::{TraitChange, Traits};
use crate::data::{GameData, PerkDef};
use crate::game::{Game, GameConfig};
use fnv_esm::{LoadOrder, Schema};
use fnv_script::FunctionTable;
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};
use std::collections::BTreeMap;

const P: FormId = FormId::PLAYER_REF;
/// A reputation (scale 100) and a perk with one rank.
const REP: FormId = FormId(0x0000_7201);
const PERK: FormId = FormId(0x0000_7202);

fn data() -> (GameData, FormStore, RefTable) {
    let plugins: &[fnv_esm::Plugin] = &[];
    let lo = LoadOrder::new(plugins).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let schema = Schema::load_dir(root.join("fnv")).unwrap();
    let path = root.join("script/functions.json");
    let catalog: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let forms = FormStore::build(&lo, &schema);
    let refs = RefTable::build(&lo, &schema);
    let mut data = GameData::build(&lo, &schema, FunctionTable::load(&path).unwrap(), &catalog, &refs);
    data.reputations.insert(REP, 100.0);
    data.perks.insert(PERK, PerkDef { name: "Perk".into(), description: String::new(), icon: None, is_trait: false, min_level: 0, ranks: 1, playable: true, hidden: false, conditions: Some(Vec::new()), entries: Vec::new() });
    (data, forms, refs)
}

fn karma(g: &mut Game) -> f64 {
    crate::functions::actor::actor_value(g, P, KARMA).unwrap_or(0.0)
}

fn fame(g: &Game) -> f64 {
    g.player.reputation.get(&REP).map_or(0.0, |v| v[1])
}

/// A guest's result script gains reputation, karma and a perk: the host's own stay as they were,
/// the change is kept for the guest, and the host's next read of the guest is the new character.
#[test]
fn a_result_script_for_a_guest_changes_the_guest_and_not_the_host() {
    let (data, forms, refs) = data();
    let mut g = Game::new(&data, World::new(&forms, &refs, SimConfig::default()), GameConfig::default());
    g.player.reputation.insert(REP, [0.0, 7.0]);
    let host_karma = karma(&mut g);
    g.party.traits.insert(1, Traits { stats: BTreeMap::from([(KARMA, 10.0)]), reps: BTreeMap::from([(REP, [0.0, 5.0])]), ..Traits::default() });
    g.party_swap(1, &BTreeMap::new(), None, |g| {
        assert_eq!(fame(g), 5.0, "the guest's own standing reads for the line");
        g.change_karma(25.0, "the script");
        crate::functions::reputation::change(g, REP, 1, 10.0);
        crate::perks::gain_rank(g, PERK);
    });
    assert_eq!(fame(&g), 7.0, "the host's standing is its own again");
    assert!(g.player.perks.is_empty(), "no perk reaches the host");
    assert_eq!(karma(&mut g), host_karma, "the host's karma did not move");
    assert_eq!(g.party.changed.len(), 1);
    let (guest, c) = g.party.changed.remove(0);
    assert_eq!(guest, 1);
    assert_eq!(c, TraitChange { karma: 25.0, perks: vec![(PERK, 1)], reps: vec![(REP, [0.0, 10.0])] });
    let t = &g.party.traits[&1];
    assert_eq!(t.reps[&REP][1], 15.0, "the guest's next line reads its raised standing");
    assert_eq!(t.perks.get(&PERK), Some(&1));
    assert_eq!(t.stats[&KARMA], 35.0);
}

/// A script that changes nothing in the character reports nothing.
#[test]
fn a_run_that_changes_no_trait_reports_nothing() {
    let (data, forms, refs) = data();
    let mut g = Game::new(&data, World::new(&forms, &refs, SimConfig::default()), GameConfig::default());
    g.party.traits.insert(1, Traits::default());
    g.party_swap(1, &BTreeMap::new(), None, |_| ());
    assert!(g.party.changed.is_empty());
}

/// The guest's game makes the change the host reports.
#[test]
fn a_guest_applies_what_the_hosts_script_changed() {
    let (data, forms, refs) = data();
    let mut g = Game::new(&data, World::new(&forms, &refs, SimConfig::default()), GameConfig::default());
    g.player.reputation.insert(REP, [0.0, 3.0]);
    let before = karma(&mut g);
    g.party_apply_traits(&TraitChange { karma: 25.0, perks: vec![(PERK, 1), (FormId(0x9999), 1)], reps: vec![(REP, [0.0, 10.0]), (FormId(0x9998), [0.0, 4.0])] });
    assert_eq!(karma(&mut g), before + 25.0);
    assert_eq!(fame(&g), 13.0);
    assert_eq!(g.player.perks.get(&PERK), Some(&1));
    assert!(!g.player.perks.contains_key(&FormId(0x9999)) && !g.player.reputation.contains_key(&FormId(0x9998)), "what the game does not know is left out");
    g.party_apply_traits(&TraitChange { perks: vec![(PERK, 0)], ..TraitChange::default() });
    assert!(g.player.perks.is_empty(), "a perk the script took away is gone");
}
