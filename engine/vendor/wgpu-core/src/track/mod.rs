/*! Resource State and Lifetime Trackers

These structures are responsible for keeping track of resource state,
generating barriers where needednd making sure resources are kept
alive until the trackers die.

## General Architecture

Tracking is some of the hottest code in the entire codebase, so the trackers
are designed to be as cache efficient as possible. They store resource state
in flat vectors, storing metadata SOA style, one vector per type of metadata.

A lot of the tracker code is deeply unsafe, using unchecked accesses all over
to make performance as good as possible. However, for all unsafe accesses, there
is a corresponding debug assert the checks if that access is valid. This helps
get bugs caught fast, while still letting users not need to pay for the bounds
checks.

In wgpu, each resource ID includes a bitfield holding an index.
Indices are allocated and re-used, so they will always be as low as
reasonably possible. This allows us to use IDs to index into an array
of tracking information.

## Statefulness

There are two main types of trackers, stateful and stateless.

Stateful trackers are for buffers and textures. They both have
resource state attached to them which needs to be used to generate
automatic synchronization. Because of the different requirements of
buffers and textures, they have two separate tracking structures.

Stateless trackers only store metadata and own the given resource.

## Use Case

Within each type of tracker, the trackers are further split into 3 different
use cases, Bind Group, Usage Scopend a full Tracker.

Bind Group trackers are just a list of different resources, their refcount,
and how they are used. Textures are used via a selector and a usage type.
Buffers by just a usage type. Stateless resources don't have a usage type.

Usage Scope trackers are only for stateful resources. These trackers represent
a single [`UsageScope`] in the spec. When a use is added to a usage scope,
it is merged with all other uses of that resource in that scope. If there
is a usage conflict, merging will fail and an error will be reported.

Full trackers represent a before and after state of a resource. These
are used for tracking on the device and on command buffers. The before
state represents the state the resource is first used as in the command buffer,
the after state is the state the command buffer leaves the resource in.
These double ended buffers can then be used to generate the needed transitions
between command buffers.

## Dense Datastructure with Sparse Data

This tracking system is based on having completely dense data, but trackers do
not always contain every resource. Some resources (or even most resources) go
unused in any given command buffer. So to help speed up the process of iterating
through possibly thousands of resources, we use a bit vector to represent if
a resource is in the buffer or not. This allows us extremely efficient memory
utilizations well as being able to bail out of whole blocks of 32-64 resources
with a single usize comparison with zero. In practice this means that merging
partially resident buffers is extremely quick.

The main advantage of this dense datastructure is that we can do merging
of trackers in an extremely efficient fashion that results in us doing linear
scans down a couple of buffers. CPUs and their caches absolutely eat this up.

## Stateful Resource Operations

All operations on stateful trackers boil down to one of four operations:
- `insert(tracker, new_state)` adds a resource with a given state to the tracker
  for the first time.
- `merge(tracker, new_state)` merges this new state with the previous state, checking
  for usage conflicts.
- `barrier(tracker, new_state)` compares the given state to the existing state and
  generates the needed barriers.
- `update(tracker, new_state)` takes the given new state and overrides the old state.

This allows us to compose the operations to form the various kinds of tracker merges
that need to happen in the codebase. For each resource in the given merger, the following
operation applies:

```text
UsageScope <- Resource = insert(scope, usage) OR merge(scope, usage)
UsageScope <- UsageScope = insert(scope, scope) OR merge(scope, scope)
CommandBuffer <- UsageScope = insert(buffer.start, buffer.end, scope)
                              OR barrier(buffer.end, scope) + update(buffer.end, scope)
Device <- CommandBuffer = insert(device.start, device.end, buffer.start, buffer.end)
                          OR barrier(device.end, buffer.start) + update(device.end, buffer.end)
```

[`UsageScope`]: https://gpuweb.github.io/gpuweb/#programming-model-synchronization
*/

mod blas;
mod buffer;
mod metadata;
mod query_set;
mod range;
mod stateless;
mod texture;

use crate::{
    binding_model, command,
    lock::{rank, Mutex},
    pipeline,
    resource::{self, Labeled, RawResourceAccess, ResourceErrorIdent},
    snatch::SnatchGuard,
    track::blas::BlasTracker,
};

use alloc::{sync::Arc, vec::Vec};
use bitflags::Flags;
use core::{fmt, mem, ops};

use thiserror::Error;

pub(crate) use crate::track::query_set::QuerySetTracker;
pub(crate) use buffer::{
    BufferBindGroupState, BufferTracker, BufferUsageScope, DeviceBufferTracker,
};
pub(crate) use metadata::CompactPtrSet;
use metadata::{ResourceMetadata, ResourceMetadataProvider};
pub(crate) use stateless::StatelessTracker;
pub(crate) use texture::{
    DeviceTextureTracker, TextureTracker, TextureTrackerSetSingle, TextureUsageScope,
    TextureViewBindGroupState,
};
use wgt::{
    error::{ErrorType, WebGpuError},
    strict_assert_ne,
};

#[repr(transparent)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct TrackerIndex(u32);

impl TrackerIndex {
    pub fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// wgpu-core internally use some array-like storage for tracking resources.
/// To that end, there needs to be a uniquely assigned index for each live resource
/// of a certain type. This index is separate from the resource ID for various reasons:
/// - There can be multiple resource IDs pointing the the same resource.
/// - IDs of dead handles can be recycled while resources are internally held alive (and tracked).
/// - The plan is to remove IDs in the long run
///   ([#5121](https://github.com/gfx-rs/wgpu/issues/5121)).
///
/// In order to produce these tracker indices, there is a shared TrackerIndexAllocator
/// per resource type. Indices have the same lifetime as the internal resource they
/// are associated to (alloc happens when creating the resource and free is called when
/// the resource is dropped).
struct TrackerIndexAllocator {
    unused: Vec<TrackerIndex>,
    next_index: TrackerIndex,
}

impl TrackerIndexAllocator {
    pub fn new() -> Self {
        TrackerIndexAllocator {
            unused: Vec::new(),
            next_index: TrackerIndex(0),
        }
    }

    pub fn alloc(&mut self) -> TrackerIndex {
        if let Some(index) = self.unused.pop() {
            return index;
        }

        let index = self.next_index;
        self.next_index.0 += 1;

        index
    }

    pub fn free(&mut self, index: TrackerIndex) {
        self.unused.push(index);
    }

    // This is used to pre-allocate the tracker storage.
    pub fn size(&self) -> usize {
        self.next_index.0 as usize
    }
}

impl fmt::Debug for TrackerIndexAllocator {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> Result<(), fmt::Error> {
        Ok(())
    }
}

/// See TrackerIndexAllocator.
#[derive(Debug)]
pub(crate) struct SharedTrackerIndexAllocator {
    inner: Mutex<TrackerIndexAllocator>,
}

impl SharedTrackerIndexAllocator {
    pub fn new() -> Self {
        SharedTrackerIndexAllocator {
            inner: Mutex::new(
                rank::SHARED_TRACKER_INDEX_ALLOCATOR_INNER,
                TrackerIndexAllocator::new(),
            ),
        }
    }

    pub fn alloc(&self) -> TrackerIndex {
        self.inner.lock().alloc()
    }

    pub fn free(&self, index: TrackerIndex) {
        self.inner.lock().free(index);
    }

    pub fn size(&self) -> usize {
        self.inner.lock().size()
    }
}

pub(crate) struct TrackerIndexAllocators {
    pub buffers: Arc<SharedTrackerIndexAllocator>,
    pub textures: Arc<SharedTrackerIndexAllocator>,
    pub external_textures: Arc<SharedTrackerIndexAllocator>,
    pub samplers: Arc<SharedTrackerIndexAllocator>,
    pub bind_groups: Arc<SharedTrackerIndexAllocator>,
    pub compute_pipelines: Arc<SharedTrackerIndexAllocator>,
    pub render_pipelines: Arc<SharedTrackerIndexAllocator>,
    pub bundles: Arc<SharedTrackerIndexAllocator>,
    pub query_sets: Arc<SharedTrackerIndexAllocator>,
    pub blas_s: Arc<SharedTrackerIndexAllocator>,
    pub tlas_s: Arc<SharedTrackerIndexAllocator>,
}

impl TrackerIndexAllocators {
    pub fn new() -> Self {
        TrackerIndexAllocators {
            buffers: Arc::new(SharedTrackerIndexAllocator::new()),
            textures: Arc::new(SharedTrackerIndexAllocator::new()),
            external_textures: Arc::new(SharedTrackerIndexAllocator::new()),
            samplers: Arc::new(SharedTrackerIndexAllocator::new()),
            bind_groups: Arc::new(SharedTrackerIndexAllocator::new()),
            compute_pipelines: Arc::new(SharedTrackerIndexAllocator::new()),
            render_pipelines: Arc::new(SharedTrackerIndexAllocator::new()),
            bundles: Arc::new(SharedTrackerIndexAllocator::new()),
            query_sets: Arc::new(SharedTrackerIndexAllocator::new()),
            blas_s: Arc::new(SharedTrackerIndexAllocator::new()),
            tlas_s: Arc::new(SharedTrackerIndexAllocator::new()),
        }
    }
}

/// A structure containing all the information about a particular resource
/// transition. User code should be able to generate a pipeline barrier
/// based on the contents.
#[derive(Debug, PartialEq)]
pub(crate) struct PendingTransition<S: ResourceUses> {
    pub id: u32,
    pub selector: S::Selector,
    pub usage: hal::StateTransition<S>,
}

pub(crate) type PendingTransitionList = Vec<PendingTransition<wgt::TextureUses>>;

impl PendingTransition<wgt::BufferUses> {
    /// Produce the hal barrier corresponding to the transition.
    pub fn into_hal<'a>(
        self,
        buf: &'a resource::Buffer,
        snatch_guard: &'a SnatchGuard<'a>,
    ) -> hal::BufferBarrier<'a, dyn hal::DynBuffer> {
        let buffer = buf.raw(snatch_guard).expect("Buffer is destroyed");
        hal::BufferBarrier {
            buffer,
            usage: self.usage,
        }
    }
}

impl PendingTransition<wgt::TextureUses> {
    /// Produce the hal barrier corresponding to the transition.
    pub fn into_hal(
        self,
        texture: &dyn hal::DynTexture,
    ) -> hal::TextureBarrier<'_, dyn hal::DynTexture> {
        // These showing up in a barrier is always a bug
        strict_assert_ne!(self.usage.from, wgt::TextureUses::UNKNOWN);
        strict_assert_ne!(self.usage.to, wgt::TextureUses::UNKNOWN);

        let mip_count = self.selector.mips.end - self.selector.mips.start;
        strict_assert_ne!(mip_count, 0);
        let layer_count = self.selector.layers.end - self.selector.layers.start;
        strict_assert_ne!(layer_count, 0);

        hal::TextureBarrier {
            texture,
            range: wgt::ImageSubresourceRange {
                aspect: wgt::TextureAspect::All,
                base_mip_level: self.selector.mips.start,
                mip_level_count: Some(mip_count),
                base_array_layer: self.selector.layers.start,
                array_layer_count: Some(layer_count),
            },
            usage: self.usage,
        }
    }
}

/// The uses that a resource or subresource can be in.
pub(crate) trait ResourceUses:
    fmt::Debug + ops::BitAnd<Output = Self> + ops::BitOr<Output = Self> + PartialEq + Sized + Copy
{
    /// All flags that are exclusive.
    const EXCLUSIVE: Self;

    /// The selector used by this resource.
    type Selector: fmt::Debug;

    /// Turn the resource into a pile of bits.
    fn bits(self) -> u16;
    /// Returns true if any of the uses are exclusive.
    fn any_exclusive(self) -> bool;
}

/// Returns true if the given states violates the usage scope rule
/// of any(inclusive) XOR one(exclusive)
fn invalid_resource_state<T: ResourceUses>(state: T) -> bool {
    // Is power of two also means "is one bit set". We check for this as if
    // we're in any exclusive state, we must only be in a single state.
    state.any_exclusive() && !state.bits().is_power_of_two()
}

/// Returns true if the transition from one state to another does not require
/// a barrier.
fn skip_barrier<F: Flags>(old_state: F, ordered_uses_mask: F, new_state: F) -> bool {
    // If the state didn't change and all the usages are ordered, the hardware
    // will guarantee the order of accesses, so we do not need to issue a barrier at all
    old_state.bits() == new_state.bits() && ordered_uses_mask.contains(old_state)
}

#[derive(Clone, Debug, Error)]
pub enum ResourceUsageCompatibilityError {
    #[error("Attempted to use {res} with {invalid_use}.")]
    Buffer {
        res: ResourceErrorIdent,
        invalid_use: InvalidUse<wgt::BufferUses>,
    },
    #[error(
        "Attempted to use {res} (mips {mip_levels:?} layers {array_layers:?}) with {invalid_use}."
    )]
    Texture {
        res: ResourceErrorIdent,
        mip_levels: ops::Range<u32>,
        array_layers: ops::Range<u32>,
        invalid_use: InvalidUse<wgt::TextureUses>,
    },
}

impl WebGpuError for ResourceUsageCompatibilityError {
    fn webgpu_error_type(&self) -> ErrorType {
        ErrorType::Validation
    }
}

impl ResourceUsageCompatibilityError {
    fn from_buffer(
        buffer: &resource::Buffer,
        current_state: wgt::BufferUses,
        new_state: wgt::BufferUses,
    ) -> Self {
        Self::Buffer {
            res: buffer.error_ident(),
            invalid_use: InvalidUse {
                current_state,
                new_state,
            },
        }
    }

    fn from_texture(
        texture: &resource::Texture,
        selector: wgt::TextureSelector,
        current_state: wgt::TextureUses,
        new_state: wgt::TextureUses,
    ) -> Self {
        Self::Texture {
            res: texture.error_ident(),
            mip_levels: selector.mips,
            array_layers: selector.layers,
            invalid_use: InvalidUse {
                current_state,
                new_state,
            },
        }
    }
}

/// Pretty print helper that shows helpful descriptions of a conflicting usage.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvalidUse<T> {
    current_state: T,
    new_state: T,
}

impl<T: ResourceUses> fmt::Display for InvalidUse<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let current = self.current_state;
        let new = self.new_state;

        let current_exclusive = current & T::EXCLUSIVE;
        let new_exclusive = new & T::EXCLUSIVE;

        let exclusive = current_exclusive | new_exclusive;

        // The text starts with "tried to use X resource with {self}"
        write!(
            f,
            "conflicting usages. Current usage {current:?} and new usage {new:?}. \
            {exclusive:?} is an exclusive usage and cannot be used with any other \
            usages within the usage scope (renderpass or compute dispatch)"
        )
    }
}

/// All the usages that a bind group contains. The uses are not deduplicated in any way
/// and may include conflicting uses. This is fully compliant by the WebGPU spec.
///
/// All bind group states are sorted by their ID so that when adding to a tracker,
/// they are added in the most efficient order possible (ascending order).
#[derive(Debug)]
pub(crate) struct BindGroupStates {
    pub buffers: BufferBindGroupState,
    pub views: TextureViewBindGroupState,
    pub external_textures: StatelessTracker<resource::ExternalTexture>,
    pub samplers: StatelessTracker<resource::Sampler>,
    pub acceleration_structures: StatelessTracker<resource::Tlas>,
}

impl BindGroupStates {
    pub fn new() -> Self {
        Self {
            buffers: BufferBindGroupState::new(),
            views: TextureViewBindGroupState::new(),
            external_textures: StatelessTracker::new(),
            samplers: StatelessTracker::new(),
            acceleration_structures: StatelessTracker::new(),
        }
    }

    /// Optimize the bind group states by sorting them by ID.
    ///
    /// When this list of states is merged into a tracker, the memory
    /// accesses will be in a constant ascending order.
    pub fn optimize(&mut self) {
        self.buffers.optimize();
        // Views are stateless, however, `TextureViewBindGroupState`
        // is special as it will be merged with other texture trackers.
        self.views.optimize();
        // Samplers and Tlas's are stateless and don't need to be optimized
        // since the tracker is never merged with any other tracker.
    }

    /// Returns `true` when every buffer and texture binding in this bind group is
    /// currently sealed in its permanent read-only state at the device's active epochs
    /// [design/CP9 M-A01].
    #[allow(dead_code)]
    #[inline]
    pub fn is_zero_track_ready(
        &self,
        ordered_buffer_usages: wgt::BufferUses,
        ordered_texture_usages: wgt::TextureUses,
    ) -> bool {
        self.buffers.is_zero_track_ready(ordered_buffer_usages)
            && self.views.is_zero_track_ready(ordered_texture_usages)
    }
}

/// This is a render bundle specific usage scope. It includes stateless resources
/// that are not normally included in a usage scope, but are used by render bundles
/// and need to be owned by the render bundles.
#[derive(Debug)]
pub(crate) struct RenderBundleScope {
    pub buffers: BufferUsageScope,
    pub textures: TextureUsageScope,
    // Don't need to track views and samplers, they are never used directly, only by bind groups.
    pub bind_groups: StatelessTracker<binding_model::BindGroup>,
    pub render_pipelines: StatelessTracker<pipeline::RenderPipeline>,
}

impl RenderBundleScope {
    /// Create the render bundle scope and pull the maximum IDs from the hubs.
    pub fn new() -> Self {
        Self {
            buffers: BufferUsageScope::default(),
            textures: TextureUsageScope::default(),
            bind_groups: StatelessTracker::new(),
            render_pipelines: StatelessTracker::new(),
        }
    }

    /// Merge the inner contents of a bind group into the render bundle tracker.
    ///
    /// Only stateful things are merged in herell other resources are owned
    /// indirectly by the bind group.
    ///
    /// # Safety
    ///
    /// The maximum ID given by each bind group resource must be less than the
    /// length of the storage given at the call to `new`.
    pub unsafe fn merge_bind_group(
        &mut self,
        bind_group: &BindGroupStates,
    ) -> Result<(), ResourceUsageCompatibilityError> {
        unsafe { self.buffers.merge_bind_group(&bind_group.buffers)? };
        unsafe { self.textures.merge_bind_group(&bind_group.views)? };

        Ok(())
    }
}

/// A pool for storing the memory used by [`UsageScope`]s. We take and store this memory when the
/// scope is dropped to avoid reallocating. The memory required only grows and allocation cost is
/// significant when a large number of resources have been used.
pub(crate) type UsageScopePool = Mutex<Vec<(BufferUsageScope, TextureUsageScope)>>;

/// Pool of reusable command-buffer [`Tracker`]s so finishing 15+ command encoders per
/// frame does not repeatedly allocate, zero-fill, and drop full-device buffer/texture
/// tracker arrays.
pub(crate) type TrackerPool = Mutex<Vec<Tracker>>;

/// A usage scope tracker. Only needs to store stateful resources as stateless
/// resources cannot possibly have a usage conflict.
#[derive(Debug)]
pub(crate) struct UsageScope<'a> {
    pub pool: &'a UsageScopePool,
    pub buffers: BufferUsageScope,
    pub textures: TextureUsageScope,
}

impl<'a> Drop for UsageScope<'a> {
    fn drop(&mut self) {
        // clear vecs and push into pool
        self.buffers.clear();
        self.textures.clear();
        self.pool
            .lock()
            .push((mem::take(&mut self.buffers), mem::take(&mut self.textures)));
    }
}

impl UsageScope<'static> {
    pub fn new_pooled<'d>(
        pool: &'d UsageScopePool,
        tracker_indices: &TrackerIndexAllocators,
        ordered_buffer_usages: wgt::BufferUses,
        ordered_texture_usages: wgt::TextureUses,
    ) -> UsageScope<'d> {
        let pooled = pool.lock().pop().unwrap_or_default();

        let mut scope = UsageScope::<'d> {
            pool,
            buffers: pooled.0,
            textures: pooled.1,
        };

        scope.buffers.set_size(tracker_indices.buffers.size());
        scope.buffers.set_ordered_uses_mask(ordered_buffer_usages);
        scope.textures.set_size(tracker_indices.textures.size());
        scope.textures.set_ordered_uses_mask(ordered_texture_usages);
        scope
    }
}

impl<'a> UsageScope<'a> {
    /// Merge a bind group whose immutable storage is already retained by the
    /// encoder's stateless bind-group tracker.
    ///
    /// # Safety
    ///
    /// The bind group must stay in that tracker until this pass scope is
    /// promoted to the encoder tracker and cleared. The scope must be sized
    /// for every index in the bind group.
    pub unsafe fn merge_pass_bind_group(
        &mut self,
        bind_group: &BindGroupStates,
    ) -> Result<(), ResourceUsageCompatibilityError> {
        unsafe {
            self.buffers.merge_bind_group_unique(&bind_group.buffers, true)?;
            self.textures.merge_bind_group_unique(&bind_group.views, true)?;
        }

        Ok(())
    }

    /// Merge the inner contents of a bind group into the usage scope.
    ///
    /// Only stateful things are merged in herell other resources are owned
    /// indirectly by a bind group or are merged directly into the command buffer tracker.
    ///
    /// # Safety
    ///
    /// The maximum ID given by each bind group resource must be less than the
    /// length of the storage given at the call to `new`.
    pub unsafe fn merge_render_bundle(
        &mut self,
        render_bundle: &RenderBundleScope,
    ) -> Result<(), ResourceUsageCompatibilityError> {
        self.buffers.merge_usage_scope(&render_bundle.buffers)?;
        self.textures.merge_usage_scope(&render_bundle.textures)?;

        Ok(())
    }
}

/// A tracker used by Device.
pub(crate) struct DeviceTracker {
    pub buffers: DeviceBufferTracker,
    pub textures: DeviceTextureTracker,
}

impl DeviceTracker {
    pub fn new(
        ordered_buffer_usages: wgt::BufferUses,
        ordered_texture_usages: wgt::TextureUses,
    ) -> Self {
        Self {
            buffers: DeviceBufferTracker::new(ordered_buffer_usages),
            textures: DeviceTextureTracker::new(ordered_texture_usages),
        }
    }
}

/// A full double sided tracker used by CommandBuffers.
pub(crate) struct Tracker {
    /// Buffers used within this command buffer.
    ///
    /// For compute passes, this only includes buffers actually used by the
    /// pipeline (contrast with the `bind_groups` member).
    pub buffers: BufferTracker,

    /// Textures used within this command buffer.
    ///
    /// For compute passes, this only includes textures actually used by the
    /// pipeline (contrast with the `bind_groups` member).
    pub textures: TextureTracker,

    pub blas_s: BlasTracker,
    pub tlas_s: StatelessTracker<resource::Tlas>,
    pub views: StatelessTracker<resource::TextureView>,

    /// Contains all bind groups that were passed in any call to
    /// `set_bind_group` on the encoder.
    ///
    /// WebGPU requires that submission fails if any resource in any of these
    /// bind groups is destroyed, even if the resource is not actually used by
    /// the pipeline (e.g. because the pipeline does not use the bound slot, or
    /// because the bind group was replaced by a subsequent call to
    /// `set_bind_group`).
    pub bind_groups: StatelessTracker<binding_model::BindGroup>,

    pub compute_pipelines: StatelessTracker<pipeline::ComputePipeline>,
    pub render_pipelines: StatelessTracker<pipeline::RenderPipeline>,
    pub bundles: StatelessTracker<command::RenderBundle>,
    pub query_sets: QuerySetTracker,
}

impl Tracker {
    pub fn new(
        ordered_buffer_usages: wgt::BufferUses,
        ordered_texture_usages: wgt::TextureUses,
    ) -> Self {
        Self {
            buffers: BufferTracker::new(ordered_buffer_usages),
            textures: TextureTracker::new(ordered_texture_usages),
            blas_s: BlasTracker::new(),
            tlas_s: StatelessTracker::new(),
            views: StatelessTracker::new(),
            bind_groups: StatelessTracker::new(),
            compute_pipelines: StatelessTracker::new(),
            render_pipelines: StatelessTracker::new(),
            bundles: StatelessTracker::new(),
            query_sets: QuerySetTracker::new(),
        }
    }

    pub fn clear(&mut self) {
        self.buffers.clear();
        self.textures.clear();
        self.blas_s.clear();
        self.tlas_s.clear();
        self.views.clear();
        self.bind_groups.clear();
        self.compute_pipelines.clear();
        self.render_pipelines.clear();
        self.bundles.clear();
        self.query_sets.clear();
    }

    pub fn has_backing_capacity(&self) -> bool {
        self.buffers.has_backing_capacity() || self.textures.has_backing_capacity()
    }

    /// Iterates through all resources in the given bind group and adopts
    /// the state given for those resources in the UsageScope. It also
    /// removes all touched resources from the usage scope.
    ///
    /// If a transition is needed to get the resources into the needed
    /// state, those transitions are stored within the tracker. A
    /// subsequent call to [`BufferTracker::drain_transitions`] or
    /// [`TextureTracker::drain_transitions`] is needed to get those transitions.
    ///
    /// This is a really funky method used by Compute Passes to generate
    /// barriers after a call to dispatch without needing to iterate
    /// over all elements in the usage scope. We use each the
    /// bind group as a source of which IDs to look at. The bind groups
    /// must have first been added to the usage scope.
    ///
    /// Only stateful things are merged in here, all other resources are owned
    /// indirectly by the bind group.
    ///
    /// # Panics
    ///
    /// If a resource in the `bind_group` is not found in the usage scope.
    pub fn set_and_remove_from_usage_scope_sparse(
        &mut self,
        scope: &mut UsageScope,
        bind_group: &BindGroupStates,
    ) {
        self.buffers
            .set_and_remove_bind_group_from_usage_scope_sparse(
                &mut scope.buffers,
                &bind_group.buffers,
            );
        self.textures
            .set_and_remove_from_usage_scope_sparse(&mut scope.textures, &bind_group.views);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::global::Global;
    use alloc::sync::Arc;
    use core::sync::atomic::Ordering;
    use hal::Instance as _;

    fn create_noop_device() -> (Global, Arc<crate::device::Device>) {
        let (global, device, _) = create_noop_device_ids();
        let device = global.hub.devices.get(device);
        (global, device)
    }

    fn create_noop_device_ids() -> (Global, crate::id::DeviceId, crate::id::QueueId) {
        let hal_instance = unsafe {
            <hal::noop::Api as hal::Api>::Instance::init(&hal::InstanceDescriptor {
                name: "wgpu-core-track-test",
                flags: wgt::InstanceFlags::empty(),
                memory_budget_thresholds: Default::default(),
                backend_options: wgt::BackendOptions {
                    noop: wgt::NoopBackendOptions {
                        enable: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                telemetry: None,
                display: None,
            })
            .expect("noop instance init")
        };
        let global = unsafe { Global::from_hal_instance::<hal::noop::Api>("test", hal_instance) };
        let adapter_id = global
            .request_adapter(
                &wgt::RequestAdapterOptions::default(),
                wgt::Backends::NOOP,
                None,
            )
            .expect("noop adapter");
        let (device_id, queue_id) = global
            .adapter_request_device(adapter_id, &wgt::DeviceDescriptor::default(), None, None)
            .expect("noop device");
        (global, device_id, queue_id)
    }

    fn create_test_texture(
        device: &Arc<crate::device::Device>,
        usage: wgt::TextureUsages,
    ) -> (Arc<resource::Texture>, Arc<resource::TextureView>) {
        let desc = wgt::TextureDescriptor {
            label: None,
            size: wgt::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgt::TextureDimension::D2,
            format: wgt::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: Vec::new(),
        };
        let (texture, err) = device.create_texture(&desc);
        assert!(err.is_none(), "create texture failed: {err:?}");
        let view = device
            .create_texture_view(&texture, &resource::TextureViewDescriptor::default())
            .expect("create view");
        (texture, view)
    }

    fn create_test_buffer(
        device: &Arc<crate::device::Device>,
        usage: wgt::BufferUsages,
    ) -> Arc<resource::Buffer> {
        let desc = wgt::BufferDescriptor {
            label: None,
            size: 64,
            usage,
            mapped_at_creation: false,
        };
        device.create_buffer(&desc).expect("create buffer")
    }

    fn mark_texture_initialized(tex: &resource::Texture) {
        let mut init = tex.initialization_status.write();
        init.mips[0].drain(0..1).for_each(drop);
        tex.sync_fully_initialized(&init);
    }

    #[test]
    fn first_binding_is_validated_through_pass_encoding_and_submission() {
        use crate::binding_model::{
            BindGroupDescriptor, BindGroupEntry, BindGroupLayoutDescriptor, BindingResource,
            BufferBinding,
        };
        use crate::command::ComputePassDescriptor;
        use crate::device::queue::QueueSubmitError;

        let (global, device, queue) = create_noop_device_ids();
        let (buffer, error) = global.device_create_buffer(device, &resource::BufferDescriptor {
            label: Some("first-bound buffer".into()),
            size: 64,
            usage: wgt::BufferUsages::UNIFORM,
            mapped_at_creation: false,
        }, None);
        assert!(error.is_none(), "{error:?}");
        let (layout, error) = global.device_create_bind_group_layout(device, &BindGroupLayoutDescriptor {
            label: None,
            entries: [wgt::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgt::ShaderStages::COMPUTE,
                ty: wgt::BindingType::Buffer {
                    ty: wgt::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }].as_slice().into(),
        }, None);
        assert!(error.is_none(), "{error:?}");
        let (group, error) = global.device_create_bind_group(device, &BindGroupDescriptor {
            label: None,
            layout,
            entries: [BindGroupEntry {
                binding: 0,
                resource: BindingResource::Buffer(BufferBinding { buffer, offset: 0, size: None }),
            }].as_slice().into(),
        }, None);
        assert!(error.is_none(), "{error:?}");

        let encode = || {
            let (encoder, error) = global.device_create_command_encoder(device, &Default::default(), None);
            assert!(error.is_none(), "{error:?}");
            let (mut pass, error) = global.command_encoder_begin_compute_pass(encoder, &ComputePassDescriptor {
                label: None,
                timestamp_writes: None,
            });
            assert!(error.is_none(), "{error:?}");
            global.compute_pass_set_bind_group(&mut pass, 0, Some(group), &[]).unwrap();
            global.compute_pass_end(&mut pass).unwrap();
            global.command_encoder_finish(encoder, &Default::default(), None)
        };
        let (control, error) = encode();
        assert!(error.is_none(), "{error:?}");
        global.queue_submit(queue, &[control]).unwrap();
        let (finished, error) = encode();
        assert!(error.is_none(), "{error:?}");

        std::thread::scope(|workers| {
            workers.spawn(|| global.buffer_destroy(buffer)).join().unwrap();
        });

        assert!(matches!(global.queue_submit(queue, &[finished]), Err((_, QueueSubmitError::DestroyedResource(_)))));
        // The encoder defers destroyed-resource errors to submission. Start a new
        // pass as well so any cached raw validation must be rechecked there.
        let (after_destroy, _) = encode();
        assert!(matches!(global.queue_submit(queue, &[after_destroy]), Err((_, QueueSubmitError::DestroyedResource(_)))));
    }

    #[test]
    fn exclusive_snatch_observes_binding_published_by_a_reader() {
        use core::sync::atomic::AtomicBool;
        let (_global, device) = create_noop_device();
        let lock = &device.snatchable_lock;
        let bound = AtomicBool::new(false);
        let reader = lock.read();
        let previous = reader.generation();
        let (begin, started) = std::sync::mpsc::channel();

        std::thread::scope(|workers| {
            let worker = workers.spawn(|| {
                begin.send(()).unwrap();
                drop(lock.write_for_binding(&bound));
            });
            started.recv().unwrap();
            bound.store(true, Ordering::Release);
            drop(reader);
            worker.join().unwrap();
        });
        assert_ne!(lock.read().generation(), previous);
    }

    #[test]
    fn concurrent_first_bind_and_destroy_never_accepts_stale_generation() {
        use alloc::borrow::Cow;
        use alloc::string::String;
        use crate::binding_model::{
            BindGroupDescriptor, BindGroupEntry, BindGroupLayoutDescriptor, BindingResource,
            BufferBinding, PipelineLayoutDescriptor,
        };
        use crate::command::{
            CommandEncoderError, RenderPassColorAttachment, RenderPassDescriptor,
            RenderPassErrorInner,
        };
        use crate::device::queue::QueueSubmitError;
        use crate::pipeline::{
            FragmentState, ProgrammableStageDescriptor, RenderPipelineDescriptor,
            ShaderModuleDescriptor, ShaderModuleSource, VertexState,
        };

        let (global, device, queue) = create_noop_device_ids();
        let device_arc = global.hub.devices.get(device);

        // Minimal render target + render pipeline whose layout uses @group(0)
        // with binding 0 (uniform buffer) and binding 1 (2D sampled texture).
        let (target_tex, error) = global.device_create_texture(
            device,
            &wgt::TextureDescriptor {
                label: Some("concurrent-race-target".into()),
                size: wgt::Extent3d {
                    width: 4,
                    height: 4,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgt::TextureDimension::D2,
                format: wgt::TextureFormat::Rgba8Unorm,
                usage: wgt::TextureUsages::RENDER_ATTACHMENT,
                view_formats: Vec::new(),
            },
            None,
        );
        assert!(error.is_none(), "{error:?}");
        let (target_view, error) = global.texture_create_view(
            target_tex,
            &resource::TextureViewDescriptor::default(),
            None,
        );
        assert!(error.is_none(), "{error:?}");

        let (layout, error) = global.device_create_bind_group_layout(
            device,
            &BindGroupLayoutDescriptor {
                label: None,
                entries: [
                    wgt::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgt::ShaderStages::FRAGMENT,
                        ty: wgt::BindingType::Buffer {
                            ty: wgt::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgt::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgt::ShaderStages::FRAGMENT,
                        ty: wgt::BindingType::Texture {
                            sample_type: wgt::TextureSampleType::Float { filterable: false },
                            view_dimension: wgt::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ]
                .as_slice()
                .into(),
            },
            None,
        );
        assert!(error.is_none(), "{error:?}");

        let (pipeline_layout, error) = global.device_create_pipeline_layout(
            device,
            &PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: [Some(layout)].as_slice().into(),
                immediate_size: 0,
            },
            None,
        );
        assert!(error.is_none(), "{error:?}");

        let mut module = naga::Module::default();
        let vec4_ty = module.types.insert(
            naga::Type {
                name: None,
                inner: naga::TypeInner::Vector {
                    size: naga::VectorSize::Quad,
                    scalar: naga::Scalar::F32,
                },
            },
            naga::Span::UNDEFINED,
        );
        let mut vs_func = naga::Function {
            result: Some(naga::FunctionResult {
                ty: vec4_ty,
                binding: Some(naga::Binding::BuiltIn(naga::BuiltIn::Position {
                    invariant: false,
                })),
            }),
            ..Default::default()
        };
        let vs_zero = vs_func
            .expressions
            .append(naga::Expression::ZeroValue(vec4_ty), naga::Span::UNDEFINED);
        vs_func.body.push(
            naga::Statement::Return {
                value: Some(vs_zero),
            },
            naga::Span::UNDEFINED,
        );
        let mut fs_func = naga::Function {
            result: Some(naga::FunctionResult {
                ty: vec4_ty,
                binding: Some(naga::Binding::Location {
                    location: 0,
                    interpolation: None,
                    sampling: None,
                    blend_src: None,
                    per_primitive: false,
                }),
            }),
            ..Default::default()
        };
        let fs_zero = fs_func
            .expressions
            .append(naga::Expression::ZeroValue(vec4_ty), naga::Span::UNDEFINED);
        fs_func.body.push(
            naga::Statement::Return {
                value: Some(fs_zero),
            },
            naga::Span::UNDEFINED,
        );
        module.entry_points.push(naga::EntryPoint {
            name: String::from("vs_main"),
            stage: naga::ShaderStage::Vertex,
            early_depth_test: None,
            workgroup_size: [0; 3],
            workgroup_size_overrides: None,
            function: vs_func,
            mesh_info: None,
            task_payload: None,
            incoming_ray_payload: None,
        });
        module.entry_points.push(naga::EntryPoint {
            name: String::from("fs_main"),
            stage: naga::ShaderStage::Fragment,
            early_depth_test: None,
            workgroup_size: [0; 3],
            workgroup_size_overrides: None,
            function: fs_func,
            mesh_info: None,
            task_payload: None,
            incoming_ray_payload: None,
        });

        let (shader, error) = global.device_create_shader_module(
            device,
            &ShaderModuleDescriptor {
                label: None,
                runtime_checks: Default::default(),
            },
            ShaderModuleSource::Naga(Cow::Owned(module)),
            None,
        );
        assert!(error.is_none(), "{error:?}");

        let (pipeline, error) = global.device_create_render_pipeline(
            device,
            &RenderPipelineDescriptor {
                label: None,
                layout: Some(pipeline_layout),
                vertex: VertexState {
                    stage: ProgrammableStageDescriptor {
                        module: shader,
                        entry_point: Some(Cow::Borrowed("vs_main")),
                        constants: Default::default(),
                        zero_initialize_workgroup_memory: true,
                    },
                    buffers: [].as_slice().into(),
                },
                primitive: wgt::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgt::MultisampleState::default(),
                fragment: Some(FragmentState {
                    stage: ProgrammableStageDescriptor {
                        module: shader,
                        entry_point: Some(Cow::Borrowed("fs_main")),
                        constants: Default::default(),
                        zero_initialize_workgroup_memory: true,
                    },
                    targets: [Some(wgt::ColorTargetState {
                        format: wgt::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgt::ColorWrites::ALL,
                    })]
                    .as_slice()
                    .into(),
                }),
                multiview_mask: None,
                cache: None,
            },
            None,
        );
        assert!(error.is_none(), "{error:?}");

        let encode_render_pass = |group: crate::id::BindGroupId, draw: bool| {
            let (encoder, error) =
                global.device_create_command_encoder(device, &Default::default(), None);
            assert!(error.is_none(), "{error:?}");
            let (mut pass, error) = global.command_encoder_begin_render_pass(
                encoder,
                &RenderPassDescriptor {
                    label: None,
                    color_attachments: [Some(RenderPassColorAttachment {
                        view: target_view,
                        depth_slice: None,
                        resolve_target: None,
                        load_op: wgt::LoadOp::Clear(wgt::Color::BLACK),
                        store_op: wgt::StoreOp::Store,
                    })]
                    .as_slice()
                    .into(),
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                },
            );
            assert!(error.is_none(), "{error:?}");
            global.render_pass_set_pipeline(&mut pass, pipeline).unwrap();
            global
                .render_pass_set_bind_group(&mut pass, 0, Some(group), &[])
                .unwrap();
            if draw {
                // `draw` triggers `flush_bindings_helper` -> `BindGroup::try_raw(snatch_guard)`
                // during render-pass validation inside `command_encoder_finish`.
                global.render_pass_draw(&mut pass, 1, 1, 0, 0).unwrap();
            }
            global.render_pass_end(&mut pass).unwrap();
            global.command_encoder_finish(encoder, &Default::default(), None)
        };

        let make_fresh_resources = || {
            let (buffer, error) = global.device_create_buffer(
                device,
                &resource::BufferDescriptor {
                    label: Some("race-buffer".into()),
                    size: 64,
                    usage: wgt::BufferUsages::UNIFORM,
                    mapped_at_creation: false,
                },
                None,
            );
            assert!(error.is_none(), "{error:?}");
            let (texture, error) = global.device_create_texture(
                device,
                &wgt::TextureDescriptor {
                    label: Some("race-texture".into()),
                    size: wgt::Extent3d {
                        width: 4,
                        height: 4,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgt::TextureDimension::D2,
                    format: wgt::TextureFormat::Rgba8Unorm,
                    usage: wgt::TextureUsages::TEXTURE_BINDING,
                    view_formats: Vec::new(),
                },
                None,
            );
            assert!(error.is_none(), "{error:?}");
            let (view, error) = global.texture_create_view(
                texture,
                &resource::TextureViewDescriptor::default(),
                None,
            );
            assert!(error.is_none(), "{error:?}");
            (buffer, texture, view)
        };

        let is_render_pass_destroyed = |err: &QueueSubmitError| {
            let QueueSubmitError::CommandEncoder(CommandEncoderError::RenderPass(pass_err)) = err
            else {
                return false;
            };
            core::error::Error::source(pass_err)
                .and_then(|src| src.downcast_ref::<RenderPassErrorInner>())
                .is_some_and(|inner| matches!(inner, RenderPassErrorInner::DestroyedResource(_)))
        };

        for destroy_texture in [false, true] {
            // Phase 1: Warm `BindGroup::validated_snatch_gen` via a real render pass,
            // encode a second pre-destroy pass, destroy on a worker thread, and verify
            // both `Queue::submit` (pre-destroy cmd) and render-pass validation
            // (post-destroy cmd) reject the destroyed resource.
            let (buffer, texture, view) = make_fresh_resources();
            let gen_before = device_arc.snatchable_lock.read().generation();
            let (group, error) = global.device_create_bind_group(
                device,
                &BindGroupDescriptor {
                    label: None,
                    layout,
                    entries: [
                        BindGroupEntry {
                            binding: 0,
                            resource: BindingResource::Buffer(BufferBinding {
                                buffer,
                                offset: 0,
                                size: None,
                            }),
                        },
                        BindGroupEntry {
                            binding: 1,
                            resource: BindingResource::TextureView(view),
                        },
                    ]
                    .as_slice()
                    .into(),
                },
                None,
            );
            assert!(error.is_none(), "{error:?}");

            let (control_cmd, error) = encode_render_pass(group, true);
            assert!(error.is_none(), "{error:?}");
            global.queue_submit(queue, &[control_cmd]).unwrap();
            let group_arc = global.hub.bind_groups.get(group).get().unwrap();
            assert_eq!(
                group_arc.validated_snatch_gen.load(Ordering::Relaxed),
                gen_before,
                "control render pass should warm BindGroup::validated_snatch_gen"
            );

            let (pre_destroy_cmd, error) = encode_render_pass(group, true);
            assert!(error.is_none(), "{error:?}");

            std::thread::scope(|workers| {
                workers
                    .spawn(|| {
                        if destroy_texture {
                            global.texture_destroy(texture);
                        } else {
                            global.buffer_destroy(buffer);
                        }
                    })
                    .join()
                    .unwrap();
            });

            assert!(
                device_arc.snatchable_lock.read().generation() > gen_before,
                "destroying bound resource must advance snatch generation"
            );
            assert!(
                matches!(
                    global.queue_submit(queue, &[pre_destroy_cmd]),
                    Err((_, QueueSubmitError::DestroyedResource(_)))
                ),
                "Queue::submit must reject pre-destroy command buffer even with warmed cache"
            );
            let (post_destroy_cmd, finish_err) = encode_render_pass(group, true);
            assert!(finish_err.is_none(), "{finish_err:?}");
            let post_res = global.queue_submit(queue, &[post_destroy_cmd]);
            assert!(
                matches!(&post_res, Err((_, err)) if is_render_pass_destroyed(err)),
                "render-pass validation must reject destroyed resource, got {post_res:?}"
            );

            global.command_buffer_drop(control_cmd);
            global.command_buffer_drop(pre_destroy_cmd);
            global.command_buffer_drop(post_destroy_cmd);
            global.bind_group_drop(group);
            global.texture_view_drop(view);
            global.texture_drop(texture);
            global.buffer_drop(buffer);

            // Phase 2: Deterministic `#[cfg(test)]` rendezvous forcing exact overlap
            // between `device_create_bind_group` (paused holding the snatch read guard
            // right before publishing `in_bind_group`) and `buffer_destroy` /
            // `texture_destroy` (reaching its exclusive snatch lock attempt while the
            // bind group is still paused and `in_bind_group == false`).
            struct ClearRendezvous<'a>(&'a crate::snatch::SnatchLock);
            impl Drop for ClearRendezvous<'_> {
                fn drop(&mut self) {
                    self.0.clear_test_rendezvous();
                }
            }

            let (buffer, texture, view) = make_fresh_resources();
            let gen_before = device_arc.snatchable_lock.read().generation();
            let rendezvous = crate::snatch::test_rendezvous::BindDestroyRendezvous::new();
            device_arc
                .snatchable_lock
                .install_test_rendezvous(rendezvous.clone());
            let clear_guard = ClearRendezvous(&device_arc.snatchable_lock);

            let bg_entries = [
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::Buffer(BufferBinding {
                        buffer,
                        offset: 0,
                        size: None,
                    }),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(view),
                },
            ];

            let (group, create_err) = std::thread::scope(|workers| {
                let creator = workers.spawn(|| {
                    global.device_create_bind_group(
                        device,
                        &BindGroupDescriptor {
                            label: None,
                            layout,
                            entries: bg_entries.as_slice().into(),
                        },
                        None,
                    )
                });

                // Wait until `create_bind_group` is paused holding the snatch read guard
                // right before publishing `in_bind_group`, then invoke `destroy` on the
                // same real buffer or texture.
                rendezvous.wait_until_bind_paused();
                if destroy_texture {
                    global.texture_destroy(texture);
                } else {
                    global.buffer_destroy(buffer);
                }

                creator.join().unwrap()
            });
            drop(clear_guard);

            assert_eq!(
                rendezvous.counts(),
                (1, 1, 1),
                "deterministic rendezvous must pause create_bind_group before marker publish, observe destroyer unbound, and observe SnatchLock::try_write contention"
            );
            assert!(
                create_err.is_none(),
                "create_bind_group holding the snatch read guard must complete before destroy snatches the resource: {create_err:?}"
            );
            assert!(
                device_arc.snatchable_lock.read().generation() > gen_before,
                "destroy overlapping initial create_bind_group must advance snatch generation"
            );

            // Seed the bind group's cached generation with `gen_before` (the generation
            // observed during `create_bind_group`) and verify neither RenderPass validation
            // nor `Queue::submit` ever accepts the stale generation.
            let group_arc = global.hub.bind_groups.get(group).get().unwrap();
            group_arc
                .validated_snatch_gen
                .store(gen_before, Ordering::Relaxed);

            let (pass_cmd, pass_finish_err) = encode_render_pass(group, true);
            assert!(pass_finish_err.is_none(), "{pass_finish_err:?}");
            let pass_res = global.queue_submit(queue, &[pass_cmd]);
            assert!(
                matches!(&pass_res, Err((_, err)) if is_render_pass_destroyed(err)),
                "render-pass validation accepted stale generation after forced bind/destroy overlap: {pass_res:?}"
            );

            let (submit_cmd, submit_finish_err) = encode_render_pass(group, false);
            assert!(submit_finish_err.is_none(), "{submit_finish_err:?}");
            let submit_res = global.queue_submit(queue, &[submit_cmd]);
            assert!(
                matches!(&submit_res, Err((_, QueueSubmitError::DestroyedResource(_)))),
                "Queue::submit accepted stale generation after forced bind/destroy overlap: {submit_res:?}"
            );

            global.command_buffer_drop(pass_cmd);
            global.command_buffer_drop(submit_cmd);
            global.bind_group_drop(group);
            global.texture_view_drop(view);
            global.texture_drop(texture);
            global.buffer_drop(buffer);
        }
    }

    #[test]
    fn sealed_bind_group_skips_scope_and_device_barriers() {
        let (_global, device) = create_noop_device();
        let ordered_buf = wgt::BufferUses::INCLUSIVE;
        let ordered_tex = wgt::TextureUses::INCLUSIVE;

        let (tex, view) = create_test_texture(
            &device,
            wgt::TextureUsages::TEXTURE_BINDING | wgt::TextureUsages::COPY_DST,
        );
        assert!(tex.immutable_sampled);
        // Mark texture fully initialized and transition into steady-state RESOURCE.
        mark_texture_initialized(&tex);
        tex.mark_immutable_shader_read();
        assert!(tex.is_immutable_shader_read());

        let buf = create_test_buffer(
            &device,
            wgt::BufferUsages::UNIFORM | wgt::BufferUsages::COPY_DST,
        );
        assert!(buf.immutable_uniform);
        buf.initialization_status.write().drain(0..64).for_each(drop);
        buf.mark_sealed_uniform_read();
        assert!(buf.is_sealed_uniform_read());

        let mut bg = BindGroupStates::new();
        tex.in_bind_group.store(true, Ordering::Release);
        buf.in_bind_group.store(true, Ordering::Release);
        bg.views.insert_single(view, wgt::TextureUses::RESOURCE);
        bg.buffers.insert_single(buf.clone(), wgt::BufferUses::UNIFORM);
        bg.optimize();
        assert!(bg.is_zero_track_ready(ordered_buf, ordered_tex));

        // Seed DeviceTracker in steady-state RESOURCE / UNIFORM.
        let mut dev_tex = DeviceTextureTracker::new(ordered_tex);
        let mut dev_buf = DeviceBufferTracker::new(ordered_buf);
        dev_tex.insert_single(&tex, wgt::TextureUses::RESOURCE);
        dev_buf.insert_single(&buf, wgt::BufferUses::UNIFORM);

        // Merge into UsageScope: sealed fast path must leave per-resource metadata empty.
        let mut scope = UsageScope::new_pooled(
            &device.usage_scopes,
            &device.tracker_indices,
            ordered_buf,
            ordered_tex,
        );
        unsafe {
            scope.merge_pass_bind_group(&bg).expect("sealed merge");
        }

        // Promote UsageScope into CommandBuffer Tracker: per-resource metadata stays empty
        // while `contains` still reports true for fence retirement, and DeviceTracker emits
        // zero transitions.
        let mut tracker = Tracker::new(ordered_buf, ordered_tex);
        tracker.textures.set_from_usage_scope(&scope.textures);
        tracker.buffers.set_from_usage_scope(&scope.buffers);
        assert_eq!(tracker.textures.used_resources().count(), 0);
        assert_eq!(tracker.buffers.used_resources().count(), 0);
        assert!(tracker.textures.contains(&tex));
        assert!(tracker.buffers.contains(&buf));

        let snatch_guard = device.snatchable_lock.read();
        let tex_barriers: Vec<_> = dev_tex
            .set_from_tracker_and_drain_transitions(&tracker.textures, &snatch_guard)
            .collect();
        let buf_barriers: Vec<_> = dev_buf
            .set_from_tracker_and_drain_transitions(&tracker.buffers, &snatch_guard)
            .collect();
        assert!(tex_barriers.is_empty(), "sealed texture emitted barrier: {tex_barriers:?}");
        assert!(buf_barriers.is_empty(), "sealed buffer emitted barrier: {buf_barriers:?}");
    }

    #[test]
    fn mutable_resources_and_epoch_mismatch_preserve_barriers() {
        let (_global, device) = create_noop_device();
        let ordered_buf = wgt::BufferUses::INCLUSIVE;
        let ordered_tex = wgt::TextureUses::INCLUSIVE;

        // Mutable render-attachment texture & storage buffer must never be sealed.
        let (mut_tex, mut_view) = create_test_texture(
            &device,
            wgt::TextureUsages::TEXTURE_BINDING | wgt::TextureUsages::RENDER_ATTACHMENT,
        );
        let mut_buf = create_test_buffer(
            &device,
            wgt::BufferUsages::UNIFORM | wgt::BufferUsages::STORAGE,
        );
        assert!(!mut_tex.immutable_sampled);
        assert!(!mut_buf.immutable_uniform);

        let mut mut_bg = BindGroupStates::new();
        mut_bg.views.insert_single(mut_view, wgt::TextureUses::RESOURCE);
        mut_bg
            .buffers
            .insert_single(mut_buf.clone(), wgt::BufferUses::STORAGE_READ_WRITE);
        mut_bg.optimize();
        assert!(!mut_bg.is_zero_track_ready(ordered_buf, ordered_tex));

        // Conflicting exclusive + shared usage in the same UsageScope must still fail.
        let mut scope = UsageScope::new_pooled(
            &device.usage_scopes,
            &device.tracker_indices,
            ordered_buf,
            ordered_tex,
        );
        unsafe {
            scope.merge_pass_bind_group(&mut_bg).expect("initial mutable merge");
        }
        let conflict = scope.buffers.merge_single(&mut_buf, wgt::BufferUses::UNIFORM);
        assert!(conflict.is_err(), "conflicting STORAGE_READ_WRITE + UNIFORM must fail");
        drop(scope);

        // Epoch mismatch between record and submit must emit fallback transitions.
        let (tex, view) = create_test_texture(
            &device,
            wgt::TextureUsages::TEXTURE_BINDING | wgt::TextureUsages::COPY_DST,
        );
        mark_texture_initialized(&tex);
        tex.mark_immutable_shader_read();

        let mut bg = BindGroupStates::new();
        tex.in_bind_group.store(true, Ordering::Release);
        bg.views.insert_single(view, wgt::TextureUses::RESOURCE);
        bg.optimize();

        let mut scope = UsageScope::new_pooled(
            &device.usage_scopes,
            &device.tracker_indices,
            ordered_buf,
            ordered_tex,
        );
        unsafe {
            scope.merge_pass_bind_group(&bg).expect("sealed merge");
        }
        let mut tracker = Tracker::new(ordered_buf, ordered_tex);
        tracker.textures.set_from_usage_scope(&scope.textures);

        // Simulate out-of-order queue upload between recording and submission.
        let mut dev_tex = DeviceTextureTracker::new(ordered_tex);
        dev_tex.insert_single(&tex, wgt::TextureUses::COPY_DST);
        tex.invalidate_immutable_shader_read();

        let snatch_guard = device.snatchable_lock.read();
        let barriers: Vec<_> = dev_tex
            .set_from_tracker_and_drain_transitions(&tracker.textures, &snatch_guard)
            .collect();
        assert_eq!(barriers.len(), 1, "epoch mismatch must emit fallback transition barrier");
        assert_eq!(barriers[0].usage.from, wgt::TextureUses::COPY_DST);
        assert_eq!(barriers[0].usage.to, wgt::TextureUses::RESOURCE);
    }

    #[test]
    fn sealed_storage_survives_unrelated_uploads_and_tracks_read_write_hazards() {
        use wgt::{BufferUsages, BufferUses};

        let (_global, device) = create_noop_device();
        let ordered_buf = BufferUses::INCLUSIVE;
        let ordered_tex = wgt::TextureUses::INCLUSIVE;
        let slab = create_test_buffer(&device, BufferUsages::STORAGE | BufferUsages::COPY_DST);
        let view = create_test_buffer(&device, BufferUsages::UNIFORM | BufferUsages::COPY_DST);
        let mut dev_buf = DeviceBufferTracker::new(ordered_buf);
        for buffer in [&slab, &view] {
            buffer.initialization_status.write().drain(0..64).for_each(drop);
            buffer.in_bind_group.store(true, Ordering::Release);
            dev_buf.insert_single(buffer, BufferUses::COPY_DST);
            dev_buf.set_single(buffer, buffer.sealed_read_usage());
        }

        let mut read = BindGroupStates::new();
        read.buffers.insert_single(slab.clone(), BufferUses::STORAGE_READ_ONLY);
        read.optimize();
        let mut write = BindGroupStates::new();
        write.buffers.insert_single(slab.clone(), BufferUses::STORAGE_READ_WRITE);
        write.optimize();
        assert!(read.is_zero_track_ready(ordered_buf, ordered_tex));
        assert!(!write.is_zero_track_ready(ordered_buf, ordered_tex));

        // Updating the view's uniform must not unseal the storage bindings.
        let epoch = device.sealed_buffer_epoch.load(Ordering::Acquire);
        dev_buf.set_single(&view, BufferUses::COPY_DST);
        assert!(device.sealed_buffer_epoch.load(Ordering::Acquire) > epoch);
        assert!(read.is_zero_track_ready(ordered_buf, ordered_tex));

        let scope = || UsageScope::new_pooled(
            &device.usage_scopes, &device.tracker_indices, ordered_buf, ordered_tex,
        );
        for (first, second) in [(&read, &write), (&write, &read)] {
            let mut conflict = scope();
            unsafe {
                conflict.merge_pass_bind_group(first).unwrap();
                assert!(conflict.merge_pass_bind_group(second).is_err());
            }
        }

        let mut write_scope = scope();
        let mut read_scope = scope();
        unsafe {
            write_scope.merge_pass_bind_group(&write).unwrap();
            read_scope.merge_pass_bind_group(&read).unwrap();
        }
        let guard = device.snatchable_lock.read();
        // The same encoder must transition between sequential read and write passes.
        let mut in_encoder = Tracker::new(ordered_buf, ordered_tex);
        in_encoder.buffers.set_from_usage_scope(&read_scope.buffers);
        assert_eq!(in_encoder.buffers.used_resources().count(), 0);
        in_encoder.buffers.set_from_usage_scope(&write_scope.buffers);
        let barriers: Vec<_> = in_encoder.buffers.drain_transitions(&guard).collect();
        assert_eq!(barriers.len(), 1);
        assert_eq!(barriers[0].usage.from, BufferUses::STORAGE_READ_ONLY);
        assert_eq!(barriers[0].usage.to, BufferUses::STORAGE_READ_WRITE);

        // A previously recorded read must transition if a write is submitted first.
        let mut recorded = Tracker::new(ordered_buf, ordered_tex);
        recorded.buffers.set_from_usage_scope(&read_scope.buffers);
        dev_buf.set_single(&slab, BufferUses::STORAGE_READ_WRITE);
        assert!(!read.is_zero_track_ready(ordered_buf, ordered_tex));
        let barriers: Vec<_> = dev_buf.set_from_tracker_and_drain_transitions(&recorded.buffers, &guard).collect();
        assert_eq!(barriers.len(), 1);
        assert_eq!(barriers[0].usage.from, BufferUses::STORAGE_READ_WRITE);
        assert_eq!(barriers[0].usage.to, BufferUses::STORAGE_READ_ONLY);
        assert!(read.is_zero_track_ready(ordered_buf, ordered_tex));
    }

    #[test]
    fn destroying_sealed_resources_invalidates_epoch_and_disables_fast_path() {
        let (_global, device) = create_noop_device();
        let ordered_buf = wgt::BufferUses::INCLUSIVE;
        let ordered_tex = wgt::TextureUses::INCLUSIVE;

        let (tex, view) = create_test_texture(
            &device,
            wgt::TextureUsages::TEXTURE_BINDING | wgt::TextureUsages::COPY_DST,
        );
        mark_texture_initialized(&tex);
        tex.mark_immutable_shader_read();

        let buf = create_test_buffer(
            &device,
            wgt::BufferUsages::UNIFORM | wgt::BufferUsages::COPY_DST,
        );
        buf.initialization_status.write().drain(0..64).for_each(drop);
        buf.mark_sealed_uniform_read();

        let mut bg = BindGroupStates::new();
        tex.in_bind_group.store(true, Ordering::Release);
        buf.in_bind_group.store(true, Ordering::Release);
        bg.views.insert_single(view, wgt::TextureUses::RESOURCE);
        bg.buffers.insert_single(buf.clone(), wgt::BufferUses::UNIFORM);
        bg.optimize();
        assert!(bg.is_zero_track_ready(ordered_buf, ordered_tex));

        let tex_epoch_before = device.sealed_texture_epoch.load(Ordering::Acquire);
        let buf_epoch_before = device.sealed_buffer_epoch.load(Ordering::Acquire);

        tex.destroy();
        buf.destroy();

        assert!(!tex.is_immutable_shader_read());
        assert!(!buf.is_sealed_uniform_read());
        assert!(device.sealed_texture_epoch.load(Ordering::Acquire) > tex_epoch_before);
        assert!(device.sealed_buffer_epoch.load(Ordering::Acquire) > buf_epoch_before);
        assert!(!bg.is_zero_track_ready(ordered_buf, ordered_tex));

        let snatch_guard = device.snatchable_lock.read();
        assert!(tex.check_destroyed(&snatch_guard).is_err());
        assert!(buf.check_destroyed(&snatch_guard).is_err());
    }
}
