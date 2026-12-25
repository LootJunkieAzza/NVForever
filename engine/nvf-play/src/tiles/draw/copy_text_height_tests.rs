//! #8916: a mod's `hudtemplates.xml` may make a HUD text template a rect with texts of its
//! own. The texts inside the engine's copies of it get their measured height like any mod's
//! text, so what the file places by them stands right in the frame the words change. The
//! layouts here are synthetic, after the shape hud.md §14.6 describes.

use super::*;
use bevy::ecs::system::SystemState;
use fnv_ui::MemSource;

/// Font 7: every glyph 10 wide, a line 42 high.
fn with_fonts(test: impl FnOnce(&mut FontKit<'_>)) {
    let mut world = World::new();
    let mut fonts = TileFonts::default();
    fonts.faces.insert(7, Face { font: plain_font(42.0, 10.0), image: Some((Handle::default(), Vec2::ONE)), vector: None });
    world.insert_resource(fonts);
    world.init_resource::<Assets<Image>>();
    let mut state = SystemState::<FontKit>::new(&mut world);
    test(&mut state.get_mut(&mut world).unwrap());
}

/// The prompt's HUD with the engine's copies of `template`.
fn hud(template: &str) -> Ui {
    let source = MemSource::default().with("hud.xml", &format!(r#"
        <menu name="HUDMainMenu">
            <template name="template_justify_center_text">{template}</template>
            <rect name="Info"><width>320</width><height>80</height></rect>
        </menu>
    "#));
    let mut ui = Ui::new();
    ui.load_menu(&source, "hud.xml").unwrap();
    fnv_game::ui_hud::build(&mut ui);
    ui.update();
    ui
}

/// A rect whose name sits on a line at 35 by its own height, the verb over the name by the
/// verb's, and the name wrapped at 200 only when a narrower hidden copy needs more lines.
const NESTED: &str = r#"
    <rect name="justify_center_text">
        <text name="Name"><font>7</font>
            <string><copy src="parent()" trait="string"/></string>
            <y><copy>35</copy><sub src="me()" trait="height"/></y>
            <wrapwidth>
                <copy>-140</copy>
                <onlyif><copy src="child(Full)" trait="height"/><eq src="child(Less)" trait="height"/></onlyif>
                <add>200</add>
            </wrapwidth>
            <text name="Full"><font>7</font><visible>0</visible><wrapwidth>200</wrapwidth>
                <string><copy src="parent()" trait="string"/></string>
            </text>
            <text name="Less"><font>7</font><visible>0</visible>
                <string><copy src="parent()" trait="string"/></string>
                <wrapwidth><copy src="sibling(Full)" trait="width"/><mul>0.8</mul></wrapwidth>
            </text>
        </text>
        <rect name="Verb">
            <y><copy src="sibling(Name)" trait="y"/><sub src="me()" trait="height"/></y>
            <height><copy src="child(Words)" trait="height"/></height>
            <text name="Words"><font>7</font><string>Steal</string></text>
        </rect>
    </rect>"#;

fn read(ui: &Ui, path: &str, name: &str) -> Option<f64> {
    let top = fnv_game::ui_hud::prompt_name_tile(ui).unwrap();
    let tile = if path.is_empty() { top } else { ui.find_child_path(top, path).unwrap() };
    ui.tile(tile).get(name).map(Value::num)
}

fn say(ui: &mut Ui, words: &str) {
    let tile = fnv_game::ui_hud::prompt_name_tile(ui).unwrap();
    ui.set_trait_str(tile, "string", words);
}

#[test]
fn a_nested_name_and_verb_stand_by_their_own_heights_in_the_frame_the_words_change() {
    let mut ui = hud(NESTED);
    let font = plain_font(42.0, 10.0);
    let one = f64::from(tallest_glyph(&font));
    let two = one + f64::from(line_pitch(7, &font));
    with_fonts(|kit| {
        // "Nuka Cola" fits in 200 and wraps in 72 (0.8 of its 90): the widest wrap stays.
        for (words, height, wrap) in [("Nuka Cola", one, 200.0), ("Sunset Sarsaparilla Crate", two, 60.0), ("Nuka Cola", one, 200.0)] {
            say(&mut ui, words);
            kit.write_widths(&mut ui);
            if words == "Nuka Cola" {
                assert_eq!(read(&ui, "Name", "wrapwidth"), Some(wrap), "{words}");
                assert_eq!(read(&ui, "Name", "height"), Some(height), "{words}");
            }
            let name = read(&ui, "Name", "height").unwrap();
            let y = 35.0 - name;
            assert_eq!(read(&ui, "Name", "y"), Some(y), "{words}: the name ends on its line");
            assert_eq!(read(&ui, "Verb", "height"), Some(one), "{words}");
            assert_eq!(read(&ui, "Verb", "y"), Some(y - one), "{words}: the verb stands over the name");
            // Nothing is left to measure: a second pass writes nothing.
            let writes = ui.trait_write_counts();
            kit.write_widths(&mut ui);
            kit.settle_after_scripts(&mut ui);
            assert_eq!(ui.trait_write_counts(), writes, "{words}");
        }
    });
}

#[test]
fn a_script_that_changes_the_words_is_settled_before_the_draw() {
    let mut ui = hud(NESTED);
    with_fonts(|kit| {
        say(&mut ui, "Crate");
        kit.write_widths(&mut ui);
        let short = read(&ui, "Name", "height").unwrap();
        say(&mut ui, "Crate\nand another");
        kit.settle_after_scripts(&mut ui);
        let long = read(&ui, "Name", "height").unwrap();
        assert!(long > short);
        assert_eq!(read(&ui, "Name", "y"), Some(35.0 - long));
    });
}

#[test]
fn an_authored_height_and_a_clipped_copy_are_left_alone() {
    let mut ui = hud(r#"<rect name="justify_center_text">
        <text name="Own"><font>7</font><string>A</string><height>15</height></text>
        <rect name="Clip"><clips>1</clips><text name="Cut"><font>7</font><string>A</string></text></rect>
    </rect>"#);
    with_fonts(|kit| kit.write_widths(&mut ui));
    assert_eq!(read(&ui, "Own", "height"), Some(15.0));
    assert_eq!((read(&ui, "Clip/Cut", "width"), read(&ui, "Clip/Cut", "height")), (Some(10.0), None));
}

#[test]
fn a_stock_text_copy_gets_no_measured_height() {
    let mut ui = hud(r#"<text name="justify_center_text"><font>7</font></text>"#);
    say(&mut ui, "Crate");
    with_fonts(|kit| {
        kit.write_widths(&mut ui);
        let writes = ui.trait_write_counts();
        kit.settle_after_scripts(&mut ui);
        assert_eq!(ui.trait_write_counts(), writes);
    });
    assert_eq!(read(&ui, "", "height"), None, "the prompt writes it (`Frame::prompt`)");
}
