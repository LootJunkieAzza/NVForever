//! A `TempCloneForm` copy of a form list is a form list to every function that takes "an
//! item or a form list": the clone's own entries, the ones ListClear and ListAddForm gave
//! it, are counted, given, taken, walked and handed on, as an authored list's are. Before,
//! these functions asked the clone's record type, which a clone made at run time does not
//! have, and took the clone for one item: GetItemCount of it read 0, ListGetCount 0, and
//! ForEach over it stopped the script. docs/spec-notes/jip-cloned-list-wildcard.md.
//!
//! [hypothesis, fit to a mod] A stimpak hotkey mod clones a form list, clears it, adds the
//! stimpaks its INI names and asks the player's GetItemCount of the clone; with the clone
//! read as one item its key always said there were none. Synthetic plugin, made-up
//! records.

use crate::common;

use common::*;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::game::{Game, GameConfig};
use fnv_game::GameData;
use fnv_script::vm::XVal;
use fnv_script::FunctionTable;
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};

const OLD: u32 = 0x820;
const STIM_A: u32 = 0x821;
const STIM_B: u32 = 0x822;
const LIST: u32 = 0x830;
const TERM: u32 = 0x860;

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
    let weap_data = [&0i32.to_le_bytes()[..], &100i32.to_le_bytes(), &2.0f32.to_le_bytes(), &15i16.to_le_bytes(), &[1u8]].concat();
    let bytes = [
        tes4(),
        top(b"NPC_", &record(b"NPC_", 0, 0x7, &[sub(b"EDID", z("Player")), sub(b"DATA", npc_data)])),
        top(b"ALCH", &[alch(OLD, "OldThing"), alch(STIM_A, "StimA"), alch(STIM_B, "StimB")].concat()),
        top(b"WEAP", &record(b"WEAP", 0, 0x850, &[sub(b"EDID", z("TestGun")), sub(b"DATA", weap_data), sub(b"DNAM", vec![0; 204])])),
        top(b"MESG", &record(b"MESG", 0, 0x840, &[sub(b"EDID", z("TestMsg")), sub(b"DESC", z("A note")), sub(b"DNAM", u32s(&[2]))])),
        top(b"TERM", &record(b"TERM", 0, TERM, &[sub(b"EDID", z("TestTerm"))])),
        // The list to clone has an entry of its own, which the clones below clear.
        top(b"FLST", &record(b"FLST", 0, LIST, &[sub(b"EDID", z("AnyList")), sub(b"LNAM", u32s(&[OLD]))])),
    ]
    .concat();
    let plugins = vec![Plugin::parse(&bytes, "ClonedLists.esm".into()).unwrap()];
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

/// `body`, then the value of `result`, in one run (the clone `body` makes is the one
/// `result` reads).
fn ask(g: &mut Game<'_>, body: &str, result: &str) -> XVal {
    let src = format!("ref rL\nref rX\nint iN\narray_var a\nBegin Function {{ }}\n{body}\nSetFunctionValue ({result})\nEnd\n");
    g.run_query(&src, Default::default()).unwrap_or_else(|e| panic!("{src}: {e}"))
}

fn num(g: &mut Game<'_>, expr: &str) -> f64 {
    match ask(g, "", expr) {
        XVal::Num(x) => x,
        v => panic!("{expr}: {v:?}"),
    }
}

/// A clone of the list, cleared and given the two stimpaks, the way the hotkey mod builds
/// the list it counts.
const CLONE: &str = "set rL to TempCloneForm AnyList 1\nListClear rL\nListAddForm rL StimA -2 1\nListAddForm rL StimB -2 1";

/// A clone of the list holding `item` alone.
fn clone_of(item: &str) -> String {
    format!("set rL to TempCloneForm AnyList 1\nListClear rL\nListAddForm rL {item}")
}

#[test]
fn items_are_counted_given_and_taken_through_a_cloned_list() {
    let f = fixture();
    let mut g = game(&f);
    ask(&mut g, "player.AddItem StimA 2\nplayer.AddItem StimB 1\nplayer.AddItem OldThing 5", "0");
    // The clone's own entries: not the clone as one item (0), not the original's entry.
    assert_eq!(ask(&mut g, CLONE, "player.GetItemCount rL"), XVal::Num(3.0));
    // AddItem and RemoveItem take each entry, as of an authored list.
    ask(&mut g, &format!("{CLONE}\nplayer.AddItem rL 2"), "0");
    assert_eq!((num(&mut g, "player.GetItemCount StimA"), num(&mut g, "player.GetItemCount StimB")), (4.0, 3.0));
    ask(&mut g, &format!("{CLONE}\nplayer.RemoveItem rL 1"), "0");
    assert_eq!((num(&mut g, "player.GetItemCount StimA"), num(&mut g, "player.GetItemCount StimB")), (3.0, 2.0));
    assert_eq!(num(&mut g, "player.GetItemCount OldThing"), 5.0, "the original's entry is not the clone's");
}

#[test]
fn a_cloned_list_is_counted_walked_and_listed() {
    let f = fixture();
    let mut g = game(&f);
    assert_eq!(ask(&mut g, CLONE, "ListGetCount rL"), XVal::Num(2.0));
    // ForEach walks its entries (before, the script stopped: "neither a form list nor a
    // container").
    let walk = format!("{CLONE}\nforeach rX <- rL\n  let iN += 1\nloop");
    assert_eq!(ask(&mut g, &walk, "iN"), XVal::Num(2.0));
    assert_eq!(ask(&mut g, &format!("{CLONE}\nlet a := ListToArray rL"), "ar_Size a"), XVal::Num(2.0));
    assert_eq!(ask(&mut g, &format!("{CLONE}\nlet a := ListToArray rL"), "a[1]"), XVal::Ref(STIM_B));
    // AddFormToFormList takes the clone as a list, the form at the top.
    let added = format!("{CLONE}\nAddFormToFormList rL OldThing");
    assert_eq!(ask(&mut g, &added, "ListGetCount rL"), XVal::Num(3.0));
    assert_eq!(ask(&mut g, &added, "ListGetNthForm rL 0"), XVal::Ref(OLD));
}

#[test]
fn functions_taking_an_item_or_a_list_reach_a_clones_entries() {
    let f = fixture();
    let mut g = game(&f);
    // SetMessageDisabled: each message of the list.
    ask(&mut g, &format!("{}\nSetMessageDisabled rL 1", clone_of("TestMsg")), "0");
    assert_eq!(num(&mut g, "GetMessageDisabled TestMsg"), 1.0);
    // AssignKeyword: each form of the list.
    ask(&mut g, &format!("{CLONE}\nAssignKeyword rL \"ClonedKeyword\""), "0");
    assert_eq!(num(&mut g, "HasKeyword StimB \"ClonedKeyword\""), 1.0);
    // ToggleItemUnique: each weapon or armour of the list.
    ask(&mut g, &format!("{}\nToggleItemUnique rL 1", clone_of("TestGun")), "0");
    assert_eq!(num(&mut g, "IsItemUnique TestGun"), 1.0);
    // SetTerminalUIModel: each terminal of the list.
    ask(&mut g, &format!("{}\nSetTerminalUIModel rL \"Interface\\Term\\Cloned.nif\"", clone_of("TestTerm")), "0");
    assert_eq!(g.terminal_ui_model(FormId(TERM)), Some("Interface\\Term\\Cloned.nif"));
    // GetEquippedItemRefForItem: the first of the list's items worn.
    ask(&mut g, "player.AddItem TestGun 1\nplayer.EquipItem TestGun 0", "0");
    assert_ne!(ask(&mut g, &clone_of("TestGun"), "player.GetEquippedItemRefForItem rL"), XVal::Ref(0));
    // ShowBarterMenuBlacklist: the list kept for the barter menu.
    let XVal::Ref(clone) = ask(&mut g, &format!("{CLONE}\nplayer.ShowBarterMenuBlacklist rL"), "rL") else { panic!("no clone") };
    assert_eq!(g.other.itr2.barter_filter, Some((FormId(clone), false)));
}
