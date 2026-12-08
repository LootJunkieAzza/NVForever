//! A script's own death of the player in co-op (`fnv_game::resurrect`, "A script's own
//! death", #6601), with made-up records only: a quest whose script kills the player, then
//! zeroes its counter and stops its own quest, as a quest that expects a reload does. After
//! a co-op revive or respawn the quest runs again with its state from before the kill; a
//! death no script caused leaves everything as the game has it.

use crate::common::*;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::game::InstKey;
use fnv_game::{Game, GameConfig, GameData};
use fnv_script::vm::Value;
use fnv_script::{FunctionTable, VarType};
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};

const QUEST: FormId = FormId(0x900);
const SCRIPT: FormId = FormId(0x901);
const TRIGGER: FormId = FormId(0x800);
const BEEPS: FormId = FormId(0x801);
const NEAR: FormId = FormId(0x802);

/// The made-up quest script: sets up a counter, beeps while the player is near and the
/// counter holds, and on the trigger kills the player and tears its own state down.
const SOURCE: &str = "scn SynthCollarScript\nint iNumRadii\nint bBoom\nint bInit\nBegin GameMode\n\
if bInit == 0\nset bInit to 1\nset iNumRadii to 3\nendif\n\
if SynthNear == 1 && iNumRadii > 0\nset SynthBeeps to SynthBeeps + 1\nendif\n\
if SynthTrigger == 1 && bBoom == 0\nplayer.KillActor\nset bBoom to 1\nset iNumRadii to 0\nset SynthTrigger to 0\nStopQuest SynthCollarQuest\nendif\nEnd\n";

struct Env;
impl fnv_script::compile::Env for Env {
    fn form(&self, name: &str) -> Option<fnv_script::compile::FormInfo> {
        let (form, sig) = match name.to_ascii_lowercase().as_str() {
            "synthcollarquest" => (QUEST.0, *b"QUST"),
            "synthtrigger" => (TRIGGER.0, *b"GLOB"),
            "synthbeeps" => (BEEPS.0, *b"GLOB"),
            "synthnear" => (NEAR.0, *b"GLOB"),
            _ => return None,
        };
        Some(fnv_script::compile::FormInfo { form, sig })
    }
    fn info(&self, _: u32) -> Option<fnv_script::compile::FormInfo> {
        None
    }
    fn editor_id(&self, _: u32) -> Option<String> {
        None
    }
    fn local_form(&self, _: u32) -> Option<u32> {
        None
    }
    fn script_vars(&self, _: u32) -> Option<Vec<fnv_script::VarDecl>> {
        None
    }
}

fn script_record(table: &FunctionTable) -> Vec<u8> {
    let c = fnv_script::compile::compile(SOURCE, table, &Env, None);
    assert!(c.errors().next().is_none(), "{:?}", c.diags);
    let vars: Vec<_> = c.variables.iter().map(|v| (v.index, v.name.as_str(), u8::from(matches!(v.ty, VarType::Int)))).collect();
    let mut u = unit(1, &c.bytes, &vars, &[]);
    u[0].data[4..8].copy_from_slice(&(c.refs.len() as u32).to_le_bytes());
    let mut sr = vec![sub(b"EDID", z("SynthCollarScript"))];
    sr.extend(u);
    for r in &c.refs {
        sr.push(match r {
            fnv_script::unit::RefSlot::Form(f) | fnv_script::unit::RefSlot::Unmapped(f) => sub(b"SCRO", f.to_le_bytes().to_vec()),
            fnv_script::unit::RefSlot::Local(v) => sub(b"SCRV", v.to_le_bytes().to_vec()),
        });
    }
    sr.push(sub(b"SCTX", SOURCE.as_bytes().to_vec()));
    record(b"SCPT", 0, SCRIPT.0, &sr)
}

struct Fixture {
    data: GameData,
    forms: FormStore,
    refs: RefTable,
}

fn fixture() -> Fixture {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let path = root.join("script/functions.json");
    let table = FunctionTable::load(&path).unwrap();
    let json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let globals: Vec<u8> = [(TRIGGER, "SynthTrigger"), (BEEPS, "SynthBeeps"), (NEAR, "SynthNear")]
        .into_iter()
        .flat_map(|(id, name)| record(b"GLOB", 0, id.0, &[sub(b"EDID", z(name)), sub(b"FNAM", vec![b'f']), sub(b"FLTV", 0f32.to_le_bytes().to_vec())]))
        .collect();
    let player = record(b"NPC_", 0, FormId::PLAYER_BASE.0, &[sub(b"EDID", z("Player")), sub(b"DATA", [500i32.to_le_bytes().to_vec(), vec![5; 7]].concat())]);
    // Flags 1 (start game enabled), priority 50, quest delay 0.5 s.
    let data8 = [vec![1u8, 50, 0, 0], 0.5f32.to_le_bytes().to_vec()].concat();
    let quest = record(b"QUST", 0, QUEST.0, &[sub(b"EDID", z("SynthCollarQuest")), sub(b"SCRI", SCRIPT.0.to_le_bytes().to_vec()), sub(b"DATA", data8)]);
    let bytes = [tes4(), top(b"GLOB", &globals), top(b"NPC_", &player), top(b"SCPT", &script_record(&table)), top(b"QUST", &quest)].concat();
    let plugins = vec![Plugin::parse(&bytes, "SyntheticScriptedDeath.esm".into()).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let schema = Schema::load_dir(root.join("fnv")).unwrap();
    let forms = FormStore::build(&lo, &schema);
    let refs = RefTable::build(&lo, &schema);
    let data = GameData::build(&lo, &schema, table, &json, &refs);
    Fixture { data, forms, refs }
}

fn game(f: &Fixture, coop: bool) -> Game<'_> {
    let mut g = Game::new(&f.data, World::new(&f.forms, &f.refs, SimConfig::default()), GameConfig::default());
    g.new_game();
    g.coop_game = coop;
    g.start_quest(QUEST);
    g
}

fn glob(g: &Game<'_>, id: FormId) -> f32 {
    g.world.global(id).unwrap()
}

fn radii(g: &Game<'_>) -> f64 {
    // `iNumRadii` is the script's second variable by declaration order: the first is index 1.
    let Value::Num(n) = g.var(InstKey::Quest { quest: QUEST }, 1) else { panic!("not a number") };
    n
}

/// Play until the collar quest has set itself up and beeped at least once while near.
fn play_to_the_blast(g: &mut Game<'_>) {
    g.world.set_global(NEAR, 1.0).unwrap();
    g.frames(90);
    assert!(glob(g, BEEPS) > 0.0, "the quest beeps near its speaker");
    assert_eq!(radii(g), 3.0);
    g.world.set_global(TRIGGER, 1.0).unwrap();
    g.frames(90);
    assert!(g.is_dead(FormId::PLAYER_REF), "the script killed the player");
    assert!(!g.quest_state(QUEST).running, "and stopped its own quest");
    assert_eq!(radii(g), 0.0);
}

fn beeps_again(g: &mut Game<'_>) -> bool {
    let before = glob(g, BEEPS);
    g.frames(90);
    glob(g, BEEPS) > before
}

#[test]
fn a_revive_after_a_script_killed_the_player_brings_its_quest_back() {
    let f = fixture();
    let mut g = game(&f, true);
    play_to_the_blast(&mut g);
    // The co-op layer's revive: restore, then resurrect.
    assert!(g.restore_scripted_death());
    g.resurrect(FormId::PLAYER_REF, false);
    assert!(g.quest_state(QUEST).running, "the quest runs again");
    assert_eq!(radii(&g), 3.0, "its counter is as before the kill");
    assert!(beeps_again(&mut g), "and it beeps again");
    // It can go off a second time.
    g.world.set_global(TRIGGER, 1.0).unwrap();
    g.frames(90);
    assert!(g.is_dead(FormId::PLAYER_REF), "the collar kills again");
}

#[test]
fn a_respawn_does_the_same_and_it_is_given_back_once() {
    let f = fixture();
    let mut g = game(&f, true);
    play_to_the_blast(&mut g);
    assert!(g.restore_scripted_death());
    g.resurrect(FormId::PLAYER_REF, false);
    // Nothing is kept for a second return.
    assert!(!g.restore_scripted_death());
    assert!(g.scripted_death.is_none());
}

#[test]
fn without_the_restore_the_quest_stays_off() {
    // The bug itself: the old revive (resurrect alone).
    let f = fixture();
    let mut g = game(&f, true);
    play_to_the_blast(&mut g);
    g.resurrect(FormId::PLAYER_REF, false);
    assert!(!beeps_again(&mut g), "a stopped quest never beeps");
    assert!(g.scripted_death.is_none(), "a stale record is not kept for a later death");
}

#[test]
fn single_player_keeps_nothing() {
    let f = fixture();
    let mut g = game(&f, false);
    play_to_the_blast(&mut g);
    assert!(g.scripted_death.is_none());
    assert!(!g.restore_scripted_death());
}

#[test]
fn a_death_no_script_caused_restores_nothing() {
    let f = fixture();
    let mut g = game(&f, true);
    g.frames(90);
    assert_eq!(radii(&g), 3.0);
    g.kill(FormId::PLAYER_REF, None);
    assert!(g.scripted_death.is_none());
    assert!(!g.restore_scripted_death());
}
