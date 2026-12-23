//! The launcher's built-in styles (#6949; docs/design/launcher-custom-themes.md, "Phase 4") [design]:
//! which there are, reading one in the background, and what the window wears this frame.
//!
//! A style is a look (metal, enamel, frames, icons) and stands beside the themes, which are colours:
//! `[Launcher] Style=<id>` names it, and the theme in use colours the text on it. The code says
//! "skin", since egui has a `Style` of its own. Its pictures are built in, so nothing about them is
//! repaired: a style with anything wrong is refused whole and the launcher draws plain.

use crate::blend::{Blend, Role, Shade};
use crate::button_look::{Look, Pic, Slice};
use crate::skin_geometry::{Anchor, admit_parts, part_max_side, BudgetItem, BudgetOutcome, ButtonState, EdgeMode, Insets, PartKind, Skin, SkinMetrics, SkinPart, ICON_KEYS, SKIN_DISK_CAP, SKIN_TEXTURE_BUDGET};
use crate::theme::{self, Palette};
use crate::theme_picture::{self as pic, Decoded, Range};
use eframe::egui::{self, Color32, Context, TextureHandle, TextureOptions, Ui};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};

/// One style of the dropdown. Its author stands in its `skin.json`.
pub struct BuiltIn {
    /// Its name in `[Launcher] Style=`.
    pub id: &'static str,
    pub name: &'static str,
    /// The theme (its id) whose colours it was drawn with. Said in the dropdown, never switched to.
    pub made_for: &'static str,
    /// Its `skin.json`.
    pub json: &'static str,
    /// Its pictures by the names `skin.json` gives them.
    pub pictures: &'static [(&'static str, &'static [u8])],
}

impl BuiltIn {
    /// Who made it.
    pub fn author(&self) -> Option<String> {
        serde_json::from_str(self.json).ok().map(Skin).and_then(|s| s.author())
    }

    /// Whether it goes with the theme it is worn in, so another theme needs its pictures read again.
    fn blends(&self) -> bool {
        serde_json::from_str(self.json).is_ok_and(|map| Blend::of(&map).is_ok_and(|b| b.is_some()))
    }
}

/// The pictures `$file` of the style in `skins/$dir/`, by name.
macro_rules! pictures {
    ($dir:literal: $($file:literal),+ $(,)?) => {
        &[$(($file, include_bytes!(concat!("../skins/", $dir, "/", $file)))),+]
    };
}

/// The styles built in, in the dropdown's order. Their art is not under the GPL: `CREDITS` beside it.
pub const STYLES: &[BuiltIn] = &[BuiltIn {
    id: "riveted",
    name: "Riveted Metal",
    made_for: "mojave",
    json: include_str!("../skins/riveted/skin.json"),
    pictures: pictures!("riveted":
        "bottom_bar.webp",
        "button.webp",
        "card_frame.webp",
        "content_frame.webp",
        "heading_ornament.webp",
        "icon_benchmark.webp",
        "icon_code_mods.webp",
        "icon_coop.webp",
        "icon_game.webp",
        "icon_github.webp",
        "icon_home.webp",
        "icon_introduction.webp",
        "icon_mods.webp",
        "icon_settings.webp",
        "icon_website.webp",
        "main_button.webp",
        "message_frame.webp",
        "page_button.webp",
        "page_button_open.webp",
        "side_bar.webp",
        "text_box_frame.webp",
        "top_bar.webp",
        "warning_plate.webp",
    ),
}, BuiltIn {
    id: "atomic",
    name: "Atomic Radio",
    made_for: "mojave",
    json: include_str!("../skins/atomic/skin.json"),
    pictures: pictures!("atomic":
        "bottom_bar.webp",
        "bottom_bar_strip.webp",
        "button.webp",
        "card_frame.webp",
        "content_decoration.webp",
        "content_frame.webp",
        "heading_ornament.webp",
        "icon_benchmark.webp",
        "icon_benchmark_open.webp",
        "icon_code_mods.webp",
        "icon_code_mods_open.webp",
        "icon_coop.webp",
        "icon_coop_open.webp",
        "icon_game.webp",
        "icon_game_open.webp",
        "icon_github.webp",
        "icon_home.webp",
        "icon_home_open.webp",
        "icon_introduction.webp",
        "icon_introduction_open.webp",
        "icon_mods.webp",
        "icon_mods_open.webp",
        "icon_settings.webp",
        "icon_settings_open.webp",
        "icon_website.webp",
        "main_button.webp",
        "message_frame.webp",
        "page_button.webp",
        "page_button_open.webp",
        "selected_marker.webp",
        "side_bar.webp",
        "text_box_frame.webp",
        "title_ornament.webp",
        "top_bar.webp",
        "top_bar_centre.webp",
        "top_bar_readout.webp",
        "warning_plate.webp",
    ),
}, BuiltIn {
    id: "dusk",
    name: "Desert Dusk",
    made_for: "mojave",
    json: include_str!("../skins/dusk/skin.json"),
    pictures: pictures!("dusk":
        "bottom_bar.webp",
        "bottom_bar_strip.webp",
        "button.webp",
        "card_frame.webp",
        "content_frame.webp",
        "heading_ornament.webp",
        "heading_ornament_light.webp",
        "icon_benchmark.webp",
        "icon_benchmark_open.webp",
        "icon_code_mods.webp",
        "icon_code_mods_open.webp",
        "icon_coop.webp",
        "icon_coop_open.webp",
        "icon_game.webp",
        "icon_game_open.webp",
        "icon_github.webp",
        "icon_home.webp",
        "icon_home_open.webp",
        "icon_introduction.webp",
        "icon_introduction_open.webp",
        "icon_mods.webp",
        "icon_mods_open.webp",
        "icon_settings.webp",
        "icon_settings_open.webp",
        "icon_website.webp",
        "main_button.webp",
        "message_frame.webp",
        "page_button.webp",
        "page_button_open.webp",
        "page_scene.webp",
        "page_scene_light.webp",
        "section_ornament.webp",
        "section_ornament_light.webp",
        "selected_marker.webp",
        "side_bar.webp",
        "text_box_frame.webp",
        "top_bar.webp",
        "top_bar_centre.webp",
        "top_bar_readout.webp",
        "warning_plate.webp",
    ),
}];

/// The parts that are neither buttons nor icons, by their keys in `skin.json`.
const PARTS: [(&str, PartKind); 17] = [
    ("top_bar", PartKind::TopBar),
    ("side_bar", PartKind::SideBar),
    ("bottom_bar", PartKind::BottomBar),
    ("top_bar_centre", PartKind::TopBarCentre),
    // The same piece as the countdown's ground.
    ("top_bar_readout", PartKind::TopBarCentre),
    ("bottom_bar_strip", PartKind::BottomBarStrip),
    ("message_frame", PartKind::MessageFrame),
    ("page_scene", PartKind::PageScene),
    ("content_frame", PartKind::ContentFrame),
    ("content_decoration", PartKind::ContentDecoration),
    ("card_frame", PartKind::CardFrame),
    ("text_box_frame", PartKind::TextBoxFrame),
    ("selected_marker", PartKind::SelectedMarker),
    ("heading_ornament", PartKind::HeadingOrnament),
    ("section_ornament", PartKind::HeadingOrnament),
    // Beside the launcher's name in the top bar.
    ("title_ornament", PartKind::HeadingOrnament),
    ("warning_plate", PartKind::WarningPlate),
];

/// The words of a style's own, which suit its pictures: they are used in a theme whose words would need
/// so much of a backing that little of a picture is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ink {
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub good: Color32,
    pub bad: Color32,
    /// The colour of the backing behind them, where they need one.
    pub plate: Color32,
}

impl Ink {
    /// The style's word for one that the theme `p` draws in `wish`.
    pub fn like(&self, wish: Color32, p: &theme::Palette) -> Color32 {
        match wish {
            c if c == p.text => self.text,
            c if c == p.good => self.good,
            c if c == p.bad => self.bad,
            c if c == p.weak => self.weak,
            c if [p.accent_text, p.gold_text, p.gold].contains(&c) => self.accent,
            _ => self.text,
        }
    }
}

/// The colours `names` of the `"ink"` in `of`. `Err`: it is there, but not whole.
pub fn inks_of<const N: usize>(of: &serde_json::Map<String, serde_json::Value>, names: [&str; N]) -> Result<Option<[Color32; N]>, ()> {
    let Some(ink) = of.get("ink") else { return Ok(None) };
    let mut out = [Color32::BLACK; N];
    for (c, name) in out.iter_mut().zip(names) {
        *c = ink.get(name).and_then(|v| v.as_str()).and_then(crate::custom_theme::parse_hex).ok_or(())?;
    }
    Ok(Some(out))
}

/// One part, uploaded.
pub struct Art {
    pub texture: TextureHandle,
    /// The picture's size in its own pixels, as are `insets` and `text`.
    pub size: [u32; 2],
    pub insets: Insets,
    /// How far in from each side the text on it stands.
    pub text: Insets,
    pub edge: EdgeMode,
    /// The corner of the page it stands in (`content_decoration`).
    pub anchor: Anchor,
    /// An ornament lies round its words, as far past them as `text` says, not beside them.
    pub around: bool,
    /// The top bar's centre keeps off the pieces at the bar's ends, and is left out where they meet.
    pub clear: bool,
    /// The picture's pixels per point: 1 or 2.
    pub density: u8,
    /// The colours it holds where its text stands.
    pub range: Range,
    /// The style's own words, if it has any.
    pub ink: Option<Ink>,
}

/// What the window wears.
pub struct Worn {
    pub metrics: SkinMetrics,
    /// The colours the theme is drawn in while this is worn; none: its own (`theme::set_worn_colours`).
    pub colours: Option<Palette>,
    /// The dark edges of the page, in a light theme.
    pub shade: Option<Shade>,
    /// The looks of Play, regular buttons and page tabs, as `button_look::set` takes them.
    pub looks: [Option<Look>; 3],
    /// Play keeps the launcher's triangle on the style's picture.
    pub play_mark: bool,
    parts: BTreeMap<&'static str, Art>,
    /// Those that look otherwise in a light theme.
    light: BTreeMap<&'static str, Art>,
    /// By key, and whether it is the one of the open page.
    icons: BTreeMap<(&'static str, bool), Art>,
    /// Keeps the buttons' textures alive (a `Look` holds only their ids).
    _textures: Vec<TextureHandle>,
}

impl Worn {
    /// The picture of a part, as it suits the theme in use.
    pub fn art(&self, part: &str) -> Option<&Art> {
        self.light.get(part).filter(|_| theme::dark_text(&theme::p())).or_else(|| self.parts.get(part))
    }

    /// The picture of a page button; `open`: its page is the open one, which can have its own.
    pub fn icon(&self, key: &'static str, open: bool) -> Option<&Art> {
        self.icons.get(&(key, open)).or_else(|| self.icons.get(&(key, false)))
    }
}

thread_local! {
    /// What the window wears this frame.
    static WORN: RefCell<Option<Rc<Worn>>> = const { RefCell::new(None) };
}

/// Sets what this frame wears.
pub fn set(worn: Option<Rc<Worn>>) {
    WORN.with(|w| *w.borrow_mut() = worn);
}

/// What `ui` wears: only the launcher's own bars and pages do, not dialogs, menus or the theme editor.
pub fn worn(ui: &Ui) -> Option<Rc<Worn>> {
    if ui.layer_id().order != egui::Order::Background || theme::is_scoped() {
        return None;
    }
    WORN.with(|w| w.borrow().clone())
}

/// Why a style that was picked is not drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// Its files are not right.
    Unreadable,
    /// The launcher ended while it was reading them, so it did not try again.
    StoppedLastTime,
}

/// The marker file in the launcher's home while a style's pictures are decoded: this process's id and
/// the style's id, a line each (docs/design/install-layout.md).
pub const MARKER: &str = "style-loading";

fn read_marker(home: &Path) -> Option<(u32, String)> {
    let text = std::fs::read_to_string(home.join(MARKER)).ok()?;
    let mut lines = text.lines();
    Some((lines.next()?.parse().ok()?, lines.next()?.to_string()))
}

/// The style whose decode a launcher that no longer runs did not live to finish.
fn left_marker(home: &Path) -> Option<String> {
    let (pid, id) = read_marker(home)?;
    (pid != std::process::id() && !crate::fomod::process_alive(pid)).then_some(id)
}

/// Removes this launcher's own marker (on exit and when the game starts); one that another running
/// launcher wrote is left.
pub fn clear_marker(home: &Path) {
    if read_marker(home).is_some_and(|(pid, _)| pid == std::process::id()) {
        let _ = std::fs::remove_file(home.join(MARKER));
    }
}

/// Runs `read` with the marker beside it, so that a launcher it brings down says so to the next one.
/// `None`: it panicked.
fn marked<R>(home: Option<&Path>, id: &str, read: impl FnOnce() -> R) -> Option<R> {
    let own = format!("{}\n{id}\n", std::process::id());
    let written = home.filter(|h| fnv_install::write_whole(&h.join(MARKER), own.as_bytes()).is_ok());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).ok();
    // Another style picked meanwhile has its own marker there by now, and keeps it.
    if let Some(home) = written.filter(|h| read_marker(h).is_some_and(|(pid, now)| pid == std::process::id() && now == id)) {
        let _ = std::fs::remove_file(home.join(MARKER));
    }
    result
}

/// Which picture of the style a part is.
#[derive(Debug, Clone, Copy)]
enum Place {
    Part(&'static str),
    /// The same in a light theme.
    Light(&'static str),
    /// Of a page button; `true`: while its page is open.
    Icon(&'static str, bool),
    /// Of Play, regular buttons or page tabs, in one state.
    Button(usize, ButtonState),
}

/// One part, read: its place, its file's index and how it is drawn.
struct Read {
    place: Place,
    file: usize,
    insets: Insets,
    text: Insets,
    edge: EdgeMode,
    anchor: Anchor,
    around: bool,
    clear: bool,
    density: u8,
    range: Range,
    /// The plate and the words of a button's picture.
    label: Option<(Color32, Color32)>,
}

/// A style's files, decoded and measured, ready to become textures.
struct Files {
    metrics: SkinMetrics,
    colours: Option<Palette>,
    shade: Option<Shade>,
    play_mark: bool,
    ink: Option<Ink>,
    /// Each picture, and whether it is drawn whole at other sizes than its own (then it needs mipmaps).
    pictures: Vec<(String, Decoded, bool)>,
    parts: Vec<Read>,
}

/// How far in from the top and the bottom a button's label stands when its picture does not say, in
/// points.
const BUTTON_TEXT_EDGE: u32 = 3;

/// The colours `d` holds inside `text`; those of all of it when nothing is left inside.
fn range_inside(d: &Decoded, text: Insets) -> Range {
    let (x0, x1) = (text.left.min(d.width), d.width.saturating_sub(text.right));
    let (y0, y1) = (text.top.min(d.height), d.height.saturating_sub(text.bottom));
    if x0 >= x1 || y0 >= y1 {
        return d.range;
    }
    let inside: Vec<u8> = (y0..y1).flat_map(|y| &d.rgba[((y * d.width + x0) * 4) as usize..((y * d.width + x1) * 4) as usize]).copied().collect();
    Range::of(&inside)
}

/// The picture that `part` has of its own for `case`.
fn nested(part: &SkinPart, case: &str) -> Option<SkinPart> {
    part.0.get(case)?.as_object().cloned().map(SkinPart)
}

/// Every part `skin` names, in one fixed order.
fn parts_of(skin: &Skin) -> Vec<(Place, PartKind, SkinPart)> {
    let mut out = Vec::new();
    for (key, kind) in PARTS {
        let part = skin.part(key);
        out.extend(part.as_ref().and_then(|p| nested(p, "light")).map(|p| (Place::Light(key), kind, p)));
        out.extend(part.map(|p| (Place::Part(key), kind, p)));
    }
    for state in ButtonState::ALL {
        out.extend(skin.main_button(state).map(|p| (Place::Button(0, state), PartKind::MainButton, p)));
        out.extend(skin.button(state).map(|p| (Place::Button(1, state), PartKind::Button, p)));
        out.extend(skin.page_button(state).map(|p| (Place::Button(2, state), PartKind::PageButton, p)));
    }
    for key in ICON_KEYS {
        let icon = skin.icon(key);
        let open = icon.as_ref().and_then(|p| nested(p, "selected"));
        out.extend(icon.map(|p| (Place::Icon(key, false), PartKind::Icon, p)));
        out.extend(open.map(|p| (Place::Icon(key, true), PartKind::Icon, p)));
    }
    out
}

/// What the picture in `place` is, for its colours in a theme.
fn role(place: Place) -> Role {
    match place {
        Place::Icon(..) => Role::Icon,
        Place::Button(0, _) => Role::Play,
        Place::Button(2, ButtonState::Selected) => Role::OpenPage,
        Place::Button(..) => Role::Bar,
        Place::Part(key) | Place::Light(key) => match key {
            "page_scene" => Role::Scene,
            "content_decoration" => Role::Keep,
            "content_frame" => Role::Page,
            "card_frame" => Role::Frame,
            "selected_marker" | "text_box_frame" | "heading_ornament" | "section_ornament" | "title_ornament" => match place {
                Place::Light(_) => Role::LightOrnament,
                _ => Role::Ornament,
            },
            _ => Role::Bar,
        },
    }
}

/// Reads a style whole for the theme `p`, or says that something about it is wrong. `None` for anything: the pictures
/// are our own, so nothing is shrunk, skipped or repaired.
fn read(style: &BuiltIn, max_side: u32, p: &Palette) -> Option<Files> {
    let skin = Skin(serde_json::from_str(style.json).ok()?);
    if skin.is_newer_format() {
        return None;
    }
    let blend = Blend::of(&skin.0).ok()?;
    let ink = inks_of(&skin.0, ["text", "weak", "accent", "good", "bad", "plate"]).ok()?;
    let ink = ink.or(blend.and_then(|b| b.ink).filter(|_| theme::dark_text(p)));
    let ink = ink.map(|[text, weak, accent, good, bad, plate]| Ink { text, weak, accent, good, bad, plate });
    let mut files: Vec<(String, &'static [u8], bool, Role)> = Vec::new();
    let mut items = Vec::new();
    let mut parts = Vec::new();
    for (place, kind, part) in parts_of(&skin) {
        let name = part.file()?;
        let &(_, bytes) = style.pictures.iter().find(|(n, _)| *n == name)?;
        let whole = part.insets() == Insets::ZERO;
        let file = files.iter().position(|(n, ..)| n == name).unwrap_or_else(|| {
            // Lamps and neon shine in their own colours, whatever the theme.
            let role = if part.flag("keep") { Role::Keep } else { role(place) };
            files.push((name.to_string(), bytes, true, role));
            files.len() - 1
        });
        files[file].2 &= whole;
        let (width, height) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
        if width.max(height) > part_max_side(kind, max_side) {
            return None;
        }
        items.push(BudgetItem { key: format!("{place:?}"), kind, file: name.to_string(), width, height, mipmaps: whole, disk_bytes: bytes.len() as u64 });
        let label = inks_of(&part.0, ["plate", "text"]).ok()?.map(|[plate, text]| (plate, text)).or(ink.map(|i| (i.plate, i.text)));
        parts.push((place, file, part, label));
    }
    if admit_parts(&items, SKIN_TEXTURE_BUDGET, SKIN_DISK_CAP).iter().any(|d| d.outcome != BudgetOutcome::Admitted) {
        return None;
    }
    let painter = blend.and_then(|b| b.painter(p));
    let pictures = files
        .into_iter()
        .map(|(name, bytes, whole, role)| {
            let mut d = pic::decode(bytes, max_side).ok()?;
            if let Some(painter) = &painter {
                painter.paint(role, &mut d);
            }
            Some((name, d, whole))
        })
        .collect::<Option<Vec<_>>>()?;
    let parts = parts
        .into_iter()
        .map(|(place, file, part, label)| {
            let (insets, density) = (part.insets(), part.density());
            let text = match place {
                // A small button's label reaches over the frame at the top and the bottom.
                Place::Button(..) => part.own_text().unwrap_or_else(|| {
                    let edge = BUTTON_TEXT_EDGE * u32::from(density);
                    Insets::new(insets.left, edge, insets.right, edge)
                }),
                _ => part.text(),
            };
            Read { place, file, insets, text, edge: part.edge(), anchor: part.anchor(), around: part.flag("around"), clear: part.flag("clear"), density, range: range_inside(&pictures[file].1, text), label }
        })
        .collect();
    let play_mark = skin.main_button(ButtonState::Normal).is_some_and(|p| p.flag("mark"));
    Some(Files { metrics: skin.metrics().unwrap_or_default(), colours: blend.map(|b| b.colours(p)), shade: blend.and_then(|b| b.page_shade(p)), play_mark, ink, pictures, parts })
}

/// A picture that is cut keeps its size, so it needs no mipmaps; one drawn whole (an icon) may be
/// drawn smaller than it is.
fn texture_options(whole: bool) -> TextureOptions {
    TextureOptions { mipmap_mode: whole.then_some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR }
}

fn art(texture: TextureHandle, size: [u32; 2], r: &Read, ink: Option<Ink>) -> Art {
    Art { texture, size, insets: r.insets, text: r.text, edge: r.edge, anchor: r.anchor, around: r.around, clear: r.clear, density: r.density, range: r.range, ink }
}

fn upload(id: &str, files: Files, ctx: &Context) -> Worn {
    let textures: Vec<(TextureHandle, [u32; 2])> = files
        .pictures
        .into_iter()
        .map(|(name, d, whole)| {
            let image = egui::ColorImage::from_rgba_premultiplied([d.width as usize, d.height as usize], &d.rgba);
            (ctx.load_texture(format!("style-{id}-{name}"), image, texture_options(whole)), [d.width, d.height])
        })
        .collect();
    let (mut parts, mut light, mut icons) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    let mut buttons = [[None; ButtonState::ALL.len()]; 3];
    for r in files.parts {
        let (texture, size) = textures[r.file].clone();
        match r.place {
            Place::Button(kind, state) => {
                let slice = Slice { size, insets: r.insets, text: r.text, density: r.density, edge: r.edge };
                buttons[kind][state as usize] = Some(Pic { id: texture.id(), range: r.range, slice: Some(slice), ink: r.label });
            }
            Place::Part(key) => drop(parts.insert(key, art(texture, size, &r, files.ink))),
            Place::Light(key) => drop(light.insert(key, art(texture, size, &r, files.ink))),
            Place::Icon(key, open) => drop(icons.insert((key, open), art(texture, size, &r, files.ink))),
        }
    }
    let looks = buttons.map(|b| {
        let of = |s: ButtonState| b[s as usize];
        of(ButtonState::Normal).map(|normal| Look { normal, hover: of(ButtonState::Hovered), pressed: of(ButtonState::Pressed), selected: of(ButtonState::Selected), disabled: of(ButtonState::Disabled), on_page: true })
    });
    Worn { metrics: files.metrics, colours: files.colours, shade: files.shade, looks, play_mark: files.play_mark, parts, light, icons, _textures: textures.into_iter().map(|(t, _)| t).collect() }
}

/// Which style the player wants, how far it has got, and its textures.
pub struct Skins {
    styles: &'static [BuiltIn],
    wanted: Option<&'static str>,
    /// The theme it is wanted in.
    theme: Option<Palette>,
    /// Counts the reads, so the answer to an earlier wish is known when it comes in late.
    read: u64,
    loading: bool,
    worn: Option<Rc<Worn>>,
    trouble: Option<Trouble>,
    tx: Sender<(u64, Option<Files>)>,
    rx: Receiver<(u64, Option<Files>)>,
}

impl Skins {
    pub fn new(styles: &'static [BuiltIn]) -> Skins {
        let (tx, rx) = channel();
        Skins { styles, wanted: None, theme: None, read: 0, loading: false, worn: None, trouble: None, tx, rx }
    }

    /// Once a frame: the style wanted now (`None`, or an id nobody has: none), in the theme `p`. `retry`:
    /// the player just picked it, so what kept it off before is forgotten. In another theme a style that
    /// blends with it is read again, and worn as it was until that is done.
    pub fn want(&mut self, id: Option<&str>, p: &Palette, home: Option<&Path>, retry: bool, ctx: &Context) {
        let style = id.and_then(|id| self.styles.iter().find(|s| s.id == id));
        let again = retry && !self.loading && self.worn.is_none();
        let same = style.map(|s| s.id) == self.wanted && !again;
        if self.theme.replace(*p) == Some(*p) && same {
            return;
        }
        if same && (self.trouble.is_some() || !style.is_some_and(BuiltIn::blends)) {
            return;
        }
        self.wanted = style.map(|s| s.id);
        self.read += 1;
        (self.loading, self.trouble) = (false, None);
        if !same {
            self.worn = None;
        }
        let Some(style) = style else { return };
        if !retry && !same && home.and_then(left_marker).as_deref() == Some(style.id) {
            self.trouble = Some(Trouble::StoppedLastTime);
            return;
        }
        let p = *p;
        let (tx, ctx, home, number) = (self.tx.clone(), ctx.clone(), home.map(Path::to_path_buf), self.read);
        let max_side = ctx.input(|i| i.max_texture_side).try_into().unwrap_or(u32::MAX);
        let thread = std::thread::Builder::new().name("style-decode".into()).spawn(move || {
            let files = marked(home.as_deref(), style.id, || read(style, max_side, &p)).flatten();
            let _ = tx.send((number, files));
            ctx.request_repaint();
        });
        self.loading = thread.is_ok();
        self.trouble = thread.is_err().then_some(Trouble::Unreadable);
    }

    /// Once a frame: makes textures of what was read.
    pub fn poll(&mut self, ctx: &Context) {
        while let Ok((number, files)) = self.rx.try_recv() {
            if number != self.read || !self.loading {
                continue;
            }
            self.loading = false;
            match files {
                Some(files) => self.worn = Some(Rc::new(upload(self.wanted.unwrap_or_default(), files, ctx))),
                None => (self.worn, self.trouble) = (None, Some(Trouble::Unreadable)),
            }
        }
    }

    /// Whether the style wanted is still being read: until then the window is drawn plain, or as it was in
    /// the theme before.
    pub fn loading(&self) -> bool {
        self.loading
    }

    pub fn worn(&self) -> Option<Rc<Worn>> {
        self.worn.clone()
    }

    pub fn trouble(&self) -> Option<Trouble> {
        self.trouble
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::skin_geometry::MIN_CONTENT_WIDTH;
    use image::ImageEncoder;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    /// A picture of `w` x `h` whose outer `frame` pixels are white and whose middle is `grey`.
    pub(crate) fn framed(w: u32, h: u32, frame: u32, grey: u8) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(w, h, |x, y| {
            let edge = x < frame || y < frame || x >= w - frame || y >= h - frame;
            let v = if edge { 255 } else { grey };
            image::Rgba([v, v, v, 255])
        });
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out).write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgba8).unwrap();
        out
    }

    pub(crate) type Pictures<'a> = &'a [(&'static str, Vec<u8>)];

    /// Styles made for one test. They are built into the launcher as `'static`, so these are leaked.
    pub(crate) fn styles(of: &[(&'static str, &str, Pictures)]) -> &'static [BuiltIn] {
        let all: Vec<BuiltIn> = of
            .iter()
            .map(|(id, json, pictures)| {
                let pictures: Vec<(&'static str, &'static [u8])> = pictures.iter().map(|(n, b)| (*n, &*b.clone().leak())).collect();
                BuiltIn { id, name: id, made_for: "classic", json: json.to_string().leak(), pictures: pictures.leak() }
            })
            .collect();
        all.leak()
    }

    const PLAIN: &str = r#"{"format":1,"author":"A","metrics":{"top_bar_height":88},
        "top_bar":{"file":"bar.png","insets":[8,2,6,2],"text":[4,4,4,4],"edge":"repeat"},
        "button":{"normal":{"file":"button.png","insets":[4,4,4,4]},"hovered":{"file":"bar.png"}},
        "icons":{"home":{"file":"icon.png"}}}"#;

    fn plain() -> Vec<(&'static str, Vec<u8>)> {
        vec![("bar.png", framed(40, 20, 4, 20)), ("button.png", framed(30, 20, 3, 60)), ("icon.png", framed(16, 16, 0, 200))]
    }

    fn one() -> &'static [BuiltIn] {
        styles(&[("plain", PLAIN, &plain())])
    }

    fn home(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nvf-skin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The theme the styles are made for: no picture changes in it.
    fn mojave() -> Palette {
        theme::builtin("mojave").palette
    }

    /// Polls until nothing loads any more.
    fn settle(s: &mut Skins, ctx: &Context) {
        let start = Instant::now();
        while s.loading() {
            assert!(start.elapsed() < Duration::from_secs(20), "it never finished");
            s.poll(ctx);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub(crate) fn load(styles: &'static [BuiltIn], id: &str) -> (Skins, Context) {
        load_in(styles, id, &mojave())
    }

    /// The style `id` as it is worn in the theme `p`.
    pub(crate) fn load_in(styles: &'static [BuiltIn], id: &str, p: &Palette) -> (Skins, Context) {
        let ctx = Context::default();
        let mut s = Skins::new(styles);
        s.want(Some(id), p, None, false, &ctx);
        settle(&mut s, &ctx);
        (s, ctx)
    }

    #[test]
    fn a_style_loads_with_its_sizes_and_insets() {
        let (s, _ctx) = load(one(), "plain");
        let w = s.worn().expect("it loads");
        let bar = w.art("top_bar").expect("the bar is there");
        assert_eq!((bar.size, bar.insets, bar.edge, bar.density), ([40, 20], Insets::new(8, 2, 6, 2), EdgeMode::Repeat, 1));
        assert_eq!(bar.text, Insets::new(4, 4, 4, 4));
        assert_eq!(w.metrics.top_bar_height, Some(88.0));
        assert_eq!(w.icon("home", false).map(|a| a.size), Some([16, 16]));
        assert!(w.icon("mods", false).is_none() && w.art("card_frame").is_none());
        let button = w.looks[1].expect("regular buttons are dressed");
        let slice = button.normal.slice.expect("a style's pictures are cut");
        assert_eq!((slice.size, slice.insets), ([30, 20], Insets::new(4, 4, 4, 4)));
        assert_eq!(button.hover.map(|p| p.id), Some(bar.texture.id()), "one file is one texture");
        assert!(button.pressed.is_none() && w.looks[0].is_none() && w.looks[2].is_none());
        assert_eq!(s.trouble(), None);
    }

    #[test]
    fn a_style_says_where_its_decoration_goes_and_has_open_icons() {
        let json = |mark: &str| {
            format!(
                r#"{{"format":1,"author":"A","content_decoration":{{"file":"a.png","anchor":"top_right"}},
                "title_ornament":{{"file":"a.png"}},"top_bar_readout":{{"file":"a.png"}},
                "main_button":{{"normal":{{"file":"a.png"{mark}}}}},
                "icons":{{"game":{{"file":"a.png","selected":{{"file":"open.png"}}}},"home":{{"file":"a.png"}}}}}}"#
            )
        };
        let worn = |mark: &str| load(styles(&[("s", &json(mark), &[("a.png", framed(16, 16, 0, 9)), ("open.png", framed(20, 16, 0, 200))])]), "s").0.worn().expect("it loads");
        let w = worn("");
        assert_eq!(w.art("content_decoration").unwrap().anchor, Anchor::TopRight);
        assert!(w.art("title_ornament").is_some() && w.art("top_bar_readout").is_some());
        let width = |key: &'static str, open: bool| w.icon(key, open).map(|a| a.size[0]);
        assert_eq!((width("game", false), width("game", true)), (Some(16), Some(20)));
        assert_eq!(width("home", true), Some(16), "without one of its own the usual icon stays");
        assert_eq!(width("mods", true), None);
        assert!(!w.play_mark);
        assert!(worn(r#","mark":true"#).play_mark);
    }

    #[test]
    fn a_style_can_have_inks_of_its_own() {
        let ink = r##""ink":{"text":"#F0E0C0","weak":"#D0C0A0","accent":"#FFD08A","good":"#A9D48C","bad":"#FF9C86","plate":"#1C130A"},"##;
        let worn = |ink: &str, own: &str| {
            let json = format!(r#"{{"format":1,"author":"A",{ink}"top_bar":{{"file":"a.png"}},"button":{{"normal":{{"file":"a.png"}}}},"main_button":{{"normal":{{"file":"a.png"{own}}}}}}}"#);
            let (s, _ctx) = load(styles(&[("s", &json, &[("a.png", framed(16, 16, 0, 9))])]), "s");
            s.worn()
        };
        let hex = |s| crate::custom_theme::parse_hex(s).unwrap();
        let w = worn(ink, r##","ink":{"text":"#201000","plate":"#FFC860"}"##).expect("it loads");
        let own = w.art("top_bar").unwrap().ink.expect("every part has the style's inks");
        assert_eq!((own.text, own.plate), (hex("#F0E0C0"), hex("#1C130A")));
        assert_eq!(w.looks[1].unwrap().normal.ink, Some((own.plate, own.text)));
        assert_eq!(w.looks[0].unwrap().normal.ink, Some((hex("#FFC860"), hex("#201000"))), "Play has its own");
        // Each of the theme's words has its like.
        let p = theme::builtin("mojave").palette;
        let like = [p.text, p.weak, p.accent_text, p.gold, p.good, p.bad].map(|c| own.like(c, &p));
        assert_eq!(like, [own.text, own.weak, own.accent, own.accent, own.good, own.bad]);
        // A style that says nothing has none, and one that says it wrong is refused.
        let w = worn("", "").expect("it loads");
        assert!(w.art("top_bar").unwrap().ink.is_none() && w.looks[1].unwrap().normal.ink.is_none());
        assert!(worn(&ink.replace("#FF9C86", "red"), "").is_none());
        assert!(worn(&ink.replace("\"weak\"", "\"week\""), "").is_none());
        assert!(worn("", r##","ink":{"text":"#201000"}"##).is_none());
    }

    #[test]
    fn a_part_can_have_a_picture_for_light_themes() {
        let json = r#"{"format":1,"author":"A","card_frame":{"file":"a.png"},
            "content_frame":{"file":"a.png","insets":[2,2,2,2],"light":{"file":"b.png","insets":[3,3,3,3]}}}"#;
        let pictures = [("a.png", framed(16, 16, 0, 9)), ("b.png", framed(20, 16, 0, 200))];
        let (s, _ctx) = load(styles(&[("s", json, &pictures)]), "s");
        let w = s.worn().expect("it loads");
        let seen = |part: &str| w.art(part).map(|a| (a.size[0], a.insets.left));
        theme::set_palette(theme::builtin("mojave").palette);
        assert_eq!((seen("content_frame"), seen("card_frame")), (Some((16, 2)), Some((16, 0))));
        theme::set_palette(crate::skin_paint::tests::parchment());
        assert_eq!(seen("content_frame"), Some((20, 3)));
        assert_eq!(seen("card_frame"), Some((16, 0)), "one without a light picture keeps the one it has");
        let (s, _ctx) = load(styles(&[("s", json, &pictures[..1])]), "s");
        assert!(s.worn().is_none(), "its file is missing");
    }

    #[test]
    fn range_is_that_of_the_text_area() {
        let (s, _ctx) = load(one(), "plain");
        let w = s.worn().unwrap();
        // The bar's text stands 4 pixels in from each side, where its white frame ends.
        assert_eq!(w.art("top_bar").unwrap().range.hi, [20; 3]);
        // A button's label stands between its left and right frame, and 3 points in from the top and
        // the bottom whatever the frame is.
        assert_eq!(w.looks[1].unwrap().normal.range.hi, [60; 3]);
        // Without insets the whole width counts, and with it the white frame.
        assert_eq!(w.looks[1].unwrap().hover.unwrap().range.hi, [255; 3]);
    }

    #[test]
    fn a_button_can_say_where_its_label_stands() {
        let json = |text: &str| format!(r#"{{"format":1,"author":"A","button":{{"normal":{{"file":"b.png","insets":[4,4,4,4]{text}}}}}}}"#);
        let of = |text: &str| load(styles(&[("s", &json(text), &[("b.png", framed(40, 30, 6, 60))])]), "s").0.worn().unwrap().looks[1].unwrap();
        // The frame is wider than 3 points: without a word on it, its white counts as under the label.
        assert_eq!(of("").normal.range.hi, [255; 3]);
        let look = of(r#","text":[7,6,8,9]"#);
        assert_eq!(look.normal.range.hi, [60; 3]);
        // The plate behind the label stays off that frame too.
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(100.0, 50.0));
        let grey = egui::Color32::from_gray;
        let plate = |look: &Look, rect| match crate::button_look::shapes(look, crate::button_look::State::Normal, rect, grey(0), grey(110), 1.0).pop() {
            Some(egui::Shape::Rect(r)) => r.rect,
            other => panic!("no plate: {other:?}"),
        };
        assert_eq!(plate(&look, rect), egui::Rect::from_min_max(egui::pos2(17.0, 26.0), egui::pos2(102.0, 61.0)));
        // On a button too small for that the plate is all but its outline.
        let small = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(100.0, 14.0));
        assert_eq!(plate(&look, small), small.shrink(3.0));
    }

    #[test]
    fn nothing_is_worn_without_a_style_or_with_an_unknown_one() {
        let ctx = Context::default();
        let mut s = Skins::new(one());
        for id in [None, Some("nobody"), Some("")] {
            s.want(id, &mojave(), None, false, &ctx);
            assert!(!s.loading(), "{id:?}");
            s.poll(&ctx);
            assert!(s.worn().is_none() && s.trouble().is_none(), "{id:?}");
        }
    }

    #[test]
    fn a_newer_format_or_a_missing_file_is_refused_whole() {
        let newer = PLAIN.replace("\"format\":1", "\"format\":2");
        let no_icon: Vec<_> = plain().into_iter().take(2).collect();
        let mut torn = plain();
        torn[1].1.truncate(40);
        for (json, pictures) in [(newer.as_str(), plain()), (PLAIN, no_icon), (PLAIN, torn), ("{", plain()), ("[]", plain())] {
            let (s, ctx) = load(styles(&[("bad", json, &pictures)]), "bad");
            assert!(s.worn().is_none(), "{json}");
            assert_eq!(s.trouble(), Some(Trouble::Unreadable));
            assert_eq!(ctx.tex_manager().read().num_allocated(), Context::default().tex_manager().read().num_allocated(), "no texture of it stays");
        }
    }

    #[test]
    fn a_change_of_style_frees_its_textures() {
        let ctx = Context::default();
        let count = || ctx.tex_manager().read().num_allocated();
        let before = count();
        let mut s = Skins::new(one());
        s.want(Some("plain"), &mojave(), None, false, &ctx);
        settle(&mut s, &ctx);
        assert_eq!(count(), before + 3, "one texture a file");
        // Asked again each frame, it stays as it is.
        s.want(Some("plain"), &mojave(), None, false, &ctx);
        assert!(!s.loading() && s.worn().is_some());
        s.want(None, &mojave(), None, false, &ctx);
        assert_eq!(count(), before);
    }

    #[test]
    fn the_last_pick_wins() {
        let ctx = Context::default();
        let other = PLAIN.replace("88", "99");
        let mut s = Skins::new(styles(&[("a", PLAIN, &plain()), ("b", &other, &plain())]));
        s.want(Some("a"), &mojave(), None, false, &ctx);
        s.want(Some("b"), &mojave(), None, false, &ctx);
        settle(&mut s, &ctx);
        // Long enough for the first one to come in late.
        for _ in 0..50 {
            s.poll(&ctx);
            assert_eq!(s.worn().unwrap().metrics.top_bar_height, Some(99.0));
            std::thread::sleep(Duration::from_millis(2));
        }
        s.want(Some("a"), &mojave(), None, false, &ctx);
        s.want(None, &mojave(), None, false, &ctx);
        assert!(!s.loading());
        for _ in 0..50 {
            s.poll(&ctx);
            assert!(s.worn().is_none(), "a style turned off stays off");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The plain style with a `blend` in it.
    fn blending() -> &'static [BuiltIn] {
        let json = format!(r#"{{"blend":{},{}"#, crate::blend::tests::BLOCK, &PLAIN[1..]);
        styles(&[("plain", &json, &plain())])
    }

    /// The colours `p` is drawn in while the style of [`blending`] is worn.
    fn bent(p: &Palette) -> Option<Palette> {
        let block = format!(r#"{{"blend":{}}}"#, crate::blend::tests::BLOCK);
        Some(Blend::of(&serde_json::from_str(&block).unwrap()).unwrap().unwrap().colours(p))
    }

    #[test]
    fn a_new_theme_keeps_the_old_look_until_the_new_one_is_read() {
        let (mut s, ctx) = load(blending(), "plain");
        let old = s.worn().unwrap();
        assert_eq!(old.colours, Some(mojave()));
        let (_, white) = crate::blend::tests::light_themes()[0];
        s.want(Some("plain"), &white, None, false, &ctx);
        assert!(s.loading() && Rc::ptr_eq(&s.worn().unwrap(), &old), "the window is not drawn plain meanwhile");
        settle(&mut s, &ctx);
        let new = s.worn().unwrap();
        let colours = new.colours.unwrap();
        assert!(colours != white && theme::dark_text(&colours), "the page leans to the style's paper");
        assert!(new.art("top_bar").unwrap().ink.is_some() && old.art("top_bar").unwrap().ink.is_none(), "words for a light theme");
        // Asked again each frame, it stays as it is.
        s.want(Some("plain"), &white, None, false, &ctx);
        assert!(!s.loading() && Rc::ptr_eq(&s.worn().unwrap(), &new));
    }

    #[test]
    fn the_last_theme_wins() {
        let (mut s, ctx) = load(blending(), "plain");
        let (classic, phosphor) = (theme::builtin("classic").palette, theme::builtin("phosphor").palette);
        s.want(Some("plain"), &classic, None, false, &ctx);
        s.want(Some("plain"), &phosphor, None, false, &ctx);
        settle(&mut s, &ctx);
        for _ in 0..50 {
            s.poll(&ctx);
            assert_eq!(s.worn().unwrap().colours, bent(&phosphor));
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_style_that_does_not_blend_is_not_read_again() {
        let (mut s, ctx) = load(one(), "plain");
        let old = s.worn().unwrap();
        s.want(Some("plain"), &theme::builtin("phosphor").palette, None, false, &ctx);
        assert!(!s.loading() && Rc::ptr_eq(&s.worn().unwrap(), &old));
        assert_eq!(old.colours, None, "the theme's own colours stay");
    }

    #[test]
    fn turned_off_and_on_it_wears_the_theme_of_now() {
        let (mut s, ctx) = load(blending(), "plain");
        let phosphor = theme::builtin("phosphor").palette;
        s.want(None, &mojave(), None, false, &ctx);
        s.want(None, &phosphor, None, false, &ctx);
        assert!(!s.loading() && s.worn().is_none());
        s.want(Some("plain"), &phosphor, None, true, &ctx);
        settle(&mut s, &ctx);
        assert_eq!(s.worn().unwrap().colours, bent(&phosphor));
    }

    #[test]
    fn a_style_that_is_off_stays_off_in_another_theme() {
        let d = home("off");
        std::fs::write(d.join(MARKER), "4194305\nplain\n").unwrap();
        let ctx = Context::default();
        let mut s = Skins::new(blending());
        s.want(Some("plain"), &mojave(), Some(&d), false, &ctx);
        s.want(Some("plain"), &theme::builtin("phosphor").palette, Some(&d), false, &ctx);
        assert_eq!((s.trouble(), s.loading()), (Some(Trouble::StoppedLastTime), false));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The JSON of `style` with this for its `blend`.
    fn with_blend(style: &BuiltIn, blend: Option<&str>) -> BuiltIn {
        let mut map: serde_json::Map<String, serde_json::Value> = serde_json::from_str(style.json).unwrap();
        map.remove("blend");
        map.extend(blend.map(|b| ("blend".to_string(), serde_json::from_str(b).unwrap())));
        BuiltIn { json: serde_json::to_string(&map).unwrap().leak(), ..*style }
    }

    #[test]
    fn a_blend_changes_nothing_in_mojave_amber() {
        for style in STYLES {
            let read = |blend| read(&with_blend(style, blend), 8192, &mojave()).unwrap_or_else(|| panic!("{} loads", style.id));
            let (with, without) = (read(Some(crate::blend::tests::BLOCK)), read(None));
            assert_eq!((with.colours, without.colours), (Some(mojave()), None));
            assert!(with.pictures == without.pictures, "{}: a picture changed", style.id);
            assert_eq!(with.ink, without.ink);
            assert!(with.parts.iter().map(|p| (p.range, p.label)).eq(without.parts.iter().map(|p| (p.range, p.label))), "{}", style.id);
        }
    }

    #[test]
    fn lamps_and_neon_keep_their_colours_in_every_theme() {
        // Atomic Radio's nixie tubes; Desert Dusk's bulbs, lamps and neon tubes.
        for (id, lit) in [("atomic", &["top_bar_centre.webp"][..]), ("dusk", &["top_bar.webp", "top_bar_centre.webp", "bottom_bar_strip.webp"])] {
            let style = STYLES.iter().find(|s| s.id == id).unwrap();
            let own = painted(style, &mojave());
            for (name, p) in crate::blend::tests::dark_themes().into_iter().chain(crate::blend::tests::light_themes()) {
                let now = painted(style, &p);
                for file in lit {
                    assert!(now[*file].rgba == own[*file].rgba, "{id}, {name}: {file} changed");
                }
                assert!(name == "mojave" || now["side_bar.webp"].rgba != own["side_bar.webp"].rgba, "{id}, {name}: the rest follows the theme");
            }
        }
    }

    #[test]
    fn a_picture_that_does_two_jobs_is_coloured_for_one() {
        // The first part that names a file decides; no style of ours has a file that is used as two things.
        for style in STYLES {
            let mut roles: BTreeMap<String, Role> = BTreeMap::new();
            for (place, _, part) in parts_of(&Skin(serde_json::from_str(style.json).unwrap())) {
                let file = part.file().unwrap().to_string();
                let role = role(place);
                assert_eq!(*roles.entry(file.clone()).or_insert(role), role, "{}: {file}", style.id);
            }
        }
    }

    #[test]
    fn it_is_loading_until_the_upload() {
        let ctx = Context::default();
        let mut s = Skins::new(one());
        assert!(!s.loading());
        s.want(Some("plain"), &mojave(), None, false, &ctx);
        assert!(s.loading() && s.worn().is_none());
        std::thread::sleep(Duration::from_millis(100));
        assert!(s.loading(), "read is not uploaded: only a poll ends it");
        settle(&mut s, &ctx);
        assert!(s.worn().is_some());
    }

    #[test]
    fn caps_and_budget_hold() {
        // An icon may be 256 pixels a side.
        let json = |file: &str| format!(r#"{{"format":1,"author":"A","icons":{{"home":{{"file":"{file}"}}}}}}"#);
        let icon = |side: u32| load(styles(&[("s", &json("i.png"), &[("i.png", framed(side, 8, 0, 9))])]), "s").0;
        assert!(icon(256).worn().is_some());
        assert_eq!(icon(257).trouble(), Some(Trouble::Unreadable));
        // And all pictures together 64 MiB: four 1024 x 1024 frames of 4 MiB are fine, but not when
        // each of five states of three buttons and four frames has one of its own.
        let big = framed(1024, 1024, 0, 9);
        let states: Vec<String> = ButtonState::ALL.iter().map(|s| format!(r#""{}":{{"file":"b.png"}}"#, s.key())).collect();
        let button = format!("{{{}}}", states.join(","));
        let all = format!(r#"{{"format":1,"author":"A","main_button":{button},"button":{button},"page_button":{button},"card_frame":{{"file":"b.png"}},"content_frame":{{"file":"b.png"}}}}"#);
        assert_eq!(load(styles(&[("s", &all, &[("b.png", big.clone())])]), "s").0.trouble(), Some(Trouble::Unreadable));
        let few = r#"{"format":1,"author":"A","card_frame":{"file":"b.png"},"content_frame":{"file":"b.png"}}"#;
        assert!(load(styles(&[("s", few, &[("b.png", big)])]), "s").0.worn().is_some());
    }

    #[test]
    fn a_marker_of_a_dead_launcher_keeps_the_style_off_until_asked() {
        let d = home("dead");
        let ctx = Context::default();
        let mark = || std::fs::write(d.join(MARKER), "4194305\nplain\n").unwrap();
        mark();
        let mut s = Skins::new(one());
        for _ in 0..3 {
            s.want(Some("plain"), &mojave(), Some(&d), false, &ctx);
            assert!(!s.loading());
        }
        assert!(s.worn().is_none());
        assert_eq!(s.trouble(), Some(Trouble::StoppedLastTime));
        // The next start finds it too: it stays off until the player asks for it.
        let mut again = Skins::new(one());
        again.want(Some("plain"), &mojave(), Some(&d), false, &ctx);
        assert_eq!(again.trouble(), Some(Trouble::StoppedLastTime));
        again.want(Some("plain"), &mojave(), Some(&d), true, &ctx);
        settle(&mut again, &ctx);
        assert!(again.worn().is_some() && again.trouble().is_none());
        assert!(!d.join(MARKER).exists());
        // Another style's marker, or one of this very launcher, keeps nothing off.
        for text in ["4194305\nother\n".to_string(), format!("{}\nplain\n", std::process::id()), "nonsense".into()] {
            std::fs::write(d.join(MARKER), text).unwrap();
            let mut s = Skins::new(one());
            s.want(Some("plain"), &mojave(), Some(&d), false, &ctx);
            settle(&mut s, &ctx);
            assert!(s.worn().is_some());
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_marker_goes_when_the_decode_ends() {
        let d = home("marker");
        let there = marked(Some(&d), "plain", || std::fs::read_to_string(d.join(MARKER)).ok());
        assert_eq!(there, Some(Some(format!("{}\nplain\n", std::process::id()))));
        assert!(!d.join(MARKER).exists());
        // A decoder that panics is a style that cannot be read, not a launcher that died.
        assert_eq!(marked(Some(&d), "plain", || -> u8 { panic!("a test's broken decoder") }), None);
        assert!(!d.join(MARKER).exists());
        // Another launcher's marker is not ours to remove.
        std::fs::write(d.join(MARKER), "1\nplain\n").unwrap();
        clear_marker(&d);
        assert!(d.join(MARKER).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn not_worn_in_a_window_or_scoped() {
        let (s, ctx) = load(one(), "plain");
        set(s.worn());
        let mut seen = Vec::new();
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                seen.push(("page", worn(ui).is_some()));
                crate::theme::scoped(ui.ctx(), crate::theme::builtin("classic").palette, || seen.push(("scoped", worn(ui).is_some())));
            });
            egui::Window::new("dialog").show(ui.ctx(), |ui| seen.push(("window", worn(ui).is_some())));
        });
        set(None);
        for (place, on) in seen {
            assert_eq!(on, place == "page", "{place}");
        }
    }

    /// The pictures of `style` as they are drawn in the theme `p`.
    pub(crate) fn painted(style: &BuiltIn, p: &Palette) -> BTreeMap<String, Decoded> {
        read(style, 8192, p).unwrap_or_else(|| panic!("{} loads", style.id)).pictures.into_iter().map(|(name, d, _)| (name, d)).collect()
    }

    /// As the owner of the launcher picked them from pictures, one for each style.
    #[test]
    fn every_built_in_style_blends_as_picked() {
        let picked = [("riveted", [216, 203, 166]), ("atomic", [230, 219, 189]), ("dusk", [233, 204, 156])];
        assert_eq!(STYLES.len(), picked.len());
        for (id, [r, g, b]) in picked {
            let style = STYLES.iter().find(|s| s.id == id).unwrap();
            let blend = Blend::of(&serde_json::from_str(style.json).unwrap()).unwrap().unwrap_or_else(|| panic!("{id} blends"));
            assert_eq!(blend.paper, Color32::from_rgb(r, g, b), "{id}");
            // Words on its dark parts are the style's own in a light theme, from one place or the other.
            assert!(style.blends() && (blend.ink.is_some() != style.json.contains("\n  \"ink\"")), "{id}");
        }
    }

    #[test]
    fn every_built_in_style_is_complete() {
        for s in STYLES {
            let map: serde_json::Map<String, serde_json::Value> = serde_json::from_str(s.json).unwrap_or_else(|e| panic!("{}: {e}", s.id));
            let skin = Skin(map);
            assert!(skin.author().is_some(), "{}: nobody is credited", s.id);
            assert!(!skin.is_newer_format());
            let known = |k: &str| ["format", "author", "metrics", "ink", "blend", "icons", "main_button", "button", "page_button"].contains(&k) || PARTS.iter().any(|(p, _)| *p == k);
            for key in skin.0.keys() {
                assert!(known(key), "{}: no part is called {key}", s.id);
            }
            let embedded: std::collections::BTreeSet<String> = s.pictures.iter().map(|(n, _)| n.to_string()).collect();
            assert_eq!(skin.referenced_files(), embedded, "{}: files named and files embedded", s.id);
            let (loaded, _ctx) = load(STYLES, s.id);
            let worn = loaded.worn().unwrap_or_else(|| panic!("{} does not load", s.id));
            let m = worn.metrics.resolve_for_window(egui::vec2(900.0, 560.0), true);
            assert!(m.content_size.x >= MIN_CONTENT_WIDTH, "{}: the smallest window", s.id);
        }
    }
}
