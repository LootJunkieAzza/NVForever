use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn is_extender(module: &str) -> bool {
    module == "nvse" || module.starts_with("nvse_") || module == "ext_probes"
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The lines of a file with their numbers, less its inline test modules, wherever they
/// stand (`game.rs` has some in the middle).
fn rule_lines(text: &str) -> Vec<(usize, &str)> {
    let mut skip = false;
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.starts_with("mod ") && line.ends_with('{') && line.contains("test") {
            skip = true;
        }
        if !skip {
            out.push((n + 1, line));
        }
        if line == "}" {
            skip = false;
        }
    }
    out
}

/// The extender modules `line` names from the crate root (`crate::nvse_hud::…`, or in a
/// `crate::{…}` group on one line).
fn named(line: &str) -> Vec<String> {
    let code = line.split("//").next().unwrap_or_default();
    let word = |s: &str| s.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>();
    let mut out = Vec::new();
    for (at, _) in code.match_indices("crate::") {
        let rest = &code[at + "crate::".len()..];
        match rest.strip_prefix('{') {
            Some(group) => out.extend(group.split(',').map(|part| word(part.trim()))),
            None => out.push(word(rest)),
        }
    }
    out.retain(|m| is_extender(m));
    out
}

/// The rules name no extender module by path but in `ext_calls.rs` (#9648): shared data
/// goes to `ext_state`, a reader to `live_reads`, a call to `EXTENDER`. Test code may.
#[test]
fn the_rules_name_no_extender_module() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut found = Vec::new();
    let mut read = 0;
    for path in files {
        let rel = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let top = rel.split('/').next().unwrap().trim_end_matches(".rs");
        // The extender's own files (`ext_save` keeps its saves), the seam, and tests.
        if is_extender(top) || top == "ext_save" || top == "ext_calls" || rel.contains("test") {
            continue;
        }
        read += 1;
        let text = std::fs::read_to_string(&path).unwrap();
        for (n, line) in rule_lines(&text) {
            found.extend(named(line).into_iter().map(|m| format!("{rel}:{n}: {m}")));
        }
    }
    assert!(read > 100, "read only {read} files");
    assert!(found.is_empty(), "the rules name extender modules; see ext_calls.rs:\n{}", found.join("\n"));
}

/// The names after `fn` on `line`, and after a `.` with a `(` behind (a method call).
fn functions(line: &str) -> (Vec<String>, Vec<String>) {
    let code = line.split("//").next().unwrap_or_default();
    let word = |s: &str| s.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>();
    let defined = code.match_indices("fn ").map(|(at, m)| word(&code[at + m.len()..])).filter(|w| !w.is_empty()).collect();
    let called = code
        .match_indices('.')
        .map(|(at, _)| (at + 1, word(&code[at + 1..])))
        .filter(|(at, w)| !w.is_empty() && code[at + w.len()..].starts_with('('))
        .map(|(_, w)| w)
        .collect();
    (defined, called)
}

/// The rules call no `Game` method that an extender module defines: one that only reads or
/// sets state goes to `ext_state`, one that runs scripts or raises events to `EXTENDER`.
/// By name, so a name that something outside those modules defines too is not judged.
#[test]
fn the_rules_call_no_extender_method() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let (mut extender, mut other, mut calls) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
    for path in files {
        let rel = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let top = rel.split('/').next().unwrap().trim_end_matches(".rs");
        if rel.contains("test") || top == "ext_save" || top == "ext_calls" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let mut in_game = false;
        for (n, line) in rule_lines(&text) {
            if line.starts_with("impl") {
                in_game = line.contains(" Game<");
            } else if line == "}" {
                in_game = false;
            }
            let (defined, called) = functions(line);
            if !is_extender(top) {
                other.extend(defined);
                calls.extend(called.into_iter().map(|m| (m, format!("{rel}:{n}"))));
            } else if in_game {
                extender.extend(defined);
            }
        }
    }
    assert!(extender.len() > 100, "found only {} methods", extender.len());
    calls.retain(|(m, _)| extender.contains(m) && !other.contains(m));
    let found: Vec<String> = calls.iter().map(|(m, at)| format!("{at}: {m}")).collect();
    assert!(found.is_empty(), "the rules call extender methods; see ext_calls.rs:\n{}", found.join("\n"));
}

#[test]
fn rules_after_a_test_module_are_read() {
    let text = "fn a() {\n}\nmod x_tests {\n    fn b() {}\n}\nfn c() {}";
    assert_eq!(rule_lines(text), [(1, "fn a() {"), (2, "}"), (6, "fn c() {}")]);
}

#[test]
fn a_method_call_is_seen() {
    let (defined, called) = functions("    pub fn perk_event(&mut self) { self.game.run_it(x.len()) } // .no()");
    assert_eq!(defined, ["perk_event"]);
    assert_eq!(called, ["run_it", "len"]);
}

#[test]
fn a_named_module_is_seen() {
    assert_eq!(named("let v = crate::nvse_hud::call(g);"), ["nvse_hud"]);
    assert_eq!(named("use crate::{game::menus, nvse_jip12::TextInput, Game};"), ["nvse_jip12"]);
    assert_eq!(named("use crate::ext_state::nvse_hud::HudState; // crate::nvse_hud"), Vec::<String>::new());
}
