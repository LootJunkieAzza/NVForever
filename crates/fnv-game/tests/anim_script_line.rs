//! Tests for KF text-key statement execution on a synthetic fixture.

use crate::common::{record, sub, tes4, top, z};
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::{Game, GameConfig, GameData};
use fnv_script::vm::XVal;
use fnv_script::FunctionTable;
use fnv_sim::{FormId, FormStore, RefTable, World};
use std::path::PathBuf;

const FIXTURE_REF: u32 = 0x801;

/// The fixture's game, handed to `f`: one MISC form, `FixtureRef`, to keep AuxVars on.
fn with_game(f: impl FnOnce(&mut Game<'_>)) {
    let bytes = [
        tes4(),
        top(b"MISC", &record(b"MISC", 0, FIXTURE_REF, &[sub(b"EDID", z("FixtureRef"))])),
    ]
    .concat();
    let plugins = [Plugin::parse(&bytes, "AnimScriptLine.esm".into()).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let schema = Schema::load_dir(root.join("fnv")).unwrap();
    let catalogue = root.join("script/functions.json");
    let forms = FormStore::build(&lo, &schema);
    let refs = RefTable::build(&lo, &schema);
    let raw = serde_json::from_slice(&std::fs::read(&catalogue).unwrap()).unwrap();
    let data = GameData::build(&lo, &schema, FunctionTable::load(&catalogue).unwrap(), &raw, &refs);
    let mut g = Game::new(&data, World::new(&forms, &refs, Default::default()), GameConfig::default());
    f(&mut g);
}

fn ask(g: &mut Game<'_>, expr: &str) -> XVal {
    g.run_query(&format!("Begin Function {{}}\nSetFunctionValue ({expr})\nEnd"), Default::default()).unwrap()
}

#[test]
fn anim_script_line_executes_auxvars_and_caches_compilation() {
    with_game(|g| {
        g.run_anim_script_line(
            FormId::PLAYER_REF,
            r#"FixtureRef.AuxVarSetStr "*_FixturePath" "Fixture\Prop.nif""#,
        )
        .expect("AuxVarSetStr ScriptLine compiles and runs");
        g.run_anim_script_line(FormId::PLAYER_REF, r#"FixtureRef.AuxVarSetFlt "*_FixturePhase" 1"#)
            .expect("AuxVarSetFlt ScriptLine compiles and runs");

        assert_eq!(ask(g, r#"FixtureRef.AuxVarGetStr "*_FixturePath""#), XVal::Str(r"Fixture\Prop.nif".into()));
        assert_eq!(ask(g, r#"FixtureRef.AuxVarGetFlt "*_FixturePhase""#), XVal::Num(1.0));

        // Repeating the same line hits the cache and updates the value cleanly.
        g.run_anim_script_line(FormId::PLAYER_REF, r#"FixtureRef.AuxVarSetFlt "*_FixturePhase" 3"#)
            .expect("detach ScriptLine runs");
        assert_eq!(ask(g, r#"FixtureRef.AuxVarGetFlt "*_FixturePhase""#), XVal::Num(3.0));
        g.run_anim_script_line(FormId::PLAYER_REF, r#"FixtureRef.AuxVarSetFlt "*_FixturePhase" 1"#)
            .expect("cached ScriptLine re-runs");
        assert_eq!(ask(g, r#"FixtureRef.AuxVarGetFlt "*_FixturePhase""#), XVal::Num(1.0));
    });
}

// kNVSE's text keys reference: in a `scriptLine:` key, `%r` is a line break and `%q` a
// double quote.

#[test]
fn a_line_break_code_splits_one_key_into_two_statements() {
    with_game(|g| {
        g.run_anim_script_line(
            FormId::PLAYER_REF,
            r#"FixtureRef.AuxVarSetStr "*_LidPart" "Parts\Lid.nif" %rFixtureRef.AuxVarSetFlt "*_LidStep" 2"#,
        )
        .expect("both statements compile and run");
        assert_eq!(ask(g, r#"FixtureRef.AuxVarGetStr "*_LidPart""#), XVal::Str(r"Parts\Lid.nif".into()));
        assert_eq!(ask(g, r#"FixtureRef.AuxVarGetFlt "*_LidStep""#), XVal::Num(2.0));
    });
}

#[test]
fn a_block_can_be_written_across_line_break_codes() {
    with_game(|g| {
        let line = r#"if FixtureRef.AuxVarGetFlt "*_Gauge" > 4%r  FixtureRef.AuxVarSetFlt "*_Branch" 1%relse%r  FixtureRef.AuxVarSetFlt "*_Branch" 2%rendif"#;
        g.run_anim_script_line(FormId::PLAYER_REF, line).expect("the block compiles and runs");
        assert_eq!(ask(g, r#"FixtureRef.AuxVarGetFlt "*_Branch""#), XVal::Num(2.0));
        g.run_anim_script_line(FormId::PLAYER_REF, r#"FixtureRef.AuxVarSetFlt "*_Gauge" 9"#).unwrap();
        // The same key again: the cached unit takes the other branch.
        g.run_anim_script_line(FormId::PLAYER_REF, line).expect("the cached block runs");
        assert_eq!(ask(g, r#"FixtureRef.AuxVarGetFlt "*_Branch""#), XVal::Num(1.0));
    });
}

#[test]
fn a_quote_code_writes_a_string_and_a_lone_percent_sign_stays() {
    with_game(|g| {
        g.run_anim_script_line(FormId::PLAYER_REF, r#"FixtureRef.AuxVarSetStr %q*_Label%q %qHalf full%q"#)
            .expect("the quoted string compiles");
        assert_eq!(ask(g, r#"FixtureRef.AuxVarGetStr "*_Label""#), XVal::Str("Half full".into()));
        g.run_anim_script_line(FormId::PLAYER_REF, r#"FixtureRef.AuxVarSetStr "*_Share" "50% off""#)
            .expect("a percent sign followed by a space is left alone");
        assert_eq!(ask(g, r#"FixtureRef.AuxVarGetStr "*_Share""#), XVal::Str("50% off".into()));
    });
}

#[test]
fn a_reference_kept_by_one_line_is_used_by_the_next() {
    // kNVSE's reference says local declarations cannot be used in `scriptLine:`; NVForever
    // compiles the key as a mod's runtime text, so a line that declares one runs [design].
    with_game(|g| {
        g.run_anim_script_line(FormId::PLAYER_REF, r#"FixtureRef.AuxVarSetRef "*_Held" FixtureRef"#).unwrap();
        g.run_anim_script_line(FormId::PLAYER_REF, r#"ref rHeld = FixtureRef.AuxVarGetRef "*_Held"%rrHeld.AuxVarSetFlt "*_Pushed" 30"#)
            .expect("the declaration and the call on it run");
        assert_eq!(ask(g, r#"FixtureRef.AuxVarGetFlt "*_Pushed""#), XVal::Num(30.0));
    });
}
