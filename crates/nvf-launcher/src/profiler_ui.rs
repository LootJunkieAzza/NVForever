//! The profiler channel's launcher UI (#8602): the hide-until-the-last-phase gate, the PROFILER
//! mark beside the version and, since phase 4, the PROFILER page: a benchmark scene or a save,
//! run with Tracy and captured by [`crate::profiler`]. Every button is [`crate::app`]'s
//! (`gold_button`, `big_button`), as #7210 asks.

use crate::bench::{self, Look, Preset, Tier};
use crate::profiler::{self, Mode, Plan, RunInfo, SaveEntry, Session};
use crate::theme;
use eframe::egui::{self, CornerRadius, Frame, Margin, RichText};
use fnv_install::{plugins, EngineHome, GameInstall};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Set to `1` to show the profiler channel's UI (the Build radio, Remove, the first-switch
/// dialog, the hand-over to it). Unset, Stable and Nightly look and act as before.
pub const GATE_ENV: &str = "NVF_LAUNCHER_PROFILER_UI";

/// Whether the gate value `v` turns the profiler UI on: exactly `1`.
pub fn enabled_from(v: Option<&str>) -> bool {
    v == Some("1")
}

/// Whether the profiler UI is on in this process.
pub fn enabled() -> bool {
    enabled_from(std::env::var(GATE_ENV).ok().as_deref())
}

/// The PROFILER mark beside the version, as [`crate::app`]'s NIGHTLY one.
pub fn profiler_badge(ui: &mut egui::Ui, size: f32) {
    Frame::new().fill(theme::p().gold).corner_radius(CornerRadius::same(3)).inner_margin(Margin::symmetric(5, 1)).show(ui, |ui| {
        ui.label(RichText::new("PROFILER").size(size).strong().color(theme::p().on_gold));
    }).response.on_hover_text("A build of the newest code with the Tracy profiler in it. It runs slower than Stable and Nightly, and it sends no automatic reports.");
}


/// What the page reads from the launcher, per frame.
pub struct Env<'a> {
    pub home: Option<&'a EngineHome>,
    pub game: Option<&'a GameInstall>,
    /// The game program (`nvforever`), when it was found.
    pub exe: Option<&'a Path>,
    /// NVForever.ini as the launcher has it, for "My settings"' window.
    pub ini_text: &'a str,
    /// TTW is in the load order: its scenes are listed.
    pub ttw: bool,
    /// The game or the Benchmark page runs: nothing starts here meanwhile.
    pub busy: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Benchmark,
    Save,
}

/// The page's state: its choices, and the run when there is one.
pub struct ProfilerUi {
    page: Page,
    scene: usize,
    mine: bool,
    preset: Preset,
    tier: Option<Tier>,
    tiers: Option<(PathBuf, Vec<Tier>)>,
    saves: Option<Vec<SaveEntry>>,
    save: Option<PathBuf>,
    secs: u32,
    session: Option<Session>,
    message: Option<(String, bool)>,
    /// Whether `latest/` held a capture, where and when it was looked (re-looked every few seconds).
    latest_seen: Option<(PathBuf, bool, std::time::Instant)>,
}

impl Default for ProfilerUi {
    fn default() -> ProfilerUi {
        ProfilerUi { page: Page::Benchmark, scene: 0, mine: false, preset: Preset::Vanilla, tier: None, tiers: None, saves: None, save: None, secs: profiler::DEFAULT_SECS, session: None, message: None, latest_seen: None }
    }
}

/// `name` cut in the middle to at most `max` characters.
fn shorten(name: &str, max: usize) -> String {
    let n: Vec<char> = name.chars().collect();
    if n.len() <= max {
        return name.to_string();
    }
    let keep = max.saturating_sub(1);
    let (a, b) = (keep.div_ceil(2), keep / 2);
    format!("{}…{}", n[..a].iter().collect::<String>(), n[n.len() - b..].iter().collect::<String>())
}

fn clock(d: std::time::Duration) -> String {
    format!("{}:{:02}", d.as_secs() / 60, d.as_secs() % 60)
}

impl ProfilerUi {
    /// Follow the run. Whether it still runs. Never waits.
    pub fn poll(&mut self) -> bool {
        if let Some(s) = &mut self.session {
            if let Some(o) = s.poll() {
                self.message = Some((o.message, o.error));
                self.session = None;
                self.latest_seen = None;
                self.saves = None;
            }
        }
        self.session.is_some()
    }

    /// Whether a run is going: Play, the Benchmark page, the updater and closing wait for it.
    pub fn running(&self) -> bool {
        self.session.is_some()
    }

    /// The launcher is closing: end the capture program and drop the staged run.
    pub fn cleanup_on_exit(&mut self) {
        if let Some(mut s) = self.session.take() {
            s.abandon();
        }
    }

    fn tiers(&mut self, env: &Env) -> Vec<Tier> {
        let Some(g) = env.game else { return Vec::new() };
        let dir = bench::quality_folder(&g.root);
        if self.tiers.as_ref().is_none_or(|(d, _)| *d != dir) {
            let found = bench::tiers_in(&dir);
            self.tiers = Some((dir, found));
        }
        self.tiers.as_ref().map(|(_, t)| t.clone()).unwrap_or_default()
    }

    /// The page. The rect it used, for layout checks.
    pub fn show(&mut self, ui: &mut egui::Ui, env: &Env) -> egui::Rect {
        let w = ui.available_width();
        egui::ScrollArea::vertical().id_salt("profiler-page").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(w);
            crate::app::card(ui, |ui| {
                ui.set_width(ui.available_width());
                self.intro(ui);
                ui.add_space(8.0);
                match (env.home, &self.session) {
                    (None, _) => {
                        ui.label(RichText::new("No home folder was found, so there is nowhere to keep a capture.").color(theme::p().bad));
                    }
                    (Some(_), Some(_)) => self.run_card(ui),
                    (Some(home), None) => self.setup(ui, env, home),
                }
                if let Some((m, bad)) = &self.message {
                    ui.add_space(8.0);
                    ui.label(RichText::new(m).color(if *bad { theme::p().bad } else { theme::p().text }));
                }
                if let Some(home) = env.home {
                    self.results(ui, home, env.busy);
                }
            });
            ui.min_rect()
        })
        .inner
    }

    fn intro(&self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Profile with Tracy").strong().size(18.0));
        ui.label("Run a benchmark scene, or a save, with the Tracy profiler on, and keep the recording. The game runs slower while it is profiled, and sends no automatic reports.");
        ui.label(
            RichText::new("Privacy: the recording (a .tracy file) stays on this PC in captures/latest/ of your NVForever folder and is never uploaded automatically. It can hold local file paths, such as your user name or mod folder names. Look it over before you share it.")
                .small()
                .color(theme::p().weak),
        );
    }

    fn setup(&mut self, ui: &mut egui::Ui, env: &Env, home: &EngineHome) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("What to profile").strong());
            ui.radio_value(&mut self.page, Page::Benchmark, "Benchmark scene");
            ui.radio_value(&mut self.page, Page::Save, "Save");
        });
        ui.add_space(4.0);
        let why = if env.busy {
            Some("The game, a benchmark, or a mod install is running. Wait for it to finish first.")
        } else if env.exe.is_none() {
            Some("The game program was not found: pick it on the Game folder page.")
        } else {
            None
        };
        match self.page {
            Page::Benchmark => self.benchmark_setup(ui, env, home, why),
            Page::Save => self.save_setup(ui, env, home, why),
        }
        if let Some(w) = why {
            ui.label(RichText::new(w).small().color(theme::p().weak));
        }
    }

    fn benchmark_setup(&mut self, ui: &mut egui::Ui, env: &Env, home: &EngineHome, why: Option<&str>) {
        let scenes = profiler::scenes(env.ttw);
        self.scene = self.scene.min(scenes.len() - 1);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Scene").strong());
            egui::ComboBox::from_id_salt("profiler-scene").selected_text(scenes[self.scene]).show_ui(ui, |ui| {
                for (i, s) in scenes.iter().enumerate() {
                    ui.selectable_value(&mut self.scene, i, *s);
                }
            });
        });
        let tiers = self.tiers(env);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Look").strong());
            ui.radio_value(&mut self.mine, false, "Fixed look");
            ui.radio_value(&mut self.mine, true, "My settings");
            if !self.mine {
                ui.radio_value(&mut self.preset, Preset::Vanilla, Preset::Vanilla.label());
                ui.radio_value(&mut self.preset, Preset::Enhanced, Preset::Enhanced.label());
            }
        });
        let chosen = bench::chosen_tier(self.tier, &tiers);
        if !self.mine && !tiers.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Quality").strong());
                egui::ComboBox::from_id_salt("profiler-tier").selected_text(chosen.map_or("", Tier::label)).show_ui(ui, |ui| {
                    for t in &tiers {
                        ui.selectable_value(&mut self.tier, Some(*t), t.label());
                    }
                });
            });
        }
        ui.add_space(6.0);
        let go = ui.add_enabled_ui(why.is_none(), |ui| crate::app::big_button(ui, "Run profiled benchmark", "One scene, Tracy on", true, 46.0)).inner;
        if go.clicked() {
            let look = if self.mine { Look::Mine } else { Look::Fixed(self.preset, chosen) };
            let ini = std::fs::read_to_string(home.config_file()).unwrap_or_else(|_| env.ini_text.to_string());
            let window = if self.mine { bench::window_args(&ini) } else { Vec::new() };
            let subject = format!("{}, {}", scenes[self.scene], look.label());
            let mode = Mode::Benchmark { scene: scenes[self.scene].to_string(), look, window };
            self.launch(env, home, mode, "benchmark", subject, profiler::BENCH_CAPTURE_SECS);
        }
    }

    fn save_setup(&mut self, ui: &mut egui::Ui, env: &Env, home: &EngineHome, why: Option<&str>) {
        let saves = self.saves.get_or_insert_with(|| profiler::list_saves(home)).clone();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Save").strong());
            if ui.add(crate::app::gold_button("Refresh", false)).on_hover_text("Read the save folders again.").clicked() {
                self.saves = None;
            }
        });
        if saves.is_empty() {
            ui.label(RichText::new("No saves were found in the Stable, Nightly or Profiler save folders.").color(theme::p().weak));
        }
        let now = SystemTime::now();
        egui::ScrollArea::vertical().id_salt("profiler-saves").max_height(110.0).auto_shrink([false, true]).show(ui, |ui| {
            for s in &saves {
                let text = format!("[{}] {} · {}", profiler::channel_label(s.channel), shorten(&s.name, 34), bench::age(now, s.modified));
                let mut on = self.save.as_deref() == Some(s.path.as_path());
                if ui.selectable_label(on, text).on_hover_text(s.path.display().to_string()).clicked() {
                    on = true;
                }
                if on {
                    self.save = Some(s.path.clone());
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Capture length").strong());
            for d in profiler::DURATIONS {
                ui.radio_value(&mut self.secs, d, format!("{d} s"));
            }
        });
        ui.add_space(6.0);
        let ready = why.is_none() && self.save.is_some();
        let go = ui.add_enabled_ui(ready, |ui| crate::app::big_button(ui, "Launch game for profiling", "Then press Start capture", true, 46.0)).inner;
        if go.clicked() {
            if let Some(src) = self.save.clone() {
                let subject = src.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                self.launch(env, home, Mode::Save { src }, "save", subject, self.secs);
            }
        }
    }

    fn launch(&mut self, env: &Env, home: &EngineHome, mode: Mode, kind: &str, subject: String, secs: u32) {
        let Some(exe) = env.exe else { return };
        let info = RunInfo { build: nvf_build::describe().to_string(), commit: nvf_build::commit().unwrap_or("unknown").to_string(), mode: kind.to_string(), subject, secs };
        let plan = Plan {
            exe: exe.to_path_buf(),
            home: home.root.clone(),
            game: env.game.cloned(),
            mode,
            secs,
            layers: plugins::mod_content_layers(&home.mods()),
            info,
            port: profiler::TRACY_PORT,
        };
        match Session::start(plan) {
            Ok(s) => {
                self.message = None;
                self.session = Some(s);
            }
            Err(e) => self.message = Some((e, true)),
        }
    }

    fn run_card(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &mut self.session else { return };
        if s.is_benchmark() {
            ui.label(RichText::new("The benchmark scene is running with Tracy on. The capture is kept when the game window closes by itself.").strong());
        } else if let Some(why) = s.capture_failed() {
            ui.label(RichText::new(format!("The capture failed: {why}. Close the game before starting another run.")).strong().color(theme::p().bad));
        } else if s.capture_finished() {
            ui.label(RichText::new("The capture is recorded. Close the game to keep it.").strong());
        } else if s.can_start_capture() {
            ui.label(RichText::new("The game is loading the save. Walk to where it is slow, then press Start capture.").strong());
        }
        if let Some((elapsed, secs, stopping)) = s.capture_progress() {
            let frac = (elapsed.as_secs_f32() / secs.max(1) as f32).clamp(0.0, 1.0);
            let left = std::time::Duration::from_secs(u64::from(secs)).saturating_sub(elapsed);
            let what = if stopping { "Stopping…".to_string() } else { format!("{} of {} · {} left", clock(elapsed), clock(std::time::Duration::from_secs(u64::from(secs))), clock(left)) };
            ui.add(egui::ProgressBar::new(frac).text(what));
        }
        ui.horizontal_wrapped(|ui| {
            if s.can_start_capture() && ui.add(crate::app::gold_button("Start capture", true)).clicked() {
                if let Err(e) = s.start_capture() {
                    self.message = Some((e, true));
                }
            }
            if s.capture_progress().is_some_and(|(_, _, stopping)| !stopping) && !s.is_benchmark() && ui.add(crate::app::gold_button("Stop capture", true)).clicked() {
                s.stop_capture();
            }
        });
        ui.label(RichText::new("The launcher stays open until the run ends.").small().color(theme::p().weak));
    }

    fn results(&mut self, ui: &mut egui::Ui, home: &EngineHome, busy: bool) {
        let latest = profiler::latest_dir(&home.root);
        let stale = self.latest_seen.as_ref().is_none_or(|(p, _, at)| *p != latest || at.elapsed() >= std::time::Duration::from_secs(2));
        if stale {
            let seen = std::fs::metadata(latest.join(profiler::CAPTURE_FILE)).is_ok_and(|m| m.is_file() && m.len() > 0);
            self.latest_seen = Some((latest.clone(), seen, std::time::Instant::now()));
            // No timed repaint while the game runs or a session is live (#6520): the app repaints
            // itself then, and the next frame after it ends refreshes this by itself.
            if !(busy || self.session.is_some()) {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
            }
        }
        let have = self.latest_seen.as_ref().is_some_and(|(_, seen, _)| *seen);
        if have {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add(crate::app::gold_button("Open capture folder", false)).on_hover_text(latest.display().to_string()).clicked() {
                    crate::launch::open_folder(&latest);
                }
                ui.label(RichText::new("The last capture only: a new one replaces it.").small().color(theme::p().weak));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_exactly_one() {
        assert!(enabled_from(Some("1")));
        for v in [None, Some(""), Some("0"), Some("true"), Some("11"), Some(" 1")] {
            assert!(!enabled_from(v), "{v:?}");
        }
        assert_eq!(GATE_ENV, "NVF_LAUNCHER_PROFILER_UI");
    }
    /// The words a frame drew.
    fn words(s: &egui::Shape, out: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| words(s, out)),
            _ => {}
        }
    }

    /// One settled frame of the page in the real geometry at `size`: the 210 px nav panel, the
    /// central panel's margins. The words, the central panel's inner rect and what the page used.
    fn shown(ui_state: &mut ProfilerUi, env: &Env, theme_id: &str, size: egui::Vec2) -> (Vec<String>, egui::Rect, egui::Rect) {
        let ctx = egui::Context::default();
        theme::set_palette(theme::builtin(theme_id).palette);
        theme::apply(&ctx);
        let (mut all, mut inner, mut used) = (Vec::new(), egui::Rect::NOTHING, egui::Rect::NOTHING);
        for _ in 0..2 {
            all.clear();
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), focused: true, ..Default::default() };
            let mut out = ctx.run_ui(input, |root| {
                egui::Panel::left("nav").exact_size(210.0).resizable(false).frame(Frame::new().inner_margin(Margin::same(12))).show(root, |_| {});
                egui::CentralPanel::default().frame(Frame::new().inner_margin(Margin::symmetric(16, 8))).show(root, |ui| {
                    inner = ui.max_rect();
                    used = ui_state.show(ui, env);
                });
            });
            for c in &out.shapes {
                words(&c.shape, &mut all);
            }
            out.textures_delta.clear();
            out.drop_without_applying_deltas();
        }
        (all, inner, used)
    }

    fn temp_home(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nvf-profiler-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn no_button_here_bypasses_the_launchers_own() {
        let src = include_str!("profiler_ui.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        for banned in ["ui.button(", "Button::new(", "small_button("] {
            assert!(!code.contains(banned), "profiler_ui.rs has {banned} (#7210)");
        }
        assert!(code.contains("crate::app::gold_button") && code.contains("crate::app::big_button"));
    }

    #[test]
    fn the_page_fits_900_by_560_in_every_theme_in_both_modes() {
        let root = temp_home("fit");
        let home = EngineHome::new(&root);
        for ch in [nvf_build::Channel::Stable, nvf_build::Channel::Nightly, nvf_build::Channel::Profiler] {
            let dir = home.for_channel(ch).saves();
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{}-a-very-long-save-name-that-goes-on-and-on-and-on-and-on-and-on.nvfsave", profiler::channel_label(ch))), b"s").unwrap();
        }
        std::fs::create_dir_all(profiler::latest_dir(&root)).unwrap();
        std::fs::write(profiler::latest_dir(&root).join(profiler::CAPTURE_FILE), b"t").unwrap();
        let exe = root.join("nvforever");
        for t in theme::THEMES {
            for page in [Page::Benchmark, Page::Save] {
                let env = Env { home: Some(&home), game: None, exe: Some(&exe), ini_text: "", ttw: true, busy: false };
                let mut ui_state = ProfilerUi { page, ..ProfilerUi::default() };
                let (words, inner, used) = shown(&mut ui_state, &env, t.id, egui::Vec2::new(900.0, 560.0));
                // 658 px: the card's 626 px and its two 16 px margins.
                assert!((inner.width() - 658.0).abs() <= 3.0, "{}: central panel {} px", t.id, inner.width());
                assert!(used.right() <= inner.right() + 0.5 && used.left() >= inner.left() - 0.5, "{} {page:?}: page spans {}..{}, panel {}..{}", t.id, used.left(), used.right(), inner.left(), inner.right());
                assert!(words.iter().any(|w| w == "Open capture folder"), "{} {page:?}: {words:?}", t.id);
                assert!(words.iter().any(|w| w.starts_with("Privacy:")), "{} {page:?}", t.id);
                let want = if page == Page::Benchmark { "Run profiled benchmark" } else { "Launch game for profiling" };
                assert!(words.iter().any(|w| w == want), "{} {page:?}: {words:?}", t.id);
                if page == Page::Save {
                    assert!(words.iter().any(|w| w.starts_with("[Profiler]") && w.contains('…')), "{}: {words:?}", t.id);
                    for d in ["30 s", "60 s", "120 s"] {
                        assert!(words.iter().any(|w| w == d), "{}: {d}", t.id);
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn no_capture_yet_no_open_button_and_no_home_a_plain_notice() {
        let root = temp_home("none");
        let home = EngineHome::new(&root);
        let env = Env { home: Some(&home), game: None, exe: None, ini_text: "", ttw: false, busy: false };
        let (words, _, _) = shown(&mut ProfilerUi::default(), &env, "classic", egui::Vec2::new(900.0, 560.0));
        assert!(!words.iter().any(|w| w == "Open capture folder"));
        assert!(words.iter().any(|w| w.contains("game program was not found")), "{words:?}");
        let env = Env { home: None, ..env };
        let (words, _, _) = shown(&mut ProfilerUi::default(), &env, "classic", egui::Vec2::new(900.0, 560.0));
        assert!(words.iter().any(|w| w.contains("No home folder")), "{words:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn long_names_are_cut_in_the_middle() {
        assert_eq!(shorten("short", 10), "short");
        let s = shorten("abcdefghijklmnopqrstuvwxyz", 10);
        assert_eq!(s.chars().count(), 10);
        assert!(s.starts_with("abcde") && s.ends_with("wxyz") && s.contains('…'));
        assert_eq!(clock(std::time::Duration::from_secs(75)), "1:15");
    }

    #[test]
    fn an_idle_page_is_not_running_and_cleans_up_nothing() {
        let mut p = ProfilerUi::default();
        assert!(!p.running() && !p.poll());
        p.cleanup_on_exit();
    }
}
