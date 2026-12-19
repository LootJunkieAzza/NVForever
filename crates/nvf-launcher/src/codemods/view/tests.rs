use super::*;

#[test]
fn deep_link_opens_a_confirmation_in_the_browser_before_persisting_or_fetching() {
    let uri = std::ffi::OsString::from("nvforever://add-source?github=Community/CodeMods");
    let handoff = cli_source(["--add-source".into(), uri]).unwrap();
    let mut browser = Browser::from_cli(handoff);
    let ctx = egui::Context::default();
    let home = EngineHome::new(
        std::env::temp_dir().join(format!("nvf-codemod-ui-{}", uuid::Uuid::new_v4())),
    );
    let mut painted = Vec::new();
    for n in 0..3 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 560.0),
            )),
            time: Some(f64::from(n) * 0.1),
            focused: true,
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| browser.page(ui, Some(&home), ""));
        for shape in &out.shapes {
            collect_words(&shape.shape, &mut painted);
        }
        out.drop_without_applying_deltas();
    }
    assert!(painted
        .iter()
        .any(|text| text == "Third-Party Source (Community/CodeMods)"));
    assert!(painted.iter().any(|text| text == "Add this source"));
    assert!(painted.iter().any(|text| text == "Cancel"));
    assert!(browser.refresh.is_none());
    assert!(!home.root.exists());
}

fn collect_words(shape: &egui::Shape, words: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(text) => words.push(text.galley.text().to_owned()),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect_words(shape, words)),
        _ => {}
    }
}

/// The page's words after a few frames with `events` in the last one.
fn frames(browser: &mut Browser, home: &EngineHome, ini: &str, events: Vec<egui::Event>) -> Vec<String> {
    let ctx = egui::Context::default();
    let mut painted = Vec::new();
    for n in 0..4 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 560.0))),
            time: Some(f64::from(n) * 0.1),
            focused: true,
            events: if n == 3 { events.clone() } else { Vec::new() },
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| browser.page(ui, Some(home), ini));
        painted.clear();
        for shape in &out.shapes {
            collect_words(&shape.shape, &mut painted);
        }
        out.drop_without_applying_deltas();
    }
    painted
}

/// A browser on its own temporary home, with the catalog request never made.
fn developer_browser() -> (developer::TempHome, EngineHome, Browser) {
    let (temp, home) = developer::temp_home();
    let browser = Browser {
        ready: true,
        ..Browser::default()
    };
    (temp, home, browser)
}

fn says(words: &[String], text: &str) -> bool {
    words.iter().any(|word| word.replace('\n', " ").contains(text))
}

#[test]
fn ticking_developer_mode_asks_once_and_the_button_opens_it_again() {
    let (_temp, home, mut browser) = developer_browser();
    let words = frames(&mut browser, &home, "", Vec::new());
    assert!(says(&words, "Developer mode") && says(&words, "Developer options…"));
    assert!(!says(&words, "Refresh key"), "no pop-up unasked");

    browser.set_developer_mode(&home, true);
    let words = frames(&mut browser, &home, "", Vec::new());
    for text in [
        "Refresh key",
        "No key set",
        "Clear",
        "Reload when files change",
        "ask for permissions again",
        "apply in a running game",
    ] {
        assert!(says(&words, text), "{text} in {words:?}");
    }
    // Cancel leaves developer mode off, and nothing stored.
    browser.close_developer_options(&home, false);
    assert_eq!(developer::read(&home).unwrap(), developer::Options::default());

    browser.set_developer_mode(&home, true);
    browser.close_developer_options(&home, true);
    let stored = developer::read(&home).unwrap();
    assert!(stored.mode && stored.seen && stored.file_reload);

    // Off and on again: no second pop-up.
    browser.set_developer_mode(&home, false);
    browser.set_developer_mode(&home, true);
    assert!(browser.developer_popup.is_none() && developer::read(&home).unwrap().mode);

    // The button opens it any time; it does not change developer mode.
    browser.set_developer_mode(&home, false);
    browser.open_developer_options(false);
    assert!(says(&frames(&mut browser, &home, "", Vec::new()), "Refresh key"));
    browser.close_developer_options(&home, true);
    assert!(!developer::read(&home).unwrap().mode);
}

#[test]
fn the_popup_takes_a_pressed_key_and_warns_when_a_control_has_it() {
    let (_temp, home, mut browser) = developer_browser();
    browser.open_developer_options(false);
    browser.developer_popup.as_mut().unwrap().listening = true;
    let press = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let words = frames(&mut browser, &home, "", vec![press(egui::Key::F5)]);
    let popup = browser.developer_popup.as_ref().unwrap();
    assert!(!popup.listening);
    assert_eq!(popup.draft.key, "F5");
    assert!(says(&words, "QuickSave") || says(&frames(&mut browser, &home, "", Vec::new()), "QuickSave"));

    browser.developer_popup.as_mut().unwrap().listening = true;
    frames(&mut browser, &home, "", vec![press(egui::Key::Escape)]);
    let popup = browser.developer_popup.as_ref().expect("Escape only stops the waiting");
    assert!(!popup.listening);
    assert_eq!(popup.draft.key, "F5");
}

#[test]
fn the_popup_refuses_f8_and_says_what_it_does() {
    let (_temp, home, mut browser) = developer_browser();
    browser.open_developer_options(false);
    browser.developer_popup.as_mut().unwrap().listening = true;
    let press = egui::Event::Key {
        key: egui::Key::F8,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let mut words = frames(&mut browser, &home, "", vec![press]);
    words.extend(frames(&mut browser, &home, "", Vec::new()));
    assert_eq!(browser.developer_popup.as_ref().unwrap().draft.key, "");
    assert!(says(&words, "F8 opens the panel"), "{words:?}");
    assert!(says(&words, "restarts all code mods"), "{words:?}");
}

// ---- The storefront (#8187) ----

/// A catalog of made-up mods `mod-000`…, named "Made-up mod 000"…, from `repo`.
fn made_up(repo: &str, count: usize, edit: impl FnOnce(&mut serde_json::Value)) -> (Repo, Result<Catalog, String>) {
    let repo = Repo::try_from(repo.to_owned()).unwrap();
    let mods: Vec<_> = (0..count)
        .map(|i| {
            serde_json::json!({
                "id": format!("mod-{i:03}"), "name": format!("Made-up mod {i:03}"),
                "version": "2.0.0", "api": "0.1", "component": "mod.wasm",
                "function-prefix": "Test_", "description": "A fixture", "authors": ["Somebody"],
                "license": "MIT", "permissions": ["config"], "tier": "visual",
                "requires": [], "after": [], "plugins": [], "tag": "v2",
                "download_url": repo.asset("v2", &format!("mod-{i:03}.zip")),
                "sha256": "0".repeat(64), "size_bytes": 15, "changelog": "Second release"
            })
        })
        .collect();
    let mut index = serde_json::json!({
        "schema_version": 1, "source_id": "made-up", "name": "Made up", "repo": repo.0,
        "homepage": repo.url(), "generated_at": "2026-02-28T10:29:00Z", "mods": mods
    });
    edit(&mut index);
    let catalog = Catalog::parse(&serde_json::to_vec(&index).unwrap(), &repo);
    (repo.clone(), Ok(catalog.unwrap()))
}

fn installed(home: &EngineHome, id: &str, repo: &str, version: &str) {
    let folder = home.root.join("codemods").join(id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join(".nvforever-source.json"),
        format!(r#"{{"repo":"{repo}","version":"{version}","pinned":false}}"#),
    )
    .unwrap();
}

/// A window that stays open over frames, as scroll positions and focus need.
struct Window {
    ctx: egui::Context,
    time: f64,
    size: egui::Vec2,
    /// Draw only the selected mod's details, and keep what they ask to do.
    details_only: bool,
    action: Option<Action>,
}

impl Window {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            time: 0.0,
            size: egui::vec2(900.0, 560.0),
            details_only: false,
            action: None,
        }
    }

    /// One frame with `events`: the words drawn inside the window, with their places.
    fn frame(&mut self, browser: &mut Browser, home: &EngineHome, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
        self.time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        let out = self.ctx.run_ui(input, |ui| {
            if self.details_only {
                // Outside `page`, which would start the install.
                if let Some(action) = browser.details(ui) {
                    self.action = Some(action);
                }
            } else {
                browser.page(ui, Some(home), "");
            }
        });
        let mut words = Vec::new();
        for clipped in &out.shapes {
            placed_words(&clipped.shape, clipped.clip_rect, &mut words);
        }
        out.drop_without_applying_deltas();
        words
    }

    fn settle(&mut self, browser: &mut Browser, home: &EngineHome) -> Vec<(String, egui::Pos2)> {
        for _ in 0..30 {
            self.frame(browser, home, Vec::new());
        }
        self.frame(browser, home, Vec::new())
    }

    fn click(&mut self, browser: &mut Browser, home: &EngineHome, text: &str) {
        let words = self.settle(browser, home);
        let pos = words
            .iter()
            .find(|(word, _)| word == text)
            .unwrap_or_else(|| panic!("no {text:?} in {words:?}"))
            .1;
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(browser, home, vec![egui::Event::PointerMoved(pos)]);
        self.frame(browser, home, vec![button(true)]);
        self.frame(browser, home, vec![button(false)]);
        self.frame(browser, home, vec![egui::Event::PointerGone]);
    }

    fn key(&mut self, browser: &mut Browser, home: &EngineHome, key: egui::Key) {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(browser, home, vec![event(true)]);
        self.frame(browser, home, vec![event(false)]);
        for _ in 0..30 {
            self.frame(browser, home, Vec::new());
        }
    }
}

fn placed_words(shape: &egui::Shape, clip: egui::Rect, words: &mut Vec<(String, egui::Pos2)>) {
    match shape {
        egui::Shape::Text(text) => {
            let center = text.visual_bounding_rect().center();
            if clip.contains(center) {
                words.push((text.galley.text().to_owned(), center));
            }
        }
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| placed_words(s, clip, words)),
        _ => {}
    }
}

fn shows(words: &[(String, egui::Pos2)], text: &str) -> bool {
    words.iter().any(|(word, _)| word == text)
}

fn mod_names(words: &[(String, egui::Pos2)]) -> Vec<String> {
    words
        .iter()
        .filter(|(word, _)| word.starts_with("Made-up mod "))
        .map(|(word, _)| word.clone())
        .collect()
}

#[test]
fn back_keeps_the_scroll_position_the_search_and_the_filters() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 120, |_| {})];
    browser.search = "made-up".into();
    browser.tier_filter = Some(Tier::Gameplay);
    let mut window = Window::new();
    window.settle(&mut browser, &home);
    let over = egui::pos2(450.0, 450.0);
    window.frame(&mut browser, &home, vec![egui::Event::PointerMoved(over)]);
    window.frame(
        &mut browser,
        &home,
        vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -3000.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    let before = mod_names(&window.settle(&mut browser, &home));
    assert!(!before.is_empty() && !before.contains(&"Made-up mod 000".to_owned()), "{before:?}");

    let open = before.last().unwrap().clone();
    window.click(&mut browser, &home, &open);
    assert!(browser.selected.is_some(), "the card opens the details");
    let details = window.settle(&mut browser, &home);
    assert!(shows(&details, &open) && shows(&details, "Permissions") && shows(&details, "Install"));
    assert_eq!(mod_names(&details).len(), 1, "the details replace the grid");

    window.click(&mut browser, &home, "Back");
    assert!(browser.selected.is_none());
    assert_eq!(mod_names(&window.settle(&mut browser, &home)), before);
    assert_eq!(browser.search, "made-up");
    assert!(browser.tier_filter == Some(Tier::Gameplay));
}

#[test]
fn only_the_rows_in_view_are_drawn_and_tab_and_enter_open_a_card() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 120, |_| {})];
    let mut window = Window::new();
    let names = mod_names(&window.settle(&mut browser, &home));
    assert!((2..=8).contains(&names.len()), "{names:?}");
    // Tab walks on past the rows in view, and Enter opens what it reached.
    for _ in 0..40 {
        window.key(&mut browser, &home, egui::Key::Tab);
    }
    window.key(&mut browser, &home, egui::Key::Enter);
    let id = browser.selected.expect("Enter opens the card in focus").1;
    assert!(id.as_str() > "mod-010", "{id}");
}

#[test]
fn a_card_has_one_status() {
    let (repo, catalog) = made_up("Community/CodeMods", 2, |index| {
        index["mods"][1]["api"] = serde_json::json!("0.99");
    });
    let catalog = catalog.unwrap();
    let (entry, newer) = (&catalog.mods[0], &catalog.mods[1]);
    let receipt = |version: &str, pinned| Receipt {
        repo: repo.clone(),
        version: version.into(),
        pinned,
        sha256: None,
    };
    let status = |entry, receipt: Option<&Receipt>| store::card_status(&repo, entry, receipt);
    assert!(status(entry, None) == store::CardStatus::Nothing);
    assert!(status(entry, Some(&receipt("1.0.0", false))) == store::CardStatus::UpdateAvailable);
    assert!(status(entry, Some(&receipt("2.0.0", false))) == store::CardStatus::Installed("2.0.0".into()));
    assert!(status(entry, Some(&receipt("1.0.0", true))) == store::CardStatus::Installed("1.0.0".into()));
    assert!(status(newer, None) == store::CardStatus::NeedsNewer);
    assert!(status(newer, Some(&receipt("1.0.0", false))) == store::CardStatus::Installed("1.0.0".into()));
    let elsewhere = Receipt {
        repo: Repo::try_from("Other/Source".to_owned()).unwrap(),
        ..receipt("1.0.0", false)
    };
    assert!(status(entry, Some(&elsewhere)) == store::CardStatus::Nothing);
}

#[test]
fn three_cards_across_and_two_in_the_smallest_window() {
    // The page's width in the 900- and 1180-point windows: beside the side bar and margins.
    assert_eq!(store::columns(658.0), 2);
    assert_eq!(store::columns(938.0), 3);
}

#[test]
fn an_entry_this_build_cannot_read_neither_opens_nor_installs() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 1, |index| {
        index["mods"][0]["something-new"] = serde_json::json!(true);
    })];
    let mut window = Window::new();
    window.click(&mut browser, &home, "mod-000");
    window.click(&mut browser, &home, UNREADABLE);
    window.key(&mut browser, &home, egui::Key::Tab);
    assert!(browser.selected.is_none());
    let words = window.settle(&mut browser, &home);
    assert!(!shows(&words, "Install"), "{words:?}");
}

#[test]
fn installed_lists_installed_mods_and_those_no_source_lists() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 3, |_| {})];
    installed(&home, "mod-001", "Community/CodeMods", "1.0.0");
    installed(&home, "gone-mod", "Other/Source", "0.1.0");
    let mut window = Window::new();
    window.size = egui::vec2(1180.0, 760.0);
    let words = window.settle(&mut browser, &home);
    assert_eq!(mod_names(&words).len(), 3);
    assert!(!shows(&words, "gone-mod"), "Browse lists what sources offer");
    assert!(shows(&words, "Update available"));

    window.click(&mut browser, &home, "Installed");
    let words = window.settle(&mut browser, &home);
    assert_eq!(mod_names(&words), ["Made-up mod 001"]);
    assert!(shows(&words, "gone-mod") && shows(&words, "Installed 0.1.0"), "{words:?}");
    assert!(shows(&words, "Third-Party Source (Other/Source)"));

    window.click(&mut browser, &home, "gone-mod");
    let words = window.settle(&mut browser, &home);
    for text in ["Back", "Pin installed version", "Uninstall…", "Installed version 0.1.0"] {
        assert!(shows(&words, text), "{text} in {words:?}");
    }
}

#[test]
fn an_empty_grid_says_why() {
    let (_temp, _home, mut browser) = developer_browser();
    let (send, receive) = mpsc::channel();
    browser.refresh = Some(receive);
    assert_eq!(browser.empty_message(), "Checking sources…");
    drop(send);
    browser.refresh = None;
    let repo = Repo::try_from("Community/CodeMods".to_owned()).unwrap();
    browser.catalogs = vec![(repo, Err("GitHub returned HTTP 404".into()))];
    assert_eq!(browser.empty_message(), "No source could be read. Open Sources for the reason, then press Refresh.");
    browser.catalogs = vec![made_up("Community/CodeMods", 0, |_| {})];
    assert_eq!(browser.empty_message(), "No code mods are listed yet.");
    browser.catalogs = vec![made_up("Community/CodeMods", 1, |_| {})];
    browser.search = "nothing".into();
    assert_eq!(browser.empty_message(), "No code mods match these filters.");
    browser.tab = Tab::Installed;
    browser.search.clear();
    assert_eq!(browser.empty_message(), "No code mods are installed.");
}

#[test]
fn the_screenshot_aid_opens_a_tab_or_a_mods_details() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 2, |_| {})];
    browser.aid("installed");
    assert!(browser.tab == Tab::Installed);
    browser.aid("details:mod-001");
    Window::new().settle(&mut browser, &home);
    assert_eq!(browser.selected.map(|(_, id)| id).as_deref(), Some("mod-001"));
}

/// An installed mod with no readable entry says why, not always that no source lists it.
#[test]
fn an_installed_mod_without_an_entry_says_why() {
    let (_temp, home, mut browser) = developer_browser();
    installed(&home, "mod-000", "Community/CodeMods", "1.0.0");
    browser.tab = Tab::Installed;
    let mut window = Window::new();

    let (send, receive) = mpsc::channel();
    browser.refresh = Some(receive);
    assert!(shows(&window.settle(&mut browser, &home), "Its source is still being read."));
    drop(send);

    let repo = Repo::try_from("Community/CodeMods".to_owned()).unwrap();
    browser.catalogs = vec![(repo, Err("GitHub returned HTTP 404".into()))];
    assert!(shows(&window.settle(&mut browser, &home), "Its source could not be read."));

    browser.catalogs = vec![made_up("Community/CodeMods", 1, |index| {
        index["mods"][0]["something-new"] = serde_json::json!(true);
    })];
    assert!(shows(&window.settle(&mut browser, &home), UNREADABLE));

    browser.catalogs = vec![made_up("Community/CodeMods", 0, |_| {})];
    assert!(shows(&window.settle(&mut browser, &home), "Its source no longer lists this mod."));
}

#[test]
fn tab_gets_past_rows_of_cards_that_cannot_be_read() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![
        made_up("Community/CodeMods", 20, |index| {
            for entry in index["mods"].as_array_mut().unwrap() {
                entry["something-new"] = serde_json::json!(true);
            }
        }),
        made_up("Other/Source", 1, |_| {}),
    ];
    // The unreadable ones first.
    browser.sort = SortBy::Source;
    let mut window = Window::new();
    window.settle(&mut browser, &home);
    let after = egui::Id::unique(("codemod-card", "Other/Source", "mod-000"));
    let reached = (0..60).any(|_| {
        window.key(&mut browser, &home, egui::Key::Tab);
        window.ctx.memory(|m| m.focused()) == Some(after)
    });
    assert!(reached, "Tab reaches the card after the unreadable rows");
    window.key(&mut browser, &home, egui::Key::Enter);
    let (repo, id) = browser.selected.expect("Enter opens it");
    assert_eq!((repo.0.as_str(), id.as_str()), ("Other/Source", "mod-000"));
}

#[test]
fn back_focuses_the_card_that_was_opened() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 120, |_| {})];
    let mut window = Window::new();
    let first = mod_names(&window.settle(&mut browser, &home));
    // In view: opened by a click, left by Back.
    let open = first[1].clone();
    window.click(&mut browser, &home, &open);
    window.click(&mut browser, &home, "Back");
    assert_eq!(mod_names(&window.settle(&mut browser, &home)), first);
    window.key(&mut browser, &home, egui::Key::Enter);
    assert_eq!(browser.selected.as_ref().map(|(_, id)| id.as_str()), Some("mod-001"));

    // Far below the rows in view: it has to be drawn to take the focus, without scrolling to it.
    let repo = browser.selected.take().unwrap().0;
    browser.selected = Some((repo, "mod-100".into()));
    window.click(&mut browser, &home, "Back");
    assert_eq!(mod_names(&window.settle(&mut browser, &home)), first);
    window.key(&mut browser, &home, egui::Key::Enter);
    assert_eq!(browser.selected.map(|(_, id)| id).as_deref(), Some("mod-100"));
}

#[test]
fn installed_says_when_only_hand_copied_mods_are_installed() {
    let (_temp, home, mut browser) = developer_browser();
    std::fs::create_dir_all(home.root.join("codemods").join("by-hand")).unwrap();
    browser.catalogs = vec![made_up("Community/CodeMods", 1, |_| {})];
    browser.tab = Tab::Installed;
    let words = Window::new().settle(&mut browser, &home);
    assert!(shows(&words, store::HAND_COPIED), "{words:?}");

    browser.search = "nothing".into();
    assert_eq!(browser.empty_message(), "No code mods match these filters.");
    browser.search.clear();
    browser.tier_filter = Some(Tier::Visual);
    assert_eq!(browser.empty_message(), "No code mods match these filters.");
}

#[test]
fn details_without_an_entry_say_why() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 1, |_| {})];
    let repo = Repo::try_from("Community/CodeMods".to_owned()).unwrap();
    browser.selected = Some((repo.clone(), "removed-mod".into()));
    let mut window = Window::new();
    let words = window.settle(&mut browser, &home);
    assert!(shows(&words, "Its source no longer lists this mod."), "{words:?}");

    let (_send, receive) = mpsc::channel();
    browser.refresh = Some(receive);
    browser.catalogs.clear();
    let words = window.settle(&mut browser, &home);
    assert!(shows(&words, "Its source is still being read."), "{words:?}");
}

#[test]
fn rollback_offers_only_older_versions_and_installs_the_chosen_one_pinned() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 1, |index| {
        let old: Vec<_> = ["1.8.0", "1.0.0"]
            .iter()
            .map(|version| {
                let mut old = index["mods"][0].clone();
                old.as_object_mut().unwrap().remove("id");
                old["version"] = serde_json::json!(version);
                old["tag"] = serde_json::json!(format!("v{version}"));
                old["download_url"] = serde_json::json!(format!(
                    "https://github.com/Community/CodeMods/releases/download/v{version}/mod-000.zip"
                ));
                old
            })
            .collect();
        index["mods"][0]["previous_versions"] = serde_json::json!(old);
    })];
    installed(&home, "mod-000", "Community/CodeMods", "1.5.0");
    let mut window = Window::new();
    window.size = egui::vec2(900.0, 1400.0);
    window.settle(&mut browser, &home);
    let repo = browser.catalogs[0].0.clone();
    browser.selected = Some((repo, "mod-000".into()));
    window.details_only = true;

    let words = window.settle(&mut browser, &home);
    assert!(shows(&words, "Update") && !shows(&words, "Rollback and pin"), "{words:?}");
    window.click(&mut browser, &home, "Choose an earlier version…");
    let words = window.settle(&mut browser, &home);
    assert!(shows(&words, "1.0.0") && !shows(&words, "1.8.0"), "{words:?}");

    window.click(&mut browser, &home, "1.0.0");
    window.click(&mut browser, &home, "Rollback and pin");
    match window.action.take() {
        Some(Action::Install { release, pin, .. }) => {
            assert_eq!((release.info.version.as_str(), pin), ("1.0.0", true));
        }
        _ => panic!("no install asked for"),
    }
}

#[test]
fn details_say_when_the_mod_is_installed_from_another_source() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 1, |_| {})];
    installed(&home, "mod-000", "Other/Source", "1.0.0");
    browser.selected = Some((browser.catalogs[0].0.clone(), "mod-000".into()));
    let words = Window::new().settle(&mut browser, &home);
    assert!(
        shows(&words, "This ID is already installed from another source or outside the browser."),
        "{words:?}"
    );
}

#[test]
fn hovering_a_card_with_a_cut_badge_shows_the_whole_repo() {
    let (_temp, home, mut browser) = developer_browser();
    let long = format!("{}/{}", "a-very-long-owner".repeat(2), "and-its-repository".repeat(5));
    browser.catalogs = vec![made_up(&long, 1, |_| {})];
    let mut window = Window::new();
    let words = window.settle(&mut browser, &home);
    assert!(!shows(&words, &long));
    let card = words.iter().find(|(w, _)| w == "Made-up mod 000").unwrap().1;
    window.frame(&mut browser, &home, vec![egui::Event::PointerMoved(card)]);
    let words = window.settle(&mut browser, &home);
    assert!(shows(&words, &long), "{words:?}");
}

// ---- Finding and judging mods (#8187, part 2) ----

/// The listed items' `source id`, in the order shown.
fn listed(browser: &Browser) -> Vec<String> {
    browser
        .shown()
        .0
        .iter()
        .map(|item| {
            let (repo, id) = item.key();
            format!("{} {id}", repo.0)
        })
        .collect()
}

fn three_sources() -> Vec<(Repo, Result<Catalog, String>)> {
    ["Zed/Mods", OFFICIAL, "Abe/Mods"]
        .iter()
        .map(|repo| made_up(repo, 2, |_| {}))
        .collect()
}

#[test]
fn official_mods_come_first_in_every_order() {
    let (_temp, _home, mut browser) = developer_browser();
    browser.catalogs = vec![
        made_up("Zed/Mods", 1, |i| {
            i["mods"][0]["name"] = serde_json::json!("alpha")
        }),
        made_up(OFFICIAL, 1, |i| {
            i["mods"][0]["id"] = serde_json::json!("zulu")
        }),
        made_up("Abe/Mods", 1, |i| {
            i["mods"][0]["id"] = serde_json::json!("other");
            i["mods"][0]["name"] = serde_json::json!("Beta");
        }),
    ];
    let official = format!("{OFFICIAL} zulu");
    // By name, without regard to case.
    assert_eq!(
        listed(&browser),
        [official.as_str(), "Zed/Mods mod-000", "Abe/Mods other"]
    );
    browser.sort = SortBy::Source;
    assert_eq!(
        listed(&browser),
        [official.as_str(), "Abe/Mods other", "Zed/Mods mod-000"]
    );
}

#[test]
fn third_party_copies_of_an_official_id_are_hidden_unless_installed() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = three_sources();
    let (items, hidden) = browser.shown();
    assert_eq!((items.len(), hidden), (2, 4));
    drop(items);
    browser.show_copies = true;
    assert_eq!(browser.shown().0.len(), 6);
    assert_eq!(browser.shown().1, 0);
    browser.show_copies = false;

    // The very one that is installed stays; the other source's copy does not.
    installed(&home, "mod-001", "Zed/Mods", "2.0.0");
    browser.local = Some(Local::read(&home, Default::default(), None).unwrap());
    let (items, hidden) = browser.shown();
    assert_eq!((items.len(), hidden), (3, 3));
    drop(items);
    assert!(listed(&browser).contains(&"Zed/Mods mod-001".to_owned()));

    // Hidden ones are counted after the other filters.
    browser.search = "mod 000".into();
    assert_eq!(browser.shown().1, 2);
}

#[test]
fn the_page_says_how_many_copies_are_hidden() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = three_sources();
    let mut window = Window::new();
    let words = window.settle(&mut browser, &home);
    assert!(
        shows(&words, "4 third-party copies are hidden."),
        "{words:?}"
    );
    window.click(&mut browser, &home, "Show third-party copies");
    assert!(browser.show_copies);
    let words = window.settle(&mut browser, &home);
    assert!(
        shows(&words, "Show third-party copies"),
        "the box stays, to hide them again"
    );
    assert!(
        !words.iter().any(|(w, _)| w.contains("hidden")),
        "{words:?}"
    );

    browser.catalogs = vec![made_up(OFFICIAL, 2, |_| {})];
    let words = window.settle(&mut browser, &home);
    assert!(
        !shows(&words, "Show third-party copies"),
        "nothing to show: {words:?}"
    );
}

#[test]
fn search_matches_authors_and_clear_filters_empties_every_filter() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 2, |i| {
        i["mods"][1]["authors"] = serde_json::json!(["Vera Keene"]);
    })];
    browser.search = "vera".into();
    assert_eq!(listed(&browser), ["Community/CodeMods mod-001"]);

    let mut window = Window::new();
    browser.source_filter = Some(browser.catalogs[0].0.clone());
    browser.tier_filter = Some(Tier::Gameplay);
    browser.permission_filter = Some("save");
    browser.state_filter = StatusFilter::Installed;
    let words = window.settle(&mut browser, &home);
    assert!(
        shows(&words, "No code mods match these filters."),
        "{words:?}"
    );
    window.click(&mut browser, &home, "Clear filters");
    assert!(browser.search.is_empty() && browser.source_filter.is_none());
    assert!(browser.tier_filter.is_none() && browser.permission_filter.is_none());
    assert!(browser.state_filter == StatusFilter::All);
    let words = window.settle(&mut browser, &home);
    assert!(!shows(&words, "Clear filters"), "{words:?}");
    assert_eq!(mod_names(&words).len(), 2);
}

#[test]
fn more_filters_counts_each_permission_and_finds_the_mods_that_have_it() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 3, |i| {
        i["mods"][1]["permissions"] = serde_json::json!(["config", "save"]);
    })];
    let mut window = Window::new();
    let words = window.settle(&mut browser, &home);
    assert!(
        shows(&words, "More filters") && !shows(&words, "All permissions"),
        "{words:?}"
    );
    window.click(&mut browser, &home, "More filters");
    let words = window.settle(&mut browser, &home);
    for text in [
        "All tiers",
        "All permissions",
        "Has settings (3)",
        "Keeps data in your saves (1)",
    ] {
        assert!(shows(&words, text), "{text} in {words:?}");
    }
    // The first card row stays in the window behind it.
    assert!(!mod_names(&words).is_empty(), "{words:?}");
    window.click(&mut browser, &home, "Keeps data in your saves (1)");
    assert_eq!(browser.permission_filter, Some("save"));
    assert_eq!(listed(&browser), ["Community/CodeMods mod-001"]);
}

#[test]
fn the_toolbar_does_not_wrap_inside_a_phrase() {
    let (_temp, home, mut browser) = developer_browser();
    let (_send, receive) = mpsc::channel();
    browser.refresh = Some(receive);
    let mut window = Window::new();
    let words = window.settle(&mut browser, &home);
    let toolbar = words.iter().find(|(w, _)| w == "Add Source…").unwrap().1.y;
    let checking = words
        .iter()
        .find(|(w, _)| w == "Checking…")
        .expect("status")
        .1
        .y;
    assert!((checking - toolbar).abs() < 4.0, "{words:?}");
    // The card row is where it was.
    assert!(
        words.iter().any(|(w, _)| w == "Checking sources…"),
        "{words:?}"
    );
}

#[test]
fn the_tier_comes_from_the_permissions_not_the_index() {
    let tier = |permissions: &[&str], index: &str| {
        let (_, catalog) = made_up("Community/CodeMods", 1, |i| {
            i["mods"][0]["permissions"] = serde_json::json!(permissions);
            i["mods"][0]["tier"] = serde_json::json!(index);
        });
        catalog.unwrap().mods[0].current.tier_shown()
    };
    assert!(tier(&[], "visual") == Tier::Gameplay);
    assert!(tier(&["config"], "visual") == Tier::Gameplay);
    assert!(tier(&["ui"], "visual") == Tier::Gameplay);
    assert!(
        tier(
            &["visual.bones", "visual.nif-data", "visual.world"],
            "gameplay"
        ) == Tier::Visual
    );
    assert!(tier(&["visual.bones", "ui", "config"], "gameplay") == Tier::Visual);
    assert!(tier(&["visual.bones", "events"], "visual") == Tier::Gameplay);
    assert!(tier(&["visual.bones", "something.new"], "visual") == Tier::Gameplay);

    let (_temp, _home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 2, |i| {
        i["mods"][0]["permissions"] = serde_json::json!(["visual.bones"]);
        i["mods"][1]["permissions"] = serde_json::json!(["game.write"]);
    })];
    browser.tier_filter = Some(Tier::Gameplay);
    assert_eq!(listed(&browser), ["Community/CodeMods mod-001"]);
}

#[test]
fn every_permission_has_a_kind() {
    let kinds: Vec<_> = PERMISSION_KINDS.iter().map(|k| k.0).collect();
    for (token, _) in PERMISSIONS {
        assert_eq!(kinds.iter().filter(|k| *k == token).count(), 1, "{token}");
    }
    assert_eq!(kinds.len(), PERMISSIONS.len());
}

/// The details alone, in a window tall enough for all of them.
fn details_of(
    browser: &mut Browser,
    home: &EngineHome,
    window: &mut Window,
) -> Vec<(String, egui::Pos2)> {
    window.size = egui::vec2(900.0, 1600.0);
    window.settle(browser, home);
    browser.selected = Some((browser.catalogs[0].0.clone(), "mod-000".into()));
    window.details_only = true;
    window.settle(browser, home)
}

fn at(words: &[(String, egui::Pos2)], text: &str) -> f32 {
    words
        .iter()
        .find(|(w, _)| w == text)
        .unwrap_or_else(|| panic!("no {text:?} in {words:?}"))
        .1
        .y
}

#[test]
fn details_group_the_mods_own_permissions_and_mark_the_strong_ones() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 1, |i| {
        i["mods"][0]["permissions"] = serde_json::json!([
            "net.sync",
            "save",
            "ui",
            "vfx.draw",
            "game.read",
            "game.write"
        ]);
    })];
    let words = details_of(&mut browser, &home, &mut Window::new());
    let order = [
        "The game",
        "Reads the game world",
        "Changes the game world (changes your game or saves)",
        "Looks and sound",
        "Draws lights and effects",
        "Menus and controls",
        "Changes menus and the HUD",
        "Saves and settings",
        "Keeps data in your saves (changes your game or saves)",
        "Other mods and co-op",
        "Syncs code-mod messages and state in co-op",
    ];
    let places: Vec<_> = order.iter().map(|text| at(&words, text)).collect();
    assert!(places.windows(2).all(|p| p[0] < p[1]), "{places:?}");
    assert!(
        !shows(&words, "Has settings") && !shows(&words, "New in this version"),
        "{words:?}"
    );
}

#[test]
fn an_update_shows_the_permissions_it_adds_first() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 1, |i| {
        i["mods"][0]["permissions"] = serde_json::json!(["config", "save"]);
    })];
    installed(&home, "mod-000", "Community/CodeMods", "1.0.0");
    manifest(&home, "mod-000", "1.0.0", &["config"]);
    let words = details_of(&mut browser, &home, &mut Window::new());
    let save = "Keeps data in your saves (changes your game or saves)";
    assert!(at(&words, "New in this version") < at(&words, save));
    assert!(at(&words, save) < at(&words, "Has settings"), "{words:?}");
    assert_eq!(words.iter().filter(|(w, _)| w == save).count(), 1);
}

/// The installed package's manifest, as far as the page reads it.
fn manifest(home: &EngineHome, id: &str, version: &str, permissions: &[&str]) {
    std::fs::write(
        home.root.join("codemods").join(id).join("codemod.toml"),
        format!("id = \"{id}\"\nversion = \"{version}\"\napi = \"0.1\"\npermissions = {permissions:?}\n"),
    )
    .unwrap();
}

#[test]
fn a_hotfix_is_newer_by_the_last_number_only() {
    for (installed_version, listed_version, hotfix) in [
        ("0.1.9", "0.1.10", true),
        ("0.1.0", "0.2.0", false),
        ("1.9.9", "2.0.0", false),
        ("1.0.0-rc.1", "1.0.0", false),
        ("1.0.0", "1.0.1-rc.1", true),
    ] {
        let (_temp, home, mut browser) = developer_browser();
        browser.catalogs = vec![made_up("Community/CodeMods", 1, |i| {
            i["mods"][0]["version"] = serde_json::json!(listed_version);
        })];
        installed(&home, "mod-000", "Community/CodeMods", installed_version);
        let mut window = Window::new();
        let words = window.settle(&mut browser, &home);
        let (status, button) = if hotfix {
            ("Hotfix available", "Hotfix")
        } else {
            ("Update available", "Update")
        };
        assert!(
            shows(&words, status),
            "{installed_version} to {listed_version}: {words:?}"
        );
        browser.state_filter = StatusFilter::UpdateAvailable;
        assert_eq!(listed(&browser).len(), 1);
        let words = details_of(&mut browser, &home, &mut window);
        assert!(shows(&words, button), "{words:?}");
    }
}

#[test]
fn changed_files_under_the_installed_version_offer_neither_install_nor_update() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 1, |i| {
        let mut old = i["mods"][0].clone();
        old.as_object_mut().unwrap().remove("id");
        old["version"] = serde_json::json!("1.0.0");
        old["tag"] = serde_json::json!("v1");
        old["download_url"] = serde_json::json!(
            "https://github.com/Community/CodeMods/releases/download/v1/mod-000.zip"
        );
        i["mods"][0]["previous_versions"] = serde_json::json!([old]);
    })];
    installed(&home, "mod-000", "Community/CodeMods", "2.0.0");
    let mut window = Window::new();
    // No hash recorded, as before this check: nothing to compare.
    let words = window.settle(&mut browser, &home);
    assert!(shows(&words, "Installed 2.0.0"), "{words:?}");

    let hash = home.root.join("codemods/mod-000/.nvforever-source.sha256");
    std::fs::write(&hash, "0".repeat(64)).unwrap();
    browser.local = None;
    assert!(
        shows(&window.settle(&mut browser, &home), "Installed 2.0.0"),
        "the same files"
    );

    std::fs::write(&hash, "1".repeat(64)).unwrap();
    browser.local = None;
    let words = window.settle(&mut browser, &home);
    assert!(shows(&words, "Changed without a new version"), "{words:?}");
    let words = details_of(&mut browser, &home, &mut window);
    assert!(
        shows(&words, "Changed without a new version") && shows(&words, "Uninstall…"),
        "{words:?}"
    );
    for text in ["Install", "Update", "Hotfix", "Choose an earlier version…"] {
        assert!(!shows(&words, text), "{text} in {words:?}");
    }

    // A higher number is offered as usual.
    browser.catalogs = vec![made_up("Community/CodeMods", 1, |i| {
        i["mods"][0]["version"] = serde_json::json!("2.0.1");
    })];
    let words = window.settle(&mut browser, &home);
    assert!(
        shows(&words, "Hotfix") && !shows(&words, "Changed without a new version"),
        "{words:?}"
    );
}

#[test]
fn the_filter_row_stays_one_row_with_everything_set() {
    let long = format!("{}/{}", "a-very-long-owner".repeat(2), "and-its-repository".repeat(5));
    for source in [OFFICIAL, long.as_str()] {
        let (_temp, home, mut browser) = developer_browser();
        browser.catalogs = vec![made_up(OFFICIAL, 3, |_| {}), made_up(&long, 4, |_| {})];
        browser.sources = browser.catalogs.iter().map(|(r, _)| r.clone()).collect();
        // The third party's fourth mod is no copy; its others add the hidden-copies line.
        installed(&home, "mod-000", OFFICIAL, "1.0.0");
        installed(&home, "mod-003", &long, "1.0.0");
        browser.source_filter = Some(Repo::try_from(source.to_owned()).unwrap());
        browser.state_filter = StatusFilter::UpdateAvailable;
        browser.sort = SortBy::Source;
        browser.tier_filter = Some(Tier::Gameplay);
        browser.permission_filter = Some("config");

        // The page's part of the 900x560 window: beside the sidebar, between the bars.
        let mut window = Window::new();
        window.size = egui::vec2(658.0, 416.0);
        let words = window.settle(&mut browser, &home);
        let row = at(&words, "More filters (2)");
        for text in [source, "By source", "Clear filters"] {
            assert!((at(&words, text) - row).abs() < 2.0, "{text}: {words:?}");
        }
        assert_eq!(mod_names(&words).len(), 1, "{words:?}");
        // The card's status, its lowest line, is inside the window.
        assert_eq!(
            words.iter().filter(|(w, _)| w == "Update available").count(),
            2,
            "{words:?}"
        );
    }
}

#[test]
fn permission_counts_are_of_the_tab_shown_and_empty_ones_are_left_out() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 3, |i| {
        i["mods"][1]["permissions"] = serde_json::json!(["config", "save"]);
    })];
    installed(&home, "mod-000", "Community/CodeMods", "2.0.0");
    browser.tab = Tab::Installed;
    let mut window = Window::new();
    window.click(&mut browser, &home, "More filters");
    let words = window.settle(&mut browser, &home);
    assert!(shows(&words, "Has settings (1)"), "{words:?}");
    assert!(
        !words.iter().any(|(w, _)| w.starts_with("Keeps data in your saves")),
        "{words:?}"
    );

    // The selected one is listed even when no mod on the tab has it.
    browser.permission_filter = Some("save");
    let words = window.settle(&mut browser, &home);
    assert!(shows(&words, "Keeps data in your saves (0)"), "{words:?}");
}

#[test]
fn more_filters_is_as_tall_as_the_window_allows() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 3, |i| {
        i["mods"][0]["permissions"] =
            serde_json::json!(["config", "game.read", "game.write", "events", "save", "ui"]);
    })];
    let mut window = Window::new();
    window.click(&mut browser, &home, "More filters");
    let words = window.settle(&mut browser, &home);
    let listed = words.iter().filter(|(w, _)| w.ends_with(')')).count();
    assert!(listed >= 4, "{words:?}");
}

#[test]
fn changed_files_under_an_earlier_version_are_said_and_a_higher_one_is_still_offered() {
    let (_temp, home, mut browser) = developer_browser();
    browser.catalogs = vec![made_up("Community/CodeMods", 1, |i| {
        let mut old = i["mods"][0].clone();
        old.as_object_mut().unwrap().remove("id");
        old["version"] = serde_json::json!("1.0.0");
        old["tag"] = serde_json::json!("v1");
        old["download_url"] = serde_json::json!(
            "https://github.com/Community/CodeMods/releases/download/v1/mod-000.zip"
        );
        i["mods"][0]["previous_versions"] = serde_json::json!([old]);
    })];
    installed(&home, "mod-000", "Community/CodeMods", "1.0.0");
    let folder = home.root.join("codemods/mod-000");
    std::fs::write(folder.join(".nvforever-source.sha256"), "1".repeat(64)).unwrap();

    let mut window = Window::new();
    let words = window.settle(&mut browser, &home);
    assert!(shows(&words, "Update available"), "{words:?}");
    let words = details_of(&mut browser, &home, &mut window);
    assert!(
        shows(&words, "Changed without a new version") && shows(&words, "Update"),
        "{words:?}"
    );

    // Pinned, nothing is offered: the card says the files changed.
    std::fs::write(
        folder.join(".nvforever-source.json"),
        r#"{"repo":"Community/CodeMods","version":"1.0.0","pinned":true}"#,
    )
    .unwrap();
    browser.local = None;
    browser.selected = None;
    window.details_only = false;
    window.size = egui::vec2(900.0, 560.0);
    let words = window.settle(&mut browser, &home);
    assert!(shows(&words, "Changed without a new version"), "{words:?}");
}
