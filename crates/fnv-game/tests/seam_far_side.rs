//! Seamless locations (#8713, docs/design/seamless-locations.md §4): the far side of a
//! staged seam loads for the game as a cell does when its 3D loads (`Game::set_seam_cell`),
//! the gate's own `Activate` moves nobody, and walking through the opening loads nothing
//! anew (`Game::complete_seam_crossing`).

use crate::common;

use common::*;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::game::{Game, GameConfig};
use fnv_game::GameData;
use fnv_script::FunctionTable;
use fnv_sim::seam::Seam;
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};
use serde_json::Value as Json;
use std::collections::BTreeSet;

/// The cell the player starts in, on the near side of the opening.
const NEAR: u32 = 0x200;
/// The cell beyond the opening, in the other world.
const FAR: u32 = 0x201;
const LAMP_SCRIPT: u32 = 0x900;
const LAMP: u32 = 0x901;
const NEAR_LAMP: u32 = 0x902;
const FAR_LAMP: u32 = 0x903;
/// The gate walked through, in the near cell, and its partner in the far cell: a door
/// pair whose teleports lead to each other.
const GATE: u32 = 0x904;
const FAR_GATE: u32 = 0x905;
const GATE_DOOR: u32 = 0x906;

fn placed(fid: u32, edid: &str, base: u32) -> Vec<u8> {
    let data = [0f32; 6].iter().flat_map(|v| v.to_le_bytes()).collect();
    record(b"REFR", 0, fid, &[sub(b"EDID", z(edid)), sub(b"NAME", base.to_le_bytes().to_vec()), sub(b"DATA", data)])
}

/// A gate placed at the origin; XTEL: the destination door, position and rotation, No
/// Alarm [xEdit REFR XTEL].
fn gate(fid: u32, edid: &str, to: u32) -> Vec<u8> {
    let xtel = [to.to_le_bytes().to_vec(), vec![0; 28]].concat();
    record(b"REFR", 0, fid, &[sub(b"EDID", z(edid)), sub(b"NAME", GATE_DOOR.to_le_bytes().to_vec()), sub(b"DATA", vec![0; 24]), sub(b"XTEL", xtel)])
}

fn cell(fid: u32, edid: &str, refs: &[u8]) -> Vec<u8> {
    [record(b"CELL", 0, fid, &[sub(b"EDID", z(edid))]), group(fid.to_le_bytes(), 6, &group(fid.to_le_bytes(), 9, refs))].concat()
}

fn plugin_bytes() -> Vec<u8> {
    // A lamp counting its OnLoads; the script compiles from its source at load (it
    // declares a string variable).
    let mut subs = unit(0, &script(&[(0, None, Vec::new())]), &[], &[]);
    subs.push(sub(b"SCTX", b"scn TestLampScript\nshort iLoads\nstring_var sText\nbegin OnLoad\nset iLoads to iLoads + 1\nend\n".to_vec()));
    let scripts = record(b"SCPT", 0, LAMP_SCRIPT, &[vec![sub(b"EDID", z("TestLampScript"))], subs].concat());
    let acbs = [vec![0; 20], 0i16.to_le_bytes().to_vec(), 0u16.to_le_bytes().to_vec()].concat();
    let npc = record(b"NPC_", 0, 0x7, &[sub(b"EDID", z("Player")), sub(b"ACBS", acbs), sub(b"DATA", [100i32.to_le_bytes().to_vec(), vec![5; 7]].concat())]);
    let acti = record(b"ACTI", 0, LAMP, &[sub(b"EDID", z("TestLamp")), sub(b"SCRI", LAMP_SCRIPT.to_le_bytes().to_vec())]);
    let door = record(b"DOOR", 0, GATE_DOOR, &[sub(b"EDID", z("TestGate"))]);
    let near = [placed(NEAR_LAMP, "NearLampRef", LAMP), gate(GATE, "GateRef", FAR_GATE)].concat();
    let far = [placed(FAR_LAMP, "FarLampRef", LAMP), gate(FAR_GATE, "FarGateRef", GATE)].concat();
    let cells = [cell(NEAR, "TestNear", &near), cell(FAR, "TestFar", &far)].concat();
    [
        tes4(),
        top(b"SCPT", &scripts),
        top(b"NPC_", &npc),
        top(b"ACTI", &acti),
        top(b"DOOR", &door),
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
    let plugins = vec![Plugin::parse(&plugin_bytes(), "SeamFarSide.esm".into()).unwrap()];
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

/// A game with the player in the near cell.
fn game(f: &Fixture) -> Game<'_> {
    let world = World::new(&f.forms, &f.refs, SimConfig::default());
    let mut g = Game::new(&f.data, world, GameConfig { strict: true, ..GameConfig::default() });
    g.player_entered(Some(FormId(NEAR)));
    g.world.get(FormId::PLAYER_REF).unwrap().cell = Some(FormId(NEAR));
    g
}

fn loads(g: &Game, lamp: u32) -> f64 {
    g.ref_var_named(FormId(lamp), "iLoads").expect("declared")
}

#[test]
fn a_seams_far_side_runs_on_load_when_staged_and_not_again_at_the_walk_through() {
    let f = fixture();
    let mut g = game(&f);
    assert_eq!((loads(&g, NEAR_LAMP), loads(&g, FAR_LAMP)), (1.0, 0.0));
    g.set_seam_cell(Some(FormId(FAR)));
    assert_eq!(loads(&g, FAR_LAMP), 1.0, "the far side seen through the opening is loaded");
    assert_eq!(g.player_cells(), &BTreeSet::from([FormId(NEAR)]), "the player is still on the near side");
    g.complete_seam_crossing(FormId(GATE), Some(FormId(FAR)));
    assert_eq!((loads(&g, NEAR_LAMP), loads(&g, FAR_LAMP)), (1.0, 1.0), "nothing loads anew at the walk-through");
    assert!(g.loaded_cells.contains(&FormId(NEAR)), "the area left stays loaded behind the opening");
    assert_eq!(g.player_cells(), &BTreeSet::from([FormId(FAR)]));
    // Staging names the area left as the far side now: still nothing loads anew.
    g.set_seam_cell(Some(FormId(NEAR)));
    assert_eq!(loads(&g, NEAR_LAMP), 1.0);
}

#[test]
fn a_seams_far_side_unloads_with_the_seam_and_loads_anew_when_staged_again() {
    let f = fixture();
    let mut g = game(&f);
    g.set_seam_cell(Some(FormId(FAR)));
    g.set_seam_cell(None);
    assert_eq!(g.loaded_cells, BTreeSet::from([FormId(NEAR)]), "released, the far side is not loaded");
    g.set_seam_cell(Some(FormId(FAR)));
    assert_eq!(loads(&g, FAR_LAMP), 2.0, "loaded again, it runs OnLoad again as a cell does");
}

#[test]
fn a_seam_gates_own_activate_moves_nobody_and_the_walk_through_loads_nothing_anew() {
    let f = fixture();
    let mut g = game(&f);
    g.set_seam_cell(Some(FormId(FAR)));
    g.seams.push(Seam { door: FormId(GATE), partner: FormId(FAR_GATE), world: FormId(NEAR), partner_world: FormId(FAR), offset: [0.0; 3], door_pos: [0.0; 3], partner_pos: [0.0; 3] });
    g.seams.active = true;
    let before = g.world.peek(FormId::PLAYER_REF).map(|p| (p.cell, p.pos));
    assert!(before.is_some(), "the player is placed");
    // The gate's own script's `Activate` at the walk-through: a scripted activation.
    let done = g.default_activation(FormId::PLAYER_REF, FormId(GATE), false).unwrap();
    assert_eq!(done["result"], "teleported", "{done}");
    assert_eq!(g.world.peek(FormId::PLAYER_REF).map(|p| (p.cell, p.pos)), before, "the gate moves nobody");
    assert_eq!(g.player_cells(), &BTreeSet::from([FormId(NEAR)]), "nor enters the cell beyond");
    g.complete_seam_crossing(FormId(GATE), Some(FormId(FAR)));
    assert!(g.loaded_cells.contains(&FormId(NEAR)), "the area left stays loaded behind the opening");
    assert_eq!((loads(&g, NEAR_LAMP), loads(&g, FAR_LAMP)), (1.0, 1.0), "nothing loads anew at the walk-through");
}
