//! Authored source-to-model controls; no game data or rendered frames.
use super::ActorListSync;
use fnv_actor::{records::ActorForms, resolve::Resolver};
use fnv_esm::{raw::{write_subrecords, Subrecord}, LoadOrder, Plugin, Schema};
use fnv_game::{game::GameConfig, Game, GameData};
use fnv_sim::{zones::LevelAt, FormId, FormStore, RefTable, World};

fn sub(sig: &[u8; 4], data: Vec<u8>) -> Subrecord {
    Subrecord { sig: *sig, data, extended: false }
}

fn record(sig: &[u8; 4], id: u32, subs: &[Subrecord]) -> Vec<u8> {
    let body = write_subrecords(subs);
    [&sig[..], &(body.len() as u32).to_le_bytes(), &[0; 4], &id.to_le_bytes(), &[0; 4], &15u16.to_le_bytes(), &[0; 2], &body].concat()
}

fn top(sig: &[u8; 4], body: Vec<u8>) -> Vec<u8> {
    [&b"GRUP"[..], &((24 + body.len()) as u32).to_le_bytes(), sig, &0i32.to_le_bytes(), &[0; 8], &body].concat()
}

fn fixture() -> Vec<u8> {
    let named = |name: &str| sub(b"EDID", [name.as_bytes(), &[0]].concat());
    let actor = |sig, id, name| record(sig, id, &[named(name)]);
    let list = |sig, id, name, item: u32| record(sig, id, &[
        named(name), sub(b"LVLD", vec![0]), sub(b"LVLF", vec![0]),
        sub(b"LVLO", [1u16.to_le_bytes().to_vec(), vec![0; 2], item.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), vec![0; 2]].concat()),
    ]);
    [record(b"TES4", 0, &[sub(b"HEDR", [1.34f32.to_le_bytes(), 0i32.to_le_bytes(), 0x800u32.to_le_bytes()].concat())]),
        top(b"NPC_", [actor(b"NPC_", 0x801, "InitialNPC"), actor(b"NPC_", 0x802, "AddedNPC")].concat()),
        top(b"CREA", [actor(b"CREA", 0x811, "InitialCreature"), actor(b"CREA", 0x812, "AddedCreature")].concat()),
        top(b"LVLN", [list(b"LVLN", 0x821, "NPCTiers", 0x801), list(b"LVLN", 0x822, "NestedNPC", 0x802)].concat()),
        top(b"LVLC", [list(b"LVLC", 0x831, "CreatureTiers", 0x811), list(b"LVLC", 0x832, "NestedCreature", 0x812)].concat()),
    ].concat()
}

fn source(g: &mut Game<'_>, text: &str) {
    g.run_query(&format!("Begin Function {{}}\n{text}\nEnd\n"), Default::default()).unwrap();
}

fn assert_pick(g: &Game<'_>, actors: &ActorForms, list: u32, level: u16, expected: Option<u32>) {
    let at = LevelAt::plain(level);
    let reference = FormId(0xA01);
    let rendered = Resolver { actors, forms: g.world.forms }.first_pick_at(FormId(list), reference, at);
    let game = g.runtime_template_source(FormId(list), reference, at, |_| false).map(|(id, _)| id);
    assert_eq!(game, expected.map(FormId));
    assert_eq!(rendered, game);
}

#[test]
fn source_actor_lists_reach_the_actual_model_resolver_across_session_and_save_transitions() {
    let bytes = fixture();
    let plugins = [Plugin::parse(&bytes, "ActorModels.esm".into()).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let schema = Schema::load_dir(root.join("fnv")).unwrap();
    let path = root.join("script/functions.json");
    let catalogue = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let forms = FormStore::build(&lo, &schema);
    let refs = RefTable::build(&lo, &schema);
    let data = GameData::build(&lo, &schema, fnv_script::FunctionTable::load(&path).unwrap(), &catalogue, &refs);
    let new_game = || Game::new(&data, World::new(&forms, &refs, Default::default()), GameConfig { strict: true, ..Default::default() });
    let mut g = new_game();
    let mut actors = ActorForms::build(&lo, &schema);
    let mut sync = ActorListSync::default();
    for (list, initial) in [(0x821, 0x801), (0x831, 0x811)] {
        assert_pick(&g, &actors, list, 5, Some(initial));
    }

    source(&mut g, "AddNPCToLeveledList NPCTiers NestedNPC 5\nAddCreatureToLeveledList CreatureTiers NestedCreature 5\n");
    sync.accept(&g, &mut actors);
    for (list, initial, added) in [(0x821, 0x801, 0x802), (0x831, 0x811, 0x812)] {
        assert_pick(&g, &actors, list, 4, Some(initial));
        assert_pick(&g, &actors, list, 5, Some(added));
    }
    source(&mut g, "SetChanceNone NPCTiers 100\nSetChanceNone CreatureTiers 100\n");
    sync.accept(&g, &mut actors);
    for list in [0x821, 0x831] { assert_pick(&g, &actors, list, 5, None); }

    let saved = g.checked_snapshot().unwrap();
    let world = World::restore(&forms, &refs, &saved.sim).unwrap();
    let restored = Game::restore(&data, world, g.cfg, &saved).unwrap();
    sync.accept(&restored, &mut actors);
    for (list, added) in [(0x821, 0x802), (0x831, 0x812)] { assert_pick(&restored, &actors, list, 5, Some(added)); }
    // Reuse the same renderer and sync state when loading a game without additions.
    let plain = new_game();
    sync.accept(&plain, &mut actors);
    for (list, initial) in [(0x821, 0x801), (0x831, 0x811)] { assert_pick(&plain, &actors, list, 5, Some(initial)); }
}

fn group(label: [u8; 4], gtype: i32, body: &[u8]) -> Vec<u8> {
    [&b"GRUP"[..], &((24 + body.len()) as u32).to_le_bytes(), &label, &gtype.to_le_bytes(), &[0; 8], body].concat()
}

fn pinned_fixture() -> Vec<u8> {
    let z = |s: &str| [s.as_bytes(), &[0]].concat();
    let acbs = |flags: u32| {
        let mut b = vec![0u8; 24];
        b[0..4].copy_from_slice(&flags.to_le_bytes());
        b[8..10].copy_from_slice(&1u16.to_le_bytes());
        b
    };
    let lvlo = |item: u32| {
        [1u16.to_le_bytes().to_vec(), vec![0; 2], item.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), vec![0; 2]].concat()
    };
    let list = |sig: &[u8; 4], id: u32, edid: &str, item: u32| {
        record(sig, id, &[sub(b"EDID", z(edid)), sub(b"LVLD", vec![0]), sub(b"LVLF", vec![0]), sub(b"LVLO", lvlo(item))])
    };
    let placed = |sig: &[u8; 4], id: u32, base: u32| {
        record(sig, id, &[sub(b"NAME", base.to_le_bytes().to_vec()), sub(b"DATA", vec![0; 24])])
    };
    let cell = |id: u32, edid: &str, refs: Vec<u8>| {
        [
            record(b"CELL", id, &[sub(b"EDID", z(edid)), sub(b"DATA", vec![1])]),
            group(id.to_le_bytes(), 6, &group(id.to_le_bytes(), 9, &refs)),
        ]
        .concat()
    };
    let race = record(b"RACE", 0x800, &[sub(b"EDID", z("SynthRace"))]);
    let alpha_npc = record(
        b"NPC_",
        0x801,
        &[
            sub(b"EDID", z("AlphaCitizen")),
            sub(b"FULL", z("Alpha Citizen")),
            sub(b"ACBS", acbs(0)),
            sub(b"RNAM", 0x800u32.to_le_bytes().to_vec()),
        ],
    );
    let beta_npc = record(
        b"NPC_",
        0x802,
        &[
            sub(b"EDID", z("BetaCitizen")),
            sub(b"FULL", z("Beta Citizen")),
            sub(b"ACBS", acbs(1)), // Female
            sub(b"RNAM", 0x800u32.to_le_bytes().to_vec()),
        ],
    );
    let alpha_crea = record(
        b"CREA",
        0x811,
        &[
            sub(b"EDID", z("AlphaCritter")),
            sub(b"FULL", z("Alpha Critter")),
            sub(b"ACBS", acbs(1 << 27)), // Not Pushable
            sub(b"MODL", z("creatures/alpha/skeleton.nif")),
        ],
    );
    let beta_crea = record(
        b"CREA",
        0x812,
        &[
            sub(b"EDID", z("BetaCritter")),
            sub(b"FULL", z("Beta Critter")),
            sub(b"ACBS", acbs(0)),
            sub(b"MODL", z("creatures/beta/skeleton.nif")),
        ],
    );
    let cell_alpha = cell(0xA00, "CellAlpha", [placed(b"ACRE", 0xA11, 0x831), placed(b"ACHR", 0xA21, 0x821)].concat());
    let cell_beta = cell(0xA01, "CellBeta", [placed(b"ACRE", 0xA12, 0x831), placed(b"ACHR", 0xA22, 0x821)].concat());
    [
        record(b"TES4", 0, &[sub(b"HEDR", [1.34f32.to_le_bytes(), 0i32.to_le_bytes(), 0x800u32.to_le_bytes()].concat())]),
        top(b"RACE", race),
        top(b"NPC_", [alpha_npc, beta_npc].concat()),
        top(b"CREA", [alpha_crea, beta_crea].concat()),
        top(b"LVLN", list(b"LVLN", 0x821, "CitizenPool", 0x801)),
        top(b"LVLC", list(b"LVLC", 0x831, "CritterPool", 0x811)),
        top(b"CELL", group(0i32.to_le_bytes(), 2, &group(0i32.to_le_bytes(), 3, &[cell_alpha, cell_beta].concat()))),
    ]
    .concat()
}

#[test]
fn editing_list_after_actor_is_drawn_keeps_body_name_and_stats_consistent() {
    use super::{ingest_drawn_picks_for, ActorPicksSync};
    use crate::actors::ActorWorld;
    use std::collections::BTreeSet;

    const ALPHA_CITIZEN: FormId = FormId(0x801);
    const BETA_CITIZEN: FormId = FormId(0x802);
    const ALPHA_CRITTER: FormId = FormId(0x811);
    const BETA_CRITTER: FormId = FormId(0x812);
    const CITIZEN_POOL: u32 = 0x821;
    const CRITTER_POOL: u32 = 0x831;
    const CELL_ALPHA: FormId = FormId(0xA00);
    const LOADED_CRITTER: u32 = 0xA11;
    const COLD_CRITTER: u32 = 0xA12;
    const LOADED_CITIZEN: u32 = 0xA21;
    const COLD_CITIZEN: u32 = 0xA22;

    let bytes = pinned_fixture();
    let plugins = [Plugin::parse(&bytes, "PinnedModels.esm".into()).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let schema = Schema::load_dir(root.join("fnv")).unwrap();
    let path = root.join("script/functions.json");
    let catalogue = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let forms = FormStore::build(&lo, &schema);
    let refs = RefTable::build(&lo, &schema);
    let data = GameData::build(&lo, &schema, fnv_script::FunctionTable::load(&path).unwrap(), &catalogue, &refs);
    let new_game = || Game::new(&data, World::new(&forms, &refs, Default::default()), GameConfig { strict: true, ..Default::default() });
    let replace_both = "LeveledListReplaceForm CritterPool AlphaCritter BetaCritter\nLeveledListReplaceForm CitizenPool AlphaCitizen BetaCitizen\n";

    // Ordering A: Game loads the cell first, then scripts edit the lists, then renderer resolves.
    {
        let mut g = new_game();
        let mut aw = ActorWorld::build(&lo, &schema);
        let mut list_sync = ActorListSync::default();
        let mut picks_sync = ActorPicksSync::default();

        g.set_loaded(BTreeSet::from([CELL_ALPHA]));
        list_sync.accept(&g, &mut aw.actors);
        picks_sync.accept(0, &g, &aw);

        source(&mut g, replace_both);
        list_sync.accept(&g, &mut aw.actors);
        picks_sync.accept(0, &g, &aw);

        let drawn_crea = aw.resolve_creature(CRITTER_POOL, LOADED_CRITTER).unwrap();
        assert_eq!(drawn_crea.creature, ALPHA_CRITTER);
        assert_eq!(drawn_crea.skeleton, r"meshes\creatures\alpha\skeleton.nif");
        assert_eq!(g.display_base(FormId(CRITTER_POOL), FormId(LOADED_CRITTER)), ALPHA_CRITTER);
        assert_eq!(g.template_source_id(FormId(CRITTER_POOL), FormId(LOADED_CRITTER), |d| d.template_stats), Some(ALPHA_CRITTER));
        assert!(g.runtime_minor_flags(FormId(CRITTER_POOL), FormId(LOADED_CRITTER), LevelAt::plain(1)).not_pushable);

        let drawn_npc = aw.resolve(CITIZEN_POOL, LOADED_CITIZEN).unwrap();
        assert_eq!(drawn_npc.npc, ALPHA_CITIZEN);
        assert!(!drawn_npc.female);
        assert_eq!(g.display_base(FormId(CITIZEN_POOL), FormId(LOADED_CITIZEN)), ALPHA_CITIZEN);
        assert_eq!(g.template_source_id(FormId(CITIZEN_POOL), FormId(LOADED_CITIZEN), |d| d.template_stats), Some(ALPHA_CITIZEN));

        // Unloaded cold actors resolve to the newly edited Beta entries in both renderer and Game.
        let cold_crea = aw.resolve_creature(CRITTER_POOL, COLD_CRITTER).unwrap();
        assert_eq!(cold_crea.creature, BETA_CRITTER);
        assert_eq!(cold_crea.skeleton, r"meshes\creatures\beta\skeleton.nif");
        assert_eq!(g.display_base(FormId(CRITTER_POOL), FormId(COLD_CRITTER)), BETA_CRITTER);

        let cold_npc = aw.resolve(CITIZEN_POOL, COLD_CITIZEN).unwrap();
        assert_eq!(cold_npc.npc, BETA_CITIZEN);
        assert!(cold_npc.female);
        assert_eq!(g.display_base(FormId(CITIZEN_POOL), FormId(COLD_CITIZEN)), BETA_CITIZEN);
    }

    // Ordering B: Renderer draws actors first (StartPlacing / streaming before Game loads cell),
    // ingest_drawn_picks merges them before scripts run, then scripts edit the lists.
    {
        let mut g = new_game();
        let mut aw = ActorWorld::build(&lo, &schema);
        let mut list_sync = ActorListSync::default();
        let mut picks_sync = ActorPicksSync::default();

        // Read-ahead / walkability resolves must not record drawn picks.
        assert_eq!(aw.resolve_creature(CRITTER_POOL, COLD_CRITTER).unwrap().creature, ALPHA_CRITTER);
        assert!(aw.drawn_picks.lock().unwrap().is_empty());

        // Actual body spawns record drawn picks.
        let initial_crea = aw.resolve_creature_drawn(CRITTER_POOL, LOADED_CRITTER).unwrap();
        let initial_npc = aw.resolve_drawn(CITIZEN_POOL, LOADED_CITIZEN).unwrap();
        assert_eq!(initial_crea.creature, ALPHA_CRITTER);
        assert_eq!(initial_npc.npc, ALPHA_CITIZEN);
        assert_eq!(aw.drawn_picks.lock().unwrap().len(), 2);

        // Before PlaySet::Scripts, ingest_drawn_picks pins those drawn picks into Game.
        ingest_drawn_picks_for(0, &mut g, &aw);
        assert!(aw.drawn_picks.lock().unwrap().is_empty());

        // Scripts now edit both lists.
        source(&mut g, replace_both);
        list_sync.accept(&g, &mut aw.actors);
        picks_sync.accept(0, &g, &aw);

        // Drawn actors remain consistent across body, name, stats, and minor flags.
        let after_crea = aw.resolve_creature(CRITTER_POOL, LOADED_CRITTER).unwrap();
        assert_eq!(after_crea.creature, ALPHA_CRITTER);
        assert_eq!(after_crea.skeleton, r"meshes\creatures\alpha\skeleton.nif");
        assert_eq!(g.display_base(FormId(CRITTER_POOL), FormId(LOADED_CRITTER)), ALPHA_CRITTER);
        assert_eq!(g.template_source_id(FormId(CRITTER_POOL), FormId(LOADED_CRITTER), |d| d.template_stats), Some(ALPHA_CRITTER));
        assert!(g.runtime_minor_flags(FormId(CRITTER_POOL), FormId(LOADED_CRITTER), LevelAt::plain(1)).not_pushable);

        let after_npc = aw.resolve(CITIZEN_POOL, LOADED_CITIZEN).unwrap();
        assert_eq!(after_npc.npc, ALPHA_CITIZEN);
        assert!(!after_npc.female);
        assert_eq!(g.display_base(FormId(CITIZEN_POOL), FormId(LOADED_CITIZEN)), ALPHA_CITIZEN);
        assert_eq!(g.template_source_id(FormId(CITIZEN_POOL), FormId(LOADED_CITIZEN), |d| d.template_stats), Some(ALPHA_CITIZEN));

        // Cold actor that was only inspected by read-ahead (not drawn) picks the new Beta entry.
        assert_eq!(aw.resolve_creature(CRITTER_POOL, COLD_CRITTER).unwrap().creature, BETA_CRITTER);
        assert_eq!(g.display_base(FormId(CRITTER_POOL), FormId(COLD_CRITTER)), BETA_CRITTER);

        // Advancing session_epoch (save restore) discards stale pre-load drawn picks and resyncs.
        let mut restored = new_game();
        let _ = aw.resolve_creature_drawn(CRITTER_POOL, COLD_CRITTER).unwrap();
        assert!(!aw.drawn_picks.lock().unwrap().is_empty());
        ingest_drawn_picks_for(1, &mut restored, &aw);
        assert!(restored.pinned_actor_picks().is_empty(), "pre-load drawn picks discarded on epoch change");
        picks_sync.accept(1, &restored, &aw);
        assert!(aw.pinned_picks.lock().unwrap().is_empty(), "renderer pins resynced on epoch change");
    }
}
