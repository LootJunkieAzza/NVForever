//! How a theme and a style go together (docs/design/launcher-custom-themes.md, "Phase 4"): a light
//! theme takes on the paper and the accent of the style that is worn, a dark one gives the style its
//! own colours, as the style's `skin.json` says. Colours in, colours out; pictures in, pictures out.
//! The numbers are judged by eye on pictures of the window [design].

use crate::custom_theme::parse_hex;
use crate::readable::{self, lab, rgb, Lab};
use crate::skin::inks_of;
use crate::theme::{self, contrast, Field, Palette};
use crate::theme_picture::{Decoded, Range};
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
    pub paper: Color32,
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

/// What a picture of a style is, for its colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// A frame round something on the page: metal that gets lighter with a light page.
    Frame,
    /// A bar, or a button on one: it stays as dark as it is, for its own pale words.
    Bar,
    /// The page's frame, inside which the page's edges darken like old paper.
    Page,
    /// The landscape behind the page.
    Scene,
    /// A page's icon: all of it shines.
    Icon,
    /// A lit line round or beside something.
    Ornament,
    /// The same in a picture that was made for light themes, so it is light enough.
    LightOrnament,
    /// The button of the open page, with its light.
    OpenPage,
    /// The Play button, in the accent's colour.
    Play,
    /// Drawn as it is in every theme.
    Keep,
}

/// Gives a style's pictures the colours that go with one theme.
#[derive(Debug, Clone, Copy)]
pub struct Painter {
    accent: Lab,
    /// The theme's own ground, whose hue the metal leans to.
    ground: Lab,
    play: Play,
    /// How far the pictures go towards the theme (0 to 1).
    art: f32,
    /// Whether frames get lighter, for a light page.
    light: bool,
    /// How dark the page's edges get (0 to 1), and where they begin.
    edges: f32,
    shade: [f32; 2],
}

impl Blend {
    /// What draws the style's pictures for the theme `p`; none where they stay as they are: in Mojave
    /// amber, which the styles are made for.
    pub fn painter(&self, p: &Palette) -> Option<Painter> {
        if *p == theme::builtin("mojave").palette {
            return None;
        }
        let light = theme::dark_text(p);
        let (art, edges) = match (light, self.light) {
            (false, _) => (1.0, 0.0),
            (true, Light::Theme) => (0.0, 1.0),
            (true, Light::Both) => (0.5, 0.5),
        };
        let ground = lab(if light { p.bg } else { p.panel });
        Some(Painter { accent: lab(p.gold), ground, play: self.play, art, light, edges, shade: self.shade })
    }
}

impl Blend {
    /// Whether buttons keep the theme's words where their pictures have some of their own: those suit the
    /// colours the pictures had before a dark theme gave them its own.
    pub fn themes_labels(&self, p: &Palette) -> bool {
        !theme::dark_text(p) && *p != theme::builtin("mojave").palette
    }
}

impl Painter {
    /// Recolours `d`, and measures its colours again.
    pub fn paint(&self, role: Role, d: &mut Decoded) {
        if role == Role::Keep {
            return;
        }
        if self.art > 0.0 {
            self.recolour(role, d);
        }
        if role == Role::Page && self.edges > 0.0 {
            self.darken_edges(d);
        }
        d.range = Range::of(&d.rgba);
    }

    fn recolour(&self, role: Role, d: &mut Decoded) {
        let (w, h) = (d.width.max(1) as usize, d.height as usize);
        let frame = self.play.frame.filter(|_| role == Role::Play);
        // A picture has far fewer colours than pixels: the last answer for each of some is kept.
        let mut known = vec![(0u32, [0u8; 3]); 1 << 14];
        for (i, px) in d.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let a = px[3] as u32;
            if a == 0 {
                continue;
            }
            let face = frame.map(|frame| {
                let (x, y) = (i % w, i / w);
                step(frame, frame + 5.0, x.min(y).min(w - 1 - x).min(h - 1 - y) as f32)
            });
            let key = u32::from_le_bytes(*px);
            let slot = (key.wrapping_mul(0x9E37_79B1) >> 18) as usize;
            if face.is_none() && known[slot].0 == key {
                px[..3].copy_from_slice(&known[slot].1);
                continue;
            }
            let own = |v: u8| ((v as u32 * 255 + a / 2) / a).min(255) as u8;
            let c = self.colour(role, lab(Color32::from_rgb(own(px[0]), own(px[1]), own(px[2]))), face);
            let new = [c.r(), c.g(), c.b()].map(|v| ((v as u32 * a + 127) / 255) as u8);
            px[..3].copy_from_slice(&new);
            known[slot] = (key, new);
        }
    }

    /// The colour for the one that is `s` in the picture. `face`: how far the pixel is Play's face, where
    /// its place says so.
    fn colour(&self, role: Role, s: Lab, face: Option<f32>) -> Color32 {
        let t = self.art;
        let c = s.a.hypot(s.b);
        // The metal: the theme's own hue, a touch of it, and daylight on what meets a light page.
        let lean = if role == Role::Scene { 0.6 } else { 0.35 } * t;
        let [ga, gb] = hue(self.ground, 0.01);
        let mut metal = Lab { l: s.l, a: s.a + (ga * c - s.a) * lean, b: s.b + (gb * c - s.b) * lean };
        if self.light && matches!(role, Role::Frame | Role::Page | Role::Icon | Role::Ornament) {
            metal.l += (1.0 - (1.0 - s.l) * 0.45 - s.l) * t;
        }
        // What shines, and Play: the accent.
        let warm = step(0.0, 0.03, s.b) * step(-0.05, -0.01, s.a);
        let shines = match role {
            Role::Scene | Role::Keep => 0.0,
            Role::Icon => 1.0,
            Role::Play => face.unwrap_or_else(|| step(0.05, 0.10, c)),
            Role::Ornament | Role::LightOrnament => step(0.02, 0.06, c),
            Role::OpenPage => warm * step(0.05, 0.09, c) * step(0.42, 0.6, s.l),
            Role::Frame | Role::Bar | Role::Page => warm * step(0.055, 0.095, c) * step(0.6, 0.75, s.l),
        };
        if shines == 0.0 {
            return rgb(metal);
        }
        let accent = self.accent.a.hypot(self.accent.b);
        let [ha, hb] = hue(self.accent, 0.04);
        let lit = match role {
            Role::Play => Lab { l: self.accent.l + (s.l - self.play.light) * 0.6, ..self.accent },
            Role::Icon => Lab { l: s.l, a: ha * c.max(accent * 0.7), b: hb * c.max(accent * 0.7) },
            _ => {
                let strong = c * (accent / 0.13).clamp(0.3, 1.4);
                Lab { l: s.l, a: ha * strong, b: hb * strong }
            }
        };
        rgb(mix(metal, lit, shines * t))
    }

    /// The page's edges darken towards the frame, as old paper does: a brown behind what the picture
    /// shows, strongest where the frame ends.
    fn darken_edges(&self, d: &mut Decoded) {
        const BROWN: [f32; 3] = [74.0, 44.0, 18.0];
        const REACH: f32 = 50.0;
        let (w, h, [left, top]) = (d.width, d.height, self.shade);
        // The frames are thicker to the right and below, where their shadow falls.
        let near = |at: u32, of: u32, start: f32, end: f32| {
            let (at, of) = (at as f32, of as f32);
            (1.0 - (at - start).min(of - 1.0 - at - end).max(0.0) / REACH).clamp(0.0, 1.0).powi(2)
        };
        let across: Vec<f32> = (0..w).map(|x| near(x, w, left, left * 1.6)).collect();
        for (y, row) in d.rgba.chunks_exact_mut(4 * w.max(1) as usize).enumerate() {
            let down = near(y as u32, h, top, top * 1.3);
            for (px, across) in row.as_chunks_mut::<4>().0.iter_mut().zip(&across) {
                let shows = 1.0 - px[3] as f32 / 255.0;
                let brown = (1.0 - (1.0 - across) * (1.0 - down)) * 0.5 * self.edges * shows;
                for (v, b) in px.iter_mut().zip(BROWN.into_iter().chain([255.0])) {
                    *v = (*v as f32 + b * brown).round().min(255.0) as u8;
                }
            }
        }
    }
}

/// The direction of a colour's hue: whole from the chroma `full`, and shorter towards grey, which has none.
fn hue(c: Lab, full: f32) -> [f32; 2] {
    let chroma = c.a.hypot(c.b).max(0.001);
    let k = step(0.0, full, chroma) / chroma;
    [c.a * k, c.b * k]
}

/// 0 up to `lo`, 1 from `hi`, and a soft step between.
fn step(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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

    /// A picture of `side` x `side` with `middle` inside a border of `edge` pixels of `rim`, as a file
    /// decodes: premultiplied.
    fn picture(side: u32, edge: u32, rim: [u8; 4], middle: [u8; 4]) -> Decoded {
        let mut rgba = Vec::new();
        for y in 0..side {
            for x in 0..side {
                let out = x < edge || y < edge || x >= side - edge || y >= side - edge;
                let [r, g, b, a] = if out { rim } else { middle };
                let m = |v: u8| ((v as u32 * a as u32 + 127) / 255) as u8;
                rgba.extend([m(r), m(g), m(b), a]);
            }
        }
        Decoded { width: side, height: side, range: Range::of(&rgba), rgba }
    }

    fn at(d: &Decoded, x: u32, y: u32) -> [u8; 4] {
        d.rgba[((y * d.width + x) * 4) as usize..][..4].try_into().unwrap()
    }

    fn colour(px: [u8; 4]) -> Color32 {
        let un = |v: u8| ((v as u32 * 255 + px[3] as u32 / 2) / px[3] as u32).min(255) as u8;
        Color32::from_rgb(un(px[0]), un(px[1]), un(px[2]))
    }

    fn chroma(c: Color32) -> f32 {
        lab(c).a.hypot(lab(c).b)
    }

    /// The degrees between the hues of two colours.
    fn turn(x: Color32, y: Color32) -> f32 {
        let h = |c: Color32| lab(c).b.atan2(lab(c).a).to_degrees();
        let d = (h(x) - h(y)).rem_euclid(360.0);
        d.min(360.0 - d)
    }

    const AMBER: [u8; 4] = [255, 182, 66, 255];
    const STEEL: [u8; 4] = [70, 68, 62, 255];
    const ROLES: [Role; 10] = [Role::Frame, Role::Bar, Role::Page, Role::Scene, Role::Icon, Role::Ornament, Role::LightOrnament, Role::OpenPage, Role::Play, Role::Keep];

    #[test]
    fn mojave_and_a_theme_that_does_all_the_bending_leave_the_pictures() {
        assert!(blend(Light::Theme).painter(&theme::builtin("mojave").palette).is_none());
        let (_, white) = light_themes()[0];
        let painter = blend(Light::Theme).painter(&white).expect("the page's edges");
        for role in ROLES {
            let was = picture(40, 6, STEEL, AMBER);
            let mut d = was.clone();
            painter.paint(role, &mut d);
            assert!(d.rgba == was.rgba, "{role:?}: it is opaque, so even the page's edges do not show");
        }
        // Where the page shows through, its edges get dark and the middle does not.
        let mut d = picture(400, 0, STEEL, [0, 0, 0, 0]);
        painter.paint(Role::Page, &mut d);
        assert!(at(&d, 24, 200)[3] > 90 && at(&d, 200, 200)[3] == 0, "{:?} {:?}", at(&d, 24, 200), at(&d, 200, 200));
        assert_eq!(d.range, Range::of(&d.rgba));
    }

    #[test]
    fn a_dark_theme_colours_what_shines_and_leaves_the_metal() {
        for (name, p) in dark_themes().into_iter().filter(|(name, _)| *name != "mojave") {
            let painter = blend(Light::Theme).painter(&p).unwrap();
            for role in [Role::Frame, Role::Bar, Role::Page, Role::Icon, Role::Ornament, Role::OpenPage] {
                for alpha in [255, 120] {
                    let mut d = picture(40, 6, [STEEL[0], STEEL[1], STEEL[2], alpha], [AMBER[0], AMBER[1], AMBER[2], alpha]);
                    painter.paint(role, &mut d);
                    let (metal, lamp) = (at(&d, 0, 0), at(&d, 20, 20));
                    assert!(turn(colour(lamp), p.gold) < 25.0, "{name} {role:?}: the lamp is {:?}, {} degrees off", colour(lamp), turn(colour(lamp), p.gold));
                    if role != Role::Icon {
                        let moved = readable::distance(colour(metal), Color32::from_rgb(STEEL[0], STEEL[1], STEEL[2]));
                        assert!(moved < 0.03, "{name} {role:?}: the metal moved {moved}");
                    }
                    assert_eq!((metal[3], lamp[3]), (alpha, alpha));
                    assert!(d.rgba.chunks(4).all(|c| c[..3].iter().all(|v| *v <= c[3])), "{name} {role:?}: not premultiplied");
                    assert_eq!(d.range, Range::of(&d.rgba));
                }
            }
            let mut d = picture(40, 6, STEEL, AMBER);
            painter.paint(Role::Keep, &mut d);
            assert_eq!(at(&d, 20, 20), AMBER);
        }
    }

    #[test]
    fn a_theme_without_a_hue_greys_the_lamps() {
        for (accent, most) in [(Color32::from_gray(230), 0.005), (Color32::from_rgb(232, 230, 226), 0.02)] {
            let p = made("mojave", Color32::from_gray(12), accent);
            let painter = blend(Light::Theme).painter(&p).unwrap();
            for role in [Role::Icon, Role::Ornament, Role::OpenPage, Role::Bar, Role::Play] {
                let mut d = picture(40, 6, STEEL, AMBER);
                painter.paint(role, &mut d);
                let c = chroma(colour(at(&d, 20, 20)));
                assert!(c < most, "{role:?}: {c}");
            }
        }
    }

    #[test]
    fn play_wears_the_accent_inside_its_frame() {
        let phosphor = theme::builtin("phosphor").palette;
        let mut d = picture(40, 0, STEEL, AMBER);
        blend(Light::Theme).painter(&phosphor).unwrap().paint(Role::Play, &mut d);
        assert!(turn(colour(at(&d, 20, 20)), phosphor.gold) < 10.0);
        assert!(turn(colour(at(&d, 1, 20)), colour(AMBER)) < 40.0, "the frame is metal, whatever its colour");
        // Without a frame's width its colour tells the face.
        let mut own = blend(Light::Theme);
        own.play.frame = None;
        let mut d = picture(40, 4, STEEL, AMBER);
        own.painter(&phosphor).unwrap().paint(Role::Play, &mut d);
        assert!(turn(colour(at(&d, 5, 20)), phosphor.gold) < 10.0);
        assert!(readable::distance(colour(at(&d, 1, 20)), colour(STEEL)) < 0.03);
    }

    #[test]
    fn half_way_frames_get_lighter_and_bars_stay_dark() {
        let (_, white) = light_themes()[0];
        let painter = blend(Light::Both).painter(&white).unwrap();
        let light = |role: Role| {
            let mut d = picture(40, 6, STEEL, STEEL);
            painter.paint(role, &mut d);
            lab(colour(at(&d, 20, 20))).l
        };
        let was = lab(colour(STEEL)).l;
        assert!(light(Role::Frame) > was + 0.1 && light(Role::Page) > was + 0.1);
        for role in [Role::Bar, Role::OpenPage, Role::Scene, Role::LightOrnament] {
            assert!((light(role) - was).abs() < 0.01, "{role:?}");
        }
    }
}
