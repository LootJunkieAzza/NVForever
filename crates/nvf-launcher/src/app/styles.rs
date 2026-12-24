//! The launcher's styles in the window (docs/design/launcher-custom-themes.md, "Phase 4"): the setting
//! that names one, its rows in the theme dropdown, and what the window wears this frame.

use super::*;
use super::themes::CLOSE_EDITOR;
use crate::skin::{self, BuiltIn, Trouble, STYLES};

/// `[Launcher] Style`: the id of the style in use. Apart from `Theme`: picking one leaves the other.
pub(super) const STYLE_KEY: &str = "Style";

/// The style `NVForever.ini` names; none when the key is missing or empty or names none of `styles`.
fn style_id(ini: &str, styles: &[BuiltIn]) -> Option<&'static str> {
    let id = ini_get(ini, LAUNCHER, STYLE_KEY)?;
    styles.iter().find(|s| s.id.eq_ignore_ascii_case(id.trim())).map(|s| s.id)
}

/// Why a style is not shown, for the player.
fn trouble_text(t: Trouble) -> &'static str {
    match t {
        Trouble::Unreadable => "Not shown: its pictures could not be read.",
        Trouble::StoppedLastTime => "Off because the launcher stopped while loading it. Click to try again.",
    }
}

fn made_by(style: &BuiltIn) -> String {
    match style.author() {
        Some(author) => format!("by {author}"),
        None => "by NVForever".to_string(),
    }
}

/// A style row's hover text.
fn style_hover(style: &BuiltIn, ticked: bool, trouble: Option<Trouble>) -> String {
    let mut text = format!("Style {}\nMade to match {}", made_by(style), theme::builtin(style.made_for).name);
    if let Some(t) = trouble {
        text = format!("{text}\n{}", trouble_text(t));
    } else if ticked {
        text.push_str("\nClick again to turn it off");
    }
    text
}

/// The dropdown's styles: a tick box each, at most one of them ticked. `on` is the style the INI
/// names, `trouble` why that one is not shown (it has no tick then, and a click tries it again).
/// Answers a click: the style picked, or none when the ticked one was clicked.
pub(super) fn style_rows(ui: &mut egui::Ui, styles: &'static [BuiltIn], on: Option<&str>, editing: bool, trouble: Option<Trouble>) -> Option<Option<&'static str>> {
    if styles.is_empty() {
        return None;
    }
    let mut picked = None;
    ui.separator();
    ui.label(RichText::new("Styles").small().color(theme::p().weak));
    ui.add_enabled_ui(!editing, |ui| {
        for s in styles {
            let trouble = trouble.filter(|_| on == Some(s.id));
            let ticked = on == Some(s.id) && trouble.is_none();
            let mut tick = ticked;
            if ui.checkbox(&mut tick, s.name).on_hover_text(style_hover(s, ticked, trouble)).on_disabled_hover_text(CLOSE_EDITOR).clicked() {
                picked = Some((!ticked).then_some(s.id));
            }
        }
    });
    picked
}

/// Whether the theme's own pictures rest: a style is worn. Not while the editor's Show is on, which
/// draws the draft as it is, without the style.
fn rests(worn: bool, show: bool) -> bool {
    worn && !show
}

impl App {
    /// The style the INI names.
    pub(super) fn style_named(&self) -> Option<&'static str> {
        style_id(&self.ini_text, STYLES)
    }

    /// Picks a style, or turns it off, and writes that to the INI.
    pub(super) fn use_style(&mut self, id: Option<&'static str>) {
        self.save_theme_key(STYLE_KEY, id.unwrap_or_default());
        self.style_retry = id.is_some();
    }

    /// Whether the window wears a style this frame.
    pub(super) fn styled(&self) -> bool {
        rests(self.skins.worn().is_some(), self.themes.editor.as_ref().is_some_and(|e| e.show))
    }

    /// Once per frame, before anything is drawn: reads the style wanted and gives the window what
    /// it wears.
    pub(super) fn styles(&mut self, ctx: &egui::Context) {
        let retry = std::mem::take(&mut self.style_retry);
        self.skins.want(self.style_named(), &theme::active(), self.home.as_ref().map(|h| h.root.as_path()), retry, ctx);
        self.skins.poll(ctx);
        let worn = self.skins.worn().filter(|_| self.styled());
        // The colours belong to the pictures: both change in the same frame.
        theme::set_worn_colours(worn.as_ref().and_then(|w| w.colours));
        skin::set(worn);
    }

    /// The closed dropdown's words about the style in use.
    pub(super) fn style_note(&self) -> Option<String> {
        let id = self.style_named()?;
        let style = STYLES.iter().find(|s| s.id == id)?;
        let line = format!("Style: {} {}", style.name, made_by(style));
        Some(match self.skins.trouble() {
            Some(t) => format!("{line}\n{}", trouble_text(t)),
            None => line,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::themes::{dropdown, theme_box, Dropdown};

    static TWO: [BuiltIn; 2] = [
        BuiltIn { id: "riveted", name: "Riveted Metal", made_for: "mojave", json: r#"{"format":1,"author":"Certified Unlucky"}"#, pictures: &[] },
        BuiltIn { id: "atomic", name: "Atomic Radio", made_for: "mojave", json: r#"{"format":1,"author":"Certified Unlucky"}"#, pictures: &[] },
    ];
    static THREE: [BuiltIn; 3] = [
        BuiltIn { id: "a", name: "Riveted Metal", made_for: "mojave", json: "{}", pictures: &[] },
        BuiltIn { id: "b", name: "Atomic Radio", made_for: "mojave", json: "{}", pictures: &[] },
        BuiltIn { id: "c", name: "Desert Dusk", made_for: "mojave", json: "{}", pictures: &[] },
    ];

    /// What a frame drew: its words with their places, and how many ticks.
    #[derive(Default)]
    struct Drawn {
        words: Vec<(String, egui::Rect)>,
        ticks: usize,
    }

    fn collect(s: &egui::Shape, out: &mut Drawn) {
        match s {
            egui::Shape::Text(t) => out.words.push((t.galley.text().to_string(), s.visual_bounding_rect())),
            egui::Shape::Path(_) => out.ticks += 1,
            egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }

    fn frame<R>(ctx: &egui::Context, events: Vec<egui::Event>, add: impl Fn(&mut egui::Ui) -> R) -> (R, Drawn) {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 560.0));
        let mut got = None;
        let out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), focused: true, events, ..Default::default() }, |ui| got = Some(add(ui)));
        let mut drawn = Drawn::default();
        out.shapes.iter().for_each(|c| collect(&c.shape, &mut drawn));
        out.drop_without_applying_deltas();
        (got.expect("the frame ran"), drawn)
    }

    /// Clicks `word` among the style rows and says what the rows answered.
    fn click(word: &str, on: Option<&str>, editing: bool, trouble: Option<Trouble>) -> Option<Option<&'static str>> {
        let ctx = egui::Context::default();
        let rows = |ui: &mut egui::Ui| style_rows(ui, &TWO, on, editing, trouble);
        let (_, drawn) = frame(&ctx, Vec::new(), rows);
        let at = drawn.words.iter().find(|(w, _)| w == word).unwrap_or_else(|| panic!("no {word:?} in {:?}", drawn.words)).1.center();
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(&ctx, vec![egui::Event::PointerMoved(at)], rows);
        frame(&ctx, vec![press(true)], rows);
        frame(&ctx, vec![press(false)], rows).0
    }

    #[test]
    fn the_ini_names_a_style() {
        let id = |ini: &str| style_id(ini, &TWO);
        assert_eq!(id(""), None);
        assert_eq!(id("[Launcher]\nTheme=mojave\n"), None);
        assert_eq!(id("[Launcher]\nStyle=\n"), None);
        assert_eq!(id("[Launcher]\nStyle=chrome\n"), None);
        assert_eq!(id("[Other]\nStyle=riveted\n"), None);
        assert_eq!(id("[Launcher]\nStyle=riveted\n"), Some("riveted"));
        assert_eq!(id("[Launcher]\nStyle=  RiveTed \n"), Some("riveted"));
    }

    #[test]
    fn picking_a_style_leaves_the_theme() {
        let ini = "[Launcher]\nTheme=custom:Pink\nScanlines=1\n";
        let styled = ini_set(ini, LAUNCHER, STYLE_KEY, "atomic");
        assert_eq!(style_id(&styled, &TWO), Some("atomic"));
        assert_eq!(ini_get(&styled, LAUNCHER, "Theme").as_deref(), Some("custom:Pink"));
        let themed = ini_set(&styled, LAUNCHER, "Theme", "phosphor");
        assert_eq!(style_id(&themed, &TWO), Some("atomic"));
        let off = ini_set(&themed, LAUNCHER, STYLE_KEY, "");
        assert_eq!(style_id(&off, &TWO), None);
        assert_eq!(ini_get(&off, LAUNCHER, "Theme").as_deref(), Some("phosphor"));
    }

    #[test]
    fn the_group_is_hidden_without_styles() {
        let ctx = egui::Context::default();
        let (_, none) = frame(&ctx, Vec::new(), |ui| style_rows(ui, &[], None, false, None));
        assert!(none.words.is_empty(), "{:?}", none.words);
        let (_, two) = frame(&ctx, Vec::new(), |ui| style_rows(ui, &TWO, None, false, None));
        let words: Vec<&str> = two.words.iter().map(|(w, _)| w.as_str()).collect();
        assert_eq!(words, ["Styles", "Riveted Metal", "Atomic Radio"]);
    }

    #[test]
    fn one_row_is_ticked_and_clicking_it_turns_it_off() {
        let ticks = |on, trouble| frame(&egui::Context::default(), Vec::new(), |ui| style_rows(ui, &TWO, on, false, trouble)).1.ticks;
        assert_eq!(ticks(None, None), 0);
        assert_eq!(ticks(Some("riveted"), None), 1);
        assert_eq!(click("Riveted Metal", Some("riveted"), false, None), Some(None));
        assert_eq!(click("Atomic Radio", Some("riveted"), false, None), Some(Some("atomic")));
        assert_eq!(click("Riveted Metal", None, false, None), Some(Some("riveted")));
        // One that is off because of a trouble has no tick, and a click tries it again.
        assert_eq!(ticks(Some("riveted"), Some(Trouble::StoppedLastTime)), 0);
        assert_eq!(click("Riveted Metal", Some("riveted"), false, Some(Trouble::StoppedLastTime)), Some(Some("riveted")));
        // The open theme editor holds styles as it holds themes.
        assert_eq!(click("Atomic Radio", Some("riveted"), true, None), None);
    }

    #[test]
    fn a_row_says_who_made_it() {
        assert_eq!(style_hover(&TWO[0], false, None), "Style by Certified Unlucky\nMade to match Mojave amber");
        assert_eq!(style_hover(&TWO[0], true, None), "Style by Certified Unlucky\nMade to match Mojave amber\nClick again to turn it off");
        for t in [Trouble::Unreadable, Trouble::StoppedLastTime] {
            let said = style_hover(&TWO[0], false, Some(t));
            assert!(said.starts_with("Style by Certified Unlucky") && said.lines().count() == 3, "{said}");
        }
    }

    #[test]
    fn a_style_rests_only_for_the_editors_show() {
        assert!(!rests(false, false) && !rests(false, true));
        assert!(rests(true, false), "the theme's own pictures rest under a style");
        assert!(!rests(true, true), "Show draws the draft as it is");
    }

    /// All of the open dropdown fits under the tallest top bar at the smallest window there is
    /// (src/main.rs), however many themes the player has.
    #[test]
    fn the_dropdown_fits_the_smallest_window() {
        let customs: Vec<(String, String, String)> = (0..40).map(|i| (format!("custom:{i}"), format!("Theme {i}"), String::new())).collect();
        for t in theme::THEMES {
            let height = theme::scoped(&egui::Context::default(), t.palette, || {
                let ctx = egui::Context::default();
                theme::apply(&ctx);
                let view = Dropdown { styles: &THREE, style: Some("a"), trouble: None, editing: false, in_use: "custom:1", customs: &customs, editable: Some(("Theme 1", t)) };
                let draw = |ui: &mut egui::Ui| {
                    ui.scope(|ui| {
                        ui.set_max_width(160.0);
                        let mut lines = theme::Scanlines::Strong;
                        dropdown(ui, &view, &mut lines);
                    })
                    .response
                    .rect
                    .height()
                };
                frame(&ctx, Vec::new(), draw);
                frame(&ctx, Vec::new(), draw).0 + ctx.global_style().spacing.menu_margin.sum().y
            });
            assert!((200.0..=560.0 - 88.0).contains(&height), "{}: {height}", t.id);
        }
    }

    /// The list opens as tall as what is in it: Edit and the way back at its end show without scrolling.
    #[test]
    fn the_opened_dropdown_shows_its_last_line() {
        let customs: Vec<(String, String, String)> = (0..5).map(|i| (format!("custom:{i}"), format!("Theme {i}"), String::new())).collect();
        for t in theme::THEMES {
            let drawn = theme::scoped(&egui::Context::default(), t.palette, || {
                let ctx = egui::Context::default();
                theme::apply(&ctx);
                let view = Dropdown { styles: &THREE, style: None, trouble: None, editing: false, in_use: "custom:1", customs: &customs, editable: Some(("Theme 1", t)) };
                let draw = |ui: &mut egui::Ui| {
                    let mut lines = theme::Scanlines::Strong;
                    theme_box("Theme 1", 130.0).show_ui(ui, |ui| dropdown(ui, &view, &mut lines)).response.rect.center()
                };
                let at = frame(&ctx, Vec::new(), draw).0;
                let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
                frame(&ctx, vec![egui::Event::PointerMoved(at)], draw);
                frame(&ctx, vec![press(true)], draw);
                frame(&ctx, vec![press(false)], draw);
                frame(&ctx, Vec::new(), draw);
                frame(&ctx, Vec::new(), draw).1
            });
            let back = format!("Back to {}", t.name);
            assert!(drawn.words.iter().any(|(w, _)| *w == back), "{}: no {back:?} in {:?}", t.id, drawn.words);
        }
    }
}
