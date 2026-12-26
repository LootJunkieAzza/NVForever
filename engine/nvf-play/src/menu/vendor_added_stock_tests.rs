//! Barter lists what a script added with `AddItemHealthPercent` to a merchant's container
//! whose base lacks the Respawns flag (#9609): at once, after a save and load, and after an
//! absence that resets the cell. Through the real barter request and open systems, on a
//! synthetic plugin (no game data). What the container itself keeps:
//! `crates/fnv-game/tests/vendor_added_stock.rs`.
//!
//! And what a script adds with `AddItem` to a merchant's container in a cell that was never
//! loaded (#10010).
use super::*;
use fnv_esm::{raw::{write_subrecords, Subrecord}, Plugin};

const SHOP: u32 = 0x200;
const ELSEWHERE: u32 = 0x201;
const VENDOR: u32 = 0x301;
const TRUNK: u32 = 0x310;
/// A vendor in the shop whose container is in the other cell, never entered.
const FAR_VENDOR: u32 = 0x302;
const FAR_TRUNK: u32 = 0x311;
const VENDOR_BASE: u32 = 0x801;
const TRUNK_BASE: u32 = 0x820;
const ARMOR: u32 = 0x901;
const RIFLE: u32 = 0x902;
/// What the trunk's base holds.
const VEST: u32 = 0x903;
const TRINKET: u32 = 0x904;
/// A misc item whose record has the Quest Item flag.
const QUEST_TRINKET: u32 = 0x905;
const KEY: u32 = 0x906;

fn sub(sig: &[u8; 4], data: Vec<u8>) -> Subrecord {
    Subrecord { sig: *sig, data, extended: false }
}
fn z(text: &str) -> Vec<u8> {
    [text.as_bytes(), &[0]].concat()
}
fn record(sig: &[u8; 4], id: u32, subs: &[Subrecord]) -> Vec<u8> {
    let body = write_subrecords(subs);
    [&sig[..], &(body.len() as u32).to_le_bytes(), &[0; 4], &id.to_le_bytes(), &[0; 4], &15u16.to_le_bytes(), &[0; 2], &body].concat()
}
fn group(label: [u8; 4], kind: i32, body: &[u8]) -> Vec<u8> {
    [&b"GRUP"[..], &((24 + body.len()) as u32).to_le_bytes(), &label, &kind.to_le_bytes(), &[0; 8], body].concat()
}
fn top(sig: &[u8; 4], body: &[u8]) -> Vec<u8> {
    group(*sig, 0, body)
}

fn plugin() -> Vec<u8> {
    let glob = |id: u32, name: &str, v: f32| record(b"GLOB", id, &[sub(b"EDID", z(name)), sub(b"FNAM", vec![b'f']), sub(b"FLTV", v.to_le_bytes().to_vec())]);
    let globs = [glob(0xA01, "GameYear", 2281.0), glob(0xA02, "GameMonth", 9.0), glob(0xA03, "GameDay", 19.0), glob(0xA04, "GameHour", 9.0), glob(0xA05, "GameDaysPassed", 1.0)].concat();
    // Biped slot bits, general flags (Playable is the absence of bit 6).
    let armor = |id: u32, name: &str| {
        record(b"ARMO", id, &[sub(b"EDID", z(name)), sub(b"FULL", z(name)), sub(b"BMDT", vec![4, 0, 0, 0, 0, 0, 0, 0]), sub(b"DATA", [500i32.to_le_bytes(), 1000i32.to_le_bytes(), 45f32.to_le_bytes()].concat())])
    };
    let rifle = record(b"WEAP", RIFLE, &[sub(b"EDID", z("TestRifle")), sub(b"FULL", z("TestRifle")), sub(b"DATA", [300i32.to_le_bytes().to_vec(), 400i32.to_le_bytes().to_vec(), 12f32.to_le_bytes().to_vec(), vec![0; 3]].concat())]);
    let priced = |sig: &[u8; 4], id: u32, name: &str| record(sig, id, &[sub(b"EDID", z(name)), sub(b"FULL", z(name)), sub(b"DATA", [10i32.to_le_bytes(), 1f32.to_le_bytes()].concat())]);
    let mut quest_trinket = priced(b"MISC", QUEST_TRINKET, "TestQuestTrinket");
    quest_trinket[8..12].copy_from_slice(&0x400u32.to_le_bytes());
    // The vendors sell weapons, armour and misc items.
    let services = fnv_game::services::WEAPONS | fnv_game::services::ARMOR | fnv_game::services::MISC;
    let vendor = record(b"NPC_", VENDOR_BASE, &[sub(b"AIDT", [&[0u8; 8][..], &services.to_le_bytes(), &[0u8; 8]].concat())]);
    // DATA: flags (Respawns, bit 1, not set) and weight.
    let trunk = record(b"CONT", TRUNK_BASE, &[sub(b"CNTO", [VEST.to_le_bytes(), 1i32.to_le_bytes()].concat()), sub(b"DATA", vec![0; 5])]);
    let refs = [
        record(b"ACHR", VENDOR, &[sub(b"EDID", z("VendorRef")), sub(b"NAME", VENDOR_BASE.to_le_bytes().to_vec()), sub(b"XMRC", TRUNK.to_le_bytes().to_vec()), sub(b"DATA", vec![0; 24])]),
        record(b"ACHR", FAR_VENDOR, &[sub(b"EDID", z("FarVendorRef")), sub(b"NAME", VENDOR_BASE.to_le_bytes().to_vec()), sub(b"XMRC", FAR_TRUNK.to_le_bytes().to_vec()), sub(b"DATA", vec![0; 24])]),
        record(b"REFR", TRUNK, &[sub(b"EDID", z("TrunkRef")), sub(b"NAME", TRUNK_BASE.to_le_bytes().to_vec()), sub(b"DATA", vec![0; 24])]),
    ]
    .concat();
    let cell = |id: u32, refs: &[u8]| [record(b"CELL", id, &[sub(b"DATA", vec![1])]), group(id.to_le_bytes(), 6, &group(id.to_le_bytes(), 8, refs))].concat();
    let far = record(b"REFR", FAR_TRUNK, &[sub(b"EDID", z("FarTrunkRef")), sub(b"NAME", TRUNK_BASE.to_le_bytes().to_vec()), sub(b"DATA", vec![0; 24])]);
    let cells = [cell(SHOP, &refs), cell(ELSEWHERE, &far)].concat();
    [
        record(b"TES4", 0, &[sub(b"HEDR", [1.34f32.to_le_bytes(), 0i32.to_le_bytes(), 0x800u32.to_le_bytes()].concat())]),
        top(b"GLOB", &globs),
        top(b"NPC_", &[record(b"NPC_", FormId::PLAYER_BASE.0, &[]), vendor].concat()),
        top(b"ARMO", &[armor(ARMOR, "TestPowerArmor"), armor(VEST, "TestVest")].concat()),
        top(b"WEAP", &rifle),
        top(b"CONT", &trunk),
        top(b"MISC", &[priced(b"MISC", TRINKET, "TestTrinket"), quest_trinket].concat()),
        top(b"KEYM", &priced(b"KEYM", KEY, "TestKey")),
        top(b"CELL", &group(0i32.to_le_bytes(), 2, &group(0i32.to_le_bytes(), 3, &cells))),
    ]
    .concat()
}

/// `f` on the game with the world in it.
fn with_game<R>(app: &mut App, f: impl FnOnce(&mut fnv_game::Game<'static>) -> R) -> R {
    app.world_mut().resource_scope(|world, mut script: Mut<crate::script::ScriptState>| {
        let mut sim = world.resource_mut::<SimState>();
        crate::script::with_world(script.rt.as_mut().unwrap(), &mut sim, |rt| f(&mut rt.game))
    })
}

fn source(app: &mut App, text: &str) {
    with_game(app, |g| g.run_query(&format!("Begin Function {{}}\n{text}\nEnd\n"), Default::default()).unwrap());
}

/// Open barter with the vendor: its rows as item, count and condition.
fn offered(app: &mut App) -> Vec<(u32, i32, Option<f32>)> {
    offered_by(app, "VendorRef", TRUNK)
}

fn offered_by(app: &mut App, vendor: &str, trunk: u32) -> Vec<(u32, i32, Option<f32>)> {
    app.world_mut().resource_mut::<ActiveMenu>().0 = None;
    source(app, &format!("{vendor}.ShowBarterMenu 0"));
    app.update();
    let menu = app.world().resource::<ActiveMenu>().0.as_ref().expect("the request opens barter");
    let trade = menu.trade.as_ref().unwrap();
    assert_eq!(trade.stock, FormId(trunk));
    assert!(trade.withheld.is_empty(), "{:?}", trade.withheld);
    let mut rows: Vec<_> = menu.list(Side::Container).rows.iter().map(|r| (r.item.0, r.count, r.condition)).collect();
    rows.sort_by_key(|r| r.0);
    rows
}

/// The game in the shop, with the systems that open barter.
fn in_the_shop() -> App {
    let bytes = plugin();
    let plugins = [Plugin::parse(&bytes, "VendorAddedStock.esm".into()).unwrap()];
    let mut script = crate::script::ScriptState::over_plugins(&plugins);
    let rt = script.rt.as_mut().unwrap();
    let (forms, refs) = (rt.game.world.forms, rt.game.world.placed);
    let sim = SimState { forms, refs, world: std::mem::replace(&mut rt.game.world, fnv_sim::World::new(forms, refs, Default::default())) };
    let mut app = App::new();
    app.insert_resource(script).insert_resource(sim)
        .insert_resource(State::new(PlayState::Playing)).init_resource::<NextState<PlayState>>()
        .init_resource::<ActiveMenu>().init_resource::<FreshMenu>()
        .add_message::<OpenContainer>().add_message::<crate::pickpocket::OpenPickpocket>()
        .add_message::<OpenInventory>().add_message::<OpenBarter>()
        .add_systems(Update, (scripts_open_barter, open_menus).chain());
    with_game(&mut app, |g| {
        g.player_entered(Some(FormId(SHOP)));
    });
    app
}

/// A container in a cell that was never loaded takes what a script adds, keeps its base's own
/// stock beside it, and barter lists both (#10010). The quest item and the key are in the
/// container too, but no barter list shows them (barter-menu.md §4): that is what
/// `MenuModel::unlisted_stock` reports for the log.
#[test]
fn barter_lists_what_a_script_adds_to_a_container_in_an_unloaded_cell() {
    let mut app = in_the_shop();
    source(&mut app, "FarTrunkRef.AddItem TestTrinket 1\nFarTrunkRef.AddItem TestQuestTrinket 1\nFarTrunkRef.AddItem TestKey 1");
    with_game(&mut app, |g| {
        for item in [TRINKET, QUEST_TRINKET, KEY, VEST] {
            assert_eq!(g.world.item_count(FormId(FAR_TRUNK), FormId(item)), Ok(1), "{item:X}");
        }
    });
    assert_eq!(offered_by(&mut app, "FarVendorRef", FAR_TRUNK), vec![(VEST, 1, Some(1.0)), (TRINKET, 1, None)]);
    let model = app.world_mut().resource_mut::<ActiveMenu>().0.take().unwrap();
    let mut sim = app.world_mut().resource_mut::<SimState>();
    let mut unlisted = model.unlisted_stock(&mut sim.world);
    unlisted.sort();
    assert_eq!(unlisted, vec![(FormId(QUEST_TRINKET), "quest item"), (FormId(KEY), "key")]);
}

#[test]
fn barter_lists_script_added_stock_after_a_load_and_a_cell_reset() {
    let mut app = in_the_shop();
    let (forms, refs) = { let sim = app.world().resource::<SimState>(); (sim.forms, sim.refs) };
    assert_eq!(offered(&mut app), vec![(VEST, 1, Some(1.0))], "the base's own stock");

    source(&mut app, "TrunkRef.AddItemHealthPercent TestPowerArmor 1 0.75\nTrunkRef.AddItemHealthPercent TestRifle 2 1.0");
    let all = vec![(ARMOR, 1, Some(0.75)), (RIFLE, 2, Some(1.0)), (VEST, 1, Some(1.0))];
    assert_eq!(offered(&mut app), all);

    with_game(&mut app, |g| {
        let text = serde_json::to_string(&g.checked_snapshot().unwrap()).unwrap();
        let snapshot: fnv_game::game::GameSnapshot = serde_json::from_str(&text).unwrap();
        let world = fnv_sim::World::restore(forms, refs, &snapshot.sim).unwrap();
        *g = fnv_extender::restore(g.data, world, g.cfg, &snapshot).unwrap();
    });
    assert_eq!(offered(&mut app), all, "after a save and load");

    with_game(&mut app, |g| {
        g.player_entered(Some(FormId(ELSEWHERE)));
        g.world.advance_hours(776.3).unwrap();
        g.player_entered(Some(FormId(SHOP)));
        assert_eq!(g.take_cell_resets().len(), 1, "the cell was reset");
    });
    assert_eq!(offered(&mut app), all, "after more than iHoursToRespawnCell away");
}
