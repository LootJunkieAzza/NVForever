//! The UI language applies only to the engine's fallback, never a plugin's words.
use fnv_ui::strings::GameStrings;
use fnv_ui::{MemSource, Ui};

#[test]
fn translating_the_builtin_fallback_keeps_plugin_text_verbatim() {
    let dir = std::env::temp_dir().join(format!("nvf-ui-words-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("test.toml"),
        r#"name = "Test interface"
[words]
"Built-in test label" = "기본 검사 문구"
"Plugin test label" = "플러그인 검사 문구"
"Accept" = "검사 확인"
"#,
    )
    .unwrap();
    assert!(fnv_util::words::load(std::slice::from_ref(&dir)).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
    let strings = GameStrings::with_built_in(
        [("sPluginTest", "Plugin test label")],
        &[
            ("sBuiltInTest", "Built-in test label", "test"),
            ("sPluginTest", "Built-in test label", "test"),
        ],
    );
    assert_eq!(
        strings.get("sBuiltInTest").as_deref(),
        Some("Built-in test label")
    );
    let mut source = MemSource::default().with("menu.xml", r#"<menu name="M"><_title>&-sAccept;</_title><_shown><copy src="me()" trait="_title"/></_shown></menu>"#);
    source.strings.insert("sAccept".into(), "Accept".into());
    source.built_in_strings.insert("saccept".into());
    let mut ui = Ui::new();
    let root = ui.load_menu(&source, "menu.xml").unwrap();
    ui.update();
    assert_eq!(ui.tile(root).get("_shown").unwrap().text(), "Accept");
    assert!(fnv_util::words::set_language("test"));
    ui.update();
    assert_eq!(ui.tile(root).get("_shown").unwrap().text(), "검사 확인");
    assert_eq!(
        strings.get("sBuiltInTest").as_deref(),
        Some("기본 검사 문구")
    );
    assert_eq!(
        strings.get("sPluginTest").as_deref(),
        Some("Plugin test label")
    );
    assert_eq!(strings.get("sUnknownTest"), None);
    assert!(fnv_util::words::set_language("en"));
    ui.update();
    assert_eq!(ui.tile(root).get("_shown").unwrap().text(), "Accept");
    assert_eq!(
        strings.get("sBuiltInTest").as_deref(),
        Some("Built-in test label")
    );
}
