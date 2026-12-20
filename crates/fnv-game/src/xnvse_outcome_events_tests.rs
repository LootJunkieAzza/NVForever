//! The lock, terminal and repair events reach `SetEventHandler` handlers once, with the
//! documented arguments (#9045).

use super::RepairKind;
use crate::common::*;
use crate::game::{Game, GameConfig, RunCtx};
use crate::GameData;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_script::vm::XVal;
use fnv_script::FunctionTable;
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};
use serde_json::Value as Json;

const TERM: u32 = 0x901;
const CELL: u32 = 0x902;
const TERM_REF: u32 = 0x910;
const VENDOR: FormId = FormId(0x920);
const ITEM: FormId = FormId(0x921);

fn make_data() -> (GameData, FormStore, RefTable) {
    let term = record(b"TERM", 0, TERM, &[sub(b"EDID", z("EvTerm")), sub(b"DNAM", vec![1, 0, 0, 0])]);
    let cell = record(b"CELL", 0, CELL, &[sub(b"EDID", z("EvCell")), sub(b"DATA", vec![1])]);
    let refr = record(b"REFR", 0x400, TERM_REF, &[sub(b"EDID", z("EvTermRef")), sub(b"NAME", TERM.to_le_bytes().to_vec()), sub(b"DATA", vec![0; 24])]);
    let cell_grp = [cell, group(CELL.to_le_bytes(), 6, &group(CELL.to_le_bytes(), 8, &refr))].concat();
    let bytes = [tes4(), top(b"TERM", &term), top(b"CELL", &cell_grp)].concat();
    let plugins = vec![Plugin::parse(&bytes, "EvTest.esm".into()).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let schema = Schema::load_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/fnv")).unwrap();
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/script/functions.json");
    let j: Json = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    let table = FunctionTable::load(&p).unwrap();
    let forms = FormStore::build(&lo, &schema);
    let placed = RefTable::build(&lo, &schema);
    let data = GameData::build(&lo, &schema, table, &j, &placed);
    (data, forms, placed)
}

fn run(g: &mut Game, body: &str) -> XVal {
    g.run_query(&format!("Begin Function {{}}\n{body}\nEnd"), RunCtx::default()).unwrap()
}

fn num(g: &mut Game, key: &str) -> f64 {
    match run(g, &format!("SetFunctionValue (GetModLocalData \"{key}\")")) {
        XVal::Num(n) => n,
        other => panic!("expected a number for {key}, got {other:?}"),
    }
}

fn form(g: &mut Game, key: &str) -> FormId {
    match run(g, &format!("SetFunctionValue (GetModLocalData \"{key}\")")) {
        XVal::Ref(id) => FormId(id),
        other => panic!("expected a reference for {key}, got {other:?}"),
    }
}

/// One handler per event that counts its calls and keeps its object.
fn watch_objects(g: &mut Game) {
    for event in ["OnLockpickSuccess", "OnLockpickBroken", "OnLockBroken", "OnTerminalHacked", "OnTerminalHackFailed"] {
        run(
            g,
            &format!(
                "SetEventHandler \"{event}\" (Begin Function {{ref rObject}}\nSetModLocalData \"{event}.n\" ((GetModLocalData \"{event}.n\") + 1)\nSetModLocalData \"{event}.on\" rObject\nEnd)"
            ),
        );
    }
}

fn calls(g: &mut Game) -> [f64; 5] {
    ["OnLockpickSuccess", "OnLockpickBroken", "OnLockBroken", "OnTerminalHacked", "OnTerminalHackFailed"].map(|e| num(g, &format!("{e}.n")))
}

#[test]
fn the_lock_events_fire_once_with_the_object() {
    let (data, forms, placed) = make_data();
    let mut g = Game::new(&data, World::new(&forms, &placed, SimConfig::default()), GameConfig::default());
    g.loaded_cells.insert(FormId(CELL));
    let object = FormId(TERM_REF);
    watch_objects(&mut g);

    crate::lockpick::opened(&mut g, object, crate::lockpick::Level::Easy, true);
    assert_eq!(calls(&mut g), [1.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(form(&mut g, "OnLockpickSuccess.on"), object);

    crate::lockpick::pin_broke(&mut g, Some(object));
    assert_eq!(calls(&mut g), [1.0, 1.0, 0.0, 0.0, 0.0]);
    assert_eq!(form(&mut g, "OnLockpickBroken.on"), object);
    // A practice lock (no reference) breaks a pin and fires nothing.
    crate::lockpick::pin_broke(&mut g, None);
    assert_eq!(calls(&mut g), [1.0, 1.0, 0.0, 0.0, 0.0]);

    crate::lockpick::broke(&mut g, object);
    assert_eq!(calls(&mut g), [1.0, 1.0, 1.0, 0.0, 0.0], "a broken lock fires OnLockBroken alone");
    assert_eq!(form(&mut g, "OnLockBroken.on"), object);
}

#[test]
fn the_terminal_events_fire_once_with_the_terminal_also_under_the_no_lockout_tweak() {
    let (data, forms, placed) = make_data();
    let mut g = Game::new(&data, World::new(&forms, &placed, SimConfig::default()), GameConfig::default());
    g.loaded_cells.insert(FormId(CELL));
    let terminal = FormId(TERM_REF);
    watch_objects(&mut g);

    crate::terminal::hacked(&mut g, terminal, false);
    assert_eq!(calls(&mut g), [0.0, 0.0, 0.0, 0.0, 1.0]);
    assert_eq!(form(&mut g, "OnTerminalHackFailed.on"), terminal);

    g.tweaks.no_terminal_lockout = true;
    crate::terminal::hacked(&mut g, terminal, false);
    assert_eq!(calls(&mut g), [0.0, 0.0, 0.0, 0.0, 2.0]);

    crate::terminal::hacked(&mut g, terminal, true);
    assert_eq!(calls(&mut g), [0.0, 0.0, 0.0, 1.0, 2.0]);
    assert_eq!(form(&mut g, "OnTerminalHacked.on"), terminal);
}

#[test]
fn on_repair_passes_the_inventory_item_the_repairer_and_the_kind() {
    let (data, forms, placed) = make_data();
    let mut g = Game::new(&data, World::new(&forms, &placed, SimConfig::default()), GameConfig::default());
    run(
        &mut g,
        "SetEventHandler \"OnRepair\" (Begin Function {ref rItem, ref rBy, int iKind}\nSetModLocalData \"n\" ((GetModLocalData \"n\") + 1)\nSetModLocalData \"item\" rItem\nSetModLocalData \"by\" rBy\nSetModLocalData \"kind\" iKind\nEnd)",
    );

    g.repaired(FormId::PLAYER_REF, ITEM, FormId::PLAYER_REF, RepairKind::Normal);
    assert_eq!(num(&mut g, "n"), 1.0);
    let inv_ref = g.temp_ref(FormId::PLAYER_REF, ITEM);
    assert_eq!(form(&mut g, "item"), inv_ref, "the player's inventory reference of the item");
    assert_eq!(form(&mut g, "by"), FormId::PLAYER_REF);
    assert_eq!(num(&mut g, "kind"), 0.0);

    g.repaired(FormId::PLAYER_REF, ITEM, VENDOR, RepairKind::Vendor);
    assert_eq!(num(&mut g, "n"), 2.0);
    assert_eq!(form(&mut g, "by"), VENDOR);
    assert_eq!(num(&mut g, "kind"), 1.0);
}
