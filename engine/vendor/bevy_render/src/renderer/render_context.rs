use crate::diagnostic::internal::DiagnosticsRecorder;
use crate::render_phase::TrackedRenderPass;
use crate::render_resource::{CommandEncoder, RenderPassDescriptor};
use crate::renderer::{wgpu_wrapper, RenderDevice};
use alloc::borrow::Cow;
use bevy_derive::{Deref, DerefMut};
use bevy_ecs::change_detection::Tick;
use bevy_ecs::component::ComponentId;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter, QueryState};
use bevy_ecs::system::{
    Deferred, SystemAccess, SystemBuffer, SystemMeta, SystemName, SystemParam,
    SystemParamValidationError,
};
use bevy_ecs::world::unsafe_world_cell::UnsafeWorldCell;
use bevy_ecs::world::DeferredWorld;
#[cfg(feature = "trace")]
use bevy_log::info_span;
#[cfg(not(target_arch = "wasm32"))]
use bevy_tasks::ComputeTaskPool;
use core::marker::PhantomData;
use wgpu::CommandBuffer;

/// Coarse render-graph wave bucket for encoder coalescing [design: ordered render waves].
///
/// Consecutive systems within the same view and wave share a single [`CommandEncoder`],
/// eliminating inter-encoder `wgpu-core` tracker merges and `zz:gap` GPU submission bubbles
/// while flushing at wave/view boundaries so `EarlyFinish` still overlaps CPU encoding
/// across waves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WaveSegment {
    /// Shadow cascades and point/spot shadow passes.
    Shadow,
    /// Depth prepass, Hi-Z downsampling, occlusion culling, reflections, and AO.
    ReflectionPrepass,
    /// Main 3D opaque, sky/atmosphere/clouds, water, decals, and transparent passes.
    Main3d,
    /// Upscaling, tonemapping, bloom/post, imagespace grade/blur, UI, and 2D passes.
    PostUi,
}

impl WaveSegment {
    /// Classify a render system name into its coarse wave bucket.
    pub fn for_system(name: &str) -> Self {
        let short = name.split('<').next().unwrap_or(name);
        let lower = if short.bytes().any(|byte| byte.is_ascii_uppercase()) {
            Cow::Owned(short.to_ascii_lowercase())
        } else {
            Cow::Borrowed(short)
        };
        if lower.contains("shadow")
            || lower.contains("cascade")
            || lower.contains("light_depth")
            || lower.contains("sun_heightfield")
            || lower.contains("lightvol")
        {
            Self::Shadow
        } else if lower.contains("prepass")
            || lower.contains("downsample_depth")
            || lower.contains("depth_pyramid")
            || lower.contains("occlusion")
            || lower.contains("ssao")
            || lower.contains("ao_lighting")
            || lower.contains("ao_before_fsr")
            || lower.contains("reflect")
            || lower.contains("medium_trace")
            || lower.contains("rtgi")
            || lower.contains("clustered")
            || lower.contains("cluster_on_gpu")
            || lower.contains("gpu_preprocess")
            || lower.contains("sparse_buffer")
            || lower.contains("allocate_uniforms")
            || lower.contains("unpack_bins")
        {
            Self::ReflectionPrepass
        } else if lower.contains("tonemap")
            || lower.contains("bloom")
            || lower.contains("post")
            || lower.contains("medium_air")
            || lower.contains("imagespace")
            || lower.contains("blur_pass")
            || lower.contains("fullscreen_material")
            || lower.contains("taa")
            || lower.contains("fsr")
            || lower.contains("dlss")
            || lower.contains("fxaa")
            || lower.contains("smaa")
            || lower.contains("upscal")
            || lower.contains("bokeh")
            || lower.contains("shaft")
            || lower.contains("heat_haze")
            || lower.contains("caustic")
            || lower.contains("scope")
            || lower.contains("pipboy")
            || lower.contains("ui")
            || lower.contains("core_2d")
            || lower.contains("sprite")
            || lower.contains("clear")
        {
            Self::PostUi
        } else {
            Self::Main3d
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Shadow => "nvf_wave_shadow",
            Self::ReflectionPrepass => "nvf_wave_prepass_ao",
            Self::Main3d => "nvf_wave_main_3d",
            Self::PostUi => "nvf_wave_post_ui",
        }
    }
}

/// Cap on how many systems share one wave encoder before sealing so `EarlyFinish` can
/// start finishing long waves on compute threads without waiting for the whole frame.
const MAX_SYSTEMS_PER_WAVE: u32 = 16;

/// Records view render-graph encoders on the schedule's render thread by default.
/// Finishing the sealed encoders still runs in parallel.
fn wave_coalescing_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        wave_coalescing_for(std::env::var("NVF_WAVE_COALESCING").ok().as_deref())
    })
}

fn wave_coalescing_for(value: Option<&str>) -> bool {
    !value.is_some_and(|value| {
        let value = value.trim();
        value == "0" || value.eq_ignore_ascii_case("false")
    })
}

#[derive(Clone, Copy)]
struct WaveKey {
    owner: std::thread::ThreadId,
    wave: WaveSegment,
    view: Entity,
}

impl WaveKey {
    fn matches(self, next: Self, systems: u32) -> bool {
        self.owner == next.owner && self.wave == next.wave && self.view == next.view
            && systems < MAX_SYSTEMS_PER_WAVE
    }
}

/// Sentinel view key used to coalesce consecutive non-view (`CurrentView == None`)
/// render-graph compute/prep systems into a shared wave encoder [design: global render waves].
pub const GLOBAL_WAVE_VIEW: Entity = Entity::PLACEHOLDER;

fn wave_view(enabled: bool, current: Option<Entity>) -> Option<Entity> {
    enabled.then(|| current.unwrap_or(GLOBAL_WAVE_VIEW))
}

struct ActiveWaveEncoder {
    key: WaveKey,
    encoder: CommandEncoder,
    systems: u32,
    finish_inline: bool,
    #[cfg(feature = "trace")]
    name: Cow<'static, str>,
}

#[derive(Default)]
struct PendingCommandBuffersInner {
    commands: Vec<PendingCommandBuffer>,
    active_wave: Option<ActiveWaveEncoder>,
}

impl PendingCommandBuffersInner {
    fn append_isolated(&mut self, commands: &mut Vec<PendingCommandBuffer>, inline: bool) {
        self.flush_active_wave();
        self.commands.extend(commands.drain(..).map(|command| match command {
            PendingCommandBuffer::Encoder {
                encoder,
                #[cfg(feature = "trace")]
                name,
            } => {
                if inline {
                    PendingCommandBuffer::Buffer(encoder.finish())
                } else {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        early::start(encoder, #[cfg(feature = "trace")] name)
                    }
                    #[cfg(target_arch = "wasm32")]
                    {
                        PendingCommandBuffer::Encoder {
                            encoder,
                            #[cfg(feature = "trace")]
                            name,
                        }
                    }
                }
            }
            buffer => buffer,
        }));
    }

    fn flush_active_wave(&mut self) {
        let Some(active) = self.active_wave.take() else {
            return;
        };
        if active.finish_inline {
            self.commands
                .push(PendingCommandBuffer::Buffer(active.encoder.finish()));
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            self.commands
                .push(early::start(active.encoder, #[cfg(feature = "trace")] active.name));
            #[cfg(target_arch = "wasm32")]
            self.commands.push(PendingCommandBuffer::Encoder {
                encoder: active.encoder,
                #[cfg(feature = "trace")]
                name: active.name,
            });
        }
    }
}

enum PendingCommandBuffer {
    Buffer(CommandBuffer),
    Encoder {
        encoder: CommandEncoder,
        #[cfg(feature = "trace")]
        name: Cow<'static, str>,
    },
    // NVForever early finish (#1427): an encoder whose system is done, already handed to
    // the compute threads to finish while the render thread records the systems after it.
    #[cfg(not(target_arch = "wasm32"))]
    Early(early::EarlyFinish),
}

/// NVForever early finish (#1427). Upstream finishes every pending encoder at once, in
/// `submit_pending_command_buffers`, while the render thread waits. Here an encoder is
/// handed to the compute threads as soon as the system that recorded it is done
/// ([`RenderContextState`]'s `queue`), so most are finished by the time the frame is
/// submitted. Whichever of a compute thread or the submission reaches an encoder first
/// finishes it; the submission waits only for one already being finished. The command
/// buffers are submitted in the same order as upstream.
#[cfg(not(target_arch = "wasm32"))]
mod early {
    use super::*;
    use core::{
        cell::UnsafeCell,
        mem::MaybeUninit,
        sync::atomic::{AtomicU8, AtomicUsize, Ordering},
    };
    use std::thread::{self, Thread};

    const FREE: u8 = 0;
    const READY: u8 = 1;
    const RUNNING: u8 = 2;
    const PARKED: u8 = 3;
    const DONE: u8 = 4;
    const TAKEN: u8 = 5;
    const FAILED: u8 = 6;

    type Reservation<'a, I, O> = (Consumer<'a, I, O>, Lease<'a, I, O>);

    struct Slot<I, O> {
        state: AtomicU8,
        owners: AtomicU8,
        input: UnsafeCell<MaybeUninit<I>>,
        output: UnsafeCell<MaybeUninit<O>>,
        waiter: UnsafeCell<Option<Thread>>,
    }

    // SAFETY: Reservation initializes input exclusively. A READY -> RUNNING CAS awards
    // exclusive access to the input and output producer. DONE releases the output to the
    // sole consumer. A Release CAS publishes the consumer's waiter to the producer.
    // The last owner has exclusive access to all cells and releases the slot for reuse.
    unsafe impl<I: Send, O: Send> Sync for Slot<I, O> {}

    impl<I, O> Slot<I, O> {
        const fn new() -> Self {
            Self {
                state: AtomicU8::new(FREE),
                owners: AtomicU8::new(0),
                input: UnsafeCell::new(MaybeUninit::uninit()),
                output: UnsafeCell::new(MaybeUninit::uninit()),
                waiter: UnsafeCell::new(None),
            }
        }

        fn reserve(&self, input: I) -> Result<Reservation<'_, I, O>, I> {
            if self
                .owners
                .compare_exchange(0, 2, Ordering::Acquire, Ordering::Relaxed)
                .is_err()
            {
                return Err(input);
            }
            // SAFETY: The reservation acquired the release of the previous last owner.
            unsafe { (*self.input.get()).write(input) };
            self.state.store(READY, Ordering::Release);
            Ok((Consumer { lease: Lease(self) }, Lease(self)))
        }

        fn publish(&self, state: u8) {
            if self.state.swap(state, Ordering::AcqRel) == PARKED {
                // SAFETY: PARKED publishes the waiter and this lease prevents reuse.
                unsafe { (*self.waiter.get()).as_ref().unwrap().unpark() };
            }
        }
    }

    struct FinishRing<I, O, const N: usize> {
        cursor: AtomicUsize,
        slots: [Slot<I, O>; N],
    }

    impl<I, O, const N: usize> FinishRing<I, O, N> {
        const fn new() -> Self {
            Self {
                cursor: AtomicUsize::new(0),
                slots: [const { Slot::new() }; N],
            }
        }

        fn reserve(&self, mut input: I) -> Result<Reservation<'_, I, O>, I> {
            let start = self.cursor.fetch_add(1, Ordering::Relaxed);
            for offset in 0..N {
                match self.slots[start.wrapping_add(offset) % N].reserve(input) {
                    Ok(leases) => return Ok(leases),
                    Err(returned) => input = returned,
                }
            }
            Err(input)
        }
    }

    struct Lease<'a, I, O>(&'a Slot<I, O>);

    impl<I, O> Lease<'_, I, O> {
        fn run(&self, finish: impl FnOnce(I) -> O) {
            let slot = self.0;
            if slot
                .state
                .compare_exchange(READY, RUNNING, Ordering::AcqRel, Ordering::Relaxed)
                .is_err()
            {
                return;
            }
            struct UnwindGuard<'a, I, O>(&'a Slot<I, O>, bool);
            impl<I, O> Drop for UnwindGuard<'_, I, O> {
                fn drop(&mut self) {
                    if !self.1 {
                        self.0.publish(FAILED);
                    }
                }
            }
            let mut unwind = UnwindGuard(slot, false);
            // SAFETY: The READY -> RUNNING transition grants this lease exclusive
            // access to move the input and write the output.
            let input = unsafe { (*slot.input.get()).assume_init_read() };
            let output = finish(input);
            // SAFETY: Only the producer can write the output before publishing DONE.
            unsafe { (*slot.output.get()).write(output) };
            unwind.1 = true;
            slot.publish(DONE);
        }
    }

    impl<I, O> Drop for Lease<'_, I, O> {
        fn drop(&mut self) {
            let slot = self.0;
            // Keep one owner while cleaning up so no producer may reserve the slot.
            if slot
                .owners
                .compare_exchange(2, 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return;
            }
            // SAFETY: Both handles have relinquished access. READY owns an untouched
            // input and DONE owns an untaken output. Move any payload out before
            // recycling so its destructor cannot strand the slot if it panics.
            let state = slot.state.load(Ordering::Relaxed);
            let (input, output, waiter) = unsafe {
                (
                    (state == READY).then(|| (*slot.input.get()).assume_init_read()),
                    (state == DONE).then(|| (*slot.output.get()).assume_init_read()),
                    (*slot.waiter.get()).take(),
                )
            };
            slot.state.store(FREE, Ordering::Relaxed);
            slot.owners.store(0, Ordering::Release);
            drop((input, output, waiter));
        }
    }

    struct Consumer<'a, I, O> {
        lease: Lease<'a, I, O>,
    }

    impl<I, O> Consumer<'_, I, O> {
        fn try_take(&mut self) -> Option<O> {
            let slot = self.lease.0;
            if slot
                .state
                .compare_exchange(DONE, TAKEN, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
            {
                // SAFETY: This is the only consumer and DONE published the output.
                Some(unsafe { (*slot.output.get()).assume_init_read() })
            } else {
                None
            }
        }

        fn wait(mut self, finish: impl FnOnce(I) -> O) -> O {
            self.lease.run(finish);
            let slot = self.lease.0;
            loop {
                match slot.state.load(Ordering::Acquire) {
                    DONE => return self.try_take().unwrap(),
                    RUNNING => {
                        // SAFETY: The single consumer initializes the waiter once. The
                        // producer may read it only after this CAS publishes PARKED.
                        unsafe { *slot.waiter.get() = Some(thread::current()) };
                        let _ = slot.state.compare_exchange(
                            RUNNING,
                            PARKED,
                            Ordering::Release,
                            Ordering::Relaxed,
                        );
                    }
                    PARKED => thread::park(),
                    FAILED => panic!("finishing a command encoder failed on a compute thread"),
                    _ => unreachable!(),
                }
            }
        }
    }

    struct FinishJob {
        encoder: CommandEncoder,
        #[cfg(feature = "trace")]
        name: Cow<'static, str>,
    }

    impl FinishJob {
        fn finish(self) -> CommandBuffer {
            #[cfg(feature = "trace")]
            let _span = info_span!("finish_command_buffer", system = self.name.as_ref()).entered();
            self.encoder.finish()
        }
    }

    static RING: FinishRing<FinishJob, CommandBuffer, 16> = FinishRing::new();

    pub(super) struct EarlyFinish(Consumer<'static, FinishJob, CommandBuffer>);

    impl EarlyFinish {
        pub(super) fn try_take(&mut self) -> Option<CommandBuffer> {
            self.0.try_take()
        }

        pub(super) fn wait(self) -> CommandBuffer {
            self.0.wait(FinishJob::finish)
        }
    }

    /// Overflow stays in submission order and can still be finished in parallel.
    pub(super) fn start(
        encoder: CommandEncoder,
        #[cfg(feature = "trace")] name: Cow<'static, str>,
    ) -> PendingCommandBuffer {
        let job = FinishJob {
            encoder,
            #[cfg(feature = "trace")]
            name,
        };
        match RING.reserve(job) {
            Ok((consumer, worker)) => {
                ComputeTaskPool::get()
                    .spawn(async move { worker.run(FinishJob::finish) })
                    .detach();
                PendingCommandBuffer::Early(EarlyFinish(consumer))
            }
            Err(job) => PendingCommandBuffer::Encoder {
                encoder: job.encoder,
                #[cfg(feature = "trace")]
                name: job.name,
            },
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use core::sync::atomic::AtomicUsize;

        #[test]
        fn ring_reuses_slots_and_each_job_finishes_once() {
            let ring = FinishRing::<usize, usize, 4>::new();
            let finished = AtomicUsize::new(0);
            for round in 0..64 {
                let jobs: Vec<_> = (0..4)
                    .map(|i| ring.reserve(round * 4 + i).ok().unwrap())
                    .collect();
                assert!(ring.reserve(0).is_err());
                thread::scope(|scope| {
                    for (i, (mut consumer, worker)) in jobs.into_iter().enumerate() {
                        let finish = |value| {
                            finished.fetch_add(1, Ordering::Relaxed);
                            value + 1
                        };
                        scope.spawn(move || worker.run(finish));
                        let result = consumer.try_take().unwrap_or_else(|| consumer.wait(finish));
                        assert_eq!(result, round * 4 + i + 1);
                    }
                });
            }
            assert_eq!(finished.load(Ordering::Relaxed), 256);
        }

        #[test]
        fn waiting_consumer_observes_success_and_worker_panic() {
            let ring = FinishRing::<(), (), 1>::new();
            for fail in [false, true] {
                let (consumer, worker) = ring.reserve(()).ok().unwrap();
                let slot = worker.0;
                let (worker_failed, consumer_failed) = thread::scope(|scope| {
                    let work = scope.spawn(move || {
                        worker.run(|()| {
                            while slot.state.load(Ordering::Acquire) != PARKED {
                                thread::yield_now();
                            }
                            assert!(!fail, "worker test failure");
                        })
                    });
                    while slot.state.load(Ordering::Acquire) != RUNNING {
                        thread::yield_now();
                    }
                    let wait = scope.spawn(move || consumer.wait(|()| unreachable!()));
                    (work.join().is_err(), wait.join().is_err())
                });
                assert_eq!((worker_failed, consumer_failed), (fail, fail));
            }
        }

        #[test]
        fn abandoned_ring_token_drops_the_payload_once() {
            let ring = FinishRing::<_, (), 1>::new();
            let count = AtomicUsize::new(0);
            struct CountDrop<'a>(&'a AtomicUsize);
            impl Drop for CountDrop<'_> {
                fn drop(&mut self) {
                    self.0.fetch_add(1, Ordering::Relaxed);
                }
            }
            let (consumer, worker) = ring.reserve(CountDrop(&count)).ok().unwrap();
            drop(consumer);
            assert_eq!(count.load(Ordering::Relaxed), 0);
            drop(worker);
            assert_eq!(count.load(Ordering::Relaxed), 1);
            assert!(ring.reserve(CountDrop(&count)).is_ok());
            assert_eq!(count.load(Ordering::Relaxed), 2);
        }
    }
}

wgpu_wrapper!(struct WgpuPendingCommandBuffersInner(std::sync::Mutex<PendingCommandBuffersInner>));

/// A resource that holds command buffers and encoders that are pending submission to the render queue.
#[derive(Resource)]
pub struct PendingCommandBuffers(WgpuPendingCommandBuffersInner);

impl Default for PendingCommandBuffers {
    fn default() -> Self {
        Self(WgpuPendingCommandBuffersInner::new(std::sync::Mutex::new(
            PendingCommandBuffersInner::default(),
        )))
    }
}

impl PendingCommandBuffers {
    fn lock_inner(&self) -> std::sync::MutexGuard<'_, PendingCommandBuffersInner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn push(&mut self, buffers: impl IntoIterator<Item = CommandBuffer>) {
        let mut inner = self.lock_inner();
        inner.flush_active_wave();
        inner
            .commands
            .extend(buffers.into_iter().map(PendingCommandBuffer::Buffer));
    }

    pub fn push_encoder(&mut self, encoder: CommandEncoder, name: impl Into<Cow<'static, str>>) {
        #[cfg(not(feature = "trace"))]
        let _ = name;

        let mut inner = self.lock_inner();
        inner.flush_active_wave();
        inner.commands.push(PendingCommandBuffer::Encoder {
            encoder,
            #[cfg(feature = "trace")]
            name: name.into(),
        });
    }

    pub fn finish(&mut self) -> impl Iterator<Item = CommandBuffer> {
        #[cfg(feature = "trace")]
        let _finish_command_buffers_span = info_span!("finish_command_buffers").entered();

        let commands = {
            let mut inner = self.lock_inner();
            inner.flush_active_wave();
            core::mem::take(&mut inner.commands)
        };
        let commands = commands.into_iter();

        #[cfg(target_arch = "wasm32")]
        {
            finish_sequential(commands)
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            finish_parallel(commands)
        }
    }

    pub fn is_empty(&self) -> bool {
        let inner = self.lock_inner();
        inner.commands.is_empty() && inner.active_wave.is_none()
    }

    pub fn len(&self) -> usize {
        let inner = self.lock_inner();
        inner.commands.len() + usize::from(inner.active_wave.is_some())
    }
}

/// Finishes pending command buffers sequentially, preserving their order.
///
/// Used on wasm, where wgpu command encoders and buffers are `!Send` and so
/// cannot be finished across task pool threads.
#[cfg(target_arch = "wasm32")]
fn finish_sequential(
    commands: impl Iterator<Item = PendingCommandBuffer>,
) -> impl Iterator<Item = CommandBuffer> {
    commands.into_iter().map(|command| match command {
        PendingCommandBuffer::Buffer(command_buffer) => command_buffer,
        PendingCommandBuffer::Encoder { encoder, .. } => encoder.finish(),
    })
}

/// Finishes pending command encoders in parallel on the [`ComputeTaskPool`],
/// then reassembles the command buffers in their original order.
#[cfg(not(target_arch = "wasm32"))]
fn finish_parallel(
    commands: impl Iterator<Item = PendingCommandBuffer>,
) -> impl Iterator<Item = CommandBuffer> {
    let mut command_buffers = Vec::with_capacity(commands.size_hint().0);
    let mut deferred = Vec::new();
    for (index, command) in commands.into_iter().enumerate() {
        match command {
            PendingCommandBuffer::Buffer(command_buffer) => {
                command_buffers.push((index, command_buffer));
            }
            // NVForever early finish (#1427): harvest already-completed slots without
            // entering `ComputeTaskPool::scope` when nothing still needs waiting [design: finish scheduling].
            PendingCommandBuffer::Early(mut slot) => match slot.try_take() {
                Some(command_buffer) => command_buffers.push((index, command_buffer)),
                None => deferred.push((index, PendingCommandBuffer::Early(slot))),
            },
            other => deferred.push((index, other)),
        }
    }
    if deferred.len() == 1 {
        let (index, command) = deferred.pop().unwrap();
        let command_buffer = match command {
            PendingCommandBuffer::Early(slot) => slot.wait(),
            PendingCommandBuffer::Encoder {
                encoder,
                #[cfg(feature = "trace")]
                name,
            } => {
                #[cfg(feature = "trace")]
                let _span = info_span!("finish_command_buffer", system = name.as_ref()).entered();
                encoder.finish()
            }
            PendingCommandBuffer::Buffer(buf) => buf,
        };
        command_buffers.push((index, command_buffer));
    } else if !deferred.is_empty() {
        let mut finished_encoders = ComputeTaskPool::get().scope(|scope| {
            for (index, command) in deferred {
                match command {
                    PendingCommandBuffer::Early(slot) => {
                        scope.spawn(async move { (index, slot.wait()) });
                    }
                    PendingCommandBuffer::Encoder {
                        encoder,
                        #[cfg(feature = "trace")]
                        name,
                    } => {
                        scope.spawn(async move {
                            #[cfg(feature = "trace")]
                            let _span =
                                info_span!("finish_command_buffer", system = name.as_ref())
                                    .entered();
                            (index, encoder.finish())
                        });
                    }
                    PendingCommandBuffer::Buffer(buf) => {
                        command_buffers.push((index, buf));
                    }
                }
            }
        });
        command_buffers.append(&mut finished_encoders);
    }
    submission_order(command_buffers)
}

#[cfg(not(target_arch = "wasm32"))]
fn submission_order<T>(mut recorded: Vec<(usize, T)>) -> impl Iterator<Item = T> {
    recorded.sort_unstable_by_key(|(index, _)| *index);
    recorded.into_iter().map(|(_, command)| command)
}

#[derive(Default)]
struct RenderContextStateInner {
    command_encoder: Option<CommandEncoder>,
    // The system owns its diagnostic span ID even when it leases a shared wave encoder.
    encoder_span_id: Option<u64>,
    // Active wave metadata when `command_encoder` was leased from `PendingCommandBuffers`
    // for coarse wave coalescing [design: ordered render waves].
    wave_meta: Option<(WaveKey, u32, bool)>,
    split_isolated: bool,
    commands: Vec<PendingCommandBuffer>,
    finish_inline: bool,
    render_device: Option<RenderDevice>,
}

impl RenderContextStateInner {
    fn flush_encoder(&mut self) {
        if let Some(encoder) = self.command_encoder.take() {
            self.commands.push(PendingCommandBuffer::Encoder {
                encoder,
                #[cfg(feature = "trace")]
                name: "RenderContextState::flush_encoder".into(),
            });
        }
    }
}

wgpu_wrapper!(struct WgpuRenderContextStateInner(RenderContextStateInner));

/// A resource that holds the current render context state, including command encoder and command buffers.
/// This is used internally by the [`RenderContext`] system parameter. Implements [`SystemBuffer`] to
/// append command buffers and unfinished encoders in topological system order. Pending encoders are
/// finished in parallel immediately before submission.
pub struct RenderContextState(WgpuRenderContextStateInner);

impl Default for RenderContextState {
    fn default() -> Self {
        Self(WgpuRenderContextStateInner::new(
            RenderContextStateInner::default(),
        ))
    }
}

impl RenderContextState {
    fn flush_encoder(&mut self) {
        self.0.flush_encoder();
    }

    fn command_encoder(&mut self, label: &str) -> &mut CommandEncoder {
        let render_device = self
            .0
            .render_device
            .clone()
            .expect("RenderDevice must be set before accessing command_encoder");

        self.0.command_encoder.get_or_insert_with(|| {
            render_device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(label) })
        })
    }
}

impl SystemBuffer for RenderContextState {
    fn queue(&mut self, _system_meta: &SystemMeta, world: DeferredWorld) {
        #[cfg(feature = "trace")]
        let _span =
            info_span!("RenderContextState::apply", system = %_system_meta.name()).entered();

        let inner = &mut *self.0;

        inner.flush_encoder();

        #[cfg(feature = "trace")]
        for command in &mut inner.commands {
            if let PendingCommandBuffer::Encoder { name, .. } = command {
                *name = _system_meta.name().clone().into();
            }
        }

        let finish_inline = core::mem::take(&mut inner.finish_inline);
        inner.wave_meta = None;
        inner.split_isolated = false;
        if !inner.commands.is_empty() {
            let pending = world.resource::<PendingCommandBuffers>();
            pending.lock_inner().append_isolated(&mut inner.commands, finish_inline);
        }

        inner.render_device = None;
        inner.encoder_span_id = None;
    }
}

#[cfg(test)]
std::thread_local! {
    static TEST_ENCODER_SPANS: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// NVForever encoder spans (measurement aid, `NVF_PLAY_TEST_PROFILE_ENCODERS=1`): a GPU
/// time span around everything each render system records, named `enc:<system>`, so the
/// work between and after the passes' own spans (copies, resolves, passes without a
/// span) is timed too. Encoder spans stay top-level and the pass hierarchy is separate.
fn encoder_spans_on() -> bool {
    #[cfg(test)]
    if TEST_ENCODER_SPANS.get() {
        return true;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("NVF_PLAY_TEST_PROFILE_ENCODERS").is_ok_and(|v| v == "1"))
}

impl Drop for RenderContext<'_, '_> {
    fn drop(&mut self) {
        self.end_encoder_span();
        if wave_view(wave_coalescing_enabled(), self.current_view.as_deref().map(|v| v.0)).is_none() {
            return;
        }
        let Some(pending) = self.pending.as_deref() else { return };

        let inner = &mut *self.state.0;
        if let Some((key, systems, was_inline)) = inner.wave_meta.take()
            && let Some(encoder) = inner.command_encoder.take()
        {
            let mut pending = pending.lock_inner();
            pending.flush_active_wave();
            let inline = core::mem::take(&mut inner.finish_inline);
            pending.active_wave = Some(ActiveWaveEncoder {
                key,
                encoder,
                systems,
                finish_inline: was_inline && inline,
                #[cfg(feature = "trace")]
                name: key.wave.label().into(),
            });
        } else {
            // A split or externally supplied buffer is a boundary in recording order.
            inner.flush_encoder();
            if !inner.commands.is_empty() {
                pending.lock_inner().append_isolated(
                    &mut inner.commands,
                    core::mem::take(&mut inner.finish_inline),
                );
            }
        }
    }
}

/// With waves enabled, every RenderContext in a view records on the same thread.
/// This rules out a deferred worker encoder between systems sharing one encoder,
/// which could not be inserted into that encoder after the fact.
struct WaveRecording;

// SAFETY: This parameter does not access world data.
unsafe impl SystemParam for WaveRecording {
    type State = ();
    type Item<'w, 's> = Self;

    fn init_state(_world: &mut World) {}

    fn init_access(
        _state: &Self::State,
        meta: &mut SystemMeta,
        _access: &mut SystemAccess,
        _world: &mut World,
    ) {
        if wave_coalescing_enabled() {
            meta.set_non_send();
        }
    }

    unsafe fn get_param<'w, 's>(
        _state: &'s mut Self::State,
        _meta: &SystemMeta,
        _world: UnsafeWorldCell<'w>,
        _tick: Tick,
    ) -> Result<Self::Item<'w, 's>, SystemParamValidationError> {
        Ok(Self)
    }
}

// SAFETY: WaveRecording only configures where the containing system may run.
unsafe impl bevy_ecs::system::ReadOnlySystemParam for WaveRecording {}

/// A system parameter that provides access to a command encoder and render device for issuing
/// rendering commands inside any system running beneath the root [`super::RenderGraph`] schedule in the
/// [`super::render_system`] system.
#[derive(SystemParam)]
pub struct RenderContext<'w, 's> {
    state: Deferred<'s, RenderContextState>,
    system_name: SystemName,
    render_device: Res<'w, RenderDevice>,
    diagnostics_recorder: Option<Res<'w, DiagnosticsRecorder>>,
    pending: Option<Res<'w, PendingCommandBuffers>>,
    current_view: Option<Res<'w, CurrentView>>,
    _wave_recording: WaveRecording,
}

impl<'w, 's> RenderContext<'w, 's> {
    fn ensure_device(&mut self) {
        if self.state.0.render_device.is_none() {
            self.state.0.render_device = Some(self.render_device.clone());
        }
    }

    /// Acquires or creates the active command encoder, coalescing consecutive same-view
    /// systems in the same coarse [`WaveSegment`] into one shared encoder [design: ordered render waves].
    fn ensure_encoder(&mut self) -> &mut CommandEncoder {
        self.ensure_device();
        if self.state.0.command_encoder.is_none()
            && let Some(view) = wave_view(wave_coalescing_enabled(), self.current_view.as_deref().map(|v| v.0))
            && !self.state.0.split_isolated
            && let Some(pending) = self.pending.as_deref()
        {
            let wave = WaveSegment::for_system(self.system_name.as_str());
            let key = WaveKey { owner: std::thread::current().id(), wave, view };
            let mut pending_inner = pending.lock_inner();
            let can_reuse = pending_inner.active_wave.as_ref()
                .is_some_and(|active| active.key.matches(key, active.systems));
            if can_reuse {
                let active = pending_inner.active_wave.take().unwrap();
                self.state.0.command_encoder = Some(active.encoder);
                self.state.0.wave_meta = Some((
                    active.key,
                    active.systems + 1,
                    active.finish_inline,
                ));
            } else {
                pending_inner.flush_active_wave();
                drop(pending_inner);
                let encoder =
                    self.render_device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some(wave.label()),
                        });
                self.state.0.command_encoder = Some(encoder);
                self.state.0.wave_meta = Some((key, 1, true));
            }
        }
        self.begin_encoder_span();
        self.state.command_encoder(self.system_name.as_str())
    }

    /// Returns the render device associated with this render context.
    pub fn render_device(&self) -> &RenderDevice {
        &self.render_device
    }

    /// Returns the diagnostics recorder, if available.
    pub fn diagnostic_recorder(&self) -> Option<Res<'w, DiagnosticsRecorder>> {
        self.diagnostics_recorder.as_ref().map(Res::clone)
    }

    /// Returns the current command encoder, creating one if it does not already exist.
    pub fn command_encoder(&mut self) -> &mut CommandEncoder {
        self.ensure_encoder()
    }

    // NVForever encoder spans: see `encoder_spans_on`.
    fn begin_encoder_span(&mut self) {
        if self.state.0.encoder_span_id.is_some() || !encoder_spans_on() {
            return;
        }
        let Some(recorder) = self.diagnostics_recorder.as_deref() else {
            return;
        };
        let name = self.system_name.as_str();
        let short = name.split('<').next().unwrap_or(name);
        let short = short.rsplit("::").next().unwrap_or(short);
        let span_name = alloc::format!("enc:{short}");
        let encoder = self.state.command_encoder(name);
        let id = crate::diagnostic::RecordDiagnostics::begin_time_span_id(
            recorder,
            encoder,
            span_name.into(),
        );
        self.state.0.encoder_span_id = Some(id);
    }

    fn end_encoder_span(&mut self) {
        let Some(span_id) = self.state.0.encoder_span_id.take() else {
            return;
        };
        if let (Some(recorder), Some(encoder)) = (
            self.diagnostics_recorder.as_deref(),
            self.state.0.command_encoder.as_mut(),
        ) {
            crate::diagnostic::RecordDiagnostics::end_time_span_id(recorder, encoder, span_id);
        }
    }

    /// Begins a tracked render pass with the given descriptor.
    pub fn begin_tracked_render_pass<'a>(
        &'a mut self,
        descriptor: RenderPassDescriptor<'_>,
    ) -> TrackedRenderPass<'a> {
        let _ = self.ensure_encoder();
        let command_encoder = self
            .state
            .0
            .command_encoder
            .as_mut()
            .expect("ensure_encoder initializes command_encoder");

        let render_pass = command_encoder.begin_render_pass(&descriptor);
        TrackedRenderPass::new(&self.render_device, render_pass)
    }

    /// NVForever split encoders (2026-11-25, engine/vendor/README.md "hosted shadow views"):
    /// what the system records from here goes into a new command encoder, submitted after
    /// the one so far. A system's encoders are finished side by side on the compute threads
    /// (early finish, above), so a system that records much can split what it records and
    /// not have the submission wait for one long encoder.
    pub fn nvf_split_encoder(&mut self) {
        self.end_encoder_span();
        self.state.0.wave_meta = None;
        self.state.0.split_isolated = true;
        self.state.flush_encoder();
    }

    /// Finish this system's short encoder on the render thread. Submission order
    /// and encoder-local diagnostic spans are preserved.
    pub fn nvf_finish_inline(&mut self) {
        self.state.0.finish_inline = true;
    }

    /// Adds a finished command buffer to be submitted later.
    pub fn add_command_buffer(&mut self, command_buffer: CommandBuffer) {
        self.end_encoder_span();
        self.state.0.wave_meta = None;
        self.state.0.split_isolated = true;
        self.state.flush_encoder();
        self.state
            .0
            .commands
            .push(PendingCommandBuffer::Buffer(command_buffer));
    }
}

/// A system parameter that can be used to explicitly flush pending command buffers to the render queue.
/// This is typically not necessary, as command buffers are automatically flushed at the end of each
/// render system. However, in some cases it may be useful to flush command buffers earlier.
#[derive(SystemParam)]
pub struct FlushCommands<'w> {
    pending: ResMut<'w, PendingCommandBuffers>,
    queue: Res<'w, super::RenderQueue>,
}

impl<'w> FlushCommands<'w> {
    /// Flushes all pending command buffers to the render queue.
    pub fn flush(&mut self) {
        let mut buffers = self.pending.finish().peekable();
        if buffers.peek().is_some() {
            self.queue.submit(buffers);
        }
    }
}

/// The entity corresponding to the current view being rendered.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Deref, DerefMut)]
pub struct CurrentView(pub Entity);

/// A query that fetches components for the entity corresponding to the current view being rendered,
/// as defined by the [`CurrentView`] resource, equivalent to `query.get(current_view.entity())`.
pub struct ViewQuery<'w, 's, D: QueryData, F: QueryFilter = ()> {
    entity: Entity,
    item: D::Item<'w, 's>,
    _filter: PhantomData<F>,
}

impl<'w, 's, D: QueryData, F: QueryFilter> ViewQuery<'w, 's, D, F> {
    #[inline]
    pub fn entity(&self) -> Entity {
        self.entity
    }

    #[inline]
    pub fn into_inner(self) -> D::Item<'w, 's> {
        self.item
    }
}

pub struct ViewQueryState<D: QueryData, F: QueryFilter> {
    resource_id: ComponentId,
    query_state: QueryState<D, F>,
}

// SAFETY: ViewQuery accesses the CurrentView resource (read) and query components.
// Access is properly registered in init_access.
unsafe impl<'a, D: QueryData + 'static, F: QueryFilter + 'static> SystemParam
    for ViewQuery<'a, '_, D, F>
{
    type State = ViewQueryState<D, F>;
    type Item<'w, 's> = ViewQuery<'w, 's, D, F>;

    fn init_state(world: &mut World) -> Self::State {
        ViewQueryState {
            resource_id: world
                .components_registrator()
                .register_component::<CurrentView>(),
            query_state: QueryState::new(world),
        }
    }

    fn init_access(
        state: &Self::State,
        system_meta: &mut SystemMeta,
        system_access: &mut SystemAccess,
        world: &mut World,
    ) {
        let component_access_set = system_access.require_shared_access::<Self>(system_meta);
        component_access_set.add_resource_read(state.resource_id);

        <Query<'_, '_, D, F> as SystemParam>::init_access(
            &state.query_state,
            system_meta,
            system_access,
            world,
        );
    }

    #[inline]
    unsafe fn get_param<'w, 's>(
        state: &'s mut Self::State,
        _system_meta: &SystemMeta,
        world: UnsafeWorldCell<'w>,
        _change_tick: Tick,
    ) -> Result<Self::Item<'w, 's>, SystemParamValidationError> {
        // SAFETY: We have registered resource read access in init_access
        let current_view = unsafe { world.get_resource::<CurrentView>() };

        let Some(current_view) = current_view else {
            return Err(SystemParamValidationError::skipped::<Self>(
                "CurrentView resource not present",
            ));
        };

        let entity = current_view.entity();

        // SAFETY: Query state access is properly registered in init_access.
        // The caller ensures the world matches the one used in init_state.
        let item = unsafe { state.query_state.get_unchecked(world, entity) }.map_err(|_| {
            SystemParamValidationError::skipped::<Self>("Current view entity does not match query")
        })?;

        Ok(ViewQuery {
            entity,
            item,
            _filter: PhantomData,
        })
    }
}

// SAFETY: ViewQuery with ReadOnlyQueryData only reads from the world.
unsafe impl<'w, 's, D: bevy_ecs::query::ReadOnlyQueryData + 'static, F: QueryFilter + 'static>
    bevy_ecs::system::ReadOnlySystemParam for ViewQuery<'w, 's, D, F>
{
}

#[cfg(test)]
mod tests {
    #[test]
    fn submitted_commands_and_profiler_spans_survive_wave_boundaries() {
        use super::{PendingCommandBuffers, RenderContext, TEST_ENCODER_SPANS};
        use crate::diagnostic::{begin_diagnostics_frame, RecordDiagnostics, RenderDiagnosticsPlugin};
        use crate::render_resource::Buffer;
        use crate::renderer::{RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue};
        use crate::{RenderApp, RenderStartup};
        use bevy_app::{App, SubApp};
        use bevy_diagnostic::{DiagnosticPath, DiagnosticsStore};
        use bevy_ecs::prelude::*;
        use bevy_tasks::{ComputeTaskPool, TaskPool};
        use wgpu::{
            util::BufferInitDescriptor, BufferDescriptor, BufferUsages, CommandEncoderDescriptor,
            ComputePassDescriptor,
        };

        #[derive(Resource)]
        struct Copies {
            source: Buffer,
            scratch: Buffer,
            output: Buffer,
        }

        fn write_for_reuse(mut ctx: RenderContext, copies: Res<Copies>) {
            ctx.command_encoder()
                .copy_buffer_to_buffer(&copies.source, 0, &copies.scratch, 0, 4);
        }

        fn read_reused_wave(mut ctx: RenderContext, copies: Res<Copies>) {
            ctx.command_encoder()
                .copy_buffer_to_buffer(&copies.scratch, 0, &copies.output, 0, 4);
        }

        fn record_split_and_insert(mut ctx: RenderContext, copies: Res<Copies>, device: Res<RenderDevice>) {
            let recorder = ctx.diagnostic_recorder().expect("render diagnostics are active");
            let encoder = ctx.command_encoder();
            // This caller-owned span overlaps the encoder span at both boundaries.
            // An imprecise encoder close would pop it and lose the compute span's parent.
            let parent = recorder.time_span(encoder, "caller");
            encoder.copy_buffer_to_buffer(&copies.source, 4, &copies.scratch, 0, 4);
            ctx.nvf_split_encoder();
            ctx.command_encoder()
                .copy_buffer_to_buffer(&copies.scratch, 0, &copies.output, 4, 4);

            let mut inserted = device.create_command_encoder(&CommandEncoderDescriptor::default());
            inserted.copy_buffer_to_buffer(&copies.source, 8, &copies.scratch, 0, 4);
            ctx.add_command_buffer(inserted.finish());
            let encoder = ctx.command_encoder();
            {
                let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor::default());
                recorder.pass_span(&mut pass, "compute").end(&mut pass);
            }
            encoder.copy_buffer_to_buffer(&copies.scratch, 0, &copies.output, 8, 4);
            parent.end(encoder);
        }

        let (device, queue, adapter_info) = crate::test_utils::create_dummy_device_with_adapter_info();
        ComputeTaskPool::get_or_init(TaskPool::new);
        let copies = Copies {
            source: device.create_buffer_with_data(&BufferInitDescriptor {
                label: None, contents: &[11, 0, 0, 0, 22, 0, 0, 0, 33, 0, 0, 0],
                usage: BufferUsages::COPY_SRC,
            }),
            scratch: device.create_buffer(&BufferDescriptor {
                label: None, size: 4, usage: BufferUsages::COPY_SRC | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            output: device.create_buffer(&BufferDescriptor {
                label: None, size: 12, usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
        };
        let output = copies.output.clone();
        let mut app = App::new();
        app.init_resource::<DiagnosticsStore>();
        let mut render = SubApp::new();
        render
            .insert_resource(device.clone())
            .insert_resource(queue)
            .insert_resource(adapter_info)
            .insert_resource(copies)
            .init_resource::<PendingCommandBuffers>()
            .add_schedule(RenderGraph::base_schedule())
            .add_systems(RenderGraph, begin_diagnostics_frame.in_set(RenderGraphSystems::Begin))
            .add_systems(RenderGraph, (
                write_for_reuse,
                read_reused_wave,
                |pending: Res<PendingCommandBuffers>| {
                    assert_eq!(pending.lock_inner().active_wave.as_ref().map(|wave| wave.systems), Some(2));
                },
                record_split_and_insert,
            ).chain().in_set(RenderGraphSystems::Render))
            .add_systems(RenderGraph,
                (|queue: Res<RenderQueue>, mut pending: ResMut<PendingCommandBuffers>| {
                    queue.submit(pending.finish());
                }).in_set(RenderGraphSystems::Submit));
        app.insert_sub_app(RenderApp, render);
        app.add_plugins(RenderDiagnosticsPlugin);
        app.finish();
        app.cleanup();
        let world = app.sub_app_mut(RenderApp).world_mut();
        world.run_schedule(RenderStartup);
        TEST_ENCODER_SPANS.with(|enabled| {
            enabled.set(true);
            world.run_schedule(RenderGraph);
            enabled.set(false);
        });

        let slice = output.slice(..);
        slice.map_async(wgpu::MapMode::Read, |result| result.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_eq!(&*slice.get_mapped_range().unwrap(), &[11, 0, 0, 0, 22, 0, 0, 0, 33, 0, 0, 0]);

        app.update();
        let diagnostics = app.world().resource::<DiagnosticsStore>();
        let encoder_spans: usize = diagnostics.iter()
            .filter(|diagnostic| diagnostic.path().as_str().starts_with("render/enc:"))
            .map(|diagnostic| diagnostic.history_len())
            .sum();
        assert_eq!(encoder_spans, 5);
        #[cfg(feature = "debug")]
        for (path, count) in [
            ("render/enc:write_for_reuse/elapsed_cpu", 1),
            ("render/enc:read_reused_wave/elapsed_cpu", 1),
            ("render/enc:record_split_and_insert/elapsed_cpu", 3),
        ] {
            let diagnostic = diagnostics.get(&DiagnosticPath::new(path)).unwrap_or_else(|| panic!("missing diagnostic {path}"));
            assert_eq!(diagnostic.history_len(), count, "{path}");
        }
        for path in ["render/caller/elapsed_cpu", "render/caller/compute/elapsed_cpu"] {
            assert_eq!(diagnostics.get(&DiagnosticPath::new(path)).unwrap_or_else(|| panic!("missing diagnostic {path}")).history_len(), 1);
        }
    }

    use super::{wave_view, WaveKey, WaveSegment, GLOBAL_WAVE_VIEW, MAX_SYSTEMS_PER_WAVE};
    use bevy_ecs::entity::Entity;

    #[test]
    fn recording_waves_coalesce_both_views_and_global_prep_systems() {
        let mut views = bevy_ecs::world::World::new();
        let view = views.spawn_empty().id();
        assert_eq!(wave_view(false, Some(view)), None);
        assert_eq!(wave_view(false, None), None);
        assert_eq!(wave_view(true, None), Some(GLOBAL_WAVE_VIEW));
        assert_eq!(wave_view(true, Some(view)), Some(view));

        let global_a = WaveKey {
            owner: std::thread::current().id(),
            wave: WaveSegment::for_system("bevy_pbr::render::gpu_preprocess::early_gpu_preprocess"),
            view: wave_view(true, None).unwrap(),
        };
        let global_b = WaveKey {
            owner: std::thread::current().id(),
            wave: WaveSegment::for_system("bevy_pbr::cluster::cluster_on_gpu"),
            view: wave_view(true, None).unwrap(),
        };
        let view_key = WaveKey {
            owner: std::thread::current().id(),
            wave: WaveSegment::ReflectionPrepass,
            view: wave_view(true, Some(view)).unwrap(),
        };
        assert!(global_a.matches(global_b, 1), "consecutive global compute prep systems share one wave encoder");
        assert!(!global_a.matches(view_key, 1), "global wave flushes before entering a view wave");
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn worker_completion_order_does_not_affect_submission_order() {
        let worker = std::thread::spawn(|| std::thread::current().id()).join().unwrap();
        let key = WaveKey { owner: std::thread::current().id(), wave: WaveSegment::Main3d, view: Entity::PLACEHOLDER };
        assert!(key.matches(key, 1));
        assert!(!key.matches(WaveKey { owner: worker, ..key }, 1));
        assert!(!key.matches(WaveKey { wave: WaveSegment::PostUi, ..key }, 1));
        let mut views = bevy_ecs::world::World::new();
        let other_view = views.spawn_empty().id();
        assert!(!key.matches(WaveKey { view: other_view, ..key }, 1));
        assert!(!key.matches(key, MAX_SYSTEMS_PER_WAVE));

        let ordered: Vec<_> = super::submission_order(vec![(3, "post"), (0, "shadow"), (2, "main"), (1, "prepass")]).collect();
        assert_eq!(ordered, ["shadow", "prepass", "main", "post"]);
    }

    #[test]
    fn wave_coalescing_defaults_on_and_retains_opt_out() {
        assert!(super::wave_coalescing_for(None));
        assert!(super::wave_coalescing_for(Some("1")));
        assert!(!super::wave_coalescing_for(Some(" 0 ")));
        assert!(!super::wave_coalescing_for(Some(" false ")));
    }

    #[test]
    fn wave_compute_producers_keep_their_render_bucket() {
        for name in [
            "nvforever::cloud_shadows::cloud_shadow_pass",
            "nvforever::terrain_shadows::terrain_shadow_pass",
            "nvforever::sun_heightfield::update",
            "nvforever::volumetric_clouds_lightvol::encode",
        ] {
            assert_eq!(WaveSegment::for_system(name), WaveSegment::Shadow, "{name}");
        }
        for name in [
            "nvforever::medium::medium_trace_pass",
            "nvforever::rtgi_volume::dispatch",
            "bevy_pbr::clustered::dispatch",
            "bevy_pbr::render::gpu_preprocess::preprocess",
        ] {
            assert_eq!(
                WaveSegment::for_system(name),
                WaveSegment::ReflectionPrepass,
                "{name}"
            );
        }
        // The air grid, filter and composite are explicitly scheduled after MainPass.
        assert_eq!(
            WaveSegment::for_system("nvforever::medium_air_grid::air_grid_pass"),
            WaveSegment::PostUi
        );
    }

    #[test]
    fn wave_segments_group_render_systems_into_four_coarse_waves() {
        assert_eq!(
            WaveSegment::for_system("bevy_pbr::render::light::shadow_pass"),
            WaveSegment::Shadow
        );
        assert_eq!(
            WaveSegment::for_system("bevy_core_pipeline::prepass::node::early_prepass"),
            WaveSegment::ReflectionPrepass
        );
        assert_eq!(
            WaveSegment::for_system("bevy_core_pipeline::mip_generation::experimental::depth::early_downsample_depth"),
            WaveSegment::ReflectionPrepass
        );
        assert_eq!(
            WaveSegment::for_system("nvforever::ssao::ao_lighting_pass"),
            WaveSegment::ReflectionPrepass
        );
        assert_eq!(
            WaveSegment::for_system("bevy_core_pipeline::core_3d::main_opaque_pass_3d_node::main_opaque_pass_3d"),
            WaveSegment::Main3d
        );
        assert_eq!(
            WaveSegment::for_system("nvforever::medium::medium_pass"),
            WaveSegment::Main3d
        );
        assert_eq!(
            WaveSegment::for_system("bevy_core_pipeline::tonemapping::tonemapping"),
            WaveSegment::PostUi
        );
        assert_eq!(
            WaveSegment::for_system("nvforever::post::post_pass"),
            WaveSegment::PostUi
        );
        assert_eq!(
            WaveSegment::for_system("bevy_core_pipeline::fullscreen_material::fullscreen_material_system<nvforever::imagespace::ImageSpaceGrade>"),
            WaveSegment::PostUi
        );
    }
}
