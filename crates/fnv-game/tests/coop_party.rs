//! Party mode (`fnv_game::coop_party`): the host's world runs a guest's conversation, with
//! the guest's items standing for the player's while it does. A synthetic plugin built in
//! memory: a clerk who takes a key item for caps and sets a quest stage, a topic that only
//! offers itself to whoever carries the key, and one that offers itself to anyone. No game data.

use crate::common;

use common::*;
use fnv_esm::raw::Subrecord;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::coop_party::{Refusal, Reply, Request, Then, Told};
use fnv_game::data::{info_flag, topic_type};
use fnv_game::game::{Game, GameConfig};
use fnv_game::trace::EventKind;
use fnv_game::GameData;
use fnv_script::FunctionTable;
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};
use serde_json::Value as Json;
use std::collections::BTreeMap;

const KEY: u32 = 0x700;
const CASH: u32 = 0x701;
const QC: u32 = 0x900;
const CLERK: u32 = 0x920;
const CLERK_REF: u32 = 0x320;
const CELL: u32 = 0x200;
const GREETING: u32 = 0x930;
const GOODBYE: u32 = 0x931;
const T_DELIVER: u32 = 0x932;
const T_CHAT: u32 = 0x933;
const T_SPEECH: u32 = 0x934;
const I_HELLO: u32 = 0xA01;
const I_BYE: u32 = 0xA02;
const I_DELIVER: u32 = 0xA03;
const I_CHAT: u32 = 0xA04;
const I_SPEECH: u32 = 0xA05;

const ADD_ITEM: u16 = 0x1002;
const REMOVE_ITEM: u16 = 0x1052;
const SET_STAGE: u16 = 0x1039;
const GET_ITEM_COUNT: u16 = 47;
const GET_ACTOR_VALUE: u16 = 14;
const SPEECH: u32 = 43;

fn u32b(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

/// `player.<op> <ref slot> <count>`: the player is SCRO 1.
fn item_call(op: u16, item_slot: u16, count: i32) -> Vec<u8> {
    let params = [le16(2), vec![b'r'], le16(item_slot), vec![b'n'], count.to_le_bytes().to_vec()].concat();
    [le16(0x1C), le16(1), st(op, &params)].concat()
}

/// `SetStage <quest slot> <stage>`.
fn set_stage(slot: u16, stage: i32) -> Vec<u8> {
    st(SET_STAGE, &[le16(2), vec![b'r'], le16(slot), vec![b'n'], stage.to_le_bytes().to_vec()].concat())
}

/// A condition `GetItemCount item >= 1` run on the target (the player).
fn carries(item: u32) -> Subrecord {
    let mut d = vec![0x60u8, 0, 0, 0];
    d.extend(1f32.to_le_bytes());
    d.extend(GET_ITEM_COUNT.to_le_bytes());
    d.extend([0, 0]);
    d.extend(item.to_le_bytes());
    d.extend([0u8; 4]);
    d.extend(1u32.to_le_bytes());
    d.extend([0u8; 4]);
    sub(b"CTDA", d)
}

/// A condition `GetActorValue Speech >= 50` run on the target (the player).
fn speaks_well() -> Subrecord {
    let mut d = vec![0x60u8, 0, 0, 0];
    d.extend(50f32.to_le_bytes());
    d.extend(GET_ACTOR_VALUE.to_le_bytes());
    d.extend([0, 0]);
    d.extend(SPEECH.to_le_bytes());
    d.extend([0u8; 4]);
    d.extend(1u32.to_le_bytes());
    d.extend([0u8; 4]);
    sub(b"CTDA", d)
}

fn info(id: u32, flags: u16, text: &str, conds: Vec<Subrecord>, end: Vec<Subrecord>) -> Vec<u8> {
    let trdt = [u32b(0), u32b(50), vec![0; 4], vec![1, 0, 0, 0], u32b(0), vec![0; 4]].concat();
    let mut s = vec![sub(b"DATA", vec![0, 0, flags as u8, (flags >> 8) as u8]), sub(b"QSTI", u32b(QC))];
    s.extend([sub(b"TRDT", trdt), sub(b"NAM1", z(text)), sub(b"NAM2", z("")), sub(b"NAM3", z(""))]);
    s.extend(conds);
    s.extend(unit(0, &[], &[], &[]));
    s.push(sub(b"NEXT", vec![]));
    s.extend(end);
    s.push(sub(b"ANAM", u32b(CLERK)));
    record(b"INFO", 0, id, &s)
}

fn topic(id: u32, edid: &str, ty: u8, flags: u8, lines: Vec<u8>) -> Vec<u8> {
    let s = [sub(b"EDID", z(edid)), sub(b"FULL", z(edid)), sub(b"PNAM", 50f32.to_le_bytes().to_vec()), sub(b"DATA", vec![ty, flags])];
    [record(b"DIAL", 0, id, &s), group(id.to_le_bytes(), 7, &lines)].concat()
}

fn plugin_bytes() -> Vec<u8> {
    let misc = |id: u32, edid: &str| record(b"MISC", 0, id, &[sub(b"EDID", z(edid)), sub(b"DATA", [1i32.to_le_bytes(), 0f32.to_le_bytes()].concat())]);
    let qust = record(
        b"QUST",
        0,
        QC,
        &[sub(b"EDID", z("QClerk")), sub(b"DATA", [vec![1u8, 50, 0, 0], 0f32.to_le_bytes().to_vec()].concat()), sub(b"INDX", 10i16.to_le_bytes().to_vec()), sub(b"QSDT", vec![0])],
    );
    let npc = [record(b"NPC_", 0, 0x7, &[sub(b"EDID", z("Player"))]), record(b"NPC_", 0, CLERK, &[sub(b"EDID", z("Clerk"))])].concat();
    // Delivering the key: it is taken from the player, caps are paid, the quest moves on.
    let body = [item_call(REMOVE_ITEM, 2, 1), item_call(ADD_ITEM, 3, 50), set_stage(4, 10)].concat();
    let deliver = unit(0, &body, &[], &[FormId::PLAYER_REF.0, KEY, CASH, QC]);
    let top_level = 2u8;
    let dial = [
        topic(GREETING, "GREETING", topic_type::TOPIC, 0, info(I_HELLO, 0, "Welcome", vec![], unit(0, &[], &[], &[]))),
        topic(GOODBYE, "GOODBYE", topic_type::CONVERSATION, 0, info(I_BYE, info_flag::GOODBYE, "Bye", vec![], unit(0, &[], &[], &[]))),
        topic(T_DELIVER, "TestDeliver", topic_type::TOPIC, top_level, info(I_DELIVER, 0, "Here is the key", vec![carries(KEY)], deliver)),
        topic(T_CHAT, "TestChat", topic_type::TOPIC, top_level, info(I_CHAT, 0, "Nice weather", vec![], unit(0, &[], &[], &[]))),
        topic(T_SPEECH, "TestSpeech", topic_type::TOPIC, top_level, info(I_SPEECH, 0, "Let me persuade you", vec![speaks_well()], unit(0, &[], &[], &[]))),
    ]
    .concat();
    let placed = record(b"ACHR", 0, CLERK_REF, &[sub(b"EDID", z("ClerkREF")), sub(b"NAME", u32b(CLERK)), sub(b"DATA", vec![0; 24])]);
    let cell = record(b"CELL", 0, CELL, &[sub(b"EDID", z("ClerkCell"))]);
    let children = group(CELL.to_le_bytes(), 6, &group(CELL.to_le_bytes(), 9, &placed));
    [
        tes4(),
        top(b"MISC", &[misc(KEY, "TestKey"), misc(CASH, "TestCash")].concat()),
        top(b"NPC_", &npc),
        top(b"QUST", &qust),
        top(b"DIAL", &dial),
        top(b"CELL", &group(0i32.to_le_bytes(), 2, &group(0i32.to_le_bytes(), 3, &[cell, children].concat()))),
    ]
    .concat()
}

struct Fixture {
    data: GameData,
    forms: FormStore,
    refs: RefTable,
}

fn fixture() -> Fixture {
    let plugins = vec![Plugin::parse(&plugin_bytes(), "Party.esm".into()).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let schema = Schema::load_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/fnv")).unwrap();
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/script/functions.json");
    let j: Json = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    let table = FunctionTable::load(&p).unwrap();
    let forms = FormStore::build(&lo, &schema);
    let refs = RefTable::build(&lo, &schema);
    let data = GameData::build(&lo, &schema, table, &j, &refs);
    assert!(data.issues.is_empty(), "{:?}", data.issues);
    Fixture { data, forms, refs }
}

fn game(f: &Fixture, guest: bool) -> Game<'_> {
    let world = World::new(&f.forms, &f.refs, SimConfig::default());
    let mut g = Game::new(&f.data, world, GameConfig { strict: true, ..GameConfig::default() });
    g.new_game();
    g.coop_guest = guest;
    // The fixture's reference has no cell of its own: put it in the shop.
    g.world.get(FormId(CLERK_REF)).unwrap().cell = Some(FormId(CELL));
    g
}

/// A host's world with a guest's actor `at` units from the clerk.
fn host_with_guest(f: &Fixture, at: f32) -> (Game<'_>, FormId) {
    let mut g = game(f, false);
    let guest = g.world.place(FormId::PLAYER_BASE, Some(FormId(CELL)), [at, 0.0, 0.0], [0.0; 3], 1).unwrap();
    g.coop_actors.insert(guest, "Guest".into());
    (g, guest)
}

fn items(list: &[(u32, i32)]) -> BTreeMap<FormId, i32> {
    list.iter().map(|&(i, n)| (FormId(i), n)).collect()
}

fn clerk() -> FormId {
    FormId(CLERK_REF)
}

fn choices(r: &Reply) -> Vec<FormId> {
    match &r.then {
        Then::Choices { choices, .. } => choices.iter().map(|c| c.info).collect(),
        other => panic!("not choices: {other:?}"),
    }
}

fn count(g: &mut Game, who: FormId, item: u32) -> i32 {
    g.world.item_count(who, FormId(item)).unwrap()
}

fn open(g: &mut Game, guest: FormId, carried: &[(u32, i32)]) -> Reply {
    g.party_open(1, Some(guest), &items(carried), clerk())
}

#[test]
fn a_guest_talks_to_an_npc_the_host_runs_and_picks_what_the_host_offers() {
    let f = fixture();
    let (mut host, guest) = host_with_guest(&f, 100.0);
    let r = open(&mut host, guest, &[]);
    assert_eq!(r.lines, vec![(FormId(GREETING), FormId(I_HELLO))], "the greeting is said");
    // A guest that carries nothing is offered the chat, the farewell, and not the delivery.
    let offered = choices(&r);
    assert!(offered.contains(&FormId(I_CHAT)) && offered.contains(&FormId(I_BYE)), "{offered:?}");
    assert!(!offered.contains(&FormId(I_DELIVER)));
    assert!(host.dialogue.is_none(), "the host's own screen is not in a conversation");
    assert!(host.party.talks.contains_key(&1));
    // It picks the chat; the host says it and offers the list again.
    let at = offered.iter().position(|i| *i == FormId(I_CHAT)).unwrap();
    let r = host.party_pick(1, Some(guest), &items(&[]), at, FormId(I_CHAT));
    assert_eq!(r.lines, vec![(FormId(T_CHAT), FormId(I_CHAT))]);
    assert!(matches!(r.then, Then::Choices { .. }) && r.items.is_empty());
    // Goodbye ends it.
    let bye = choices(&r).iter().position(|i| *i == FormId(I_BYE)).unwrap();
    let r = host.party_pick(1, Some(guest), &items(&[]), bye, FormId(I_BYE));
    assert_eq!(r.then, Then::Ended);
    assert!(host.party.talks.is_empty() && host.dialogue.is_none());
}

#[test]
fn a_key_item_is_taken_from_the_guest_that_holds_it_and_the_host_keeps_its_own() {
    let f = fixture();
    let (mut host, guest) = host_with_guest(&f, 100.0);
    host.world.add_item(FormId::PLAYER_REF, FormId(KEY), 1).unwrap();
    host.coop_rewards.on = true;
    let r = open(&mut host, guest, &[(KEY, 1)]);
    let offered = choices(&r);
    let at = offered.iter().position(|i| *i == FormId(I_DELIVER)).expect("a guest with the key is offered the delivery");
    let r = host.party_pick(1, Some(guest), &items(&[(KEY, 1)]), at, FormId(I_DELIVER));
    // The key goes from the guest and the caps come to it; nothing of the host's moves.
    let mut change = r.items.clone();
    change.sort();
    assert_eq!(change, vec![(FormId(KEY), -1), (FormId(CASH), 50)]);
    assert_eq!(count(&mut host, FormId::PLAYER_REF, KEY), 1, "the host still has its key");
    assert_eq!(count(&mut host, FormId::PLAYER_REF, CASH), 0, "the reward is not the host's");
    // The quest moved on in the host's world, which is what the quest sync carries to every player.
    assert_eq!(host.quests.get(&FormId(QC)).map(|q| q.stage()), Some(10));
    // The reward is the guest's alone: no hand-out for the party, nothing on the host's screen.
    assert!(host.coop_rewards.due(u64::MAX).is_empty(), "no caps held for a quest's completion");
    assert!(!host.events.iter().any(|e| matches!(e.kind, EventKind::ItemAdded { to: FormId::PLAYER_REF, .. } | EventKind::ItemRemoved { from: FormId::PLAYER_REF, .. })), "the host's HUD shows none of it");
    assert!(host.events.iter().any(|e| matches!(e.kind, EventKind::StageSet { stage: 10, .. })), "the stage is told as any stage is");
}

#[test]
fn a_guest_without_the_key_is_not_offered_the_line_though_the_host_holds_one() {
    let f = fixture();
    let (mut host, guest) = host_with_guest(&f, 100.0);
    host.world.add_item(FormId::PLAYER_REF, FormId(KEY), 1).unwrap();
    let r = open(&mut host, guest, &[]);
    let offered = choices(&r);
    assert!(!offered.contains(&FormId(I_DELIVER)), "the host's key does not count for the guest");
    // Asking for it anyway (a made-up pick): not an offered entry.
    for index in 0..offered.len() + 1 {
        let r = host.party_pick(1, Some(guest), &items(&[]), index, FormId(I_DELIVER));
        assert_eq!(r.then, Then::Refused(Refusal::NotAvailable), "index {index}");
        assert!(r.items.is_empty() && r.lines.is_empty());
    }
    assert_eq!(host.quests.get(&FormId(QC)).map(|q| q.stage()).unwrap_or(0), 0, "nothing moved");
    assert_eq!(count(&mut host, FormId::PLAYER_REF, KEY), 1);
}

#[test]
fn a_line_that_the_guests_items_no_longer_allow_is_refused() {
    let f = fixture();
    let (mut host, guest) = host_with_guest(&f, 100.0);
    let r = open(&mut host, guest, &[(KEY, 1)]);
    let at = choices(&r).iter().position(|i| *i == FormId(I_DELIVER)).unwrap();
    // The guest gave the key away between the list and the pick.
    let r = host.party_pick(1, Some(guest), &items(&[]), at, FormId(I_DELIVER));
    assert_eq!(r.then, Then::Refused(Refusal::NotAvailable));
    assert!(r.items.is_empty());
    assert!(host.party.talks.contains_key(&1), "the talk goes on");
}

#[test]
fn the_host_refuses_a_talk_out_of_reach_and_a_guest_without_an_actor() {
    let f = fixture();
    let (mut host, guest) = host_with_guest(&f, 5000.0);
    assert_eq!(open(&mut host, guest, &[]).then, Then::Refused(Refusal::OutOfReach), "5000 units away");
    assert_eq!(host.party_open(1, None, &items(&[]), clerk()).then, Then::Refused(Refusal::NoPlace), "no actor in this world and no pose heard: not 'out of reach'");
    assert!(host.party.talks.is_empty());
    // A talk that stretched too far on its way: ended on the next pick.
    let (mut host, guest) = host_with_guest(&f, 100.0);
    let r = open(&mut host, guest, &[]);
    let at = choices(&r).iter().position(|i| *i == FormId(I_CHAT)).unwrap();
    host.world.get(guest).unwrap().pos = [9000.0, 0.0, 0.0];
    let r = host.party_pick(1, Some(guest), &items(&[]), at, FormId(I_CHAT));
    assert_eq!(r.then, Then::Refused(Refusal::OutOfReach));
    assert!(host.party.talks.is_empty(), "the talk is over");
}

#[test]
fn nobody_else_may_be_in_a_conversation_with_the_npc() {
    let f = fixture();
    // The host is talking to it.
    let (mut host, guest) = host_with_guest(&f, 100.0);
    host.start_dialogue(clerk(), None).unwrap();
    assert!(host.dialogue.is_some());
    assert_eq!(open(&mut host, guest, &[]).then, Then::Refused(Refusal::Busy));
    assert!(host.dialogue.is_some(), "the host's own conversation is left as it was");
    // Another guest is talking to it.
    let (mut host, guest) = host_with_guest(&f, 100.0);
    assert!(matches!(host.party_open(2, Some(guest), &items(&[]), clerk()).then, Then::Choices { .. }));
    assert_eq!(host.party_open(1, Some(guest), &items(&[]), clerk()).then, Then::Refused(Refusal::Busy));
    // It leaves; the NPC is free again.
    assert!(host.party_leave(2));
    assert!(matches!(host.party_open(1, Some(guest), &items(&[]), clerk()).then, Then::Choices { .. }));
    // A guest that opens the one it already talks to starts over.
    assert!(matches!(host.party_open(1, Some(guest), &items(&[]), clerk()).then, Then::Choices { .. }));
    // A pick with no talk open.
    assert_eq!(host.party_pick(3, Some(guest), &items(&[]), 0, FormId(I_CHAT)).then, Then::Refused(Refusal::NoTalk));
}

#[test]
fn the_guests_game_says_the_hosts_lines_asks_for_its_picks_and_takes_the_items() {
    let f = fixture();
    let (mut host, stand_in) = host_with_guest(&f, 100.0);
    let mut guest = game(&f, true);
    guest.party.remote = true;
    guest.world.add_item(FormId::PLAYER_REF, FormId(KEY), 1).unwrap();
    // E on the clerk: a request goes out and nothing opens yet.
    assert_eq!(guest.start_dialogue(clerk(), None), Ok(FormId(0)));
    assert!(guest.dialogue.is_none());
    assert_eq!(guest.party.out, vec![Request::Open { actor: clerk() }]);
    guest.party.out.clear();
    // The host's answer opens it; the greeting is said here, and run by no script here.
    let r = open(&mut host, stand_in, &[(KEY, 1)]);
    guest.party_reply(r.clone());
    assert!(guest.dialogue.as_ref().is_some_and(|c| c.line.as_ref().is_some_and(|l| l.info == FormId(I_HELLO))));
    for _ in 0..8 {
        if guest.dialogue.as_ref().is_some_and(|c| c.line.is_some()) {
            guest.skip_response();
        }
    }
    let shown: Vec<FormId> = guest.dialogue.as_ref().unwrap().choices.iter().map(|c| c.info).collect();
    assert_eq!(shown, choices(&r), "the host's choices, not this game's own");
    // It picks the delivery: a request, the list is held until the answer.
    let at = shown.iter().position(|i| *i == FormId(I_DELIVER)).unwrap();
    guest.choose(at).unwrap();
    assert_eq!(guest.party.out, vec![Request::Pick { index: at, info: FormId(I_DELIVER) }]);
    assert!(guest.dialogue.as_ref().unwrap().choices.is_empty());
    assert!(guest.choose(0).is_err(), "nothing is picked while the host answers");
    // The host's answer: the line is said, the key leaves this guest and the caps come to it.
    let r = host.party_pick(1, Some(stand_in), &items(&[(KEY, 1)]), at, FormId(I_DELIVER));
    guest.party_reply(r);
    assert_eq!(count(&mut guest, FormId::PLAYER_REF, KEY), 0);
    assert_eq!(count(&mut guest, FormId::PLAYER_REF, CASH), 50);
    assert_eq!(guest.quests.get(&FormId(QC)).map(|q| q.stage()).unwrap_or(0), 0, "this game's own quests are not touched: the host's world has them");
    // Leaving the talk tells the host.
    guest.party.out.clear();
    guest.end_dialogue();
    assert_eq!(guest.party.out, vec![Request::Leave]);
}

#[test]
fn a_refused_opening_leaves_the_guest_free_and_says_why() {
    let f = fixture();
    let mut guest = game(&f, true);
    guest.party.remote = true;
    guest.start_dialogue(clerk(), None).unwrap();
    assert!(guest.start_dialogue(clerk(), None).is_err(), "one request at a time");
    guest.party_reply(Reply::refused(Refusal::Busy));
    assert!(guest.dialogue.is_none() && guest.party.guest.is_none());
    assert_eq!(guest.party.refused, Some(Refusal::Busy));
    // Free to ask again.
    assert!(guest.start_dialogue(clerk(), None).is_ok());
}

#[test]
fn with_party_mode_off_a_guest_talks_as_it_always_did() {
    let f = fixture();
    let mut guest = game(&f, true);
    assert!(!guest.party.remote);
    // No trade or game at this clerk: the guest has nothing to talk about, and no request goes out.
    assert!(guest.start_dialogue(clerk(), None).is_err());
    assert!(guest.party.out.is_empty() && guest.dialogue.is_none());
    // And the host alone is not changed: its own conversation opens as ever.
    let mut host = game(&f, false);
    assert!(host.start_dialogue(clerk(), None).is_ok() && host.dialogue.is_some());
}

#[test]
fn a_skill_check_reads_the_guest_that_told_its_skill_and_not_the_host() {
    let f = fixture();
    let (mut host, guest) = host_with_guest(&f, 100.0);
    // Nothing told: the line is not offered (the host's own Speech is below 50).
    let r = open(&mut host, guest, &[]);
    assert!(!choices(&r).contains(&FormId(I_SPEECH)));
    // A guest whose Speech is 80 is offered it.
    host.party_set_traits(1, &Told { stats: vec![(SPEECH as u16, 80.0)], ..Default::default() });
    let r = open(&mut host, guest, &[]);
    assert!(choices(&r).contains(&FormId(I_SPEECH)), "the guest's Speech counts");
    // The host's own reading is untouched once the talk step is over.
    assert!(host.party.stats.is_none());
    // A guest that tells less is not offered it, and a pick of it is refused.
    host.party_set_traits(1, &Told { stats: vec![(SPEECH as u16, 20.0)], ..Default::default() });
    let r = open(&mut host, guest, &[]);
    assert!(!choices(&r).contains(&FormId(I_SPEECH)));
    let r = host.party_pick(1, Some(guest), &items(&[]), 0, FormId(I_SPEECH));
    assert_eq!(r.then, Then::Refused(Refusal::NotAvailable));
}

#[test]
fn what_a_guest_tells_of_itself_is_kept_within_the_games_ranges() {
    let f = fixture();
    let (mut host, _) = host_with_guest(&f, 100.0);
    // Speech past 100, a number that is not one, a code that is not told, a perk the data lacks.
    host.party_set_traits(1, &Told { stats: vec![(SPEECH as u16, 900.0), (36, f32::NAN), (16, 5000.0), (23, -9999.0), (5, 0.0)], perks: vec![(FormId(0xDEAD), 1)], reps: vec![(FormId(0xDEAD), [5.0, 5.0])] });
    let t = &host.party.traits[&1];
    assert_eq!(t.stats.get(&(SPEECH as u16)), Some(&100.0));
    assert_eq!(t.stats.get(&23), Some(&-1000.0), "karma is kept within its range");
    assert_eq!(t.stats.get(&5), Some(&1.0), "S.P.E.C.I.A.L. is at least 1");
    assert!(!t.stats.contains_key(&36) && !t.stats.contains_key(&16));
    assert!(t.perks.is_empty() && t.reps.is_empty(), "a perk or reputation the data lacks is left out");
    let told = host.party_my_traits();
    assert!(told.stats.iter().any(|(c, _)| *c == SPEECH as u16));
}

#[test]
fn the_guests_heard_pose_counts_before_where_its_actor_was_left() {
    let f = fixture();
    // The actor was left far away (the AI moved it); the guest says it is beside the clerk.
    let (mut host, guest) = host_with_guest(&f, 9000.0);
    let (space, at) = host.space_pos(clerk()).unwrap();
    assert_eq!(open(&mut host, guest, &[]).then, Then::Refused(Refusal::OutOfReach), "by its actor alone it is too far");
    host.party.spots.insert(1, (space, [at[0] + 100.0, at[1], at[2]]));
    let r = open(&mut host, guest, &[]);
    assert!(matches!(r.then, Then::Choices { .. }), "the heard pose, 100 units away, is within reach: {:?}", r.then);
    // A pose far away refuses even though the actor stands beside the clerk.
    let (mut host, guest) = host_with_guest(&f, 50.0);
    let (space, at) = host.space_pos(clerk()).unwrap();
    host.party.spots.insert(1, (space, [at[0] + 9000.0, at[1], at[2]]));
    assert_eq!(open(&mut host, guest, &[]).then, Then::Refused(Refusal::OutOfReach));
    // Without an actor, a heard pose is enough; in another space it is out of reach.
    let (mut host, _) = host_with_guest(&f, 50.0);
    let (space, at) = host.space_pos(clerk()).unwrap();
    host.party.spots.insert(1, (space, at));
    assert!(matches!(host.party_open(1, None, &items(&[]), clerk()).then, Then::Choices { .. }), "no actor needed when the pose is heard");
    host.party.spots.insert(1, (FormId(0x1234_5678), at));
    host.party.talks.clear();
    assert_eq!(host.party_open(1, None, &items(&[]), clerk()).then, Then::Refused(Refusal::OutOfReach), "another space");
}

#[test]
fn a_guest_with_no_place_known_is_told_so_and_not_that_it_is_out_of_reach() {
    let f = fixture();
    let (mut host, _) = host_with_guest(&f, 50.0);
    // No actor given and no pose heard: NoPlace.
    let r = host.party_open(1, None, &items(&[]), clerk());
    assert_eq!(r.then, Then::Refused(Refusal::NoPlace));
    assert_ne!(Refusal::NoPlace, Refusal::OutOfReach);
    assert_eq!(Refusal::from_code(Refusal::NoPlace.code()), Some(Refusal::NoPlace));
    // An actor that is in the world but not placed in a cell has no place either.
    let ghost = host.world.place(FormId::PLAYER_BASE, None, [0.0; 3], [0.0; 3], 1).unwrap();
    assert_eq!(host.party_open(1, Some(ghost), &items(&[]), clerk()).then, Then::Refused(Refusal::NoPlace));
}
