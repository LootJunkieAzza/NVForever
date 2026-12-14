//! The Frame generation row's ANR download action and in-game opt-in consent dialog.
//! Downloads the pinned FG-V.B20 provider tree into `<exe_dir>/anr/` only after explicit
//! player acknowledgment in the Bevy UI overlay (`FormOver`), and optionally activates
//! `FrameGenKind::Anr` once SHA-256 verification succeeds.

use bevy::image::CompressedImageFormatSupport;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use fnv_util::words::tr;
use nvf_assets::GameData;
use nvf_play::interface::{amber, bc_supported, set_line, u, Face};
use nvf_play::pause::FormOver;
use nvf_play::start_menu::Faces;
use nvf_play::ui_pointer::{Button as UiButton, PointerState};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) const CHOICE: &str = "Download Apex Neural Rendering…";
const CONSENT_TITLE: &str = "Download Apex Neural Rendering?";
const CONSENT_BODY: &str = "Download the FG V.B20 beta binaries and model files (~4 MB) from Apex Compute's GitHub release (apex-compute/ANR)? Apex Compute has published no open-source license for these files, and they are not bundled with NVForever. Every file is verified by SHA-256 before enabling experimental ANR frame generation.";

#[derive(Resource)]
pub(crate) struct Policy {
    pub network_allowed: bool,
}

/// Cached flag set once the pinned ANR files are verified on disk this session.
static INSTALLED_CACHE: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    static TEST_INSTALLED_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) struct TestInstalledOverride(Option<bool>);

#[cfg(test)]
impl TestInstalledOverride {
    pub(crate) fn new(value: Option<bool>) -> Self {
        let previous = TEST_INSTALLED_OVERRIDE.with(|cell| cell.replace(value));
        Self(previous)
    }
}

#[cfg(test)]
impl Drop for TestInstalledOverride {
    fn drop(&mut self) {
        TEST_INSTALLED_OVERRIDE.with(|cell| cell.set(self.0));
    }
}

/// Returns true when all 30 pinned ANR FG-V.B20 files are present in `<exe_dir>/anr/`.
pub(crate) fn installed_on_disk() -> bool {
    #[cfg(test)]
    if let Some(override_val) = TEST_INSTALLED_OVERRIDE.with(std::cell::Cell::get) {
        return override_val;
    }
    if INSTALLED_CACHE.load(Ordering::Relaxed) {
        return true;
    }
    let present = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(nvf_dlss_files::anr::install_status))
        .is_some_and(|status| status.complete());
    if present {
        INSTALLED_CACHE.store(true, Ordering::Relaxed);
    }
    present
}

pub(crate) fn is_choice(name: &str) -> bool {
    name == CHOICE
}

pub(crate) fn offered(world: &World) -> bool {
    cfg!(windows) && world.get_resource::<Policy>().is_some_and(|policy| policy.network_allowed)
}

pub(crate) fn label(world: &World) -> String {
    if let Some(task) = world.get_resource::<Task>() {
        return task.label();
    }
    if installed_on_disk() {
        return tr("Apex Neural Rendering files installed").to_string();
    }
    tr(CHOICE).to_string()
}

/// Request the in-game consent dialog without changing the active Frame generation mode.
pub(crate) fn ask(world: &mut World) -> bool {
    ask_inner(world, false)
}

/// Request the in-game consent dialog, switching `FrameGeneration` to `Anr` once
/// verification succeeds. Returns `false` if offline, blocked, or no active UI (`FormOver`)
/// is present, leaving the previous Frame generation choice untouched.
pub(crate) fn ask_and_select(world: &mut World) -> bool {
    ask_inner(world, true)
}

fn ask_inner(world: &mut World, select_on_success: bool) -> bool {
    if !offered(world) {
        return false;
    }
    if !world.contains_resource::<FormOver>() {
        return false;
    }
    if world.get_resource::<FormOver>().is_some_and(|over| over.0) {
        return false;
    }
    if let Some(mut task) = world.get_resource_mut::<Task>() {
        if task.status() == Status::Running {
            if select_on_success {
                task.select_on_success = true;
            }
            world.insert_resource(Asked { select_on_success });
            return true;
        }
    }
    info!("ANR download: opening in-game consent dialog");
    world.insert_resource(Asked { select_on_success });
    true
}

/// Clears any pending automatic switch to `FrameGenKind::Anr` when the player explicitly
/// chooses another frame-generation mode while a download is running or queued.
pub(crate) fn cancel_auto_select(world: &mut World) {
    if let Some(mut task) = world.get_resource_mut::<Task>() {
        task.select_on_success = false;
    }
    if let Some(mut asked) = world.get_resource_mut::<Asked>() {
        asked.select_on_success = false;
    }
    if let Some(mut dialog) = world.get_resource_mut::<Dialog>() {
        dialog.select_on_success = false;
    }
}

/// Registers the in-game ANR consent dialog and background download poller.
pub(crate) fn add(app: &mut App) {
    app.init_resource::<Dialog>()
        .add_systems(PreUpdate, clear_form_over.run_if(resource_exists::<FormOver>))
        .add_systems(Update, (open, keys, clicks, follow, draw).chain().run_if(resource_exists::<FormOver>))
        .add_systems(Update, poll_download);
}

/// Polls an active background ANR download and activates `FrameGenKind::Anr` if the download was
/// triggered by selecting `ANR (Experimental)`.
pub(crate) fn poll_download(world: &mut World) {
    let activate = {
        let Some(mut task) = world.get_resource_mut::<Task>() else { return };
        if task.applied {
            return;
        }
        match task.status() {
            Status::Installed => {
                INSTALLED_CACHE.store(true, Ordering::Relaxed);
                task.applied = true;
                task.select_on_success
            }
            Status::Failed => {
                task.applied = true;
                false
            }
            Status::Running => false,
        }
    };
    if activate {
        if let Some(mut fg) = world.get_resource_mut::<crate::frame_gen::FrameGeneration>() {
            fg.kind = crate::frame_gen::FrameGenKind::Anr;
            info!("ANR download: activated ANR (Experimental) frame generation after verification");
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Status {
    #[default]
    Running,
    Installed,
    Failed,
}

#[derive(Default)]
struct TaskState {
    status: Status,
    error: Option<String>,
}

#[derive(Resource, Clone)]
struct Task {
    state: Arc<Mutex<TaskState>>,
    handle: Arc<Mutex<Option<std::thread::JoinHandle<()>>>>,
    select_on_success: bool,
    applied: bool,
}

impl Task {
    #[cfg(test)]
    fn from_state(state: Arc<Mutex<TaskState>>, select_on_success: bool) -> Self {
        Self {
            state,
            handle: Arc::new(Mutex::new(None)),
            select_on_success,
            applied: false,
        }
    }

    fn reconcile_finished_worker(&self) {
        let finished = {
            let mut slot = self.handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if slot.as_ref().is_some_and(std::thread::JoinHandle::is_finished) {
                slot.take()
            } else {
                None
            }
        };
        if let Some(handle) = finished {
            let panicked = handle.join().is_err();
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.status == Status::Running {
                let msg = if panicked {
                    "Download worker panicked unexpectedly"
                } else {
                    "Download worker exited unexpectedly"
                };
                warn!("ANR download: {msg}");
                *state = TaskState { status: Status::Failed, error: Some(msg.to_string()) };
            }
        }
    }

    fn status(&self) -> Status {
        self.reconcile_finished_worker();
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status
    }

    fn error(&self) -> Option<String> {
        self.reconcile_finished_worker();
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).error.clone()
    }

    fn label(&self) -> String {
        match self.status() {
            Status::Running => tr("Downloading Apex Neural Rendering…"),
            Status::Installed => tr("Apex Neural Rendering files installed"),
            Status::Failed => tr("Apex Neural Rendering download failed. Retry…"),
        }
        .to_string()
    }
}

/// Ensures a worker panic or unexpected early return transitions `Running` to `Failed`.
struct CompletionGuard {
    state: Arc<Mutex<TaskState>>,
    finished: bool,
}

impl CompletionGuard {
    fn new(state: Arc<Mutex<TaskState>>) -> Self {
        Self { state, finished: false }
    }

    fn finish(mut self, next: TaskState) {
        *self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = next;
        self.finished = true;
    }
}

impl Drop for CompletionGuard {
    fn drop(&mut self) {
        if !self.finished {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.status == Status::Running {
                warn!("ANR download: worker exited unexpectedly before reporting a result");
                *state = TaskState {
                    status: Status::Failed,
                    error: Some("Download worker exited unexpectedly".to_string()),
                };
            }
        }
    }
}

#[derive(Resource, Clone, Copy, Debug, Default)]
struct Asked {
    select_on_success: bool,
}

const PANEL_WIDTH: f32 = 1120.0;
const TEXT_WIDTH: f32 = PANEL_WIDTH - 48.0;
const ACCEPT_ARMS_AFTER: f64 = 0.5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Closed,
    Consent,
    Progress,
    Result,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Accept,
    OpenGithub,
    Decline,
    Hide,
    OpenRelease,
    Again,
    Close,
}

#[derive(Component)]
struct DialogRoot;

#[derive(Resource, Default)]
struct Dialog {
    page: Page,
    faces: Option<Faces>,
    select_on_success: bool,
    opened_at: f64,
    arming: u8,
    dirty: bool,
    closing: bool,
    end_seen: bool,
    drawn_status: Option<Status>,
}

impl Dialog {
    fn close(&mut self, why: &str) {
        if self.page == Page::Closed {
            return;
        }
        info!("ANR download: dialog {why}");
        self.page = Page::Closed;
        self.closing = true;
        self.dirty = true;
    }

    fn act(&mut self, act: Act, now: f64, network_allowed: bool, spawn_worker: impl FnOnce(bool, bool) -> Task) -> Option<Task> {
        let mut new_task = None;
        match (act, self.page) {
            (Act::Accept, Page::Consent) if now - self.opened_at < ACCEPT_ARMS_AFTER => return None,
            (Act::Accept, Page::Consent) => {
                if !network_allowed {
                    info!("ANR download: offline policy blocked download");
                    self.close("closed (offline)");
                    return None;
                }
                let task = spawn_worker(network_allowed, self.select_on_success);
                new_task = Some(task);
                self.page = Page::Progress;
                self.end_seen = false;
                self.drawn_status = None;
            }
            (Act::OpenGithub, Page::Consent) | (Act::OpenRelease, Page::Result) => {
                crate::dlss_download::open_in_shell(nvf_dlss_files::anr::RELEASE_URL.into());
            }
            (Act::Decline, Page::Consent) => {
                info!("ANR download: consent declined; nothing downloaded");
                self.select_on_success = false;
                self.close("closed");
            }
            (Act::Hide, Page::Progress) => self.close("hidden; download continues"),
            (Act::Again, Page::Result) => {
                self.page = Page::Consent;
                self.opened_at = now;
                self.arming = 1;
            }
            (Act::Close, Page::Result) => {
                self.select_on_success = false;
                self.close("closed");
            }
            _ => return None,
        }
        self.dirty = true;
        new_task
    }

    fn escape(&mut self, now: f64, network_allowed: bool) {
        let act = match self.page {
            Page::Consent => Act::Decline,
            Page::Progress => Act::Hide,
            Page::Result => Act::Close,
            Page::Closed => return,
        };
        let _ = self.act(act, now, network_allowed, |_, _| unreachable!("escape never starts a download"));
    }
}

fn spawn_download_worker(network_allowed: bool, select_on_success: bool) -> Task {
    spawn_download_worker_with(select_on_success, move || {
        let result = nvf_dlss_files::anr::install(nvf_dlss_files::anr::Acknowledged::by_player(), network_allowed);
        match result {
            Ok(()) => {
                INSTALLED_CACHE.store(true, Ordering::Relaxed);
                info!("ANR download: verified and installed FG V.B20");
                TaskState { status: Status::Installed, error: None }
            }
            Err(error) => {
                warn!("ANR download: {error}");
                TaskState { status: Status::Failed, error: Some(error.to_string()) }
            }
        }
    })
}

fn spawn_download_worker_with(
    select_on_success: bool,
    work: impl FnOnce() -> TaskState + Send + 'static,
) -> Task {
    let state = Arc::new(Mutex::new(TaskState::default()));
    let worker_state = state.clone();
    let started = std::thread::Builder::new().name("nvf-anr-download".into()).spawn(move || {
        let guard = CompletionGuard::new(worker_state);
        let next = work();
        guard.finish(next);
    });
    let handle = match started {
        Ok(handle) => Some(handle),
        Err(error) => {
            warn!("ANR download: could not start worker: {error}");
            *state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = TaskState {
                status: Status::Failed,
                error: Some(format!("Could not start download worker: {error}")),
            };
            None
        }
    };
    Task {
        state,
        handle: Arc::new(Mutex::new(handle)),
        select_on_success,
        applied: false,
    }
}

fn next_page_for(task: Option<&Task>, end_seen: bool) -> Page {
    match task.map(Task::status) {
        Some(Status::Running) => Page::Progress,
        Some(_) if !end_seen => Page::Result,
        _ => Page::Consent,
    }
}

fn clear_form_over(mut d: ResMut<Dialog>, mut over: ResMut<FormOver>) {
    if d.closing {
        d.closing = false;
        over.set_if_neq(FormOver(false));
    }
}

#[allow(clippy::too_many_arguments)]
fn open(
    mut commands: Commands,
    asked: Option<Res<Asked>>,
    task: Option<Res<Task>>,
    mut d: ResMut<Dialog>,
    mut over: ResMut<FormOver>,
    real: Res<Time<Real>>,
    data: Option<Res<GameData>>,
    mut images: ResMut<Assets<Image>>,
    formats: Option<Res<CompressedImageFormatSupport>>,
) {
    let Some(asked) = asked else { return };
    let select_on_success = asked.select_on_success;
    commands.remove_resource::<Asked>();
    if d.page != Page::Closed {
        return;
    }
    if d.faces.is_none() {
        d.faces = Some(Faces::load(data.as_deref(), &mut images, bc_supported(formats.as_deref())));
    }
    d.select_on_success = select_on_success;
    d.page = next_page_for(task.as_deref(), d.end_seen);
    let now = real.elapsed_secs_f64();
    d.opened_at = now;
    d.arming = u8::from(d.page == Page::Consent);
    d.drawn_status = None;
    d.dirty = true;
    over.set_if_neq(FormOver(true));
}

fn keys(mut typed: MessageReader<KeyboardInput>, held: Res<ButtonInput<KeyCode>>, mut d: ResMut<Dialog>, real: Res<Time<Real>>, policy: Option<Res<Policy>>) {
    let events: Vec<KeyboardInput> = typed.read().cloned().collect();
    if d.page == Page::Closed {
        return;
    }
    let now = real.elapsed_secs_f64();
    if d.arming == 2 {
        d.opened_at = now;
        d.arming = 0;
    }
    let typed_esc = events.iter().any(|k| k.state.is_pressed() && !k.repeat && k.logical_key == Key::Escape);
    if typed_esc || keys_just_escaped(&events, &held) {
        let network_allowed = policy.is_some_and(|p| p.network_allowed);
        d.escape(now, network_allowed);
    }
}

fn keys_just_escaped(typed: &[KeyboardInput], held: &ButtonInput<KeyCode>) -> bool {
    let typed_now = typed.iter().any(|k| k.state.is_pressed() && !k.repeat && k.key_code == KeyCode::Escape);
    held.just_pressed(KeyCode::Escape) && !typed_now
}

fn clicks(
    mut commands: Commands,
    pressed: Query<(&PointerState, &Act), Changed<PointerState>>,
    mut d: ResMut<Dialog>,
    real: Res<Time<Real>>,
    policy: Option<Res<Policy>>,
) {
    let Some(act) = pressed.iter().find(|(s, _)| **s == PointerState::Pressed).map(|(_, a)| *a) else {
        return;
    };
    let network_allowed = cfg!(windows) && policy.is_some_and(|p| p.network_allowed);
    if let Some(task) = d.act(act, real.elapsed_secs_f64(), network_allowed, spawn_download_worker) {
        commands.insert_resource(task);
    }
}

fn follow(mut d: ResMut<Dialog>, task: Option<Res<Task>>) {
    if !matches!(d.page, Page::Progress | Page::Result) {
        return;
    }
    let Some(status) = task.as_ref().map(|t| t.status()) else { return };
    if d.page == Page::Progress && status != Status::Running {
        d.page = Page::Result;
        d.dirty = true;
    }
    if d.page == Page::Result {
        d.end_seen = true;
    } else if d.drawn_status != Some(status) {
        d.dirty = true;
    }
}

fn block(p: &mut ChildSpawnerCommands, face: &Face, text: &str, width: f32, color: Color) {
    let lines = face.font.lines(text, Some(width));
    let step = face.font.size;
    p.spawn(Node { width: u(width), height: u(step * lines.len() as f32), flex_shrink: 0.0, ..default() }).with_children(|b| {
        for (i, line) in lines.iter().enumerate() {
            set_line(b, face, line, 0.0, step * (i as f32 + 0.8), color);
        }
    });
}

fn button(p: &mut ChildSpawnerCommands, face: &Face, label: &str, act: Act) {
    let bright = amber(255.0);
    let line = face.font.lines(label, None).into_iter().next().unwrap_or_default();
    let h = face.font.size;
    p.spawn((
        Node { padding: UiRect::axes(u(14.0), u(4.0)), border: UiRect::all(Val::Px(1.0)), ..default() },
        BorderColor::all(bright),
        BackgroundColor(amber(40.0)),
        UiButton,
        act,
    ))
    .with_children(|b| {
        b.spawn(Node { width: u(line.width), height: u(h), ..default() }).with_children(|t| set_line(t, face, &line, 0.0, h * 0.8, bright));
    });
}

fn buttons(p: &mut ChildSpawnerCommands, face: &Face, list: &[(String, Act)]) {
    p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: u(16.0), justify_content: JustifyContent::FlexEnd, margin: UiRect::top(u(6.0)), ..default() }).with_children(|r| {
        for (label, act) in list {
            button(r, face, label, *act);
        }
    });
}

fn with_key(label: &str, key: &str) -> String {
    format!("{label}  {key}")
}

fn draw(mut commands: Commands, mut d: ResMut<Dialog>, roots: Query<Entity, With<DialogRoot>>, task: Option<Res<Task>>) {
    if !std::mem::take(&mut d.dirty) {
        return;
    }
    for e in &roots {
        commands.entity(e).despawn();
    }
    if d.page == Page::Closed {
        return;
    }
    if d.arming == 1 && d.page == Page::Consent {
        d.arming = 2;
    }
    let status = task.as_ref().map(|t| t.status());
    let error = task.as_ref().and_then(|t| t.error());
    d.drawn_status = status;
    let d = &*d;
    let Some(faces) = &d.faces else { return };
    let (bright, dim, faint) = (amber(255.0), amber(170.0), amber(90.0));
    let full = Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() };
    commands.spawn((DialogRoot, full, nvf_play::pause::form_shade(), GlobalZIndex(nvf_play::pause::FORM_Z))).with_children(|root| {
        let panel = Node { width: u(PANEL_WIDTH), flex_direction: FlexDirection::Column, padding: UiRect::all(u(24.0)), row_gap: u(10.0), border: UiRect::all(Val::Px(2.0)), ..default() };
        root.spawn((panel, nvf_play::pause::form_panel(), BorderColor::all(dim))).with_children(|p| {
            let (title, small) = (&faces.entry, &faces.small);
            match d.page {
                Page::Consent => {
                    block(p, title, tr(CONSENT_TITLE), TEXT_WIDTH, bright);
                    block(p, small, tr(CONSENT_BODY), TEXT_WIDTH, dim);
                    block(p, small, tr("Accept and download starts the download; the game goes on meanwhile."), TEXT_WIDTH, dim);
                    buttons(
                        p,
                        small,
                        &[
                            (tr("Accept and download").to_string(), Act::Accept),
                            (tr("Open on GitHub").to_string(), Act::OpenGithub),
                            (with_key(tr("Cancel"), "Esc"), Act::Decline),
                        ],
                    );
                }
                Page::Progress => {
                    block(p, title, tr("Downloading Apex Neural Rendering…"), TEXT_WIDTH, bright);
                    block(p, small, tr("Verifying archive and 30 provider files with SHA-256…"), TEXT_WIDTH, bright);
                    block(p, small, tr("The game goes on meanwhile. Hide keeps the download running."), TEXT_WIDTH, dim);
                    buttons(p, small, &[(with_key(tr("Hide"), "Esc"), Act::Hide)]);
                }
                Page::Result => match status {
                    Some(Status::Installed) => {
                        block(p, title, tr("Apex Neural Rendering files installed"), TEXT_WIDTH, bright);
                        block(p, small, tr("ANR FG-V.B20 is verified and ready for ANR (Experimental) frame generation."), TEXT_WIDTH, bright);
                        buttons(p, small, &[(with_key(tr("Close"), "Esc"), Act::Close)]);
                    }
                    _ => {
                        block(p, title, tr("Apex Neural Rendering download failed. Retry…"), TEXT_WIDTH, bright);
                        if let Some(why) = &error {
                            block(p, small, why, TEXT_WIDTH, faint);
                        }
                        buttons(
                            p,
                            small,
                            &[
                                (tr("Open release page").to_string(), Act::OpenRelease),
                                (tr("Try again").to_string(), Act::Again),
                                (with_key(tr("Close"), "Esc"), Act::Close),
                            ],
                        );
                    }
                },
                Page::Closed => {}
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn anr_action_fails_closed_without_network_permission() {
        let mut world = World::new();
        assert!(!offered(&world));
        let args = crate::Args::try_parse_from(["nvforever", "--no-anr-download"]).unwrap();
        world.insert_resource(Policy {
            network_allowed: !args.no_anr_download,
        });
        assert!(!offered(&world));
        assert!(!ask(&mut world));
        assert!(!ask_and_select(&mut world));
        world.insert_resource(Policy { network_allowed: true });
        assert_eq!(offered(&world), cfg!(windows));
        assert!(!ask(&mut world), "consent requires an active UI (FormOver)");
        assert!(!ask_and_select(&mut world), "selection download also requires an active UI (FormOver)");

        if cfg!(windows) {
            world.init_resource::<FormOver>();
            assert!(ask(&mut world));
            assert!(world.remove_resource::<Asked>().is_some());
            assert!(ask_and_select(&mut world));
            assert!(world.get_resource::<Asked>().is_some_and(|a| a.select_on_success));
        }
    }

    #[test]
    fn anr_consent_dialog_guards_premature_accept_and_cancel_starts_nothing() {
        let mut d = Dialog { page: Page::Consent, opened_at: 10.0, ..Default::default() };
        // Click within ACCEPT_ARMS_AFTER does nothing.
        assert!(d.act(Act::Accept, 10.2, true, |_, _| panic!("must not start")).is_none());
        assert_eq!(d.page, Page::Consent);

        // Escape / Cancel closes without starting a download.
        d.escape(11.0, true);
        assert_eq!(d.page, Page::Closed);
        assert!(d.closing);

        // After arming delay with network allowed, Accept starts the task and transitions to Progress.
        let mut d = Dialog { page: Page::Consent, opened_at: 10.0, select_on_success: true, ..Default::default() };
        let task = d.act(Act::Accept, 10.6, true, |allowed, select| {
            assert!(allowed && select);
            Task::from_state(Arc::new(Mutex::new(TaskState::default())), select)
        });
        assert!(task.is_some());
        assert_eq!(d.page, Page::Progress);
    }

    #[cfg(windows)]
    #[test]
    fn anr_poll_activates_frame_generation_only_on_verified_install() {
        let mut world = World::new();
        world.insert_resource(crate::frame_gen::FrameGeneration { kind: crate::frame_gen::FrameGenKind::Off });
        let state = Arc::new(Mutex::new(TaskState { status: Status::Running, error: None }));
        world.insert_resource(Task::from_state(state.clone(), true));

        // Running: keeps previous choice.
        poll_download(&mut world);
        assert_eq!(world.resource::<crate::frame_gen::FrameGeneration>().kind, crate::frame_gen::FrameGenKind::Off);

        // Failed: keeps previous choice and marks handled.
        state.lock().unwrap().status = Status::Failed;
        poll_download(&mut world);
        assert_eq!(world.resource::<crate::frame_gen::FrameGeneration>().kind, crate::frame_gen::FrameGenKind::Off);

        // Fresh retry that succeeds with select_on_success=true switches to Anr.
        let ok_state = Arc::new(Mutex::new(TaskState { status: Status::Installed, error: None }));
        world.insert_resource(Task::from_state(ok_state, true));
        poll_download(&mut world);
        assert_eq!(world.resource::<crate::frame_gen::FrameGeneration>().kind, crate::frame_gen::FrameGenKind::Anr);
    }

    #[test]
    fn anr_hide_then_explicit_non_anr_choice_cancels_auto_activation() {
        let _absent = TestInstalledOverride::new(Some(false));
        let mut world = World::new();
        world.insert_resource(Policy { network_allowed: true });
        world.init_resource::<FormOver>();
        world.insert_resource(crate::frame_gen::FrameGeneration { kind: crate::frame_gen::FrameGenKind::Off });
        world.insert_resource(Dialog::default());

        let select_on_success = if cfg!(windows) {
            assert!(!crate::settings::pick_frame_generation_ui(&mut world, "ANR (Experimental)"));
            world.remove_resource::<Asked>().expect("consent requested").select_on_success
        } else {
            true
        };
        assert!(select_on_success);

        let state = Arc::new(Mutex::new(TaskState { status: Status::Running, error: None }));
        {
            let mut d = world.resource_mut::<Dialog>();
            d.page = Page::Consent;
            d.opened_at = 10.0;
            d.select_on_success = select_on_success;
            let task = d.act(Act::Accept, 10.6, true, |_, select| Task::from_state(state.clone(), select)).expect("download started");
            assert!(task.select_on_success);
            d.escape(11.0, true);
            assert_eq!(d.page, Page::Closed);
            world.insert_resource(task);
        }

        // Player explicitly picks Off (or another non-ANR mode) while download runs in background.
        assert!(crate::settings::pick_frame_generation_ui(&mut world, "Off"));
        assert!(!world.resource::<Task>().select_on_success);

        // Download finishes successfully afterwards; Off must remain selected.
        state.lock().unwrap().status = Status::Installed;
        poll_download(&mut world);
        assert_eq!(world.resource::<crate::frame_gen::FrameGeneration>().kind, crate::frame_gen::FrameGenKind::Off);
        assert!(world.resource::<Task>().applied);
    }

    #[test]
    fn anr_worker_panic_transitions_to_failed_and_allows_retry() {
        let task = spawn_download_worker_with(true, || -> TaskState {
            panic!("simulated ANR download worker panic");
        });

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while task.status() == Status::Running && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        assert_eq!(task.status(), Status::Failed, "worker panic must not leave task stuck Running");
        assert!(task.error().is_some());

        let mut world = World::new();
        world.insert_resource(crate::frame_gen::FrameGeneration { kind: crate::frame_gen::FrameGenKind::Off });
        world.insert_resource(task);
        poll_download(&mut world);
        assert!(world.resource::<Task>().applied);
        assert_eq!(world.resource::<crate::frame_gen::FrameGeneration>().kind, crate::frame_gen::FrameGenKind::Off);

        // Reopening while end_seen=false lands on Result and allows Try again -> Accept retry.
        let mut d = Dialog::default();
        d.page = next_page_for(world.get_resource::<Task>(), d.end_seen);
        assert_eq!(d.page, Page::Result);
        assert!(d.act(Act::Again, 10.0, true, |_, _| panic!("Again only opens consent")).is_none());
        assert_eq!(d.page, Page::Consent);
        let retry = d.act(Act::Accept, 10.6, true, |_, select| {
            Task::from_state(Arc::new(Mutex::new(TaskState::default())), select)
        });
        assert!(retry.is_some());
        assert_eq!(d.page, Page::Progress);

        // Closing Result (end_seen=true) and reopening later also reaches Consent for retry.
        d.page = Page::Result;
        d.end_seen = true;
        d.escape(11.0, true);
        assert_eq!(d.page, Page::Closed);
        assert_eq!(next_page_for(world.get_resource::<Task>(), d.end_seen), Page::Consent);
    }
}
