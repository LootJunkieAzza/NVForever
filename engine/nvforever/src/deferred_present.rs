//! The window's image off the render thread (Neon plan item 5, #8601): the window draws into
//! a [`DeferredSwapchain`] stand-in, and a presenter thread pre-acquires the next window image
//! in the background while the render thread extracts, prepares, and records the frame. After
//! `render_system` submits the frame (`cmd_N`), `hand_over` waits for the pre-acquired image
//! (recording that wait in `perf_overlay::split::RenderSpan`), copies the stand-in into it and
//! submits the copy (`copy_N`) on the render thread — guaranteeing strict FIFO queue order
//! `cmd_N -> copy_N -> cmd_{N+1}` so `copy_N` can never slip behind `cmd_{N+1}` when GPU-bound
//! under VSync (`FifoRelaxed`) — and signals the presenter thread to call `present` and begin
//! pre-acquiring the next image. The image is not touched: the copy is bit for bit (same size
//! and format, no sampling, `COPY_DST` on the surface where the device offers it), so the
//! window shows the pixels the render target holds.
//!
//! The settings row Deferred present (Display › Frame Generation and Latency) switches it,
//! off by default [design: the owner, 2026-12-06: an experimental row, so the frame of input
//! delay is the player's choice]; the render app reads the row every frame, so it switches
//! live. The test aid `NVF_TEST_DEFERRED_PRESENT=1`/`=0` wins over the row, so A/B runs differ
//! only in it.
//!
//! One window, one frame in flight. Off while frame generation owns the window's present
//! (its presenter copies generated frames into the same stand-ins) and while latency
//! reduction (Reflex/anti-lag) is on: its markers describe the render thread's own present,
//! which this path does not make. Screenshots still read the render target, so they capture
//! the frame itself.
//!
//! The present mode does not turn it off: the one measurement so far
//! (docs/spec-notes/deferred-present.md §3) was taken with `AutoNoVsync` and showed a gain,
//! so a bypass without vsync waits for an A/B under both kinds of mode (#6865). [`decide`]
//! holds the order: latency reduction, then the aid, then the row; the log names the path
//! and the primary window's present mode, for that A/B.

use bevy::prelude::*;
use bevy::render::renderer::{render_system, RenderDevice, RenderQueue};
use bevy::render::view::{create_surfaces, DeferredSwapchain, SharedSurface, SurfaceData};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use bevy::window::PrimaryWindow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// The settings row `deferred-present` (`settings.rs`): the render app's extraction reads it
/// every frame, so the row switches the presenter live. Off at the start (the owner's
/// 2026-12-06 decision: an experimental row, so the frame of input delay is the player's
/// choice), which `bool`'s own default gives.
#[derive(Resource, Default)]
pub struct DeferredPresent {
    pub on: bool,
}

/// What the render app should do this frame, less the modes that own the window's present.
#[derive(Resource, Default)]
struct Wanted {
    on: bool,
    /// Frame generation owns the window's present (its presenter, or DLSS-G's swapchain).
    frame_gen: bool,
    /// `NVF_TEST_DEFERRED_PRESENT=1`/`=0`: wins over the row ([`DeferredPresent`]).
    forced: Option<bool>,
    /// The last [`Path`] logged, so the log names the path at start-up and on each change.
    logged: Option<Path>,
}

/// Which way the window's image goes this frame, and why ([`decide`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Path {
    /// Latency reduction is on: its markers need the render thread's own present.
    OffLatency,
    /// `NVF_TEST_DEFERRED_PRESENT=0`.
    OffForced,
    /// The settings row is off (the default).
    OffRow,
    /// `NVF_TEST_DEFERRED_PRESENT=1`, whatever the row and the present mode say.
    OnForced,
    /// The row is on.
    OnRow,
}

impl Path {
    fn on(self) -> bool {
        matches!(self, Path::OnForced | Path::OnRow)
    }

    fn reason(self) -> &'static str {
        match self {
            Path::OffLatency => "off: latency reduction is on",
            Path::OffForced => "off: NVF_TEST_DEFERRED_PRESENT=0",
            Path::OffRow => "off: the settings row is off",
            Path::OnForced => "on: NVF_TEST_DEFERRED_PRESENT=1",
            Path::OnRow => "on: the settings row is on",
        }
    }
}

/// The path this frame takes, frame generation aside (`manage` guards that). Latency reduction
/// wins over everything, then the test aid, then the row [design: #6865].
fn decide(row_on: bool, forced: Option<bool>, latency_on: bool) -> Path {
    if latency_on {
        return Path::OffLatency;
    }
    match forced {
        Some(true) => Path::OnForced,
        Some(false) => Path::OffForced,
        None if !row_on => Path::OffRow,
        None => Path::OnRow,
    }
}

/// A presenter thread that stopped or could not start: no more threads this run, as
/// `frame_gen`'s presenters give the window back once one fails.
#[derive(Resource, Default)]
struct Failed(bool);

/// Commands from the render thread to the presenter worker thread.
enum WorkerCmd {
    /// First handoff only: perform the initial `acquire()` once `DeferredSwapchain` is live
    /// so the worker never touches the surface while Bevy's `prepare_windows` may still own it.
    Prime,
    /// Present the image stashed in the surface slot, then pre-acquire the next frame's image.
    Present,
    /// Skip presenting this frame (acquire miss, concurrent reconfigure, or format/size
    /// mismatch), discard any stashed image, and pre-acquire the next frame's image.
    Skip,
}

/// Outcome of one render-thread handoff ([`PresenterCore::hand_over`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HandoverOutcome {
    /// Copy was submitted on the render thread and `Present` was sent to the presenter.
    Presented,
    /// Frame was skipped (acquire missed, concurrent discard, or format/size mismatch).
    Skipped,
    /// The presenter thread ended unexpectedly.
    Ended,
}

/// Swapchain slot abstraction so [`PresenterCore`] can run against [`SharedSurface`] in
/// production and a synthetic mock in unit tests without a GPU.
trait SwapchainSlot: Send + Sync + Clone + 'static {
    type Image;
    type Meta;

    /// Acquire the next swapchain image and stash it under the surface lock; returns `true`
    /// if an image was acquired or `false` on miss (`Outdated`, `Lost`, `Timeout`, `Occluded`).
    fn pre_acquire(&self) -> bool;

    /// Under the surface lock, take any stashed image and invoke `f`. If `f` returns `true`,
    /// stash the image back for the presenter thread to present and return `true`; otherwise
    /// drop the image under the lock and return `false`.
    fn with_stashed(&self, f: impl FnOnce(&Self::Image, Self::Meta) -> bool) -> bool;

    /// Under the surface lock, take any stashed image and present it.
    fn present_stashed(&self);

    /// Under the surface lock, discard any stashed image.
    fn discard_stashed(&self);
}

#[derive(Clone)]
struct RealSwapchain {
    surface: SharedSurface,
    queue: wgpu::Queue,
}

impl SwapchainSlot for RealSwapchain {
    type Image = wgpu::SurfaceTexture;
    type Meta = (wgpu::TextureFormat, wgpu::TextureFormat);

    fn pre_acquire(&self) -> bool {
        let mut guard = self.surface.lock();
        if guard.discard_pre_acquired() || guard.is_outdated() {
            return false;
        }
        match guard.acquire() {
            Some(image) => {
                guard.store_pre_acquired(image);
                true
            }
            None => false,
        }
    }

    fn with_stashed(&self, f: impl FnOnce(&Self::Image, Self::Meta) -> bool) -> bool {
        let mut guard = self.surface.lock();
        let meta = guard.formats();
        let Some(image) = guard.take_pre_acquired() else {
            return false;
        };
        if f(&image, meta) {
            guard.store_pre_acquired(image);
            true
        } else {
            guard.discard_acquired(image);
            false
        }
    }

    fn present_stashed(&self) {
        let mut guard = self.surface.lock();
        if let Some(image) = guard.take_pre_acquired() {
            guard.present(&self.queue, image);
        }
    }

    fn discard_stashed(&self) {
        let _ = self.surface.discard_pre_acquired();
    }
}

/// Presenter worker lifecycle and handoff state machine.
///
/// The swapchain image never leaves the [`SwapchainSlot`] lock (neither in channels nor
/// across blocking waits): `create_surfaces` can safely discard any stashed image before
/// `configure_surface` without hitting wgpu-core's `PreviousOutputExists`.
struct PresenterCore<S: SwapchainSlot> {
    surface: S,
    cmds: Option<mpsc::SyncSender<WorkerCmd>>,
    /// Wrapped in a `Mutex` only to satisfy Bevy `Resource: Sync`; accessed via `get_mut()`
    /// under `&mut self` with zero runtime locking.
    ready: Mutex<Option<mpsc::Receiver<bool>>>,
    shutdown: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    primed: bool,
}

impl<S: SwapchainSlot> PresenterCore<S> {
    fn spawn(name: &str, surface: S) -> std::io::Result<Self> {
        let (cmds_tx, cmds_rx) = mpsc::sync_channel(1);
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_surface = surface.clone();
        let worker_shutdown = shutdown.clone();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || run_worker(&cmds_rx, &ready_tx, &worker_shutdown, &worker_surface))?;
        Ok(Self {
            surface,
            cmds: Some(cmds_tx),
            ready: Mutex::new(Some(ready_rx)),
            shutdown,
            thread: Some(thread),
            primed: false,
        })
    }

    /// Wait for the pre-acquired swapchain image (returning only that wait duration), run
    /// `copy_and_submit` on the calling (render) thread, and signal the worker to present
    /// (or skip) and pre-acquire the next image.
    fn hand_over(
        &mut self,
        copy_and_submit: impl FnOnce(&S::Image, S::Meta) -> bool,
    ) -> (HandoverOutcome, Duration) {
        let ready_slot = self.ready.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (Some(cmds), Some(ready)) = (&self.cmds, ready_slot.as_ref()) else {
            return (HandoverOutcome::Ended, Duration::ZERO);
        };
        if !self.primed {
            if cmds.send(WorkerCmd::Prime).is_err() {
                return (HandoverOutcome::Ended, Duration::ZERO);
            }
            self.primed = true;
        }
        let wait_start = Instant::now();
        let Ok(acquired) = ready.recv() else {
            return (HandoverOutcome::Ended, wait_start.elapsed());
        };
        let waited = wait_start.elapsed();
        if !acquired {
            return if cmds.send(WorkerCmd::Skip).is_ok() {
                (HandoverOutcome::Skipped, waited)
            } else {
                (HandoverOutcome::Ended, waited)
            };
        }
        let copied = self.surface.with_stashed(copy_and_submit);
        let cmd = if copied { WorkerCmd::Present } else { WorkerCmd::Skip };
        if cmds.send(cmd).is_err() {
            self.surface.discard_stashed();
            return (HandoverOutcome::Ended, waited);
        }
        let outcome = if copied { HandoverOutcome::Presented } else { HandoverOutcome::Skipped };
        (outcome, waited)
    }
}

impl<S: SwapchainSlot> Drop for PresenterCore<S> {
    /// Signal shutdown, close both channels so the worker cannot block on `cmds.recv()` or
    /// `ready.send(...)`, join the thread, and discard any stashed image so Bevy's
    /// `prepare_windows` never sees a leftover output.
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        self.cmds.take();
        self.ready.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.surface.discard_stashed();
    }
}

fn run_worker<S: SwapchainSlot>(
    cmds: &mpsc::Receiver<WorkerCmd>,
    ready: &mpsc::SyncSender<bool>,
    shutdown: &AtomicBool,
    surface: &S,
) {
    // Wait for `Prime` so the worker never calls `acquire()` while Bevy's `prepare_windows`
    // may still own the window surface on the frame `DeferredSwapchain` is inserted.
    loop {
        match cmds.recv() {
            Ok(WorkerCmd::Prime) => break,
            Ok(WorkerCmd::Present | WorkerCmd::Skip) => continue,
            Err(_) => return,
        }
    }

    loop {
        if shutdown.load(Ordering::Acquire) {
            surface.discard_stashed();
            return;
        }
        let acquired = surface.pre_acquire();
        if shutdown.load(Ordering::Acquire) || ready.send(acquired).is_err() {
            surface.discard_stashed();
            return;
        }
        match cmds.recv() {
            Ok(WorkerCmd::Present) => surface.present_stashed(),
            Ok(WorkerCmd::Skip | WorkerCmd::Prime) => surface.discard_stashed(),
            Err(_) => {
                surface.discard_stashed();
                return;
            }
        }
    }
}

/// The presenter thread of the window it was started for.
#[derive(Resource)]
struct Presenter {
    window: Entity,
    core: PresenterCore<RealSwapchain>,
    blit: crate::frame_gen::Blit,
}

pub fn install(app: &mut App) {
    app.init_resource::<DeferredPresent>();
    let Some(render) = app.get_sub_app_mut(RenderApp) else { return };
    let forced = match std::env::var("NVF_TEST_DEFERRED_PRESENT").as_deref() {
        Ok("1") => Some(true),
        Ok("0") => Some(false),
        _ => None,
    };
    render
        .insert_resource(Wanted { on: false, frame_gen: false, forced, logged: None })
        .init_resource::<Failed>()
        .add_systems(ExtractSchedule, extract)
        .add_systems(Render, manage.in_set(RenderSystems::PrepareViews).before(create_surfaces))
        .add_systems(Render, hand_over.in_set(RenderSystems::Render).after(render_system));
}

/// The rows, less the modes that cannot have this path ([`decide`]): latency reduction's
/// markers describe the render thread's own present, and frame generation has its own
/// presenter or swapchain. The primary window's present mode is read for the log only.
fn extract(
    row: Extract<Option<Res<DeferredPresent>>>,
    latency: Extract<Option<Res<crate::anti_lag::LatencyReduction>>>,
    frame_gen: Extract<Option<Res<crate::frame_gen::FrameGeneration>>>,
    primary: Extract<Query<&Window, With<PrimaryWindow>>>,
    mut wanted: ResMut<Wanted>,
) {
    let row_on = row.as_ref().is_some_and(|row| row.on);
    let latency_on = latency.as_ref().is_some_and(|latency| latency.active());
    let present = primary.iter().next().map(|window| window.present_mode);
    wanted.frame_gen = frame_gen.as_ref().is_some_and(|frame_gen| frame_gen.kind != crate::frame_gen::FrameGenKind::Off);
    let path = decide(row_on, wanted.forced, latency_on);
    wanted.on = path.on();
    if wanted.logged != Some(path) {
        let mode = present.map_or_else(|| "no window".to_owned(), |mode| format!("{mode:?}"));
        bevy::log::info!("deferred present: {} (present mode {mode})", path.reason());
        wanted.logged = Some(path);
    }
}

/// Start, keep or stop the presenter so the window follows [`Wanted`] and frame generation.
fn manage(
    mut commands: Commands,
    wanted: Res<Wanted>,
    failed: Res<Failed>,
    presenter: Option<Res<Presenter>>,
    // Every window with a surface: what the presenter can be started for.
    windows: Query<(Entity, &SurfaceData, Has<DeferredSwapchain>)>,
    // Every window, surface or not: whether the presenter's own window is still there.
    all_windows: Query<(Option<&SurfaceData>, Has<DeferredSwapchain>)>,
    queue: Res<RenderQueue>,
) {
    // Frame generation has its own presenter, or DLSS-G its own swapchain, on this window.
    let frame_gen_on = wanted.frame_gen;
    let want = wanted.on && !frame_gen_on;
    if let Some(presenter) = &presenter {
        let window = presenter.window;
        let state = all_windows.get(window).ok();
        let surface = state.and_then(|(surface, _)| surface);
        if !want || surface.is_none() {
            commands.remove_resource::<Presenter>();
            // Frame generation inserts its own stand-in ring; that one stays.
            if !frame_gen_on && state.is_some() {
                commands.entity(window).remove::<DeferredSwapchain>();
            }
            let why = if frame_gen_on {
                "frame generation took the window"
            } else if state.is_none() {
                "the window closed"
            } else {
                "the row, the test aid or latency reduction"
            };
            bevy::log::info!("deferred present: off ({why}); the window is presented as before");
            return;
        }
        if !state.is_some_and(|(_, deferred)| deferred) {
            commands.entity(window).insert(DeferredSwapchain::default());
        }
        return;
    }
    if !want || failed.0 {
        return;
    }
    let Some((entity, surface, deferred)) = windows.iter().next() else { return };
    if deferred {
        return;
    }
    let swapchain = RealSwapchain { surface: surface.shared(), queue: (**queue).clone() };
    match PresenterCore::spawn("nvf-deferred-present", swapchain) {
        Ok(core) => {
            commands.insert_resource(Presenter { window: entity, core, blit: default() });
            commands.entity(entity).insert(DeferredSwapchain::default());
            bevy::log::info!("deferred present: on (the window's image is taken off the render thread)");
        }
        Err(e) => {
            bevy::log::warn!("deferred present: the presenter thread could not start ({e}); keeping Bevy's path");
            commands.insert_resource(Failed(true));
        }
    }
}

/// After the frame is recorded and submitted: wait for the presenter's pre-acquired window
/// image, copy the stand-in and submit the copy on the render thread (keeping strict
/// `cmd_N -> copy_N -> cmd_{N+1}` order on the graphics queue), then instruct the presenter
/// thread to present it and pre-acquire the next image.
fn hand_over(
    mut commands: Commands,
    windows: Query<(Entity, &DeferredSwapchain)>,
    presenter: Option<ResMut<Presenter>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut span: Option<ResMut<crate::perf_overlay::split::RenderSpan>>,
) {
    let Some(mut presenter) = presenter else { return };
    let Presenter { window, core, blit } = &mut *presenter;
    for (entity, deferred) in &windows {
        if entity != *window {
            continue;
        }
        let Some((texture, _view)) = deferred.take_stand_in() else { break };
        let wgpu_device = device.wgpu_device();
        let (outcome, waited) = core.hand_over(|image, (format, view_format)| {
            // A frame from before a resize or a format change is not shown (the window keeps
            // its last image); the next frame, prepared for the new surface, is.
            if texture.format() != format || texture.format() != image.texture.format() || texture.size() != image.texture.size() {
                return false;
            }
            let mut encoder = wgpu_device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("deferred_present_copy") });
            if image.texture.usage().contains(wgpu::TextureUsages::COPY_DST) {
                // Bit for bit: same format and size, no sampling, no colour conversion, alpha kept.
                encoder.copy_texture_to_texture(texture.as_image_copy(), image.texture.as_image_copy(), texture.size());
            } else {
                // A surface that does not offer COPY_DST: the nearest 1:1 blit (same format).
                let target = image.texture.create_view(&wgpu::TextureViewDescriptor { format: Some(view_format), ..default() });
                let source = texture.create_view(&wgpu::TextureViewDescriptor { format: Some(view_format), ..default() });
                // The stand-in holds the window's own values (Bevy drew into it through the window's
                // view format), so this is a plain copy, not the main texture's HDR conversion.
                blit.draw(wgpu_device, &mut encoder, &source, &target, view_format, None, "deferred_present_blit");
            }
            queue.submit([encoder.finish()]);
            true
        });
        if let Some(span) = span.as_deref_mut() {
            span.add_wait(waited);
        }
        if outcome == HandoverOutcome::Ended {
            // The presenter ended: give the window back to Bevy's path rather than leave it
            // drawing into a stand-in nobody presents.
            commands.insert_resource(Failed(true));
            commands.remove_resource::<Presenter>();
            commands.entity(entity).remove::<DeferredSwapchain>();
        }
        break;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_turns_it_on() {
        assert_eq!(decide(true, None, false), Path::OnRow);
        assert!(decide(true, None, false).on());
        assert_eq!(decide(false, None, false), Path::OffRow);
        assert!(!decide(false, None, false).on());
    }

    #[test]
    fn the_test_aid_wins_over_the_row() {
        for row in [false, true] {
            assert_eq!(decide(row, Some(true), false), Path::OnForced, "row {row}");
            assert_eq!(decide(row, Some(false), false), Path::OffForced, "row {row}");
        }
    }

    #[test]
    fn latency_reduction_wins_over_everything() {
        for row in [false, true] {
            for forced in [None, Some(true), Some(false)] {
                let path = decide(row, forced, true);
                assert_eq!(path, Path::OffLatency, "row {row} forced {forced:?}");
                assert!(!path.on());
            }
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum QueueEvent {
        Cmd(u32),
        Copy(u32),
        Present(u32),
    }

    #[derive(Default)]
    struct MockState {
        next_token: u32,
        stashed: Option<u32>,
        outdated: bool,
        acquire_calls: u32,
        presented: Vec<u32>,
        events: Vec<QueueEvent>,
        discarded: u32,
        acquire_delay: Duration,
        acquire_results: std::collections::VecDeque<bool>,
        on_stashed: Option<mpsc::SyncSender<u32>>,
    }

    #[derive(Clone, Default)]
    struct MockSwapchain(Arc<Mutex<MockState>>);

    impl MockSwapchain {
        fn with_delay(acquire_delay: Duration) -> Self {
            Self(Arc::new(Mutex::new(MockState { acquire_delay, ..Default::default() })))
        }

        fn with_notifier() -> (Self, mpsc::Receiver<u32>) {
            let (tx, rx) = mpsc::sync_channel(8);
            let mock = Self(Arc::new(Mutex::new(MockState { on_stashed: Some(tx), ..Default::default() })));
            (mock, rx)
        }

        /// Simulates `create_surfaces`: drops any stashed image under the lock and clears `outdated`.
        fn reconfigure(&self) {
            let mut state = self.0.lock().unwrap();
            if state.stashed.take().is_some() {
                state.discarded += 1;
            }
            state.outdated = false;
        }
    }

    impl SwapchainSlot for MockSwapchain {
        type Image = u32;
        type Meta = ();

        fn pre_acquire(&self) -> bool {
            let (delay, ok) = {
                let mut state = self.0.lock().unwrap();
                if state.stashed.take().is_some() {
                    state.discarded += 1;
                    state.outdated = true;
                }
                if state.outdated {
                    return false;
                }
                state.acquire_calls += 1;
                let ok = state.acquire_results.pop_front().unwrap_or(true);
                (state.acquire_delay, ok)
            };
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
            if !ok {
                return false;
            }
            let (token, notify) = {
                let mut state = self.0.lock().unwrap();
                state.next_token += 1;
                let token = state.next_token;
                state.stashed = Some(token);
                (token, state.on_stashed.clone())
            };
            if let Some(tx) = notify {
                let _ = tx.try_send(token);
            }
            true
        }

        fn with_stashed(&self, f: impl FnOnce(&Self::Image, Self::Meta) -> bool) -> bool {
            let token = {
                let mut state = self.0.lock().unwrap();
                let Some(token) = state.stashed.take() else {
                    return false;
                };
                token
            };
            if f(&token, ()) {
                let mut state = self.0.lock().unwrap();
                state.stashed = Some(token);
                true
            } else {
                let mut state = self.0.lock().unwrap();
                state.discarded += 1;
                state.outdated = true;
                false
            }
        }

        fn present_stashed(&self) {
            let mut state = self.0.lock().unwrap();
            if let Some(token) = state.stashed.take() {
                state.presented.push(token);
                state.events.push(QueueEvent::Present(token));
            }
        }

        fn discard_stashed(&self) {
            let mut state = self.0.lock().unwrap();
            if state.stashed.take().is_some() {
                state.discarded += 1;
                state.outdated = true;
            }
        }
    }

    #[test]
    fn strict_fifo_submission_ordering_surfaces_acquire_wait() {
        let mock = MockSwapchain::with_delay(Duration::from_millis(25));
        let mut core = PresenterCore::spawn("test-deferred-order", mock.clone()).expect("spawn");
        let mut waits = Vec::new();
        for frame in 0..4u32 {
            mock.0.lock().unwrap().events.push(QueueEvent::Cmd(frame));
            let (outcome, waited) = core.hand_over(|_token, ()| {
                mock.0.lock().unwrap().events.push(QueueEvent::Copy(frame));
                true
            });
            assert_eq!(outcome, HandoverOutcome::Presented, "frame {frame}");
            waits.push(waited);
        }
        drop(core);

        let state = mock.0.lock().unwrap();
        assert_eq!(state.presented.len(), 4);
        assert!(state.stashed.is_none());
        let pos = |ev: QueueEvent| state.events.iter().position(|e| *e == ev).unwrap_or_else(|| panic!("missing {ev:?} in {:?}", state.events));
        for frame in 0..4u32 {
            assert!(pos(QueueEvent::Cmd(frame)) < pos(QueueEvent::Copy(frame)), "cmd({frame}) must precede copy({frame}): {:?}", state.events);
            if frame + 1 < 4 {
                assert!(pos(QueueEvent::Copy(frame)) < pos(QueueEvent::Cmd(frame + 1)), "copy({frame}) must precede cmd({}): {:?}", frame + 1, state.events);
            }
        }
        for (frame, waited) in waits.iter().enumerate() {
            assert!(*waited >= Duration::from_millis(10), "frame {frame} should surface acquire delay, got {waited:?}");
        }
    }

    #[test]
    fn concurrent_discard_before_handoff_skips_cleanly_and_resumes() {
        let (mock, stashed_rx) = MockSwapchain::with_notifier();
        let mut core = PresenterCore::spawn("test-deferred-resize", mock.clone()).expect("spawn");

        // Frame 0: prime and present token 1.
        let (outcome, _) = core.hand_over(|_, ()| true);
        assert_eq!(outcome, HandoverOutcome::Presented);
        let token1 = stashed_rx.recv_timeout(Duration::from_secs(2)).expect("token 1 stashed");
        assert_eq!(token1, 1);

        // Wait until worker pre-acquires token 2 for Frame 1, then simulate `create_surfaces`
        // discarding it and reconfiguring during a concurrent resize.
        let token2 = stashed_rx.recv_timeout(Duration::from_secs(2)).expect("token 2 stashed");
        assert_eq!(token2, 2);
        mock.reconfigure();

        // Frame 1: handoff sees the empty slot, skips cleanly without invoking copy.
        let (outcome, _) = core.hand_over(|_, ()| panic!("copy must not run after concurrent discard"));
        assert_eq!(outcome, HandoverOutcome::Skipped);

        // Worker pre-acquires token 3 after the skip, and Frame 2 presents normally.
        let token3 = stashed_rx.recv_timeout(Duration::from_secs(2)).expect("token 3 stashed");
        assert_eq!(token3, 3);
        let (outcome, _) = core.hand_over(|_, ()| true);
        assert_eq!(outcome, HandoverOutcome::Presented);

        drop(core);
        let state = mock.0.lock().unwrap();
        assert_eq!(state.presented, vec![1, 3]);
        assert!(state.stashed.is_none());
    }

    #[test]
    fn acquire_miss_signals_skip_without_blocking_and_recovers() {
        let mock = MockSwapchain::default();
        {
            let mut state = mock.0.lock().unwrap();
            state.acquire_results.push_back(false);
            state.acquire_results.push_back(true);
        }
        let mut core = PresenterCore::spawn("test-deferred-miss", mock.clone()).expect("spawn");
        let (first, _) = core.hand_over(|_, ()| panic!("copy must not run on acquire miss"));
        assert_eq!(first, HandoverOutcome::Skipped);
        let (second, _) = core.hand_over(|_, ()| true);
        assert_eq!(second, HandoverOutcome::Presented);
        drop(core);

        let state = mock.0.lock().unwrap();
        assert_eq!(state.presented, vec![1]);
        assert!(state.stashed.is_none());
    }

    #[test]
    fn drop_while_pre_acquired_stashed_cleans_slot_and_joins_without_deadlock() {
        // Dropping an unprimed presenter must also join immediately.
        let unprimed_mock = MockSwapchain::default();
        let unprimed = PresenterCore::spawn("test-deferred-unprimed", unprimed_mock.clone()).expect("spawn");
        let start = Instant::now();
        drop(unprimed);
        assert!(start.elapsed() < Duration::from_secs(2));
        {
            let state = unprimed_mock.0.lock().unwrap();
            assert!(state.stashed.is_none());
            assert!(!state.outdated, "unprimed drop acquired nothing so surface stays non-outdated");
        }

        // Dropping while a pre-acquired token is stashed must clean the slot, mark outdated,
        // and join promptly.
        let (mock, stashed_rx) = MockSwapchain::with_notifier();
        let mut core = PresenterCore::spawn("test-deferred-drop", mock.clone()).expect("spawn");
        let (outcome, _) = core.hand_over(|_, ()| true);
        assert_eq!(outcome, HandoverOutcome::Presented);
        assert_eq!(stashed_rx.recv_timeout(Duration::from_secs(2)).expect("token 1"), 1);
        let token2 = stashed_rx.recv_timeout(Duration::from_secs(2)).expect("token 2 pre-acquired");
        assert_eq!(mock.0.lock().unwrap().stashed, Some(token2));

        let drop_start = Instant::now();
        drop(core);
        assert!(drop_start.elapsed() < Duration::from_secs(2), "drop/join must not deadlock");
        let state = mock.0.lock().unwrap();
        assert!(state.stashed.is_none(), "pre-acquired slot must be empty after drop");
        assert!(state.discarded >= 1, "stashed pre-acquired token must be discarded");
        assert!(state.outdated, "discarding a pre-acquired token must mark the surface outdated");
    }

    #[test]
    fn discard_marks_outdated_and_suppresses_acquire_until_reconfigured() {
        let mock = MockSwapchain::default();
        let mut core = PresenterCore::spawn("test-deferred-outdated", mock.clone()).expect("spawn");

        // Frame 0: format/size mismatch causes `with_stashed` to discard token 1 and mark outdated.
        let (outcome, _) = core.hand_over(|_, ()| false);
        assert_eq!(outcome, HandoverOutcome::Skipped);
        // Frame 1 (before reconfigure): worker must suppress `acquire` while outdated.
        let (outcome, _) = core.hand_over(|_, ()| panic!("copy must not run while outdated"));
        assert_eq!(outcome, HandoverOutcome::Skipped);
        {
            let state = mock.0.lock().unwrap();
            assert!(state.outdated);
            assert_eq!(state.acquire_calls, 1, "no further acquire while outdated");
            assert!(state.stashed.is_none());
        }

        // Simulate `create_surfaces` reconfiguring and clearing `outdated`.
        mock.reconfigure();

        // At most one already-queued `false` from before `reconfigure()` may skip, then
        // acquiring and presenting resume cleanly.
        let mut presented = false;
        for _ in 0..2 {
            let (outcome, _) = core.hand_over(|_, ()| true);
            if outcome == HandoverOutcome::Presented {
                presented = true;
                break;
            }
        }
        assert!(presented, "must resume acquiring and presenting after reconfigure");
        drop(core);

        let state = mock.0.lock().unwrap();
        assert_eq!(state.presented, vec![2]);
        assert!(state.stashed.is_none());
    }
}
