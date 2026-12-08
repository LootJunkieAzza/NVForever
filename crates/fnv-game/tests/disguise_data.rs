//! Faction disguises against the game's own master (docs/spec-notes/disguises.md): the
//! owner's report of 2026-12-08, Sgt. Kilborn killed at the Mojave Outpost by a player in
//! NCR armour while no trooper turned. They need the game data, which is never in the
//! repository: set `FNVLAB_DATA_DIR` to the game's `Data` folder. Without it each test
//! prints why it was skipped and passes.

use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::detection::{Band, Detection};
use fnv_game::game::{Game, GameConfig, RunCtx};
use fnv_game::GameData;
use fnv_script::FunctionTable;
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};
use serde_json::Value as Json;
use std::path::{Path, PathBuf};

fn data_dir() -> Option<PathBuf> {
    let Some(dir) = std::env::var_os("FNVLAB_DATA_DIR").map(PathBuf::from) else {
        eprintln!("skipped: FNVLAB_DATA_DIR is not set (no game data)");
        return None;
    };
    if !dir.join("FalloutNV.esm").is_file() {
        eprintln!("skipped: FalloutNV.esm is not in {}", dir.display());
        return None;
    }
    Some(dir)
}

/// vMojaveKilbornREF: Sgt. Kilborn, in NCRFactionNV but not in ArmorNCRFactionNV.
const KILBORN: u32 = 0x001370C9;
/// Ranger Ghost and the two troopers by the gate: NCRFactionNV and ArmorNCRFactionNV.
const NCR: [u32; 3] = [0x00140DAC, 0x00178A29, 0x00178A2A];
/// A caravan's pack brahmin and its merchant, near the gate: no NCR.
const BYSTANDERS: [u32; 2] = [0x001650BA, 0x001650BC];

fn sees_player(g: &mut Game, w: u32) {
    let t = g.time;
    g.detection.pairs.insert((FormId(w), FormId::PLAYER_REF), (Detection { value: 10.0, band: Band::Detected, ..Default::default() }, t));
}

/// A sneak kill of Kilborn in NCR armour that the troopers turn to see at the shot: they
/// see it, the disguise ends for every NCR soldier, the bystanders stay out of it.
#[test]
fn kilborn_killed_in_ncr_armour_turns_the_outpost() {
    let Some(dir) = data_dir() else { return };
    let plugins = vec![Plugin::open(dir.join("FalloutNV.esm")).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let schema = Schema::load_dir(root.join("schemas/fnv")).unwrap();
    let fp = root.join("schemas/script/functions.json");
    let j: Json = serde_json::from_str(&std::fs::read_to_string(&fp).unwrap()).unwrap();
    let table = FunctionTable::load(&fp).unwrap();
    let forms = FormStore::build(&lo, &schema);
    let refs = RefTable::build(&lo, &schema);
    let data = GameData::build(&lo, &schema, table, &j, &refs);
    let mut g = Game::new(&data, World::new(&forms, &refs, SimConfig::default()), GameConfig::default());
    g.new_game();
    let p = FormId::PLAYER_REF;
    // What NCRFactionOutfitWarningScript's OnEquip does to the factions (disguises.md §2).
    let src = "Begin Function { }\nplayer.AddToFaction ArmorNCRFactionNVEnemy 0\nSetAlly PlayerFaction ArmorNCRFactionNV 1 1\nEnd\n";
    g.run_query(src, RunCtx { self_ref: Some(p), ..Default::default() }).unwrap();
    for &w in &NCR {
        assert!(!g.would_attack(FormId(w), p), "{w:#x} is fooled");
    }
    // Only Kilborn had the player detected when the shot went off.
    sees_player(&mut g, KILBORN);
    g.player_kills(FormId(KILBORN));
    for &w in &NCR {
        assert!(!g.would_attack(FormId(w), p), "{w:#x} saw nothing yet");
    }
    g.time += 0.25;
    for &w in NCR.iter().chain(&BYSTANDERS) {
        sees_player(&mut g, w);
    }
    g.crime_tick();
    for &w in &NCR {
        assert!(g.would_attack(FormId(w), p), "{w:#x} turns on the player");
    }
    for &w in &BYSTANDERS {
        assert!(!g.would_attack(FormId(w), p), "{w:#x} has nothing to do with it");
    }
}
