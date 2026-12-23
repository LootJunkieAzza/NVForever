//! A player-made theme's button pictures and window icon (phase 3 of #6949;
//! docs/design/launcher-custom-themes.md, "Pictures (phases 2 and 3)") [design]: which file each
//! picture wants (the theme in use's, the editor's draft), the looks the buttons draw this
//! frame, the window icon, and what the editor's rows do.

use super::pictures::{part, part_in_folder, Want};
use super::*;
use crate::button_look::{self, Look};
use crate::custom_theme::{ICON_PART, PARTS};
use crate::theme_picture::Reason;
use eframe::egui::IconData;

/// What the editor's picture rows ask of the App.
pub(super) enum PartAct {
    /// Use the path typed in picture `.0`'s box.
    Typed(usize),
    /// Windows' file picker, for picture `.0`.
    #[cfg(windows)]
    Choose(usize),
    Remove(usize),
}

/// The window icon NVForever's own icon.
pub fn default_icon() -> Option<IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon-64.png")).ok()
}

/// Gives the window `icon`.
#[cfg(not(windows))]
fn set_window_icon(ctx: &egui::Context, _frame: &eframe::Frame, icon: Arc<IconData>) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(icon)));
}

/// Gives the window `icon`. Windows holds two for a window: the title bar shows the small one and
/// Alt+Tab the large one [documented: Microsoft Learn, "WM_SETICON message"], which is the
/// taskbar's too (winit's name for it). egui's command sets the small one only, so both are set
/// here, each at the size it is drawn at (16 and 32 px at 100 %), as eframe does for the icon the
/// window opens with.
#[cfg(windows)]
fn set_window_icon(_ctx: &egui::Context, frame: &eframe::Frame, icon: Arc<IconData>) {
    use image::{imageops, RgbaImage};
    use winit::{platform::windows::WindowExtWindows, window::Icon};
    let Some(window) = frame.winit_window() else { return };
    let Some(picture) = RgbaImage::from_raw(icon.width, icon.height, icon.rgba.clone()) else { return };
    let sized = |side: f64| {
        let side = (side * window.scale_factor()).round() as u32;
        Icon::from_rgba(imageops::resize(&picture, side, side, imageops::FilterType::Lanczos3).into_raw(), side, side).ok()
    };
    if let (Some(small), Some(large)) = (sized(16.0), sized(32.0)) {
        window.set_window_icon(Some(small));
        window.set_taskbar_icon(Some(large));
    }
}

impl App {
    /// Once per frame, before anything is drawn: what each picture wants, and the looks the buttons
    /// draw this frame (the draft's while Show is on, else the theme in use's). A picture nobody
    /// wants any more is dropped, so its texture is freed.
    pub(super) fn part_pictures(&mut self, ctx: &egui::Context) {
        let home = self.home.as_ref().map(|h| h.root.clone());
        for i in 0..PARTS {
            let in_use = self.in_use_folder().and_then(|(dir, c)| part_in_folder(&dir, c, i));
            self.pictures.want(part(false, i), in_use, home.as_deref(), ctx);
            let draft = self.draft_part_want(i);
            self.pictures.want(part(true, i), draft, home.as_deref(), ctx);
        }
        let show = self.themes.editor.as_ref().is_some_and(|e| e.show);
        let mut looks = [None; 3];
        for (k, look) in looks.iter_mut().enumerate() {
            *look = self.pictures.part_pic(show, k * 3).map(|normal| Look {
                normal,
                hover: self.pictures.part_pic(show, k * 3 + 1),
                pressed: self.pictures.part_pic(show, k * 3 + 2),
                selected: None,
                disabled: None,
                on_page: true,
            });
        }
        // A style dresses the buttons in place of the theme's pictures.
        if let Some(worn) = self.skins.worn().filter(|_| self.styled()) {
            looks = worn.looks;
        }
        button_look::set(looks);
    }

    /// Once per frame: gives the window the icon of the theme in use once it has loaded, or
    /// NVForever's own back.
    pub(super) fn window_icon(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        // On Windows eframe sets the icon the window opened with in the first frame that finds the
        // window active, over any set before it, so a theme's waits for the focus.
        if cfg!(windows) && ctx.input(|i| i.viewport().focused) != Some(true) {
            return;
        }
        let Some(icon) = self.pictures.icon_change() else { return };
        if let Some(icon) = icon.or_else(|| default_icon().map(Arc::new)) {
            set_window_icon(ctx, frame, icon);
        }
    }

    /// The file the editor's draft wants for picture `i`.
    fn draft_part_want(&self, i: usize) -> Option<Result<Want, Reason>> {
        let ed = self.themes.editor.as_ref()?;
        if let Some(p) = &ed.picks[i] {
            return Some(Ok(p.clone()));
        }
        part_in_folder(&self.saved_folder()?, &ed.draft, i)
    }

    /// Uses a picture file the player gave in the editor's draft for picture `i`: in place when
    /// it is in the theme's own folder, else read from where it is and copied on Save.
    fn use_part(&mut self, i: usize, path: PathBuf) {
        let own = self.own_file(&path);
        let Some(ed) = self.themes.editor.as_mut() else { return };
        let copied = own.is_some() && ed.draft.part_file(i) == own.as_deref() && ed.draft.part_copied(i);
        ed.draft.set_part(i, own.as_deref().unwrap_or_default(), copied);
        ed.picks[i] = Some(if own.is_some() { Want::InFolder(path) } else { Want::Picked(path) });
        self.pictures.slot(part(true, i)).retry = true;
    }

    pub(super) fn part_act(&mut self, act: PartAct) {
        match act {
            PartAct::Typed(i) => {
                if let Some(p) = self.typed(|e| &e.part_text[i]) {
                    self.use_part(i, p);
                }
            }
            #[cfg(windows)]
            PartAct::Choose(i) => {
                if let Some(p) = super::pictures::choose(crate::custom_theme::part_label(i)) {
                    self.use_part(i, p);
                }
            }
            PartAct::Remove(i) => {
                if let Some(ed) = self.themes.editor.as_mut() {
                    ed.draft.clear_part(i);
                    // A kind's normal picture takes its hover and pressed ones with it.
                    let end = if i != ICON_PART && i % 3 == 0 { i + 3 } else { i + 1 };
                    ed.picks[i..end].fill(None);
                }
            }
        }
    }
}
