//! A co-op guest wears what the host's quest script handed out and equipped in one stage
//! (`Game::coop_wear_hand_outs`), locked on as on the host's player, and never keeps a lock
//! of the host's story in its own save. A synthetic plugin built in memory; no game data.

use crate::common;

use common::*;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::coop_joint::ClaimedStage;
use fnv_game::coop_rewards::Gift;
use fnv_game::game::{Game, GameConfig, GameSnapshot};
use fnv_game::GameData;
use fnv_script::FunctionTable;
use fnv_sim::world::EquipLock;
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};

const Q: FormId = FormId(0x900);
/// Hands the same items out: one given by a single quest would be a unique reward, which a
/// guest gets only with a claim (`fnv_game::coop_uniques`).
const OTHER: FormId = FormId(0x901);
const SUIT: FormId = FormId(0xA00);
const COLLAR: FormId = FormId(0xA01);
const ME: FormId = FormId::PLAYER_REF;
const STAGE: i32 = 5;

const ADD_ITEM: u16 = 0x1002;
const EQUIP_ITEM: u16 = 0x10EE;

/// `player.<op> <ref slot> <number>`; reference 1 is the player.
fn call(op: u16, slot: u16, n: i32) -> Vec<u8> {
    let params = [le16(2), vec![b'r'], le16(slot), vec![b'n'], n.to_le_bytes().to_vec()].concat();
    [le16(0x1C), le16(1), st(op, &params)].concat()
}

fn quest(id: FormId, edid: &str) -> Vec<u8> {
    quest_giving(id, edid, SUIT, COLLAR)
}

/// A quest whose stage gives and equips the suit, and the collar with NoUnequipFlag 1.
fn quest_giving(id: FormId, edid: &str, suit: FormId, collar: FormId) -> Vec<u8> {
    let body = [call(ADD_ITEM, 2, 1), call(ADD_ITEM, 3, 1), call(EQUIP_ITEM, 2, 0), call(EQUIP_ITEM, 3, 1)].concat();
    let mut subs = vec![sub(b"EDID", z(edid)), sub(b"DATA", vec![0; 8]), sub(b"INDX", (STAGE as i16).to_le_bytes().to_vec()), sub(b"QSDT", vec![0])];
    subs.extend(unit(0, &body, &[], &[ME.0, suit.0, collar.0]));
    record(b"QUST", 0, id.0, &subs)
}

fn armour(id: FormId, edid: &str, slots: u32) -> Vec<u8> {
    let data = [u32s(&[1, 100]), 1f32.to_le_bytes().to_vec()].concat();
    record(b"ARMO", 0, id.0, &[sub(b"EDID", z(edid)), sub(b"BMDT", [u32s(&[slots]), vec![0; 4]].concat()), sub(b"DATA", data)])
}

struct Fixture {
    data: GameData,
    forms: FormStore,
    refs: RefTable,
}

fn fixture() -> Fixture {
    let bytes = [
        tes4(),
        top(b"ARMO", &[armour(SUIT, "TestSuit", 1 << 2), armour(COLLAR, "TestCollar", 1 << 1)].concat()),
        top(b"NPC_", &record(b"NPC_", 0, 0x7, &[sub(b"EDID", z("Player"))])),
        top(b"QUST", &[quest(Q, "TestQuest"), quest(OTHER, "TestOtherQuest")].concat()),
    ]
    .concat();
    build(&[Plugin::parse(&bytes, "Worn.esm".into()).unwrap()])
}

fn build(plugins: &[Plugin]) -> Fixture {
    let lo = LoadOrder::new(plugins).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let schema = Schema::load_dir(root.join("fnv")).unwrap();
    let path = root.join("script/functions.json");
    let catalogue = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let forms = FormStore::build(&lo, &schema);
    let refs = RefTable::build(&lo, &schema);
    let data = GameData::build(&lo, &schema, FunctionTable::load(&path).unwrap(), &catalogue, &refs);
    Fixture { data, forms, refs }
}

fn game(f: &Fixture) -> Game<'_> {
    let mut g = Game::new(&f.data, World::new(&f.forms, &f.refs, SimConfig::default()), GameConfig { strict: true, ..GameConfig::default() });
    g.new_game();
    g
}

/// The add-on's items, quest and strip container: the second plugin's.
const LENT_SUIT: FormId = FormId(0x0100_0A00);
const LENT_COLLAR: FormId = FormId(0x0100_0A01);
const ADD_ON_QUEST: FormId = FormId(0x0100_0900);
const STRIP: FormId = FormId(0x0100_0B00);

/// The quest and items in an add-on over an empty master, as Dead Money's bunker has them.
fn add_on() -> Fixture {
    let hedr = [1.34f32.to_le_bytes(), 0i32.to_le_bytes(), 0x800u32.to_le_bytes()].concat();
    let head = record(b"TES4", 1, 0, &[sub(b"HEDR", hedr), sub(b"MAST", z("Base.esm")), sub(b"DATA", vec![0; 8])]);
    let base = [tes4(), top(b"NPC_", &record(b"NPC_", 0, 0x7, &[sub(b"EDID", z("Player"))]))].concat();
    let bytes = [
        head,
        top(b"ARMO", &[armour(LENT_SUIT, "TestSuit", 1 << 2), armour(LENT_COLLAR, "TestCollar", 1 << 1)].concat()),
        top(b"QUST", &quest_giving(ADD_ON_QUEST, "TestQuest", LENT_SUIT, LENT_COLLAR)),
    ]
    .concat();
    build(&[Plugin::parse(&base, "Base.esm".into()).unwrap(), Plugin::parse(&bytes, "AddOn.esm".into()).unwrap()])
}

/// A guest that shares no quest progress, its own suit handed over at the add-on's strip.
fn stripped_unsynced(f: &Fixture) -> Game<'_> {
    let mut g = guest(f);
    g.player.quest_sync.on = Some(false);
    g.strip_containers = Some([STRIP].into());
    g.world.add_item(ME, LENT_SUIT, 1).unwrap();
    assert_eq!(g.coop_check_in(STRIP, -1, None), 1);
    g
}

fn guest(f: &Fixture) -> Game<'_> {
    let mut g = game(f);
    g.coop_guest = true;
    g
}

/// The host sets the stage: its hand-outs, and what its scripts put on it.
fn host_stage(f: &Fixture) -> (Vec<Gift>, Vec<(FormId, bool)>) {
    let mut host = game(f);
    host.coop_rewards.on = true;
    host.set_stage(Q, STAGE);
    let gifts = std::mem::take(&mut host.coop_rewards.gifts);
    let gear = host.story_gear();
    assert_eq!(gifts.iter().map(|g| (g.item, g.quest, g.stage)).collect::<Vec<_>>(), [(SUIT, Some(Q), Some(STAGE)), (COLLAR, Some(Q), Some(STAGE))]);
    assert_eq!(gear, [(SUIT, false), (COLLAR, true)]);
    (gifts, gear)
}

/// The guest takes every hand-out; how many of each it was given.
fn take(g: &mut Game, gifts: &[Gift]) -> Vec<i32> {
    let mut last = None;
    gifts.iter().map(|gift| g.take_coop_gift(gift, &mut last).unwrap()).collect()
}

fn worn(g: &Game, item: FormId) -> bool {
    g.world.peek(ME).and_then(|s| s.inventory.as_ref()).is_some_and(|i| i.is_equipped(item))
}

fn count(g: &mut Game, item: FormId) -> i32 {
    g.world.item_count(ME, item).unwrap()
}

/// The guest's own save, as leaving writes it.
fn saved(g: &Game) -> GameSnapshot {
    let mut s = g.snapshot();
    g.coop_story_to_undo().undo_on(&mut s);
    s
}

#[test]
fn a_hand_out_the_same_stage_equips_is_worn_and_locked_on_the_guest_too() {
    let f = fixture();
    let (gifts, gear) = host_stage(&f);
    let mut g = guest(&f);
    // The host's word and its hand-outs travel apart: the word first equips nothing.
    g.coop_wear_hand_outs(&gear);
    assert_eq!((count(&mut g, SUIT), count(&mut g, COLLAR)), (0, 0));
    assert_eq!(take(&mut g, &gifts), [1, 1]);
    assert!(!worn(&g, SUIT) && !worn(&g, COLLAR));
    g.coop_wear_hand_outs(&gear);
    assert!(worn(&g, SUIT) && worn(&g, COLLAR));
    assert_eq!((g.world.equip_lock(ME, SUIT), g.world.equip_lock(ME, COLLAR)), (None, Some(EquipLock::NoUnequip)));
    assert!(g.world.unequip(ME, COLLAR).is_err(), "locked on");
    // The suit is not locked: taken off by hand it stays off.
    g.world.unequip(ME, SUIT).unwrap();
    g.coop_wear_hand_outs(&gear);
    assert!(!worn(&g, SUIT) && worn(&g, COLLAR));
    assert_eq!((count(&mut g, SUIT), count(&mut g, COLLAR)), (1, 1));
}

#[test]
fn the_lock_stays_while_the_hosts_does_and_goes_with_it() {
    let f = fixture();
    let (gifts, gear) = host_stage(&f);
    let mut g = guest(&f);
    take(&mut g, &gifts);
    g.coop_wear_hand_outs(&gear);
    g.time += 600.0;
    g.coop_wear_hand_outs(&gear);
    // One older word without it takes nothing off.
    g.time += 1.0;
    g.coop_wear_hand_outs(&[]);
    assert_eq!(g.world.equip_lock(ME, COLLAR), Some(EquipLock::NoUnequip));
    // The host's script took its own off.
    g.time += 5.0;
    g.coop_wear_hand_outs(&[(SUIT, false)]);
    assert!(!worn(&g, COLLAR) && worn(&g, SUIT));
    assert_eq!(g.world.equip_lock(ME, COLLAR), None);
    assert_eq!(count(&mut g, COLLAR), 1);
    assert!(!g.coop_hand_outs_wait());
}

#[test]
fn a_locked_hand_out_never_stays_locked_in_the_guests_own_save() {
    let f = fixture();
    let (gifts, gear) = host_stage(&f);
    let mut g = guest(&f);
    take(&mut g, &gifts);
    g.coop_wear_hand_outs(&gear);
    // Nothing shared: the save has neither the item nor the lock.
    let s = saved(&g);
    let me = &s.sim.refs[&ME];
    assert_eq!(me.inventory.as_ref().map_or(0, |i| i.count(COLLAR)), 0);
    assert!(me.equip_locks.is_empty(), "{:?}", me.equip_locks);
    // The stage claimed: the save keeps the item, off and unlocked.
    g.player.claims.stages.entry(Q).or_default().push(ClaimedStage { stage: STAGE, line: None });
    g.player.claims.order.push(Q);
    let s = saved(&g);
    let me = &s.sim.refs[&ME];
    assert!(me.inventory.as_ref().is_some_and(|i| i.count(COLLAR) == 1 && !i.is_equipped(COLLAR)));
    assert!(me.equip_locks.is_empty(), "{:?}", me.equip_locks);
    assert!(worn(&g, COLLAR), "the running game is as it was");
}

#[test]
fn a_hand_out_the_guest_did_not_take_is_not_equipped() {
    let f = fixture();
    let (gifts, gear) = host_stage(&f);
    // It has its own already: refused, and its own stays off and free.
    let mut g = guest(&f);
    for item in [SUIT, COLLAR] {
        g.world.add_item(ME, item, 1).unwrap();
    }
    assert_eq!(take(&mut g, &gifts), [0, 0]);
    g.coop_wear_hand_outs(&gear);
    assert!(!worn(&g, SUIT) && !worn(&g, COLLAR) && g.world.equip_lock(ME, COLLAR).is_none());
    // Sharing off: the engine takes no hand-out (`Game::coop_takes_quest`), so the host's
    // word equips and gives nothing.
    let mut g = guest(&f);
    g.player.quest_sync.on = Some(false);
    assert!(!g.coop_takes_quest(Some(Q)));
    g.coop_wear_hand_outs(&gear);
    assert_eq!((count(&mut g, SUIT), count(&mut g, COLLAR)), (0, 0));
    assert!(!g.coop_hand_outs_wait());
}

#[test]
fn an_equip_long_after_the_hand_out_is_another_scripts() {
    let f = fixture();
    let (gifts, gear) = host_stage(&f);
    let mut g = guest(&f);
    take(&mut g, &gifts);
    g.coop_wear_hand_outs(&[]);
    g.time += 60.0;
    g.coop_wear_hand_outs(&gear);
    assert!(!worn(&g, SUIT) && !worn(&g, COLLAR));
    assert!(!g.coop_hand_outs_wait());
}

/// The add-on's stage as an unsynced, stripped guest hears it: taken as the engine takes it
/// (only what the checkpoint lends), then worn.
fn lend(g: &mut Game, f: &Fixture) {
    let mut host = game(f);
    host.coop_rewards.on = true;
    host.set_stage(ADD_ON_QUEST, STAGE);
    let gifts = std::mem::take(&mut host.coop_rewards.gifts);
    assert_eq!(gifts.len(), 2);
    assert!(gifts.iter().all(|gift| !g.coop_takes_quest(gift.quest) && g.coop_checkpoint_lends(gift)));
    assert_eq!(take(g, &gifts), [1, 1]);
    g.coop_wear_hand_outs(&host.story_gear());
}

#[test]
fn an_unsynced_guest_is_lent_the_checkpoints_gear_and_claims_nothing() {
    let f = add_on();
    let mut g = stripped_unsynced(&f);
    // Its own game did that stage: the gear is only lent, so it comes all the same.
    g.quest(ADD_ON_QUEST).stages_done.insert(STAGE);
    lend(&mut g, &f);
    assert!(worn(&g, LENT_SUIT) && worn(&g, LENT_COLLAR));
    assert_eq!(g.world.equip_lock(ME, LENT_COLLAR), Some(EquipLock::NoUnequip));
    assert_eq!(g.coop_checkpoint_gear[&STRIP], [(LENT_SUIT, 1), (LENT_COLLAR, 1)]);
    assert!(g.player.claims.is_empty(), "no stage claimed or marked as given: {:?}", g.player.claims);
}

#[test]
fn an_unsynced_guest_is_lent_nothing_else() {
    let f = add_on();
    let gift = |quest: Option<FormId>| Gift { batch: 1, item: LENT_COLLAR, count: 1, quest, stage: Some(STAGE) };
    let mut g = stripped_unsynced(&f);
    assert!(g.coop_checkpoint_lends(&gift(Some(ADD_ON_QUEST))));
    assert!(!g.coop_checkpoint_lends(&gift(Some(Q))), "a quest of another plugin");
    assert!(!g.coop_checkpoint_lends(&gift(None)), "no quest");
    g.coop_check_out(STRIP);
    assert!(!g.coop_checkpoint_lends(&gift(Some(ADD_ON_QUEST))), "nothing held any more");
}

#[test]
fn the_lent_gear_goes_when_the_guests_own_comes_back() {
    let f = add_on();
    for leaves in [true, false] {
        let mut g = stripped_unsynced(&f);
        lend(&mut g, &f);
        // Another checkpoint's return in between changes nothing.
        g.coop_check_out(FormId(0xB01));
        assert!(worn(&g, LENT_COLLAR));
        if leaves {
            assert_eq!(g.coop_check_out_on_leave(), (1, false));
        } else {
            assert_eq!(g.coop_check_out(STRIP), 1);
        }
        // The suit it has now is its own, off as it was handed over.
        assert_eq!((count(&mut g, LENT_SUIT), count(&mut g, LENT_COLLAR)), (1, 0), "leaves: {leaves}");
        assert!(!worn(&g, LENT_SUIT) && g.world.equip_lock(ME, LENT_COLLAR).is_none());
        assert!(g.coop_checked.is_empty() && g.coop_checkpoint_gear.is_empty() && !g.coop_hand_outs_wait());
        // The save written next does not take the own suit for the lent one.
        let s = saved(&g);
        let me = &s.sim.refs[&ME];
        assert_eq!(me.inventory.as_ref().map_or((0, 0), |i| (i.count(LENT_SUIT), i.count(LENT_COLLAR))), (1, 0));
        assert!(me.equip_locks.is_empty(), "{:?}", me.equip_locks);
    }
}
