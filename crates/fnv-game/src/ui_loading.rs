//! Files and startup loading for the tile tree [design: ui-tile-tree.md §3, §9].

use crate::{game::menus, Game};
use fnv_sim::{settings::Setting, World};
use fnv_ui::{
    tree::prefab_path,
    uio::Target,
    value::{menu_class_name, menu_class_number},
    xml,
    GameStrings, MenuIndex, Source, Ui, Value,
};
use fnv_vfs::Vfs;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, RwLock};

/// Where a headless run (`runner::run`, as `fnvtool ext queries`) reads the menus: the
/// files and the menu paths, made from the run's world. Without it the tree stays empty
/// and GetUIFloat reads -999 as for a menu not loaded [design].
pub type HeadlessMenus = Arc<dyn Fn(&World<'_>) -> Option<(Box<dyn Source + Send + Sync>, Vec<String>)> + Send + Sync>;

static HEADLESS: Mutex<Option<HeadlessMenus>> = Mutex::new(None);

/// Set where headless runs read the menus from (the tool's archives).
pub fn set_headless_menus(f: HeadlessMenus) {
    *HEADLESS.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// Load the always-loaded menus into a headless run's tree, as the engine does at its
/// start ([`load`]), when [`set_headless_menus`] gave the files.
pub(crate) fn load_headless(game: &mut Game<'_>) -> Option<LoadReport> {
    let f = HEADLESS.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    let (files, paths) = f(&game.world)?;
    let report = load(game, files, paths);
    headless_hud(game);
    Some(report)
}

/// The HUD as the engine writes it in GameMode with nothing to show beyond the HUD itself
/// (no sneaking, radiation, prompt or target), once: a headless run has no frames of the
/// engine's HUD [design]. The need words from their settings; every other text as the
/// menu file left it.
fn headless_hud(game: &mut Game<'_>) {
    use crate::ui_hud::{Shown, Texts, NEED_WORDS};
    let needs = NEED_WORDS.map(|(setting, word)| match game.world.setting_value(setting) {
        Some(Setting::Str(v)) if !v.is_empty() => v.clone(),
        _ => word.to_string(),
    });
    let ui = &mut game.ui_tree;
    let text = |p: &str| ui.get_string(&format!("HUDMainMenu/{p}/string")).unwrap_or_default();
    let texts = Texts {
        radiation_word: text("RadiationMeter/radiation_text"),
        radiation_value: text("RadiationMeter/radiation_text_value"),
        xp_label: text("XPMeter/XPLabel"),
        xp_level_up: text("XPMeter/XPLevelUp"),
        needs,
        sneak: None,
        prompt_key: None,
        prompt_verb: None,
        frame: Default::default(),
    };
    let shown = Shown { root: true, corners: true, reticle: true, ..Default::default() };
    crate::ui_hud::write(ui, shown, &texts);
}

/// Menus kept for the run [documented: InjectUIXML notes, ui-tile-tree.md §3.3].
pub const ALWAYS_LOADED: &[&str] = &["HUDMainMenu", "InventoryMenu", "MapMenu", "RepairMenu", "StatsMenu", "ItemModMenu"];

/// Logging remembered until the tree is rebuilt after a load [design].
#[derive(Default)]
pub struct MenuLifetime {
    /// `(menu_code, jip_text_input)` pairs that failed to load so a missing vanilla
    /// `TextEditMenu` does not suppress a present `NVSE\Plugins\textinput\texteditmenu.xml`
    /// (or vice versa) [design].
    unavailable: BTreeSet<(u16, bool)>,
    warnings: BTreeSet<String>,
}

#[derive(Default, Debug)]
pub struct LifetimeReport {
    pub changes: Vec<String>,
    pub warnings: Vec<String>,
}

fn class_code(ui: &Ui, root: fnv_ui::TileId) -> Option<u16> {
    match ui.tile(root).get("class")? {
        Value::Sym(name) => menu_class_number(name),
        _ => None,
    }
}

fn warning_key(warning: &str) -> String {
    let (file, message) = warning.split_once(": ").unwrap_or(("tree", warning));
    format!("{}: {message}", file.replace('/', "\\").to_ascii_lowercase())
}

/// The engine calls before scripts, including while its own pause/main menu holds them
/// [design: ui-tile-tree.md §4.1; owner-review.md item 34]. No side menus or groups.
pub fn sync(game: &mut Game<'_>, paused: bool, main_menu: bool) -> LifetimeReport {
    let mut report = LifetimeReport::default();
    let Some(files) = game.ui_files.as_deref() else { return report };
    // The engine's prompt over the open menu (`Game::ui_prompt`, T15a) builds as well.
    let mut open: BTreeSet<_> = game.menu.into_iter().chain(game.menu_under).chain(game.ui_prompt).collect();
    if game.dialogue.is_some() {
        open.insert(menus::DIALOGUE);
    }
    if paused || main_menu {
        open.insert(menus::START);
    }
    open.retain(|code| !matches!(*code, menus::PIPBOY | menus::LOADING | menus::VATS));
    // The engine's classic VATS target screen, drawn from the game's file (`Game::ui_vats`).
    if game.ui_vats {
        open.insert(menus::VATS);
    }
    let roots: Vec<_> = game.ui_tree.menus().collect();
    for root in roots {
        let tile = game.ui_tree.tile(root);
        if ALWAYS_LOADED.iter().any(|name| tile.name.eq_ignore_ascii_case(name)) {
            continue;
        }
        if let Some(code) = class_code(&game.ui_tree, root) {
            if !open.contains(&code) {
                let _span = tracing::info_span!("tiles::write::menu_drop").entered();
                game.ui_tree.unload_tile(root);
                report.changes.push(format!("dropped {}", menu_class_name(code).unwrap()));
            }
        }
    }
    let warning_start = game.ui_tree.warnings.len();
    let uio_before: Vec<_> = game.ui_tree.uio.decisions.iter().map(|d| d.applied).collect();
    for code in open {
        let text_input_mode = code == menus::NAME && game.text_input().is_some();
        let desired_path = if code == menus::NAME {
            crate::ui_text_input::menu_path(game, files).map(str::to_owned)
        } else {
            game.ui_menus.code_path(code).map(str::to_owned)
        };
        let existing_root = game.ui_tree.menus().find(|&root| class_code(&game.ui_tree, root) == Some(code));
        if let Some(existing_root) = existing_root {
            // If `TextEditMenu` switched between vanilla `menus\dialog\texteditmenu.xml`
            // and JIP `nvse\plugins\textinput\texteditmenu.xml` without an intervening
            // closed frame, drop the stale root and rebuild from the active layout [design].
            let stale_text_edit = code == menus::NAME
                && desired_path.as_deref().is_some_and(|want| match &game.ui_tree.tile(existing_root).origin {
                    fnv_ui::Origin::File { path, .. } => {
                        !path.replace('/', "\\").eq_ignore_ascii_case(&want.replace('/', "\\"))
                    }
                    _ => false,
                });
            if !stale_text_edit {
                continue;
            }
            let _span = tracing::info_span!("tiles::write::menu_drop").entered();
            game.ui_tree.unload_tile(existing_root);
            report.changes.push(format!("dropped {}", menu_class_name(code).unwrap()));
        }
        if game.ui_lifetime.unavailable.contains(&(code, text_input_mode)) {
            continue;
        }
        let name = menu_class_name(code).map_or_else(|| format!("menu {code}"), str::to_owned);
        // An attempt: entered too for a menu with no file and a load that fails.
        let span = tracing::info_span!("tiles::write::menu_build").entered();
        let result = match desired_path {
            Some(path) => game.ui_tree.load_menu(files, &path).map(|root| (path, root)),
            None => Err(format!("{name}: no file with matching menu class")),
        };
        drop(span);
        match result {
            Ok((path, root)) => {
                if let Some(input) = game.text_input().filter(|_| code == menus::NAME).cloned() {
                    crate::ui_text_input::sync_to_tree(&mut game.ui_tree, root, &input);
                }
                if game.ysi_xml_enabled() && crate::ui_ysi::is_present(files) {
                    crate::ui_ysi::publish_for_menu(&mut game.ui_tree, files, root, Some(code));
                }
                if crate::ui_search_bar::menu_search_enabled(game) {
                    crate::ui_search_bar::publish_for_menu(&mut game.ui_tree, files, root, Some(code));
                }
                let mut count = 0;
                let mut stack = vec![root];
                while let Some(id) = stack.pop() {
                    count += 1;
                    stack.extend(game.ui_tree.tile(id).children.iter().copied());
                }
                report.changes.push(format!("built {name} ({path}, {count} tiles)"));
            }
            Err(message) => {
                game.ui_lifetime.unavailable.insert((code, text_input_mode));
                report.warnings.push(message);
            }
        }
    }
    // New menus' expressions must be readable by this frame's scripts [design: §4.1].
    if !report.changes.is_empty() {
        let _span = tracing::info_span!("tiles::write::menu_update").entered();
        game.ui_tree.update();
    }
    for warning in &game.ui_tree.warnings[warning_start..] {
        if game.ui_lifetime.warnings.insert(warning_key(warning)) {
            report.warnings.push(warning.clone());
        }
    }
    for (i, d) in game.ui_tree.uio.decisions.iter().enumerate() {
        if d.applied > uio_before[i] {
            report.changes.push(format!("UIO {}:{}: {} applied ({} applications)", d.entry.list, d.entry.line, d.entry.include, d.applied));
        }
    }
    report
}

pub struct UiFiles {
    vfs: Arc<Vfs>,
    strings: GameStrings,
    parsed: Arc<RwLock<BTreeMap<String, PreparedDoc>>>,
}

#[derive(Clone)]
struct PreparedDoc {
    doc: Arc<xml::Doc>,
    /// Indexed loose files can still change or disappear between loads [design].
    loose_bytes: Option<Arc<[u8]>>,
}

impl UiFiles {
    /// The game strings are the load order's string settings as they are now (one value
    /// per name: the last plugin's record, or a run-time change), over the built-in table
    /// (`fnv_ui::strings`; menu-xml.md §2.4, task T10).
    pub fn new(vfs: Arc<Vfs>, world: &World<'_>) -> Self {
        // Own the strings: scripts keep this source after the world's borrow ends [design].
        let strings = GameStrings::from_settings(world.forms.settings.keys().filter_map(|name| match world.setting_value(name) {
            Some(Setting::Str(value)) => Some((name.as_str(), value.clone())),
            _ => None,
        }));
        Self { vfs, strings, parsed: Default::default() }
    }

    /// The table `&-sName;` reads from.
    pub fn game_strings(&self) -> &GameStrings {
        &self.strings
    }

    pub fn menu_paths(&self) -> Vec<String> {
        self.vfs.paths(|p| p.starts_with("menus\\") && p.ends_with(".xml") && !p.starts_with("menus\\prefabs\\"))
    }
}

impl Source for UiFiles {
    fn list(&self, dir: &str) -> Vec<String> {
        let prefix = format!("{}\\", fnv_vfs::normalize(dir).trim_end_matches('\\'));
        self.vfs.paths(|p| p.starts_with(&prefix))
    }
    fn is_loose(&self, path: &str) -> bool {
        self.vfs.source_of(path) == Some("loose")
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.vfs.read(path)?.ok()
    }

    fn parsed_doc(&self, path: &str) -> Option<Arc<xml::Doc>> {
        let prepared = self.parsed.read().unwrap_or_else(|p| p.into_inner()).get(&fnv_vfs::normalize(path))?.clone();
        if let Some(bytes) = prepared.loose_bytes {
            let current = self.read(path)?;
            if current.as_slice() != bytes.as_ref() {
                return None;
            }
        }
        Some(prepared.doc)
    }

    fn warm_menu_documents(&self, paths: Vec<String>) {
        let vfs = Arc::clone(&self.vfs);
        let parsed = Arc::clone(&self.parsed);
        // [design] The normal loader handles misses while the worker runs or if it cannot start.
        let _ = std::thread::Builder::new().name("pipboy-xml".into()).spawn(move || {
            let mut pending = VecDeque::from(paths);
            let mut visited = BTreeSet::new();
            let mut ready = BTreeMap::new();
            while let Some(path) = pending.pop_front() {
                let path = fnv_vfs::normalize(&path);
                if !visited.insert(path.clone()) {
                    continue;
                }
                let Some(Ok(bytes)) = vfs.read(&path) else { continue };
                let doc = Arc::new(xml::parse(&xml::decode(&bytes)));
                collect_includes(&doc.nodes, &mut pending);
                let loose_bytes = (vfs.source_of(&path) == Some("loose")).then(|| bytes.into());
                ready.insert(path, PreparedDoc { doc, loose_bytes });
            }
            parsed.write().unwrap_or_else(|p| p.into_inner()).extend(ready);
        });
    }

    fn read_archived(&self, path: &str) -> Option<Vec<u8>> {
        self.vfs.read_archived(path)?.ok()
    }

    fn game_string(&self, name: &str) -> Option<String> {
        self.strings.get(name)
    }

    fn game_string_is_built_in(&self, name: &str) -> bool {
        matches!(self.strings.lookup(name), Some((_, fnv_ui::strings::Origin::BuiltIn)))
    }
}

fn collect_includes(nodes: &[xml::Node], pending: &mut VecDeque<String>) {
    for node in nodes {
        let xml::Node::Element(element) = node else { continue };
        if element.is("include") {
            pending.push_back(prefab_path(element.attr("src").unwrap_or("")));
        }
        collect_includes(&element.children, pending);
    }
}

const PIPBOY_MENUS: [(&str, &str); 3] = [
    ("StatsMenu", "menus\\main\\stats_menu.xml"),
    ("InventoryMenu", "menus\\main\\inventory_menu.xml"),
    ("MapMenu", "menus\\main\\map_menu.xml"),
];

fn warm_pipboy_documents(ui: &Ui, files: &dyn Source) {
    let mut paths: Vec<_> = PIPBOY_MENUS.iter().map(|(_, path)| (*path).into()).collect();
    paths.extend(ui.uio.decisions.iter().filter(|d| d.enabled).filter_map(|d| {
        match &d.entry.target {
            Target::Prefab(_) => Some(prefab_path(&d.entry.include)),
            Target::Menu(name) if PIPBOY_MENUS.iter().any(|(menu, _)| name.eq_ignore_ascii_case(menu)) => {
                Some(prefab_path(&d.entry.include))
            }
            Target::Menu(_) => None,
        }
    }));
    files.warm_menu_documents(paths);
}

/// The text of the game setting `name` for the engine's own menus that stand in for menu
/// files (the tutorial menu, the lockpick menu): what `&-name;` reads in the tree, the load
/// order's string setting over NVForever's labels (`fnv_ui::strings::BUILT_IN`), or the
/// label alone before the menu files are read; empty for a name in neither
/// (menu-xml.md §2.4, task T10).
pub fn game_string(game: &Game<'_>, name: &str) -> String {
    game.ui_files.as_deref().and_then(|f| f.game_string(name)).or_else(|| fnv_ui::strings::built_in(name).map(str::to_owned)).unwrap_or_default()
}

#[derive(Default)]
pub struct LoadReport {
    pub menus: usize,
    pub tiles: usize,
    /// One entry per file; repeated reads of an include report its mends once [design].
    pub warnings: BTreeMap<String, Vec<String>>,
    /// The game strings (`&-sName;`) the loaded menus read, and how many of them had no
    /// text (menu-xml.md §2.4: no plugin record and no built-in text yet).
    pub game_strings: usize,
    pub game_strings_unresolved: usize,
}

impl LoadReport {
    pub fn warning_count(&self) -> usize {
        self.warnings.values().map(Vec::len).sum()
    }
}

pub fn load(game: &mut Game<'_>, files: Box<dyn Source + Send + Sync>, paths: impl IntoIterator<Item = String>) -> LoadReport {
    let mut ui = Ui::new();
    ui.configure_uio(files.as_ref(), |name| game.data.load_order.iter().any(|p| p.eq_ignore_ascii_case(name)));
    warm_pipboy_documents(&ui, files.as_ref());
    if !ui.load_globals(files.as_ref()) {
        ui.warnings.push("menus\\globals.xml: not found".into());
    }
    let index = MenuIndex::build(files.as_ref(), paths);
    ui.warnings.extend(index.warnings.iter().cloned());
    let mut report = LoadReport::default();
    let menu_search = crate::ui_search_bar::menu_search_enabled(game);
    let ysi_present = game.ysi_xml_enabled() && crate::ui_ysi::is_present(files.as_ref());
    for name in ALWAYS_LOADED {
        let Some(path) = index.path(name) else {
            ui.warnings.push(format!("{name}: menu not found"));
            continue;
        };
        match ui.load_menu(files.as_ref(), path) {
            Ok(root) => {
                if *name == "HUDMainMenu" {
                    crate::ui_hud::build(&mut ui);
                }
                if ysi_present {
                    let code = class_code(&ui, root);
                    crate::ui_ysi::publish_for_menu(&mut ui, files.as_ref(), root, code);
                }
                if menu_search {
                    let code = class_code(&ui, root);
                    crate::ui_search_bar::publish_for_menu(&mut ui, files.as_ref(), root, code);
                }
                report.menus += 1;
                let mut stack = vec![root];
                while let Some(id) = stack.pop() {
                    report.tiles += 1;
                    stack.extend(ui.tile(id).children.iter().copied());
                }
            }
            Err(e) => ui.warnings.push(e),
        }
    }
    ui.update();
    report.game_strings = ui.game_strings_read.len();
    report.game_strings_unresolved = ui.game_strings_read.values().filter(|&&found| !found).count();
    ui.warnings.extend(ui.uio.lines());
    for warning in &ui.warnings {
        let (file, message) = warning.split_once(": ").unwrap_or(("tree", warning));
        let file = if file.to_ascii_lowercase().ends_with(".xml") { file.replace('/', "\\").to_ascii_lowercase() } else { file.into() };
        let messages = report.warnings.entry(file).or_default();
        if !messages.iter().any(|m| m == message) {
            messages.push(message.into());
        }
    }
    game.ui_tree = ui;
    crate::ui_more::tree_rebuilt(game);
    // The old tree's tiles are gone with it [design].
    game.ui_pointer = fnv_ui::input::Pointer::default();
    game.ui_menus = index;
    game.ui_files = Some(files);
    game.ui_lifetime = MenuLifetime { unavailable: BTreeSet::new(), warnings: game.ui_tree.warnings.iter().map(|w| warning_key(w)).collect() };
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs, thread,
        time::{Duration, Instant},
    };

    #[test]
    fn warm_menu_documents_follow_nested_and_uio_includes() {
        // Synthetic loose files exercise VFS normalization, mutation and removal.
        let dir = std::env::temp_dir().join(format!("nvf-ui-warm-{}", std::process::id()));
        let paths = [
            (PIPBOY_MENUS[0].1, r#"<menu name="StatsMenu"><include src="MiX/first.xml"/><include src="missing.xml"/></menu><!--"#),
            ("menus/prefabs/mix/first.xml", r#"<rect name="First"><include src="./mix/SECOND.XML"/></rect>"#),
            ("menus/prefabs/mix/second.xml", r#"<rect name="Second"><include src="mix/first.xml"/></rect>"#),
            ("menus/prefabs/menu-patch.xml", r#"<rect name="MenuPatch"><include src="patch-leaf.xml"/></rect>"#),
            ("menus/prefabs/prefab-patch.xml", r#"<rect name="PrefabPatch"/>"#),
            ("menus/prefabs/patch-leaf.xml", r#"<rect name="PatchLeaf"><x>5</x></rect>"#),
            ("menus/prefabs/unrelated.xml", r#"<rect name="Unrelated"/>"#),
            (
                "uio/public/test.txt",
                "menu-patch.xml::sTaTsMeNu\ntrue\nprefab-patch.xml::@prefabs/mix/first.xml\ntrue\nunrelated.xml::HUDMainMenu\ntrue\n",
            ),
        ];
        for (path, text) in paths {
            let path = dir.join(path.replace('\\', "/"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let vfs = Arc::new(Vfs::open(&dir, &[]).unwrap());
        let files = UiFiles { vfs, strings: GameStrings::default(), parsed: Default::default() };
        let load_tree = || {
            let mut ui = Ui::new();
            ui.configure_uio(&files, |_| false);
            ui
        };
        let path = "/MENUS//MAIN/Stats_Menu.XML";
        let mut cold = load_tree();
        let cold_root = cold.load_menu(&files, path).unwrap();
        let mut warm = load_tree();
        warm_pipboy_documents(&warm, &files);
        let deadline = Instant::now() + Duration::from_secs(5);
        while files.parsed_doc(path).is_none() {
            assert!(Instant::now() < deadline, "background XML warm did not complete");
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(files.parsed.read().unwrap().len(), 6);
        let first = files.parsed_doc("MENUS/PREFABS/MIX/FIRST.XML").unwrap();
        let alias = files.parsed_doc(r"menus\prefabs\mix\first.xml").unwrap();
        assert!(Arc::ptr_eq(&first, &alias));
        assert!(files.parsed_doc("menus/prefabs/missing.xml").is_none());
        assert!(files.parsed_doc("menus/prefabs/unrelated.xml").is_none());

        let warm_root = warm.load_menu(&files, path).unwrap();
        assert_eq!(cold.warnings, warm.warnings);
        assert!(cold.warnings.iter().any(|w| w.contains("nested too deep")));
        assert!(cold.warnings.iter().any(|w| w.contains("missing.xml: not found")));
        assert_eq!(cold.live_tiles(), warm.live_tiles());
        assert_eq!(cold.get("StatsMenu/MenuPatch/PatchLeaf/x"), Some(&Value::Num(5.0)));
        assert_eq!(cold.get("StatsMenu/MenuPatch/PatchLeaf/x"), warm.get("StatsMenu/MenuPatch/PatchLeaf/x"));
        let mut pending = vec![(cold_root, warm_root)];
        while let Some((a, b)) = pending.pop() {
            let (a, b) = (cold.tile(a), warm.tile(b));
            assert_eq!(a.name, b.name);
            assert_eq!(a.kind, b.kind);
            assert_eq!(a.origin, b.origin);
            assert_eq!(a.children.len(), b.children.len());
            pending.extend(a.children.iter().copied().zip(b.children.iter().copied()));
        }
        assert!(warm.uio.decisions.iter().any(|d| matches!(&d.entry.target, Target::Prefab(_)) && d.applied > 0));

        let loose_menu = dir.join(PIPBOY_MENUS[0].1.replace('\\', "/"));
        fs::write(&loose_menu, r#"<menu name="Edited"/>"#).unwrap();
        assert!(files.parsed_doc(path).is_none());
        let root = warm.load_menu(&files, path).unwrap();
        assert_eq!(warm.tile(root).name, "Edited");
        fs::remove_file(loose_menu).unwrap();
        assert!(files.parsed_doc(path).is_none());
        assert_eq!(warm.load_menu(&files, path), Err(format!("{path}: not found")));
        fs::remove_dir_all(dir).unwrap();
    }
}
