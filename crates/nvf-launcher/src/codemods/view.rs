use super::{
    developer,
    install::{self, Local, Receipt},
    UNREADABLE, *,
};
use crate::theme;
use eframe::egui::{self, RichText};
use fnv_install::EngineHome;
use std::sync::mpsc::{self, Receiver};

mod store;
use store::badge;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Browse,
    Installed,
}

#[derive(Default)]
pub(crate) struct Browser {
    sources: Vec<Repo>,
    catalogs: Vec<(Repo, Result<Catalog, String>)>,
    local: Option<Local>,
    refresh: Option<Receiver<(Repo, Result<Catalog, String>)>>,
    operation: Option<Receiver<Result<String, String>>>,
    ready: bool,
    note: Option<(String, bool)>,
    enter_source: Option<String>,
    confirmation: Option<Confirm>,
    search: String,
    source_filter: Option<Repo>,
    tier_filter: Option<Tier>,
    permission_filter: Option<&'static str>,
    state_filter: StatusFilter,
    tab: Tab,
    /// The mod whose details replace the grid.
    selected: Option<(Repo, String)>,
    /// The card Back returns the focus to, and whether it has asked for it.
    back_to: Option<((Repo, String), bool)>,
    /// Screenshot aid: the mod whose details open once a source lists it.
    open_id: Option<String>,
    rollback: Option<String>,
    developer: developer::Options,
    developer_popup: Option<DeveloperPopup>,
}

/// The developer options being edited; nothing is stored until OK.
struct DeveloperPopup {
    draft: developer::Options,
    /// Opened by ticking "Developer mode": OK turns it on.
    first: bool,
    /// Waiting for the key to set.
    listening: bool,
    /// F8, the panel's own key, was just pressed for it.
    refused_f8: bool,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum StatusFilter {
    #[default]
    All,
    Compatible,
    Incompatible,
    Installed,
    UpdateAvailable,
}

enum Confirm {
    Add(Repo),
    RemoveSource(Repo),
    Uninstall(String, Receipt),
}

enum Action {
    Install {
        repo: Repo,
        id: String,
        release: Box<Release>,
        installed: Option<Receipt>,
        pin: bool,
    },
    Pin(String, Receipt, bool),
    Uninstall(String, Receipt),
}

fn updateable(repo: &Repo, entry: &Entry, installed: Option<&Receipt>) -> bool {
    installed.is_some_and(|r| {
        r.repo.matches(repo)
            && !r.pinned
            && entry.current.compatible()
            && version::compare(&entry.current.info.version, &r.version).is_some_and(|o| o.is_gt())
    })
}

impl Browser {
    pub(crate) fn from_cli(value: Result<String, String>) -> Self {
        match value.and_then(Repo::try_from) {
            Ok(repo) => Self {
                confirmation: Some(Confirm::Add(repo)),
                ..Self::default()
            },
            Err(error) => Self {
                note: Some((error, true)),
                ..Self::default()
            },
        }
    }

    pub(crate) fn open(&mut self) {
        // Re-read the plugin list and installed mods when returning to the page.
        self.local = None;
    }

    fn set_developer_mode(&mut self, home: &EngineHome, on: bool) {
        if on && !self.developer.seen {
            self.open_developer_options(true);
            return;
        }
        let mut next = self.developer.clone();
        next.mode = on;
        self.store_developer(home, next);
    }

    fn open_developer_options(&mut self, first: bool) {
        self.developer_popup = Some(DeveloperPopup {
            draft: self.developer.clone(),
            first,
            listening: false,
            refused_f8: false,
        });
    }

    fn close_developer_options(&mut self, home: &EngineHome, accept: bool) {
        let Some(popup) = self.developer_popup.take() else {
            return;
        };
        if !accept {
            return;
        }
        let mut next = popup.draft;
        next.seen = true;
        next.mode |= popup.first;
        self.store_developer(home, next);
    }

    fn store_developer(&mut self, home: &EngineHome, next: developer::Options) {
        match developer::write(home, &next) {
            Ok(()) => self.developer = next,
            Err(error) => self.note = Some((error, true)),
        }
    }

    /// The developer controls, in the row the caller has open.
    fn developer_row(&mut self, ui: &mut egui::Ui, home: &EngineHome) {
        let mut on = self.developer.mode;
        let idle = self.operation.is_none();
        if ui
            .add_enabled(idle, egui::Checkbox::new(&mut on, "Developer mode"))
            .changed()
        {
            self.set_developer_mode(home, on);
        }
        if ui
            .add_enabled(idle, egui::Button::new("Developer options…"))
            .clicked()
        {
            self.open_developer_options(false);
        }
    }

    /// `ini` is NVForever.ini, for the game's controls.
    fn developer_dialog(&mut self, ctx: &egui::Context, home: &EngineHome, ini: &str) {
        let Some(popup) = &mut self.developer_popup else {
            return;
        };
        if popup.listening {
            // Taken before the dialog sees them: Escape only stops the waiting.
            let pressed = ctx.input_mut(|input| {
                let pressed = input.events.iter().find_map(|event| match event {
                    egui::Event::Key {
                        key, pressed: true, ..
                    } => Some(*key),
                    _ => None,
                });
                if let Some(key) = pressed {
                    input.consume_key(input.modifiers, key);
                }
                pressed
            });
            match pressed.map(|key| (key, developer::key_name(key))) {
                Some((egui::Key::Escape, _)) => popup.listening = false,
                Some((egui::Key::F8, _)) => {
                    popup.listening = false;
                    popup.refused_f8 = true;
                }
                Some((_, Some(name))) => {
                    popup.draft.key = name.to_owned();
                    popup.listening = false;
                }
                _ => {}
            }
        }
        let response = egui::Modal::new(egui::Id::unique("codemod-developer-options")).show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.heading("Developer options");
            ui.horizontal(|ui| {
                ui.label("Refresh key");
                let shown = if popup.listening {
                    "Press a key…"
                } else if popup.draft.key.is_empty() {
                    "No key set"
                } else {
                    &popup.draft.key
                };
                if ui.button(shown).clicked() {
                    popup.listening = true;
                    popup.refused_f8 = false;
                }
                if ui
                    .add_enabled(!popup.draft.key.is_empty(), egui::Button::new("Clear"))
                    .clicked()
                {
                    popup.draft.key.clear();
                }
            });
            if popup.refused_f8 {
                ui.colored_label(theme::p().gold, "F8 opens the panel, so it cannot be the refresh key.");
            }
            if let Some(control) = developer::control_using(ini, &popup.draft.key) {
                ui.colored_label(
                    theme::p().gold,
                    format!("The game control \"{control}\" uses this key, and wins over refresh."),
                );
            }
            ui.checkbox(&mut popup.draft.file_reload, "Reload when files change");
            ui.colored_label(
                theme::p().gold,
                "A refresh restarts all code mods: saved storage is kept, what they made while running (quests, markers, orders) goes. Refreshed mods don't ask for permissions again. Use developer mode only with mods you trust.",
            );
            ui.label(
                "Changes made in the launcher apply in a running game with \"Refresh code mods\" (F8) or your refresh key.",
            );
            ui.horizontal(|ui| {
                let accept = ui.button("OK").clicked();
                let cancel = ui.button("Cancel").clicked();
                (accept, cancel)
            })
            .inner
        });
        let (accept, cancel) = response.inner;
        if accept || cancel || response.should_close() {
            self.close_developer_options(home, accept);
        }
    }

    pub(crate) fn page(&mut self, ui: &mut egui::Ui, home: Option<&EngineHome>, ini: &str) {
        ui.horizontal(|ui| {
            ui.heading("Code Mods");
            ui.add_space(12.0);
            for (tab, label) in [(Tab::Browse, "Browse"), (Tab::Installed, "Installed")] {
                if ui.selectable_label(self.tab == tab, label).clicked() {
                    self.tab = tab;
                    self.selected = None;
                    self.back_to = None;
                    self.rollback = None;
                }
            }
            // Beside the tabs, so the filters fit one row in the smallest window.
            if self.selected.is_none() {
                ui.add_space(12.0);
                let width = ui.available_width().min(280.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search code mods")
                        .desired_width(width),
                );
            }
        });
        let Some(home) = home else {
            ui.label("NVForever needs a home folder before it can manage code mods.");
            return;
        };
        self.poll(ui);
        if self.local.is_none() {
            match developer::read(home) {
                Ok(options) => self.developer = options,
                Err(error) => self.note = Some((error, true)),
            }
            let game = install::game_install(ini);
            if let Err(error) = fnv_install::guard_write(&home.root, game.as_ref()) {
                ui.colored_label(theme::p().bad, error.to_string());
                return;
            }
            let recovered = if self.operation.is_none() {
                install::recover_pending(home)
            } else {
                Ok(())
            };
            if let Err(error) = recovered {
                ui.colored_label(theme::p().bad, format!("Code-mod recovery: {error}"));
            }
            match install::active_plugins(home, game.as_ref()).and_then(|active| {
                Local::read(home, active, game.as_ref().map(|g| g.data.as_path()))
            }) {
                Ok(local) => self.local = Some(local),
                Err(error) => {
                    ui.colored_label(theme::p().bad, format!("Could not read installed code mods: {error}"));
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_secs(2));
                }
            }
        }
        // A protocol invocation asks for consent before starting any catalog request.
        if !self.ready && self.confirmation.is_none() {
            self.reload(home, ui.ctx());
        }

        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.operation.is_none(), egui::Button::new("Add Source…"))
                .clicked()
            {
                self.enter_source = Some(String::new());
            }
            if ui
                .add_enabled(
                    self.refresh.is_none() && self.operation.is_none(),
                    egui::Button::new("Refresh"),
                )
                .clicked()
            {
                self.open();
                self.reload(home, ui.ctx());
            }
            self.developer_row(ui, home);
            if self.refresh.is_some() || self.operation.is_some() {
                ui.spinner();
                ui.label(if self.operation.is_some() {
                    "Applying change…"
                } else {
                    "Checking sources…"
                });
            }
        });
        if let Some((note, error)) = &self.note {
            ui.colored_label(if *error { theme::p().bad } else { theme::p().good }, note);
        }
        self.open_from_aid();
        let action = if self.selected.is_some() {
            ui.separator();
            self.details(ui)
        } else {
            self.source_list(ui);
            self.filters(ui);
            ui.separator();
            self.grid(ui);
            None
        };
        if let Some(action) = action {
            self.run(home.clone(), ui.ctx().clone(), action);
        }
        self.source_dialog(ui.ctx(), home);
        self.developer_dialog(ui.ctx(), home, ini);
    }

    fn poll(&mut self, ui: &mut egui::Ui) {
        if let Some(receiver) = &self.refresh {
            loop {
                match receiver.try_recv() {
                    Ok(result) => self.catalogs.push(result),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.refresh = None;
                        break;
                    }
                }
            }
        }
        if let Some(receiver) = &self.operation {
            let result = match receiver.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err("Code-mod operation stopped unexpectedly.".into())
                }
            };
            self.operation = None;
            self.local = None;
            self.note = Some(match result {
                Ok(note) => (note, false),
                Err(error) => (error, true),
            });
            ui.ctx().request_repaint();
        }
    }

    fn reload(&mut self, home: &EngineHome, ctx: &egui::Context) {
        self.ready = true;
        let sources = match install::sources(home) {
            Ok(sources) => sources,
            Err(error) => {
                self.note = Some((error, true));
                vec![Repo(OFFICIAL.to_owned())]
            }
        };
        self.sources = sources.clone();
        self.catalogs.clear();
        self.source_filter = self
            .source_filter
            .take()
            .filter(|r| sources.iter().any(|s| s.matches(r)));
        let (send, receive) = mpsc::channel();
        self.refresh = Some(receive);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for repo in sources {
                let catalog = fetch_catalog(&repo);
                if send.send((repo, catalog)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            drop(send);
            ctx.request_repaint();
        });
    }

    fn source_list(&mut self, ui: &mut egui::Ui) {
        let any_errors = self.catalogs.iter().any(|(_, result)| result.is_err());
        let title = if any_errors {
            "Sources · Check connection or release"
        } else {
            "Sources"
        };
        egui::CollapsingHeader::new(title).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("codemod-sources")
                .max_height(140.0)
                .show(ui, |ui| {
                    for source in &self.sources {
                        let catalog = self.catalogs.iter().find(|(repo, _)| repo.matches(source));
                        ui.horizontal_wrapped(|ui| {
                            badge(ui, source);
                            if let Some((_, Ok(catalog))) = catalog {
                                ui.label(format!(
                                    "{} · {} · {}",
                                    catalog.name, catalog.source_id, catalog.generated_at
                                ));
                            }
                            ui.hyperlink_to(&source.0, source.url());
                            if !source.verified()
                                && ui
                                    .add_enabled(
                                        self.operation.is_none(),
                                        egui::Button::new("Remove source"),
                                    )
                                    .clicked()
                            {
                                self.confirmation = Some(Confirm::RemoveSource(source.clone()));
                            }
                        });
                        if let Some((_, Err(error))) = catalog {
                            ui.colored_label(theme::p().weak, error);
                        }
                    }
                });
        });
    }

    fn filters(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("codemod-source")
                .selected_text(self.source_filter.as_ref().map_or("All sources", |r| &r.0))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.source_filter, None, "All sources");
                    for repo in &self.sources {
                        ui.selectable_value(&mut self.source_filter, Some(repo.clone()), &repo.0);
                    }
                });
            egui::ComboBox::from_id_salt("codemod-tier")
                .selected_text(self.tier_filter.map_or("All tiers", tier_name))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.tier_filter, None, "All tiers");
                    for tier in [Tier::Visual, Tier::Gameplay] {
                        ui.selectable_value(&mut self.tier_filter, Some(tier), tier_name(tier));
                    }
                });
            egui::ComboBox::from_id_salt("codemod-permission")
                .selected_text(self.permission_filter.unwrap_or("All permissions"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.permission_filter, None, "All permissions");
                    for &(permission, words) in PERMISSIONS {
                        ui.selectable_value(&mut self.permission_filter, Some(permission), words);
                    }
                });
            let choices = [
                (StatusFilter::All, "All statuses"),
                (StatusFilter::Compatible, "Compatible"),
                (StatusFilter::Incompatible, "Incompatible"),
                (StatusFilter::Installed, "Installed"),
                (StatusFilter::UpdateAvailable, "Update available"),
            ];
            let name = choices
                .iter()
                .find(|(s, _)| *s == self.state_filter)
                .map_or("", |(_, name)| *name);
            egui::ComboBox::from_id_salt("codemod-status")
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for (status, name) in choices {
                        ui.selectable_value(&mut self.state_filter, status, name);
                    }
                });
        });
    }

    fn source_dialog(&mut self, ctx: &egui::Context, home: &EngineHome) {
        if let Some(input) = &mut self.enter_source {
            let mut next = None;
            let mut cancel = false;
            egui::Modal::new(egui::Id::unique("enter-codemod-source")).show(ctx, |ui| {
                ui.heading("Add Source");
                ui.label("Paste a GitHub owner/repo or an Add Source link.");
                ui.add(
                    egui::TextEdit::singleline(input)
                        .desired_width(320.0)
                        .char_limit(512),
                );
                ui.horizontal(|ui| {
                    if ui.button("Continue").clicked() {
                        match add_source(input) {
                            Ok(repo) => next = Some(Confirm::Add(repo)),
                            Err(error) => self.note = Some((error, true)),
                        }
                    }
                    cancel = ui.button("Cancel").clicked();
                });
                if let Some((error, true)) = &self.note {
                    ui.colored_label(theme::p().bad, error);
                }
            });
            if next.is_some() || cancel {
                self.enter_source = None;
                self.confirmation = next;
            }
        }
        let Some(confirm) = &self.confirmation else {
            return;
        };
        let mut apply = false;
        let response = egui::Modal::new(egui::Id::unique("confirm-codemod-action")).show(ctx, |ui| {
            ui.set_max_width(400.0);
            let label = match confirm {
                Confirm::Add(repo) => {
                    ui.heading("Add Source");
                    badge(ui, repo);
                    ui.hyperlink_to(&repo.0, repo.url());
                    ui.label("The launcher will fetch this public repository's release catalog. Review each mod's permissions before enabling it.");
                    "Add this source"
                }
                Confirm::RemoveSource(repo) => {
                    ui.heading("Remove Source");
                    ui.label(&repo.0);
                    ui.label("You can manage its installed versions under Installed.");
                    "Remove this source"
                }
                Confirm::Uninstall(id, _) => {
                    ui.heading("Uninstall code mod");
                    ui.label(id);
                    ui.label("The mod's local package will be removed. Its storage stays in your saves.");
                    "Uninstall"
                }
            };
            ui.horizontal(|ui| {
                apply = ui.button(label).clicked();
                ui.button("Cancel").clicked()
            }).inner
        });
        if apply {
            match self.confirmation.take().expect("confirmation is open") {
                Confirm::Uninstall(id, receipt) => {
                    self.run(home.clone(), ctx.clone(), Action::Uninstall(id, receipt))
                }
                choice => {
                    let result = match choice {
                        Confirm::Add(repo) => {
                            install::add_repo(home, repo).map(|()| "Source added.")
                        }
                        Confirm::RemoveSource(repo) => {
                            install::remove_repo(home, &repo).map(|()| "Source removed.")
                        }
                        Confirm::Uninstall(..) => unreachable!(),
                    };
                    match result {
                        Ok(note) => {
                            self.note = Some((note.into(), false));
                            self.reload(home, ctx);
                        }
                        Err(error) => self.note = Some((error, true)),
                    }
                }
            }
        } else if response.inner || response.should_close() {
            self.confirmation = None;
        }
    }

    fn run(&mut self, home: EngineHome, ctx: egui::Context, action: Action) {
        let (send, receive) = mpsc::channel();
        self.operation = Some(receive);
        self.note = None;
        std::thread::spawn(move || {
            let result = match action {
                Action::Install {
                    repo,
                    id,
                    release,
                    installed,
                    pin,
                } => install::install(&home, &repo, &id, &release, installed.as_ref(), pin).map(
                    |()| {
                        format!(
                            "Installed {} {}. Review its permissions before enabling.",
                            release.info.name, release.info.version
                        )
                    },
                ),
                Action::Pin(id, expected, pinned) => {
                    install::set_pin(&home, &id, &expected, pinned)
                        .map(|()| format!("{id} {}.", if pinned { "pinned" } else { "unpinned" }))
                }
                Action::Uninstall(id, receipt) => {
                    install::uninstall(&home, &id, &receipt).map(|()| format!("Uninstalled {id}."))
                }
            };
            let _ = send.send(result);
            ctx.request_repaint();
        });
    }
}

fn tier_name(tier: Tier) -> &'static str {
    match tier {
        Tier::Visual => "Visual",
        Tier::Gameplay => "Gameplay",
    }
}

#[cfg(test)]
mod tests;
