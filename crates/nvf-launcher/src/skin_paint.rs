//! A style's drawing beside the buttons (docs/design/launcher-custom-themes.md, "Phase 4") [design]:
//! the bars' art, the frame round the bottom bar's message, and words that stand on art. Without a
//! style each of these draws what the launcher draws by itself.

use crate::button_look::{cut_alpha, CUT_RATIO};
use crate::readable::{over, panel_fill, scanlined};
use crate::skin::{worn, Art};
use crate::skin_geometry::{nine_slice, ResolvedMetrics};
use crate::theme;
use eframe::egui::{self, Color32, Rect, Ui};

/// The bottom bar's height when the player set none, and what a double click on its edge sets.
pub const BAR_DEFAULT: f32 = 56.0;
/// The heights the player can drag the bottom bar to.
const BAR_RANGE: (f32, f32) = (48.0, 160.0);
/// The least width of the frame round the bottom bar's message.
const MESSAGE_MIN: f32 = 80.0;
/// How far that frame stays from the bar's top and bottom.
const MESSAGE_EDGE: f32 = 6.0;
/// The least height of the bottom bar's buttons.
const BUTTON_MIN: f32 = 36.0;

/// The sizes the style in use gives the window this frame.
pub fn metrics(ui: &Ui) -> Option<ResolvedMetrics> {
    let w = worn(ui)?;
    Some(w.metrics.resolve_for_window(ui.ctx().content_rect().size(), w.art("warning_plate").is_some()))
}

/// Draws `art` over `rect`.
pub fn part(ui: &Ui, art: &Art, rect: Rect) {
    let mut mesh = egui::Mesh::with_texture(art.texture.id());
    for q in nine_slice(rect, art.size, art.insets, (1.0, 1.0), art.density, ui.ctx().pixels_per_point(), art.edge) {
        mesh.add_rect_with_uv(q.rect, q.uv, Color32::WHITE);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Draws the part `key` over the whole bar whose content `ui` is.
pub fn dress(ui: &Ui, key: &str) {
    if let Some(art) = worn(ui).as_ref().and_then(|w| w.art(key)) {
        // A panel clips its content to all of itself, its margins too.
        part(ui, art, ui.clip_rect());
    }
}

/// The colour for words that stand on `art` with nothing round them, and how solid (out of 255) the
/// backing of `fill` behind them is: `wish`, unless `other` needs less of it.
pub fn inks(art: &Art, fill: Color32, wish: Color32, other: Color32) -> (Color32, u8) {
    let (dark, light) = art.range.over(fill);
    let (a, b) = (backing(dark, light, fill, wish), backing(dark, light, fill, other));
    if b < a { (other, b) } else { (wish, a) }
}

/// The least backing of `fill` that keeps `ink` readable on art showing `dark` to `light`, in a
/// theme with scanlines also under strong ones.
fn backing(dark: Color32, light: Color32, fill: Color32, ink: Color32) -> u8 {
    let least = cut_alpha(dark, light, fill, ink);
    if !theme::p().scanlines {
        return least;
    }
    let brighter = |c: Color32| theme::luminance(c) > theme::luminance(ink);
    let ok = |a: u8| {
        [dark, light].into_iter().all(|back| {
            let c = if a == 0 { back } else { over(back, fill, a) };
            (a == 0 || brighter(c) == brighter(fill)) && theme::contrast(ink, c) >= CUT_RATIO && scanlined(ink, c, theme::Scanlines::Strong.alpha()) >= CUT_RATIO
        })
    };
    (least..=255).find(|&a| ok(a)).unwrap_or(255)
}

/// Runs `add` with a backing of `fill` at `alpha` behind what it draws.
pub fn legible<R>(ui: &mut Ui, fill: Color32, alpha: u8, add: impl FnOnce(&mut Ui) -> R) -> R {
    match alpha {
        0 => add(ui),
        _ => theme::behind(ui, panel_fill(fill, alpha), add),
    }
}

/// Runs `add` with the colour its words take on the part `key` ([`inks`]), over the backing they need
/// there. Without that part: with `wish`.
pub fn words<R>(ui: &mut Ui, key: &str, fill: Color32, wish: Color32, other: Color32, add: impl FnOnce(&mut Ui, Color32) -> R) -> R {
    let (ink, alpha) = worn(ui).as_ref().and_then(|w| w.art(key)).map_or((wish, 0), |art| inks(art, fill, wish, other));
    legible(ui, fill, alpha, |ui| add(ui, ink))
}

/// The bottom bar's height: the player's own, or the style's while the player's is the default.
pub fn bar_height(saved: f32, style: Option<f32>) -> f32 {
    match style {
        Some(h) if saved == BAR_DEFAULT => h,
        _ => saved.clamp(BAR_RANGE.0, BAR_RANGE.1),
    }
}

/// The height a drag of the bar's edge by `up` points gives a bar now `shown` high. With a style it
/// steps over what would be saved as the default (whole points), which stands for the style's height.
pub fn dragged(shown: f32, up: f32, style: Option<f32>) -> f32 {
    let h = (shown + up).clamp(BAR_RANGE.0, BAR_RANGE.1);
    match style {
        Some(_) if (h - BAR_DEFAULT).abs() <= 0.5 => BAR_DEFAULT + if up < 0.0 { -1.0 } else { 1.0 },
        _ => h,
    }
}

/// The panel of a bar (`theme`'s frame round it is `plain`) as the part `key` needs it: without the
/// lines the launcher draws at its edges, which would cross the art.
pub fn bar(ui: &Ui, key: &str, panel: egui::Panel, plain: egui::Frame) -> egui::Panel {
    match worn(ui).as_ref().and_then(|w| w.art(key)) {
        Some(_) => panel.show_separator_line(false).frame(plain.stroke(egui::Stroke::NONE)),
        None => panel.frame(plain),
    }
}

/// Lays `add` out in one row, in the middle of the height there is when `fill` (a style's bar is
/// higher than its row), else as `Ui::horizontal` does.
pub fn row<R>(ui: &mut Ui, fill: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    if !fill {
        return ui.horizontal(add).inner;
    }
    let size = ui.available_size_before_wrap();
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), add).inner
}

/// Lays `add` out in a column, in the middle of the height there is when `fill`. Its height is that
/// of the frame before.
pub fn column<R>(ui: &mut Ui, fill: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    if !fill {
        return ui.vertical(add).inner;
    }
    let id = ui.scope_id().with("skin-column");
    let room = ui.available_height();
    let before: Option<f32> = ui.data(|d| d.get_temp(id));
    ui.vertical(|ui| {
        ui.add_space(before.map_or(0.0, |h| ((room - h) / 2.0).max(0.0)));
        let r = ui.vertical(add);
        let h = r.response.rect.height();
        if before != Some(h) {
            ui.data_mut(|d| d.insert_temp(id, h));
            ui.ctx().request_repaint();
        }
        r.inner
    })
    .inner
}

/// Where the frame round the bottom bar's message goes: in `bar` between `left` and `right`. None
/// when it would be narrower than [`MESSAGE_MIN`].
pub fn message_room(bar: Rect, left: f32, right: f32) -> Option<Rect> {
    let room = Rect::from_min_max(egui::pos2(left, bar.top() + MESSAGE_EDGE), egui::pos2(right, bar.bottom() - MESSAGE_EDGE));
    (room.is_finite() && room.is_positive() && room.width() >= MESSAGE_MIN).then_some(room)
}

/// Draws the frame round the bottom bar's message in what the row has left of the bar `whole`, and
/// says where its words go. None: the style has no such frame, or there is no room for it.
pub fn message_frame(ui: &Ui, whole: Rect) -> Option<Rect> {
    let w = worn(ui)?;
    let art = w.art("message_frame")?;
    let left = ui.available_rect_before_wrap();
    let room = message_room(whole, left.left(), left.right())?;
    part(ui, art, room);
    let px = |v: u32| v as f32 / f32::from(art.density.max(1));
    Some(Rect::from_min_max(room.min + egui::vec2(px(art.text.left), px(art.text.top)), room.max - egui::vec2(px(art.text.right), px(art.text.bottom))))
}

/// How high the bottom bar's buttons are: `room`, or less where the window is so narrow that they
/// would not fit into `width` beside each other. `ratio`: their widths together, in heights.
pub fn button_height(room: f32, width: f32, ratio: f32) -> f32 {
    room.min((width / ratio).max(BUTTON_MIN))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::{self, tests as skins};
    use crate::skin_geometry::{EdgeMode, Insets};
    use crate::theme::THEMES;
    use crate::theme_picture::Range;
    use eframe::egui::{pos2, vec2, Shape};
    use std::rc::Rc;

    fn grey(lo: u8, hi: u8) -> Range {
        Range { lo: [lo; 3], hi: [hi; 3], alpha_lo: 255, alpha_hi: 255 }
    }

    fn art(range: Range) -> Art {
        let texture = egui::Context::default().load_texture("a", egui::ColorImage::filled([4, 4], Color32::WHITE), Default::default());
        Art { texture, size: [4, 4], insets: Insets::ZERO, text: Insets::ZERO, edge: EdgeMode::Stretch, density: 1, range }
    }

    /// A style with one bar whose middle is `v`.
    fn bar_of(v: u8) -> (Rc<skin::Worn>, egui::Context) {
        let json = r#"{"format":1,"author":"A","metrics":{"top_bar_height":88},"top_bar":{"file":"b.png","insets":[4,4,4,4]}}"#;
        let (s, ctx) = skins::load(skins::styles(&[("s", json, &[("b.png", skins::framed(40, 20, 4, v))])]), "s");
        (s.worn().expect("it loads"), ctx)
    }

    /// The shapes of a frame with a 1000 x 60 bar.
    fn frame(ctx: &egui::Context, worn: Option<Rc<skin::Worn>>, add: impl Fn(&mut Ui)) -> Vec<Shape> {
        skin::set(worn);
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0))), ..Default::default() };
        let out = ctx.run_ui(raw, |ui| {
            egui::Panel::top("bar").exact_size(60.0).show_separator_line(false).frame(egui::Frame::new().inner_margin(8)).show(ui, |ui| add(ui));
        });
        skin::set(None);
        let shapes = out.shapes.iter().map(|c| c.shape.clone()).filter(seen).collect();
        out.drop_without_applying_deltas();
        shapes
    }

    /// Not a placeholder, nor the box of a `Frame` without a fill and a line.
    fn seen(s: &Shape) -> bool {
        !matches!(s, Shape::Noop) && !matches!(s, Shape::Rect(r) if r.fill == Color32::TRANSPARENT && r.stroke.is_empty())
    }

    fn label(ui: &mut Ui, ink: Color32) {
        ui.label(egui::RichText::new("Launcher").color(ink));
    }

    #[test]
    fn without_a_style_the_bars_draw_as_before() {
        let p = theme::builtin("mojave").palette;
        theme::set_palette(p);
        let ctx = egui::Context::default();
        let ours = frame(&ctx, None, |ui| {
            assert!(metrics(ui).is_none());
            dress(ui, "top_bar");
            words(ui, "top_bar", p.panel, p.weak, p.text, label);
        });
        let plain = frame(&egui::Context::default(), None, |ui| label(ui, p.weak));
        assert_eq!(format!("{ours:?}"), format!("{plain:?}"));
        assert_eq!(bar_height(BAR_DEFAULT, None), BAR_DEFAULT);
    }

    #[test]
    fn a_bar_is_covered_by_its_art() {
        let (worn, ctx) = bar_of(20);
        let id = worn.art("top_bar").unwrap().texture.id();
        let shapes = frame(&ctx, Some(worn), |ui| {
            assert_eq!(metrics(ui).map(|m| m.top_bar_height), Some(88.0));
            dress(ui, "top_bar");
            dress(ui, "side_bar");
            words(ui, "top_bar", Color32::BLACK, Color32::WHITE, Color32::WHITE, label);
        });
        let [Shape::Mesh(mesh), Shape::Text(_)] = &shapes[..] else { panic!("the art, then the words: {shapes:?}") };
        assert_eq!(mesh.texture_id, id);
        assert_eq!(mesh.calc_bounds(), Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 60.0)), "its margins too");
    }

    #[test]
    fn a_dressed_bar_has_no_lines_of_the_launchers_own() {
        let bars = |worn: Option<(Rc<skin::Worn>, egui::Context)>| {
            let (worn, ctx) = worn.map_or_else(|| (None, egui::Context::default()), |(w, c)| (Some(w), c));
            skin::set(worn);
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0))), ..Default::default() };
            let out = ctx.run_ui(raw, |ui| {
                let plain = egui::Frame::new().inner_margin(8).stroke(egui::Stroke::new(1.0, Color32::RED));
                bar(ui, "top_bar", egui::Panel::top("bar").exact_size(60.0), plain).show(ui, |ui| dress(ui, "top_bar"));
            });
            skin::set(None);
            let n = out.shapes.iter().filter(|c| seen(&c.shape) && !matches!(c.shape, Shape::Mesh(_))).count();
            out.drop_without_applying_deltas();
            n
        };
        assert_eq!(bars(None), 2, "the frame's line and egui's own");
        assert_eq!(bars(Some(bar_of(20))), 0);
    }

    #[test]
    fn a_row_and_its_column_stand_in_the_middle_of_a_high_bar() {
        let ctx = egui::Context::default();
        let run = |fill: bool| {
            let mut at = (Rect::NOTHING, Rect::NOTHING);
            for _ in 0..3 {
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0))), ..Default::default() };
                let out = ctx.run_ui(raw, |ui| {
                    egui::Panel::top("bar").exact_size(100.0).show_separator_line(false).frame(egui::Frame::new()).show(ui, |ui| {
                        row(ui, fill, |ui| {
                            at.0 = ui.allocate_exact_size(vec2(44.0, 44.0), egui::Sense::hover()).0;
                            column(ui, fill, |ui| at.1 = ui.allocate_exact_size(vec2(90.0, 30.0), egui::Sense::hover()).0);
                        });
                    });
                });
                out.drop_without_applying_deltas();
            }
            at
        };
        let (logo, words) = run(true);
        assert!((logo.center().y - 50.0).abs() <= 1.0 && (words.center().y - 50.0).abs() <= 1.0, "{logo:?} {words:?}");
        let (logo, words) = run(false);
        assert_eq!((logo.top(), words.top()), (0.0, 0.0), "without a style they stand at the top");
    }

    #[test]
    fn text_on_a_bar_is_backed_only_as_needed() {
        let p = theme::builtin("mojave").palette;
        theme::set_palette(p);
        let backing = |v| {
            let (worn, ctx) = bar_of(v);
            let shapes = frame(&ctx, Some(worn), |ui| words(ui, "top_bar", p.panel, p.text, p.text, label));
            let text = shapes.iter().find(|s| matches!(s, Shape::Text(_))).expect("the words").visual_bounding_rect();
            fn rects(s: &Shape, out: &mut Vec<Rect>) {
                match s {
                    Shape::Rect(r) => out.push(r.rect),
                    Shape::Vec(v) => v.iter().for_each(|s| rects(s, out)),
                    _ => {}
                }
            }
            let mut found = Vec::new();
            shapes.iter().for_each(|s| rects(s, &mut found));
            (text, found)
        };
        assert!(backing(20).1.is_empty(), "dark art reads by itself");
        let (text, found) = backing(150);
        let [one] = found[..] else { panic!("one backing: {found:?}") };
        assert!(one.contains_rect(text) && one.width() < text.width() + 20.0, "{one:?} behind {text:?}");
    }

    #[test]
    fn text_on_any_bar_reads_in_every_theme() {
        for t in THEMES {
            let p = t.palette;
            theme::set_palette(p);
            for range in [grey(0, 0), grey(20, 60), grey(60, 110), grey(90, 170), grey(0, 255), grey(200, 255)] {
                let a = art(range);
                for (wish, other) in [(p.accent_text, p.text), (p.weak, p.text), (p.good, p.good), (p.bad, p.bad)] {
                    let (ink, alpha) = inks(&a, p.panel, wish, other);
                    assert!(ink == wish || ink == other);
                    let (dark, light) = range.over(p.panel);
                    for back in [dark, light] {
                        let c = if alpha == 0 { back } else { crate::readable::over(back, p.panel, alpha) };
                        let ratio = theme::contrast(ink, c);
                        assert!(ratio >= 4.5, "{}: {ratio} for {ink:?} on {range:?} at {alpha}", t.id);
                        if p.scanlines {
                            let ratio = crate::readable::scanlined(ink, c, theme::Scanlines::Strong.alpha());
                            assert!(ratio >= 4.5, "{}: {ratio} under strong lines for {ink:?} on {range:?} at {alpha}", t.id);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn words_take_the_colour_that_needs_less_backing() {
        let p = theme::builtin("mojave").palette;
        theme::set_palette(p);
        let dim = Color32::from_gray(110);
        let a = art(grey(50, 60));
        assert_eq!(inks(&a, p.panel, dim, p.text), (p.text, 0));
        assert_eq!(inks(&a, p.panel, p.text, dim), (p.text, 0));
        // With nothing between them it is the one asked for.
        assert_eq!(inks(&art(grey(0, 5)), p.panel, p.gold, p.text).0, p.gold);
    }

    #[test]
    fn bar_height_follows_the_style_only_from_the_default() {
        assert_eq!(bar_height(BAR_DEFAULT, Some(72.0)), 72.0);
        for own in [48.0, 55.0, 57.0, 72.0, 160.0] {
            assert_eq!(bar_height(own, Some(72.0)), own);
        }
        // A bar dragged through the default, a point or less at a time, never jumps to the style's height.
        for step in [1.0, 0.75, 0.3] {
            let mut saved = BAR_DEFAULT;
            let mut shown = bar_height(saved, Some(72.0));
            while shown > 48.0 {
                saved = dragged(shown, -step, Some(72.0));
                let next = bar_height(saved, Some(72.0));
                assert!(next < shown && next > shown - 2.5, "down from {shown} to {next}");
                shown = next;
            }
            while shown < 160.0 {
                saved = dragged(shown, step, Some(72.0));
                let next = bar_height(saved, Some(72.0));
                assert!(next > shown && next < shown + 2.5, "up from {shown} to {next}");
                shown = next;
            }
        }
        // Without a style it moves as it did.
        assert_eq!(dragged(57.0, -1.0, None), 56.0);
        assert_eq!((dragged(50.0, -9.0, None), dragged(150.0, 90.0, Some(72.0))), (48.0, 160.0));
    }

    #[test]
    fn no_message_frame_without_room() {
        let bar = Rect::from_min_max(pos2(0.0, 500.0), pos2(900.0, 572.0));
        assert_eq!(message_room(bar, 100.0, 179.0), None);
        assert_eq!(message_room(bar, 400.0, 100.0), None, "never inside out");
        assert_eq!(message_room(bar, f32::NAN, 400.0), None);
        assert_eq!(message_room(bar, 100.0, 180.0), Some(Rect::from_min_max(pos2(100.0, 506.0), pos2(180.0, 566.0))));
    }

    #[test]
    fn the_message_frame_fills_what_the_buttons_leave() {
        let json = r#"{"format":1,"author":"A","message_frame":{"file":"b.png","insets":[4,4,4,4],"text":[10,5,12,5]}}"#;
        let (s, ctx) = skins::load(skins::styles(&[("s", json, &[("b.png", skins::framed(40, 20, 4, 9))])]), "s");
        let run = |worn: Option<Rc<skin::Worn>>, button: f32| {
            let words = std::cell::Cell::new(None);
            let shapes = frame(&ctx, worn, |ui| {
                let whole = ui.clip_rect();
                row(ui, true, |ui| {
                    ui.allocate_exact_size(vec2(100.0, 20.0), egui::Sense::hover());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.allocate_exact_size(vec2(button, 30.0), egui::Sense::hover());
                        words.set(message_frame(ui, whole));
                    });
                });
            });
            (words.get(), shapes)
        };
        let gap = egui::style::Spacing::default().item_spacing.x;
        let (words, shapes) = run(s.worn(), 300.0);
        let [Shape::Mesh(mesh)] = &shapes[..] else { panic!("the frame alone: {shapes:?}") };
        // The bar is 1000 x 60 with a margin of 8; the frame ends a gap before what is beside it.
        let frame = Rect::from_min_max(pos2(108.0 + gap, 6.0), pos2(692.0 - gap, 54.0));
        assert_eq!(mesh.calc_bounds(), frame);
        assert_eq!(words, Some(Rect::from_min_max(pos2(frame.left() + 10.0, 11.0), pos2(frame.right() - 12.0, 49.0))));
        // No room, no such part, no style: nothing.
        for (worn, button) in [(s.worn(), 820.0), (Some(bar_of(20).0), 300.0), (None, 300.0)] {
            let (words, shapes) = run(worn, button);
            assert!(words.is_none() && shapes.is_empty(), "{shapes:?}");
        }
    }

    #[test]
    fn the_buttons_fit_a_narrow_window() {
        // Continue, Play Co-Op, Main menu and the save's picture.
        let all = 4.8 + 3.3 + 3.3 + 1.7;
        assert_eq!(button_height(60.0, 1200.0, all), 60.0);
        let narrow = button_height(60.0, 660.0, all);
        assert!(narrow * all <= 660.0 && narrow > 48.0, "{narrow}");
        assert_eq!(button_height(60.0, 100.0, all), BUTTON_MIN);
        assert_eq!(button_height(30.0, 1200.0, all), 30.0);
    }
}
