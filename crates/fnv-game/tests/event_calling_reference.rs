//! DispatchEventAlt written without a reference passes on the calling script's own
//! reference, the one GetSelf returns. A call written without a reference goes to the
//! calling reference [documented: Calling reference], and DispatchEventAlt passes its
//! calling reference on to the handlers [documented: DispatchEventAlt]
//! (docs/spec-notes/ext-events.md §5). The handlers of an event sent from a script running
//! on the player then run on the player, so a store they read with no reference written is
//! the player's.
//!
//! The third test is an item queue in our own words: an aid item picked from the inventory
//! is kept in a store on the player, and a main-loop callback (which runs on the player)
//! sends an event whose handler reads the store with no reference written, gives the item
//! back and uses it. Synthetic plugin, made-up records.

use crate::common;

use common::*;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::game::{Game, GameConfig, RunCtx};
use fnv_game::GameData;
use fnv_script::vm::XVal;
use fnv_script::FunctionTable;
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};

const FIZZ: u32 = 0x821;
const PLAYER: u32 = 0x14;

struct Fixture {
    data: GameData,
    forms: FormStore,
    refs: RefTable,
}

fn fixture() -> Fixture {
    let npc_data = [50i32.to_le_bytes().to_vec(), vec![5; 7]].concat();
    // ENIT: value, flags, withdrawal, addiction chance, consume sound.
    let enit = [u32s(&[5]), vec![0; 4], u32s(&[0]), 0f32.to_le_bytes().to_vec(), u32s(&[0])].concat();
    let alch = |fid: u32, edid: &str| record(b"ALCH", 0, fid, &[sub(b"EDID", z(edid)), sub(b"FULL", z(edid)), sub(b"DATA", 0.5f32.to_le_bytes().to_vec()), sub(b"ENIT", enit.clone())]);
    let bytes = [
        tes4(),
        top(b"NPC_", &record(b"NPC_", 0, 0x7, &[sub(b"EDID", z("Player")), sub(b"DATA", npc_data)])),
        top(b"ALCH", &alch(FIZZ, "Fizz")),
    ]
    .concat();
    let plugins = vec![Plugin::parse(&bytes, "SentEvents.esm".into()).unwrap()];
    let order = LoadOrder::new(&plugins).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let schema = Schema::load_dir(root.join("fnv")).unwrap();
    let path = root.join("script/functions.json");
    let catalogue = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let forms = FormStore::build(&order, &schema);
    let refs = RefTable::build(&order, &schema);
    let data = GameData::build(&order, &schema, FunctionTable::load(&path).unwrap(), &catalogue, &refs);
    Fixture { data, forms, refs }
}

fn game(f: &Fixture) -> Game<'_> {
    Game::new(&f.data, World::new(&f.forms, &f.refs, SimConfig::default()), GameConfig::default())
}

/// `body` run as a function on `on` (none: a script with no reference of its own), then
/// the value of `result`.
fn ask_on(g: &mut Game<'_>, on: Option<u32>, body: &str, result: &str) -> XVal {
    let src = format!("ref rX\nBegin Function {{ }}\n{body}\nSetFunctionValue ({result})\nEnd\n");
    let ctx = RunCtx { self_ref: on.map(FormId), ..RunCtx::default() };
    g.run_query(&src, ctx).unwrap_or_else(|e| panic!("{src}: {e}"))
}

fn ask(g: &mut Game<'_>, body: &str, result: &str) -> XVal {
    ask_on(g, None, body, result)
}

/// A handler that notes the reference it runs on, in a store on the player.
const NOTE_SELF: &str = "SetEventHandlerAlt \"NoteSelf\" (begin function {}\n    Player.AuxVarSetRef \"*Self\" (GetSelf)\n    Player.AuxVarSetFlt \"*Heard\" ((Player.AuxVarGetFlt \"*Heard\") + 1)\nend)";

#[test]
fn a_handler_runs_on_the_reference_the_sender_runs_on_when_none_is_written() {
    let f = fixture();
    let mut g = game(&f);
    ask(&mut g, NOTE_SELF, "0");
    // From a script running on the player, with no reference written: the player.
    ask_on(&mut g, Some(PLAYER), "DispatchEventAlt \"NoteSelf\"", "0");
    assert_eq!(ask(&mut g, "", "Player.AuxVarGetRef \"*Self\""), XVal::Ref(PLAYER));
    // A reference written before the call wins over the sender's own.
    let other = g.world.place(FormId(FIZZ), None, [0.0; 3], [0.0; 3], 1).unwrap();
    ask_on(&mut g, Some(other.0), "Player.AuxVarSetRef \"*Other\" (GetSelf)", "0");
    ask_on(&mut g, Some(PLAYER), "set rX to Player.AuxVarGetRef \"*Other\"\nrX.DispatchEventAlt \"NoteSelf\"", "0");
    assert_eq!(ask(&mut g, "", "Player.AuxVarGetRef \"*Self\""), XVal::Ref(other.0));
    // From a script with no reference of its own, none is written and none passed on.
    ask(&mut g, "Player.AuxVarErase \"*Self\"\nDispatchEventAlt \"NoteSelf\"", "0");
    assert_eq!(ask(&mut g, "", "Player.AuxVarGetRef \"*Self\""), XVal::Ref(0));
    assert_eq!(ask(&mut g, "", "Player.AuxVarGetFlt \"*Heard\""), XVal::Num(3.0));
}

#[test]
fn a_calling_reference_filter_hears_an_event_sent_from_a_script_on_that_reference() {
    let f = fixture();
    let mut g = game(&f);
    ask(&mut g, "SetEventHandlerAlt \"OnlyPlayer\" (begin function {}\n    Player.AuxVarSetFlt \"*Heard\" ((Player.AuxVarGetFlt \"*Heard\") + 1)\nend) 0::Player", "0");
    ask_on(&mut g, Some(PLAYER), "DispatchEventAlt \"OnlyPlayer\"", "0");
    assert_eq!(ask(&mut g, "", "Player.AuxVarGetFlt \"*Heard\""), XVal::Num(1.0), "sent on the player");
    ask(&mut g, "DispatchEventAlt \"OnlyPlayer\"", "0");
    assert_eq!(ask(&mut g, "", "Player.AuxVarGetFlt \"*Heard\""), XVal::Num(1.0), "sent on no reference: not heard");
}

#[test]
fn a_queued_item_kept_on_the_player_is_used_by_an_event_sent_from_a_main_loop_callback() {
    let f = fixture();
    let mut g = game(&f);
    // The queue: a handler that reads the waiting item from a store with no reference
    // (the player's, through the reference it runs on), gives the item back and uses it;
    // a main-loop callback, which runs on the player, sends the event while one waits.
    // A use-item handler notes what was used.
    let setup = "SetEventHandlerAlt \"UseWaiting\" (begin function {}\n    ref rNext = AuxVarGetRef \"*_Wait\" 0\n    if rNext\n        player.AddItem rNext 1 1\n        player.EquipItem rNext 0 1\n    endif\n    Player.AuxVarErase \"*_Wait\"\nend)\nSetGameMainLoopCallback (begin function {}\n    if Player.AuxVarSize \"*_Wait\"\n        DispatchEventAlt \"UseWaiting\"\n    endif\nend) 1 1 1\nSetOnUseAidItemEventHandler (begin function {ref rUsed}\n    Player.AuxVarSetRef \"*Used\" rUsed\nend) 1 Fizz";
    ask(&mut g, setup, "0");
    // The player has three; one is picked: taken from the inventory and kept waiting.
    ask(&mut g, "player.AddItem Fizz 3 1\nPlayer.AuxVarSetRef \"*_Wait\" Fizz 0\nplayer.RemoveItem Fizz 1 1", "0");
    assert_eq!(ask(&mut g, "", "player.GetItemCount Fizz"), XVal::Num(2.0), "taken while it waits");
    g.tick();
    assert_eq!(ask(&mut g, "", "Player.AuxVarGetRef \"*Used\""), XVal::Ref(FIZZ), "the waiting item was used");
    assert_eq!(ask(&mut g, "", "player.GetItemCount Fizz"), XVal::Num(2.0), "given back, then used up");
    assert_eq!(ask(&mut g, "", "Player.AuxVarSize \"*_Wait\""), XVal::Num(0.0), "the queue is empty");
}
