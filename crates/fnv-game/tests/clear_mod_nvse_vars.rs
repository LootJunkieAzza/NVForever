//! Clean-room integration tests for `ClearModNVSEVars` (0x275D).
use crate::common::*;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::{Game, GameConfig, GameData};
use fnv_script::vm::XVal;
use fnv_script::FunctionTable;
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};
use serde_json::Value as Json;

const CELL: u32 = 0x900;
const ACTOR_BASE: u32 = 0x910;
const ACTOR_REF: u32 = 0x911;

fn plugin_bytes() -> Vec<u8> {
    let npcs = [
        record(b"NPC_", 0, 7, &[sub(b"EDID", z("Player")), sub(b"DATA", [100i32.to_le_bytes().to_vec(), vec![5; 7]].concat())]),
        record(b"NPC_", 0, ACTOR_BASE, &[sub(b"EDID", z("TestActorBase")), sub(b"DATA", [100i32.to_le_bytes().to_vec(), vec![5; 7]].concat())]),
    ]
    .concat();
    let cell = record(b"CELL", 0, CELL, &[sub(b"EDID", z("ClearVarsCell")), sub(b"DATA", vec![1])]);
    let actor_ref = record(
        b"ACHR",
        0,
        ACTOR_REF,
        &[sub(b"EDID", z("TestActorRef")), sub(b"NAME", ACTOR_BASE.to_le_bytes().to_vec()), sub(b"DATA", vec![0u8; 24])],
    );
    let cell_children = group(CELL.to_le_bytes(), 6, &group(CELL.to_le_bytes(), 9, &actor_ref));
    let cell_top = top(b"CELL", &group(0i32.to_le_bytes(), 2, &group(0i32.to_le_bytes(), 3, &[cell, cell_children].concat())));
    [tes4(), top(b"NPC_", &npcs), cell_top].concat()
}

struct Fixture {
    data: GameData,
    forms: FormStore,
    refs: RefTable,
}

fn fixture() -> Fixture {
    let plugins = vec![Plugin::parse(&plugin_bytes(), "ClearModVarsTest.esm".into()).unwrap()];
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

fn game(f: &Fixture) -> Game<'_> {
    let world = World::new(&f.forms, &f.refs, SimConfig::default());
    let mut g = Game::new(&f.data, world, GameConfig::default());
    g.player_entered(Some(FormId(CELL)));
    g
}

fn query(g: &mut Game<'_>, body: &str) -> XVal {
    g.run_query(&format!("Begin Function {{ }}\n{body}\nEnd\n"), Default::default())
        .unwrap_or_else(|e| panic!("{body}: {e}"))
}

fn num(g: &mut Game<'_>, expr: &str) -> f64 {
    match query(g, &format!("SetFunctionValue ({expr})")) {
        XVal::Num(x) => x,
        v => panic!("{expr}: {v:?}"),
    }
}

#[test]
fn clear_mod_nvse_vars_returns_zero_and_preserves_jip_stores_and_kept_arrays() {
    let f = fixture();
    let mut g = game(&f);
    let target = ACTOR_REF;

    // Seed calling-mod private (`\u{1}` + plugin), other-mod private (`\u{1}other.esp`),
    // and public (`_pubKey` / `_pubMap`) JIP AuxVar/RefMap entries; run_query executes
    // with empty plugin "".
    g.ext.jip.aux.entry(target).or_default().insert("privkey\u{1}".into(), vec![XVal::Num(42.0)]);
    g.ext.jip.aux.entry(target).or_default().insert("otherkey\u{1}other.esp".into(), vec![XVal::Num(55.0)]);
    g.ext.jip.aux.entry(target).or_default().insert("_pubkey".into(), vec![XVal::Num(99.0)]);
    g.ext.jip.refmaps.entry("privmap\u{1}".into()).or_default().push((target, XVal::Num(7.0)));
    g.ext.jip.refmaps.entry("othermap\u{1}other.esp".into()).or_default().push((target, XVal::Num(6.0)));
    g.ext.jip.refmaps.entry("_pubmap".into()).or_default().push((target, XVal::Num(8.0)));

    assert_eq!(num(&mut g, "ClearModNVSEVars"), 0.0, "no-arg ClearModNVSEVars returns 0.0");

    let kept_sum = query(
        &mut g,
        "array_var inner\narray_var keep\nlet inner := ar_List 10, 20\nlet keep := ar_List inner\nClearModNVSEVars keep\nSetFunctionValue (inner[0] + inner[1])",
    );
    assert_eq!(kept_sum, XVal::Num(30.0), "arrays in keep remain intact after ClearModNVSEVars");

    assert_eq!(
        g.ext.jip.aux.get(&target).and_then(|m| m.get("privkey\u{1}")),
        Some(&vec![XVal::Num(42.0)]),
        "calling-mod private AuxVar preserved"
    );
    assert_eq!(
        g.ext.jip.aux.get(&target).and_then(|m| m.get("otherkey\u{1}other.esp")),
        Some(&vec![XVal::Num(55.0)]),
        "other-mod private AuxVar preserved"
    );
    assert_eq!(num(&mut g, "TestActorRef.AuxVarGetFlt \"_pubKey\""), 99.0, "public AuxVar preserved");
    assert_eq!(
        g.ext.jip.refmaps.get("privmap\u{1}"),
        Some(&vec![(target, XVal::Num(7.0))]),
        "calling-mod private RefMap preserved"
    );
    assert!(g.ext.jip.refmaps.contains_key("othermap\u{1}other.esp"), "other-mod private RefMap preserved");
    assert_eq!(num(&mut g, "TestActorRef.RefMapGetFlt \"_pubMap\""), 8.0, "public RefMap preserved");
}
