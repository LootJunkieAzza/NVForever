//! The page's storefront (#8187): a grid of cards, and one mod's details in its place.

use super::*;
use eframe::egui::{text::LayoutJob, Color32, FontId, Rect, Sense, Stroke, StrokeKind};

const CARD_HEIGHT: f32 = 206.0;
const GAP: f32 = 8.0;
const PICTURE_HEIGHT: f32 = 48.0;
const NO_MATCH: &str = "No code mods match these filters.";
pub(super) const HAND_COPIED: &str =
    "The installed code mods were copied in by hand. They aren't listed here yet.";

/// Cards across a grid `width` points wide: 3, or 2 in the smallest window.
pub(super) fn columns(width: f32) -> usize {
    if width >= 800.0 {
        3
    } else {
        2
    }
}

/// The one status a card shows.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum CardStatus {
    UpdateAvailable,
    Installed(String),
    NeedsNewer,
    Nothing,
}

pub(super) fn card_status(repo: &Repo, entry: &Entry, installed: Option<&Receipt>) -> CardStatus {
    if updateable(repo, entry, installed) {
        CardStatus::UpdateAvailable
    } else if let Some(receipt) = installed.filter(|r| r.repo.matches(repo)) {
        CardStatus::Installed(receipt.version.clone())
    } else if !entry.current.compatible() {
        CardStatus::NeedsNewer
    } else {
        CardStatus::Nothing
    }
}

/// What one card stands for.
enum Item<'a> {
    Listed(&'a Repo, &'a Entry),
    /// An entry this build can't read: shown greyed, never opened.
    Unreadable(&'a Repo, &'a str),
    /// An installed mod that no source's catalog lists now.
    Orphan(&'a str, &'a Receipt),
}

impl<'a> Item<'a> {
    /// The source and ID, which also name the card's widget.
    fn key(&self) -> (&'a Repo, &'a str) {
        match *self {
            Item::Listed(repo, entry) => (repo, &entry.id),
            Item::Unreadable(repo, id) => (repo, id),
            Item::Orphan(id, receipt) => (&receipt.repo, id),
        }
    }
}

struct Card<'a> {
    /// The source and ID, which also name the card's widget.
    key: (&'a Repo, &'a str),
    opens: bool,
    name: &'a str,
    authors: String,
    description: &'a str,
    status: Option<(String, Color32)>,
}

impl Browser {
    fn visible(&self, repo: &Repo, entry: &Entry, search: &str) -> bool {
        let released = &entry.current;
        let local = self.local.as_ref().and_then(|l| l.installed.get(&entry.id));
        let installed = local.is_some_and(|r| r.as_ref().is_none_or(|r| r.repo.matches(repo)));
        let status = match self.state_filter {
            StatusFilter::All => true,
            StatusFilter::Compatible => released.compatible(),
            StatusFilter::Incompatible => !released.compatible(),
            StatusFilter::Installed => installed,
            StatusFilter::UpdateAvailable => {
                updateable(repo, entry, local.and_then(Option::as_ref))
            }
        };
        status
            && self.source_filter.as_ref().is_none_or(|r| r.matches(repo))
            && self.tier_filter.is_none_or(|t| t == released.tier)
            && self
                .permission_filter
                .is_none_or(|p| released.info.permissions.contains(p))
            && (search.is_empty()
                || [&entry.id, &released.info.name, &released.info.description]
                    .iter()
                    .any(|s| s.to_lowercase().contains(search)))
    }

    fn items(&self) -> Vec<Item<'_>> {
        let search = self.search.trim().to_lowercase();
        let mut items = Vec::new();
        for (repo, catalog) in &self.catalogs {
            let Ok(catalog) = catalog else { continue };
            for entry in &catalog.mods {
                let here = self.tab == Tab::Browse
                    || self
                        .local
                        .as_ref()
                        .and_then(|l| l.installed.get(&entry.id))
                        .is_some_and(|r| r.as_ref().is_none_or(|r| r.repo.matches(repo)));
                if here && self.visible(repo, entry, &search) {
                    items.push(Item::Listed(repo, entry));
                }
            }
            if self.tab == Tab::Browse && self.state_filter == StatusFilter::All {
                for id in catalog.unreadable.iter().filter(|id| id.contains(&search)) {
                    items.push(Item::Unreadable(repo, id));
                }
            }
        }
        if self.tab == Tab::Installed {
            self.orphans(&search, &mut items);
        }
        items
    }

    fn orphans<'a>(&'a self, search: &str, items: &mut Vec<Item<'a>>) {
        if !matches!(
            self.state_filter,
            StatusFilter::All | StatusFilter::Installed
        ) || self.permission_filter.is_some()
            || self.tier_filter.is_some()
        {
            return;
        }
        let Some(local) = &self.local else { return };
        for (id, receipt) in &local.installed {
            let Some(receipt) = receipt else { continue };
            let listed = self.catalogs.iter().any(|(repo, result)| {
                receipt.repo.matches(repo)
                    && result
                        .as_ref()
                        .is_ok_and(|c| c.mods.iter().any(|entry| entry.id == *id))
            });
            if !listed
                && id.contains(search)
                && self
                    .source_filter
                    .as_ref()
                    .is_none_or(|r| r.matches(&receipt.repo))
            {
                items.push(Item::Orphan(id, receipt));
            }
        }
    }

    fn card<'a>(&'a self, item: &Item<'a>) -> Card<'a> {
        let weak = theme::p().weak;
        match *item {
            Item::Listed(repo, entry) => {
                let installed = self
                    .local
                    .as_ref()
                    .and_then(|l| l.installed.get(&entry.id))
                    .and_then(Option::as_ref);
                Card {
                    key: item.key(),
                    opens: true,
                    name: &entry.current.info.name,
                    authors: entry.current.info.authors.join(", "),
                    description: &entry.current.info.description,
                    status: match card_status(repo, entry, installed) {
                        CardStatus::UpdateAvailable => {
                            Some(("Update available".into(), theme::p().good))
                        }
                        CardStatus::Installed(version) => {
                            Some((format!("Installed {version}"), weak))
                        }
                        CardStatus::NeedsNewer => {
                            Some(("Needs a newer NVForever".into(), theme::p().bad))
                        }
                        CardStatus::Nothing => None,
                    },
                }
            }
            Item::Unreadable(_, id) => Card {
                key: item.key(),
                opens: false,
                name: id,
                authors: String::new(),
                description: UNREADABLE,
                status: None,
            },
            Item::Orphan(id, receipt) => Card {
                key: item.key(),
                opens: true,
                name: id,
                authors: String::new(),
                description: self.why_unlisted(id, &receipt.repo),
                status: Some((format!("Installed {}", receipt.version), weak)),
            },
        }
    }

    /// Why a mod has no entry to take its name and description from.
    fn why_unlisted(&self, id: &str, source: &Repo) -> &'static str {
        match self.catalogs.iter().find(|(repo, _)| source.matches(repo)) {
            Some((_, Ok(catalog))) if catalog.unreadable.iter().any(|other| other == id) => {
                UNREADABLE
            }
            Some((_, Err(_))) => "Its source could not be read.",
            None if self.refresh.is_some() => "Its source is still being read.",
            _ => "Its source no longer lists this mod.",
        }
    }

    /// Why the grid is empty.
    pub(super) fn empty_message(&self) -> &'static str {
        if self.tab == Tab::Installed {
            let Some(local) = self.local.as_ref().filter(|l| !l.installed.is_empty()) else {
                return "No code mods are installed.";
            };
            let filtered = !self.search.trim().is_empty()
                || self.state_filter != StatusFilter::All
                || self.source_filter.is_some()
                || self.tier_filter.is_some()
                || self.permission_filter.is_some();
            return if !filtered && local.installed.values().all(Option::is_none) {
                HAND_COPIED
            } else {
                NO_MATCH
            };
        }
        if self.refresh.is_some() {
            return "Checking sources…";
        }
        if !self.catalogs.is_empty() && self.catalogs.iter().all(|(_, c)| c.is_err()) {
            return "No source could be read. Open Sources for the reason, then press Refresh.";
        }
        let none_listed = self
            .catalogs
            .iter()
            .filter_map(|(_, c)| c.as_ref().ok())
            .all(|c| c.mods.is_empty() && c.unreadable.is_empty());
        if none_listed {
            "No code mods are listed yet."
        } else {
            NO_MATCH
        }
    }

    /// The cards, only the rows in view drawn. The scroll position is kept per tab.
    pub(super) fn grid(&mut self, ui: &mut egui::Ui) {
        let mut back_to = self.back_to.take();
        let items = self.items();
        if items.is_empty() {
            ui.label(self.empty_message());
            return;
        }
        let mut open = None;
        let back = back_to.as_ref().and_then(|((repo, id), _)| {
            items
                .iter()
                .position(|item| item.key() == (repo, id.as_str()))
        });
        if back.is_none() {
            back_to = None;
        }
        egui::ScrollArea::vertical()
            .id_salt(("codemod-grid", self.tab == Tab::Installed))
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, view| {
                let across = columns(ui.available_width());
                let width = (ui.available_width() - GAP * (across - 1) as f32) / across as f32;
                let rows = items.len().div_ceil(across);
                let step = CARD_HEIGHT + GAP;
                let origin = ui.max_rect().min;
                ui.set_height(rows as f32 * step - GAP);
                // One row more on each side, so Tab has a card to move on to.
                let first = ((view.min.y / step).floor() as usize).saturating_sub(1);
                let last = ((view.max.y / step).ceil() as usize + 1).min(rows);
                // The card Back returns to is drawn wherever it is, to keep its focus.
                let back_row = back.map(|i| i / across);
                let above = back_row.filter(|row| *row < first);
                let below = back_row.filter(|row| *row >= last);
                for row in above.into_iter().chain(first..last).chain(below) {
                    for (column, item) in items.iter().skip(row * across).take(across).enumerate() {
                        let rect = Rect::from_min_size(
                            origin + egui::vec2(column as f32 * (width + GAP), row as f32 * step),
                            egui::vec2(width, CARD_HEIGHT),
                        );
                        let card = self.card(item);
                        let response = draw_card(ui, rect, &card);
                        if card.opens && response.clicked() {
                            open = Some((card.key.0.clone(), card.key.1.to_owned()));
                        }
                        if back == Some(row * across + column) {
                            if let Some((_, asked)) = &mut back_to {
                                if !*asked {
                                    // After `draw_card`, so this focus does not scroll.
                                    response.request_focus();
                                    ui.ctx().request_repaint();
                                    *asked = true;
                                } else if !response.has_focus() {
                                    back_to = None;
                                }
                            }
                        }
                    }
                }
            });
        self.back_to = back_to;
        if open.is_some() {
            self.back_to = None;
            self.selected = open;
            self.rollback = None;
        }
    }

    /// The selected mod in the grid's place, with the way back.
    pub(super) fn details(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let (repo, id) = self.selected.clone()?;
        if ui.button("Back").clicked() {
            self.back_to = self.selected.take().map(|key| (key, false));
            self.rollback = None;
            ui.ctx().request_repaint();
            return None;
        }
        egui::ScrollArea::vertical()
            .id_salt(("codemod-details", &repo.0, &id))
            .auto_shrink([false, false])
            .show(ui, |ui| self.inspect(ui, repo.clone(), id.clone()))
            .inner
    }

    /// `NVF_LAUNCHER_PAGE=codemods:<spec>`, for screenshots: `installed` or `details:<id>`.
    pub(crate) fn aid(&mut self, spec: &str) {
        if spec == "installed" {
            self.tab = Tab::Installed;
        } else if let Some(id) = spec.strip_prefix("details:") {
            self.open_id = Some(id.to_owned());
        }
    }

    pub(super) fn open_from_aid(&mut self) {
        let Some(id) = &self.open_id else { return };
        let found = self
            .catalogs
            .iter()
            .find(|(_, c)| c.as_ref().is_ok_and(|c| c.mods.iter().any(|e| e.id == *id)));
        if let Some((repo, _)) = found {
            self.selected = Some((repo.clone(), id.clone()));
            self.open_id = None;
        }
    }

    /// Whether sources are still being read (a screenshot waits for them).
    pub(crate) fn loading(&self) -> bool {
        self.refresh.is_some()
    }

    /// Everything about the selected mod, under its name and main button.
    fn inspect(&mut self, ui: &mut egui::Ui, repo: Repo, id: String) -> Option<Action> {
        let local = self.local.as_ref()?;
        let installed = local.installed.get(&id);
        let owned = installed
            .and_then(Option::as_ref)
            .filter(|r| r.repo.matches(&repo));
        let entry = self
            .catalogs
            .iter()
            .find(|(source, _)| source.matches(&repo))
            .and_then(|(_, r)| r.as_ref().ok())
            .and_then(|c| c.mods.iter().find(|e| e.id == id));
        let mut action = None;
        let can_change = self.operation.is_none();
        let history = |old: &&Release| {
            owned.is_some_and(|receipt| {
                version::compare(&old.info.version, &receipt.version).is_some_and(|o| o.is_lt())
            })
        };
        self.rollback = self.rollback.take().filter(|v| {
            entry.is_some_and(|entry| {
                entry
                    .previous_versions
                    .iter()
                    .filter(history)
                    .any(|r| r.info.version == *v)
            })
        });
        let old = self.rollback.as_ref().and_then(|v| {
            entry?
                .previous_versions
                .iter()
                .find(|r| r.info.version == *v)
        });
        let reviewed = entry.map(|entry| old.unwrap_or(&entry.current));
        ui.horizontal_wrapped(|ui| {
            ui.heading(entry.map_or(id.as_str(), |e| &e.current.info.name));
            let (Some(entry), Some(reviewed)) = (entry, reviewed) else {
                return;
            };
            let label = if old.is_some() {
                "Rollback and pin"
            } else if installed.is_none() {
                "Install"
            } else if updateable(&repo, entry, owned) {
                "Update"
            } else {
                return;
            };
            let button = egui::Button::new(RichText::new(label).color(theme::p().on_gold))
                .fill(theme::p().gold);
            if ui
                .add_enabled(can_change && reviewed.compatible(), button)
                .clicked()
            {
                action = Some(Action::Install {
                    repo: repo.clone(),
                    id: id.clone(),
                    release: Box::new(reviewed.clone()),
                    installed: owned.cloned(),
                    pin: old.is_some(),
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            badge(ui, &repo);
            ui.hyperlink_to(&repo.0, repo.url());
        });
        if entry.is_none() {
            ui.label(self.why_unlisted(&id, &repo));
        }
        if let Some(receipt) = owned {
            ui.label(format!(
                "Installed version {}{}",
                receipt.version,
                if receipt.pinned { " · Pinned" } else { "" }
            ));
        } else if installed.is_some() {
            ui.colored_label(
                theme::p().weak,
                "This ID is already installed from another source or outside the browser.",
            );
        }
        if let (Some(entry), Some(reviewed)) = (entry, reviewed) {
            inspect_release(ui, reviewed, local);
            if entry.previous_versions.iter().any(|old| history(&old)) {
                ui.strong("Older versions");
                egui::ComboBox::from_id_salt("codemod-rollback")
                    .selected_text(
                        self.rollback
                            .as_deref()
                            .unwrap_or("Choose an earlier version…"),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.rollback, None, "Current release");
                        for old in entry.previous_versions.iter().filter(history) {
                            ui.selectable_value(
                                &mut self.rollback,
                                Some(old.info.version.clone()),
                                &old.info.version,
                            );
                        }
                    });
            }
        }
        if let Some(receipt) = owned {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let pin_label = if receipt.pinned {
                    "Unpin"
                } else {
                    "Pin installed version"
                };
                if ui
                    .add_enabled(can_change, egui::Button::new(pin_label))
                    .clicked()
                {
                    action = Some(Action::Pin(id.clone(), receipt.clone(), !receipt.pinned));
                }
                if ui
                    .add_enabled(can_change, egui::Button::new("Uninstall…"))
                    .clicked()
                {
                    self.confirmation = Some(Confirm::Uninstall(id.clone(), receipt.clone()));
                }
            });
        }
        action
    }
}

/// Text from `top` down, at most `rows` rows with an ellipsis where it is cut.
fn text(
    painter: &egui::Painter,
    area: Rect,
    top: f32,
    words: &str,
    size: f32,
    color: Color32,
    rows: usize,
) -> bool {
    let mut job = LayoutJob::simple(
        words.replace('\n', " "),
        FontId::proportional(size),
        color,
        area.width(),
    );
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    let galley = painter.layout_job(job);
    let cut = galley.elided;
    painter.galley(egui::pos2(area.left(), top), galley, color);
    cut
}

/// One card. Its response is clicked by a click, or by Enter or Space in focus.
fn draw_card(ui: &mut egui::Ui, rect: Rect, card: &Card<'_>) -> egui::Response {
    let (repo, id) = card.key;
    let sense = if card.opens {
        Sense::click()
    } else {
        // Takes the focus, so Tab moves on past it to the cards not drawn yet.
        Sense::focusable_noninteractive()
    };
    let response = ui.interact(rect, egui::Id::unique(("codemod-card", &repo.0, id)), sense);
    if response.gained_focus() {
        ui.scroll_to_rect(rect, None);
    }
    let p = theme::p();
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let lit = response.has_focus() || (card.opens && response.hovered());
    painter.rect(
        rect,
        p.radius(6),
        p.card,
        Stroke::new(
            if lit { 2.0 } else { 1.0 },
            if lit { p.gold } else { p.line },
        ),
        StrokeKind::Inside,
    );
    let area = rect.shrink(10.0);
    let picture = Rect::from_min_size(area.min, egui::vec2(area.width(), PICTURE_HEIGHT));
    painter.rect_filled(picture, p.radius(4), p.button);
    let initial: String = card
        .name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    painter.text(
        picture.center(),
        egui::Align2::CENTER_CENTER,
        initial,
        crate::fonts::title(30.0),
        if card.opens { p.accent_text } else { p.weak },
    );
    let strong = if card.opens { p.text } else { p.weak };
    let mut top = picture.bottom() + 6.0;
    text(&painter, area, top, card.name, 16.0, strong, 1);
    top += 21.0;
    text(&painter, area, top, &card.authors, 13.0, p.weak, 1);
    top += 18.0;
    text(&painter, area, top, card.description, 14.0, strong, 2);
    top += 38.0;
    let (badge, color) = badge_text(repo);
    let badge_cut = text(&painter, area, top, &badge, 13.0, color, 2);
    top += 34.0;
    if let Some((status, color)) = &card.status {
        text(&painter, area, top, status, 13.0, *color, 1);
    }
    if badge_cut {
        response.on_hover_text(&repo.0)
    } else {
        response
    }
}

/// A source's badge: its words and their colour. A third party's always names `owner/repo`.
fn badge_text(repo: &Repo) -> (String, egui::Color32) {
    match repo.trust() {
        SourceTrust::OfficialVerified => ("Official / Verified".to_string(), theme::p().good),
        SourceTrust::ThirdParty => (format!("Third-Party Source ({})", repo.0), theme::p().weak),
    }
}

pub(super) fn badge(ui: &mut egui::Ui, repo: &Repo) {
    let (label, color) = badge_text(repo);
    ui.label(RichText::new(label).color(color).small().strong());
}

fn inspect_release(ui: &mut egui::Ui, release: &Release, local: &Local) {
    ui.label(format!(
        "{} · {} · API {}",
        release.info.version,
        tier_name(release.tier),
        release.info.api
    ));
    ui.label(format!(
        "By {} · {}",
        release.info.authors.join(", "),
        release.info.license
    ));
    if let Some(reason) = release.unsupported() {
        ui.colored_label(theme::p().bad, reason);
    }
    ui.separator();
    ui.label(&release.info.description);
    ui.strong("Permissions");
    if release.info.permissions.is_empty() {
        ui.label("No additional permissions");
    }
    for (permission, words) in PERMISSIONS {
        if release.info.permissions.contains(*permission) {
            ui.label(*words).on_hover_text(*permission);
        }
    }
    for permission in release.unknown_permissions() {
        ui.colored_label(theme::p().bad, format!("Unknown permission: {permission}"));
    }
    if !release.requires.is_empty() {
        ui.strong("Required code mods");
        for requirement in &release.requires {
            ui.label(format!("{} ({})", requirement.id, requirement.version));
        }
    }
    if !release.plugins.is_empty() {
        ui.strong("Expected plugins");
        ui.label(release.plugins.join(", "));
    }
    for warning in local.warnings(release) {
        ui.colored_label(crate::theme::p().gold, warning);
    }
    if !release.changelog.is_empty() {
        ui.strong("Changelog");
        ui.label(&release.changelog);
    }
}
