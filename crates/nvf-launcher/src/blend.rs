//! How a theme and a style go together (docs/design/launcher-custom-themes.md, "Phase 4"): a light
//! theme takes on the paper and the accent of the style that is worn, a dark one gives the style its
//! own colours, as the style's `skin.json` says. Colours in, colours out; pictures in, pictures out.
//! The numbers are judged by eye on pictures of the window [design].

use crate::custom_theme::parse_hex;
use crate::readable::{self, lab, rgb, Lab};
use crate::skin::inks_of;
use crate::theme::{self, contrast, Field, Palette};
use eframe::egui::Color32;
use serde_json::{Map, Value};

/// The contrast bent words keep: a little over the table's [`readable::TEXT`].
const WORDS: f32 = 5.0;

/// What gives way in a light theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    /// The theme: it takes on the style's paper and accent.
    Theme,
    /// Both, each half of the way.
    Both,
}

/// The `"blend"` of a style.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blend {
    pub light: Light,
    paper: Color32,
    accent: Color32,
    /// Words for a light theme, in the order of [`crate::skin::Ink`]'s fields, for a style that has none
    /// of its own in every theme.
    pub ink: Option<[Color32; 6]>,
    play: Play,
    /// How far in from the left and from the top the page's edges begin to darken, in the picture's pixels.
    shade: [f32; 2],
}

/// How Play's picture tells its face from the metal round it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Play {
    /// The face's OKLab lightness.
    light: f32,
    /// The width of the frame in pixels; without it the face is what has a strong colour.
    frame: Option<f32>,
}

impl Blend {
    /// The `"blend"` in `skin`. `Err`: it is there, but not whole.
    pub fn of(skin: &Map<String, Value>) -> Result<Option<Blend>, ()> {
        let Some(blend) = skin.get("blend") else { return Ok(None) };
        let blend = blend.as_object().ok_or(())?;
        let word = |key: &str| blend.get(key).and_then(Value::as_str).ok_or(());
        let colour = |key: &str| word(key).and_then(|s| parse_hex(s).ok_or(()));
        let number = |v: &Value| v.as_f64().map(|n| n as f32).ok_or(());
        let light = match word("light")? {
            "theme" => Light::Theme,
            "both" => Light::Both,
            _ => return Err(()),
        };
        // In a dark theme only the style gives way.
        if word("dark")? != "style" {
            return Err(());
        }
        let play = blend.get("play").ok_or(())?;
        let play = Play { light: play.get("light").ok_or(()).and_then(number)?, frame: play.get("frame").map(number).transpose()? };
        let shade: &[Value; 2] = blend.get("shade").and_then(Value::as_array).and_then(|a| a.as_slice().try_into().ok()).ok_or(())?;
        let shade = [number(&shade[0])?, number(&shade[1])?];
        let ink = inks_of(blend, ["text", "weak", "accent", "good", "bad", "plate"])?;
        Ok(Some(Blend { light, paper: colour("paper")?, accent: colour("accent")?, ink, play, shade }))
    }

    /// How far a light theme goes towards the style (0 to 1).
    fn way(&self) -> f32 {
        match self.light {
            Light::Theme => 1.0,
            Light::Both => 0.5,
        }
    }

    /// The colours the theme `p` is drawn in while the style is worn.
    pub fn colours(&self, p: &Palette) -> Palette {
        if !theme::dark_text(p) {
            return *p;
        }
        let t = self.way();
        let mut q = *p;
        let (bg, paper, accent) = (lab(p.bg), lab(self.paper), lab(self.accent));
        // Every surface keeps its step from the page.
        for f in [Field::Bg, Field::Panel, Field::Card, Field::Button, Field::ButtonHover, Field::ButtonActive, Field::Selected, Field::Line] {
            let c = lab(p.get(f));
            q.set(f, rgb(mix(c, Lab { l: paper.l + (c.l - bg.l) * 0.9, ..paper }, t)));
        }
        q.selection = rgb(mix(lab(p.selection), Lab { l: paper.l - 0.12, a: paper.a + 0.01, b: paper.b + 0.03 }, t));
        for f in [Field::Gold, Field::GoldHover, Field::GoldDim, Field::GoldText, Field::AccentText] {
            let c = lab(p.get(f));
            q.set(f, rgb(mix(c, Lab { l: (c.l + accent.l) / 2.0, ..accent }, t * 0.85)));
        }
        // Words turn from black to a brown ink.
        for f in [Field::Text, Field::Weak] {
            let c = lab(p.get(f));
            q.set(f, rgb(mix(c, Lab { l: c.l, a: 0.012, b: 0.028 }, t * 0.8)));
        }
        // Then what the new grounds made hard to read gets darker.
        let grounds = [q.bg, q.panel, q.card, q.button, q.selected, q.button_hover, q.button_active, q.selection];
        let mut fit = |f: Field, on: &[Color32], least: f32| q.set(f, readable::reach(q.get(f), Color32::BLACK, on, least, p.scanlines));
        fit(Field::Text, &grounds, WORDS);
        fit(Field::Weak, &grounds[..7], WORDS);
        for f in [Field::GoldText, Field::AccentText, Field::Good, Field::Bad, Field::Winner, Field::Loser, Field::Separator] {
            fit(f, &grounds[..5], WORDS);
        }
        for f in [Field::Gold, Field::GoldDim] {
            fit(f, &grounds[..3], readable::MARK);
        }
        // One ink has to read on the accent and on its hover, whose step shrinks until one does.
        let hover = lab(q.gold_hover);
        for k in (0..=10).rev() {
            q.gold_hover = rgb(mix(lab(q.gold), hover, k as f32 / 10.0));
            q.on_gold = ink_on(q.on_gold, &[q.gold, q.gold_hover]);
            if contrast(q.on_gold, q.gold).min(contrast(q.on_gold, q.gold_hover)) >= readable::TEXT {
                break;
            }
        }
        q.on_bad = ink_on(q.on_bad, &[q.bad]);
        q
    }
}

/// `ink`, or black or white where it does not read on all of `fills`.
fn ink_on(ink: Color32, fills: &[Color32]) -> Color32 {
    if fills.iter().all(|f| contrast(ink, *f) >= readable::TEXT) { ink } else { readable::best_ink(fills) }
}

/// The colour between `x` (at 0) and `y` (at 1).
fn mix(x: Lab, y: Lab, t: f32) -> Lab {
    let of = |x: f32, y: f32| x + (y - x) * t;
    Lab { l: of(x.l, y.l), a: of(x.a, y.a), b: of(x.b, y.b) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::custom_theme::Custom;

    pub(crate) const BLOCK: &str = r##"{"light":"theme","dark":"style","paper":"#D8CBA6","accent":"#8A4A16","play":{"light":0.87,"frame":3},"shade":[20,24],
        "ink":{"text":"#F6E2BC","weak":"#E2CDA4","accent":"#FFD59F","good":"#B7D98A","bad":"#FF9E6E","plate":"#1E1B12"}}"##;

    fn of(block: &str) -> Result<Option<Blend>, ()> {
        Blend::of(serde_json::from_str::<Value>(&format!(r#"{{"blend":{block}}}"#)).unwrap().as_object().unwrap())
    }

    fn blend(light: Light) -> Blend {
        Blend { light, ..of(BLOCK).unwrap().unwrap() }
    }

    /// A theme as a player makes it from two colours.
    pub(crate) fn made(base: &'static str, background: Color32, accent: Color32) -> Palette {
        let mut t = Custom::new("made", base, theme::builtin(base).palette);
        (t.background, t.accent) = (background, accent);
        t.simple_palette().0
    }

    /// Light themes: made from two colours, and two whose every colour was picked by hand.
    pub(crate) fn light_themes() -> Vec<(&'static str, Palette)> {
        let hex = |s: &str| parse_hex(s).unwrap();
        let mut all: Vec<_> = [("white", "mojave", "#FFFFFF", "#9A4A10"), ("blue white", "classic", "#E6EEF8", "#1F5FA8"), ("parchment", "mojave", "#EFE6CF", "#8A3B12")]
            .map(|(name, base, b, a)| (name, made(base, hex(b), hex(a))))
            .into();
        let picked = |rows: [&str; 5], words: [&str; 2]| {
            let mut p = theme::builtin("mojave").palette;
            let [bg, panel, card, button, held] = rows.map(hex);
            (p.bg, p.panel, p.card, p.button, p.scanlines) = (bg, panel, card, button, false);
            for f in [Field::ButtonHover, Field::ButtonActive, Field::Selected, Field::Selection, Field::Line] {
                p.set(f, held);
            }
            (p.text, p.weak, p.bad, p.good, p.winner, p.loser) = (hex(words[0]), hex(words[1]), hex("#A01818"), hex("#1F6B2A"), hex("#1F6B2A"), hex("#7A5200"));
            (p.on_gold, p.on_bad) = (Color32::WHITE, Color32::WHITE);
            p
        };
        let accents = |mut p: Palette, a: &str| {
            for f in [Field::Gold, Field::GoldHover, Field::GoldDim, Field::GoldText, Field::AccentText, Field::Separator] {
                p.set(f, hex(a));
            }
            p
        };
        all.push(("hand-picked cream", accents(picked(["#EFE6CF", "#F5EEDC", "#FAF5E8", "#E2D6B8", "#C9B98F"], ["#2A2015", "#5C4E3A"]), "#8A3B12")));
        all.push(("hand-picked white", accents(picked(["#FFFFFF", "#F6F7F9", "#FFFFFF", "#E8EBF0", "#C5CCD8"], ["#111827", "#4B5563"]), "#1D4ED8")));
        all
    }

    /// Dark themes: the built-in ones and one a player made.
    pub(crate) fn dark_themes() -> Vec<(&'static str, Palette)> {
        let mut all: Vec<_> = theme::THEMES.iter().map(|t| (t.id, t.palette)).filter(|(_, p)| !theme::dark_text(p)).collect();
        all.push(("night blue", made("classic", Color32::from_rgb(0x0B, 0x17, 0x30), Color32::from_rgb(0x58, 0xB4, 0xFF))));
        all
    }

    #[test]
    fn a_blend_is_read_whole_or_not_at_all() {
        let b = of(BLOCK).unwrap().unwrap();
        assert_eq!((b.light, b.paper, b.play, b.shade), (Light::Theme, parse_hex("#D8CBA6").unwrap(), Play { light: 0.87, frame: Some(3.0) }, [20.0, 24.0]));
        assert_eq!(b.ink.unwrap()[5], parse_hex("#1E1B12").unwrap());
        assert_eq!(Blend::of(&Map::new()), Ok(None));
        let without = |key: &str| {
            let mut v: Value = serde_json::from_str(BLOCK).unwrap();
            assert!(v.as_object_mut().unwrap().remove(key).is_some());
            of(&v.to_string())
        };
        assert_eq!(without("ink").unwrap().unwrap().ink, None);
        for key in ["light", "dark", "paper", "accent", "play", "shade"] {
            assert_eq!(without(key), Err(()), "{key} is missing");
        }
        for (right, wrong) in [
            (r#""light":"theme""#, r#""light":"style""#),
            (r#""dark":"style""#, r#""dark":"theme""#),
            ("#D8CBA6", "paper"),
            ("#8A4A16", "rust"),
            (r#""light":0.87"#, r#""light":"bright""#),
            (r#""frame":3"#, r#""frame":"wide""#),
            ("[20,24]", "[20]"),
            ("#FF9E6E", "red"),
        ] {
            assert!(BLOCK.contains(right), "{right}");
            assert_eq!(of(&BLOCK.replace(right, wrong)), Err(()), "{wrong}");
        }
        assert_eq!(of("7"), Err(()));
    }

    #[test]
    fn dark_themes_keep_their_colours() {
        for (name, p) in dark_themes() {
            for light in [Light::Theme, Light::Both] {
                assert_eq!(blend(light).colours(&p), p, "{name}");
            }
        }
    }

    #[test]
    fn a_light_theme_takes_on_the_styles_paper_and_accent() {
        for (name, p) in light_themes() {
            let (whole, half) = (blend(Light::Theme), blend(Light::Both));
            let far = |q: &Palette| readable::distance(q.bg, whole.paper);
            assert!(far(&whole.colours(&p)) < 0.02, "{name}");
            let part = far(&half.colours(&p)) / far(&p);
            assert!((0.33..0.67).contains(&part), "{name}: {part}");
            let hue = |c: Color32| lab(c).b.atan2(lab(c).a).to_degrees();
            let off = (hue(whole.colours(&p).gold) - hue(whole.accent)).abs();
            assert!(off < 20.0, "{name}: the accent is {off} degrees off");
        }
    }

    /// Backgrounds and accents all round the hue circle, as light as a light theme can be and as dark.
    #[test]
    fn bent_colours_read_and_stay_light() {
        let mut all: Vec<(String, Palette)> = light_themes().into_iter().map(|(n, p)| (n.to_string(), p)).collect();
        for step in 0..=5 {
            for turn in 0..6 {
                for hue in 0..6 {
                    let at = |l: f32, chroma: f32, h: i32| {
                        let h = (h as f32 * 60.0).to_radians();
                        rgb(Lab { l, a: chroma * h.cos(), b: chroma * h.sin() })
                    };
                    let (b, a) = (at(0.6 + step as f32 * 0.08, 0.05, turn), at(0.35 + step as f32 * 0.08, 0.12, hue));
                    for base in ["mojave", "classic"] {
                        all.push((format!("{base} {b:?} {a:?}"), made(base, b, a)));
                    }
                }
            }
        }
        let mut seen = 0;
        for (name, p) in all.iter().filter(|(_, p)| theme::dark_text(p)) {
            seen += 1;
            for light in [Light::Theme, Light::Both] {
                let q = blend(light).colours(p);
                assert!(theme::dark_text(&q), "{name} {light:?} turned dark");
                let hard: Vec<_> = readable::misses(&q).into_iter().filter(|m| m.hard).collect();
                assert!(hard.is_empty(), "{name} {light:?}: {hard:?}");
                assert!(contrast(q.gold, q.bg) >= readable::MARK, "{name} {light:?}: the accent is lost on the page");
            }
        }
        assert!(seen > 300, "only {seen} light themes");
    }
}
