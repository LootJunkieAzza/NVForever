//! A co-op guest who reaches a place before the host leaves its setup to the host's world:
//! the cell's OnLoad runs once for the guest's arrival, a setup trigger runs for the
//! guest's step into it as it would for the host's, a trigger that moves the story still
//! waits for the host's own player, and nothing runs twice when the host comes later
//! (docs/spec-notes/coop-guest-first-setup.md). A synthetic plugin built in memory, its
//! scripts compiled from source at load; no game data.

use crate::common;

use common::*;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::game::{event, Game, GameConfig};
use fnv_game::GameData;
use fnv_script::vm::Value;
use fnv_script::FunctionTable;
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};
use serde_json::Value as Json;
use std::collections::BTreeSet;

const HOST_CELL: u32 = 0x200;
const GUEST_CELL: u32 = 0x201;
const QUEST: u32 = 0x310;
const S_PATROL: u32 = 0x900;
const S_SETUP: u32 = 0x901;
const S_STORY: u32 = 0x902;
const S_PLAYER_CALL: u32 = 0x903;
const B_PATROL: u32 = 0xA00;
const B_SETUP: u32 = 0xA01;
const B_STORY: u32 = 0xA02;
const B_PLAIN: u32 = 0xA03;
const B_PLAYER_CALL: u32 = 0xA04;
const R_PATROL: u32 = 0xB00;
const R_SETUP: u32 = 0xB01;
const R_STORY: u32 = 0xB02;
const R_SPAWN: u32 = 0xB03;
const R_PLAYER_CALL: u32 = 0xB04;

const INITIALLY_DISABLED: u32 = 0x800;

fn source_script(fid: u32, edid: &str, source: &str, vars: &[(u32, &str, u8)]) -> Vec<u8> {
    let mut subs = unit(0, &script(&[(0, None, Vec::new())]), vars, &[]);
    subs.push(sub(b"SCTX", format!("scn {edid}\nstring_var sSource\n{source}").into_bytes()));
    record(b"SCPT", 0, fid, &[vec![sub(b"EDID", z(edid))], subs].concat())
}

fn npc(fid: u32, edid: &str, script: Option<u32>) -> Vec<u8> {
    let mut d = 0u32.to_le_bytes().to_vec();
    d.extend([0u8; 16]);
    d.extend(0i16.to_le_bytes());
    d.extend(0u16.to_le_bytes());
    let mut subs = vec![sub(b"EDID", z(edid)), sub(b"ACBS", d), sub(b"DATA", [100i32.to_le_bytes().to_vec(), vec![5; 7]].concat())];
    if let Some(s) = script {
        subs.push(sub(b"SCRI", s.to_le_bytes().to_vec()));
    }
    record(b"NPC_", 0, fid, &subs)
}

fn acti(fid: u32, edid: &str, script: u32) -> Vec<u8> {
    record(b"ACTI", 0, fid, &[sub(b"EDID", z(edid)), sub(b"SCRI", script.to_le_bytes().to_vec())])
}

fn placed(sig: &[u8; 4], flags: u32, fid: u32, edid: &str, base: u32, x: f32) -> Vec<u8> {
    let data = [x, 0.0, 0.0, 0.0, 0.0, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    record(sig, flags, fid, &[sub(b"EDID", z(edid)), sub(b"NAME", base.to_le_bytes().to_vec()), sub(b"DATA", data)])
}

fn cell(id: u32, edid: &str, refs: &[u8]) -> Vec<u8> {
    let rec = record(b"CELL", 0, id, &[sub(b"EDID", z(edid)), sub(b"DATA", vec![1])]);
    [rec, group(id.to_le_bytes(), 6, &group(id.to_le_bytes(), 9, refs))].concat()
}

fn plugin_bytes() -> Vec<u8> {
    let scripts = [
        // A patrol's setup, run when its cell loads.
        source_script(S_PATROL, "TestPatrolScript", "short iLoads\nbegin OnLoad\nset iLoads to iLoads + 1\nend\n", &[(1, "sSource", 0), (2, "iLoads", 1)]),
        // A trigger that only places an ambush in.
        source_script(S_SETUP, "TestSetupScript", "short iRuns\nbegin OnTriggerEnter player\nset iRuns to iRuns + 1\nTestSpawnRef.Enable\nend\n", &[(1, "sSource", 0), (2, "iRuns", 1)]),
        // A trigger that moves a quest's story.
        source_script(S_STORY, "TestStoryScript", "short iRuns\nbegin OnTriggerEnter player\nset iRuns to iRuns + 1\nTestSpawnRef.Enable\nSetStage TestQuest 10\nend\n", &[(1, "sSource", 0), (2, "iRuns", 1)]),
        // A trigger that does something to the player itself.
        source_script(S_PLAYER_CALL, "TestPlayerCallScript", "short iRuns\nbegin OnTriggerEnter player\nset iRuns to iRuns + 1\nplayer.MoveTo TestSpawnRef\nend\n", &[(1, "sSource", 0), (2, "iRuns", 1)]),
    ]
    .concat();
    let npcs = [npc(0x7, "Player", None), npc(B_PATROL, "TestPatrol", Some(S_PATROL)), npc(B_PLAIN, "TestPlain", None)].concat();
    let actis = [acti(B_SETUP, "TestSetup", S_SETUP), acti(B_STORY, "TestStory", S_STORY), acti(B_PLAYER_CALL, "TestPlayerCall", S_PLAYER_CALL)].concat();
    let quest = record(b"QUST", 0, QUEST, &[sub(b"EDID", z("TestQuest")), sub(b"DATA", [vec![0, 50, 0, 0], 0f32.to_le_bytes().to_vec()].concat())]);
    let guest_refs = [
        placed(b"ACHR", 0, R_PATROL, "TestPatrolRef", B_PATROL, 100.0),
        placed(b"REFR", 0, R_SETUP, "TestSetupRef", B_SETUP, 200.0),
        placed(b"REFR", 0, R_STORY, "TestStoryRef", B_STORY, 300.0),
        placed(b"ACHR", INITIALLY_DISABLED, R_SPAWN, "TestSpawnRef", B_PLAIN, 400.0),
        placed(b"REFR", 0, R_PLAYER_CALL, "TestPlayerCallRef", B_PLAYER_CALL, 500.0),
    ]
    .concat();
    let cells = [cell(HOST_CELL, "TestHostCell", &[]), cell(GUEST_CELL, "TestGuestCell", &guest_refs)].concat();
    [
        tes4(),
        top(b"NPC_", &npcs),
        top(b"ACTI", &actis),
        top(b"SCPT", &scripts),
        top(b"QUST", &quest),
        top(b"CELL", &group(0i32.to_le_bytes(), 2, &group(0i32.to_le_bytes(), 3, &cells))),
    ]
    .concat()
}

struct Fixture {
    data: GameData,
    forms: FormStore,
    refs: RefTable,
}

fn fixture() -> Fixture {
    let plugins = vec![Plugin::parse(&plugin_bytes(), "CoopGuestFirst.esm".into()).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let schema = Schema::load_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/fnv")).unwrap();
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/script/functions.json");
    let j: Json = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    let table = FunctionTable::load(&p).unwrap();
    let forms = FormStore::build(&lo, &schema);
    let refs = RefTable::build(&lo, &schema);
    let data = GameData::build(&lo, &schema, table, &j, &refs);
    Fixture { data, forms, refs }
}

/// A host game in its own cell, with a guest's stand-in in the guest cell.
fn host_game(f: &Fixture) -> (Game<'_>, FormId) {
    let world = World::new(&f.forms, &f.refs, SimConfig::default());
    let mut g = Game::new(&f.data, world, GameConfig::default());
    g.new_game();
    g.player_entered(Some(FormId(HOST_CELL)));
    let guest = g.world.place(FormId::PLAYER_BASE, Some(FormId(GUEST_CELL)), [250.0, 0.0, 0.0], [0.0; 3], 1).unwrap();
    g.coop_actors.insert(guest, "P2".into());
    (g, guest)
}

fn var(g: &Game, r: u32, name: &str) -> f64 {
    // Never written: no instance yet, 0.
    g.ref_var_named(FormId(r), name).unwrap_or(0.0)
}

fn enters(g: &mut Game, trigger: u32, by: FormId) {
    g.ref_event(FormId(trigger), event::ON_TRIGGER_ENTER, Some(Value::Ref(by.0)), Some(by));
}

#[test]
fn a_guest_alone_in_a_cell_sets_it_up_once_and_the_host_coming_later_sets_up_nothing_again() {
    let f = fixture();
    let (mut g, _guest) = host_game(&f);
    assert_eq!(var(&g, R_PATROL, "iLoads"), 0.0, "the host's own cell is not that cell");
    // The host's world loads the cells around the guest: the cell's OnLoad runs once.
    g.set_coop_cells(BTreeSet::from([FormId(GUEST_CELL)]));
    assert!(g.loaded_cells.contains(&FormId(GUEST_CELL)));
    assert_eq!(var(&g, R_PATROL, "iLoads"), 1.0);
    // Held where it is: no second run for the same load.
    g.set_coop_cells(BTreeSet::from([FormId(GUEST_CELL)]));
    assert_eq!(var(&g, R_PATROL, "iLoads"), 1.0);
    // The host comes into the cell where the guest already is: it is loaded, so nothing runs again.
    g.player_entered(Some(FormId(GUEST_CELL)));
    g.set_coop_cells(BTreeSet::new());
    assert!(g.loaded_cells.contains(&FormId(GUEST_CELL)));
    assert_eq!(var(&g, R_PATROL, "iLoads"), 1.0);
}

#[test]
fn a_guests_step_into_a_setup_trigger_runs_it_as_the_players() {
    let f = fixture();
    let (mut g, guest) = host_game(&f);
    g.set_coop_cells(BTreeSet::from([FormId(GUEST_CELL)]));
    let trigger = FormId(R_SETUP);
    assert!(g.coop_setup_trigger(trigger), "it only places an ambush in");
    assert!(g.trigger_admits(trigger, guest, false));
    assert!(!g.trigger_admits(trigger, guest, true), "a trap's model trigger is the guest's own game's");
    assert!(g.trigger_admits(trigger, FormId::PLAYER_REF, true), "the host's own is not changed");
    assert!(g.trigger_admits(trigger, FormId(R_PATROL), false), "nor an NPC's");
    enters(&mut g, R_SETUP, guest);
    assert_eq!(var(&g, R_SETUP, "iRuns"), 1.0, "`OnTriggerEnter player` takes the guest's step");
}

#[test]
fn a_trigger_that_moves_the_story_waits_for_the_hosts_own_player() {
    let f = fixture();
    let (mut g, guest) = host_game(&f);
    g.set_coop_cells(BTreeSet::from([FormId(GUEST_CELL)]));
    let trigger = FormId(R_STORY);
    assert!(!g.coop_setup_trigger(trigger), "it sets a quest's stage");
    assert!(!g.trigger_admits(trigger, guest, false), "the guest does not set it off");
    assert!(g.trigger_admits(trigger, FormId::PLAYER_REF, false));
    // Even where its event reaches the script, the guest's step is not the player's.
    enters(&mut g, R_STORY, guest);
    assert_eq!(var(&g, R_STORY, "iRuns"), 0.0);
    enters(&mut g, R_STORY, FormId::PLAYER_REF);
    assert_eq!(var(&g, R_STORY, "iRuns"), 1.0, "the host's own step runs it as before");
    // A trigger that does something to the player itself is the host's too.
    assert!(!g.coop_setup_trigger(FormId(R_PLAYER_CALL)));
}

#[test]
fn the_players_are_one_side_in_a_setup_trigger_so_it_runs_once() {
    let f = fixture();
    let (mut g, guest) = host_game(&f);
    let t = FormId(R_SETUP);
    let npc = FormId(R_PATROL);
    let host = FormId::PLAYER_REF;
    let inside = |pairs: &[(FormId, FormId)]| pairs.iter().copied().collect::<BTreeSet<_>>();
    // Alone in the game: nothing is shared.
    g.coop_actors.clear();
    assert!(!g.another_player_in(t, host, &inside(&[(t, guest)])));
    g.coop_actors.insert(guest, "P2".into());
    // The host steps in where the guest already stands: not again. And the reverse.
    assert!(g.another_player_in(t, host, &inside(&[(t, guest)])));
    assert!(g.another_player_in(t, guest, &inside(&[(t, host)])));
    // Its own entry, an NPC inside, or another trigger's players do not count.
    assert!(!g.another_player_in(t, host, &inside(&[(t, host)])));
    assert!(!g.another_player_in(t, host, &inside(&[(t, npc)])));
    assert!(!g.another_player_in(t, host, &inside(&[(FormId(R_STORY), guest)])));
    // An NPC's step is its own; a story trigger is not shared.
    assert!(!g.another_player_in(t, npc, &inside(&[(t, guest)])));
    assert!(!g.another_player_in(FormId(R_STORY), host, &inside(&[(FormId(R_STORY), guest)])));
}
