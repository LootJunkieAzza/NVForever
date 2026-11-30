//! Buffer Trackers
//!
//! Buffers are represented by a single state for the whole resource,
//! a 16 bit bitflag of buffer usages. Because there is only ever
//! one subresource, they have no selector.

use alloc::{
    sync::{Arc, Weak},
    vec::Vec,
};

use hal::BufferBarrier;
use wgt::{strict_assert, strict_assert_eq, BufferUses};

use super::{PendingTransition, TrackerIndex};
use crate::{
    resource::{Buffer, Trackable},
    snatch::SnatchGuard,
    track::{
        invalid_resource_state, skip_barrier, ResourceMetadata, ResourceMetadataProvider,
        ResourceUsageCompatibilityError, ResourceUses,
    },
};

impl ResourceUses for BufferUses {
    const EXCLUSIVE: Self = Self::EXCLUSIVE;

    type Selector = ();

    fn bits(self) -> u16 {
        Self::bits(&self)
    }

    fn any_exclusive(self) -> bool {
        self.intersects(Self::EXCLUSIVE)
    }
}

/// Stores a bind group's buffers + their usages (within the bind group).
#[derive(Debug)]
pub(crate) struct BufferBindGroupState {
    buffers: Vec<(Arc<Buffer>, BufferUses)>,
    /// True when every buffer in this bind group is read-only (no exclusive write usage),
    /// allowing `BufferUsageScope::merge_bind_group` to memoize already-merged bind groups
    /// within the same pass [design/CP8 M-T02].
    all_read_only: bool,
    /// Buffers eligible for the shared shader-read path, sorted by tracker index.
    sealed_buffers: Option<Arc<[Arc<Buffer>]>>,
    sealed_uses: BufferUses,
}
impl BufferBindGroupState {
    pub fn new() -> Self {
        Self {
            buffers: Vec::new(),
            all_read_only: true,
            sealed_buffers: None,
            sealed_uses: BufferUses::empty(),
        }
    }

    /// Optimize the buffer bind group state by sorting it by ID.
    ///
    /// When this list of states is merged into a tracker, the memory
    /// accesses will be in a constant ascending order.
    pub(crate) fn optimize(&mut self) {
        self.buffers.sort_unstable_by_key(|(b, usage)| {
            (b.tracker_index(), Arc::as_ptr(b) as usize, usage.bits())
        });
        self.buffers
            .dedup_by(|a, b| !a.1.any_exclusive() && a.1 == b.1 && Arc::ptr_eq(&a.0, &b.0));
        self.all_read_only = self.buffers.iter().all(|(_, usage)| !usage.any_exclusive());
        self.sealed_uses = BufferUses::empty();
        let all_sealed = !self.buffers.is_empty()
            && self.buffers.iter().all(|(buffer, usage)| {
                self.sealed_uses |= *usage;
                !usage.is_empty() && *usage == buffer.sealed_read_usage()
            });
        if all_sealed {
            let mut list: Vec<Arc<Buffer>> =
                self.buffers.iter().map(|(b, _)| Arc::clone(b)).collect();
            list.dedup_by_key(|b| b.tracker_index());
            self.sealed_buffers = Some(Arc::from(list));
        } else {
            self.sealed_buffers = None;
        }
    }

    #[inline]
    pub(crate) fn try_sealed_buffers(
        &self,
        ordered_uses_mask: BufferUses,
    ) -> Option<&Arc<[Arc<Buffer>]>> {
        let buffers = self.sealed_buffers.as_ref()?;
        if ordered_uses_mask.contains(self.sealed_uses)
            && buffers.iter().all(|b| b.is_sealed_uniform_read())
        {
            Some(buffers)
        } else {
            None
        }
    }

    #[allow(dead_code)]
    #[inline]
    pub(crate) fn is_zero_track_ready(&self, ordered_uses_mask: BufferUses) -> bool {
        self.buffers.is_empty() || self.try_sealed_buffers(ordered_uses_mask).is_some()
    }

    /// Returns an iterator over the tracked buffers. May contain duplicates.
    pub fn used_resources(&self) -> impl Iterator<Item = &Arc<Buffer>> {
        self.buffers.iter().map(|(b, _)| b)
    }

    /// Adds the given resource with the given state.
    pub fn insert_single(&mut self, buffer: Arc<Buffer>, state: BufferUses) {
        if state.any_exclusive() {
            self.all_read_only = false;
        }
        self.buffers.push((buffer, state));
    }
}

/// Stores all buffer state within a single usage scope.
#[derive(Debug)]
pub(crate) struct BufferUsageScope {
    state: Vec<BufferUses>,
    metadata: ResourceMetadata<Arc<Buffer>>,
    ordered_uses_mask: BufferUses,
    /// Read-only `BufferBindGroupState` pointers already validated & merged into this scope
    /// [design/CP8 M-T02]. Cleared on `clear()` and `remove_usage()`.
    seen_bind_groups: crate::FastHashSet<usize>,
    /// Sealed shader-read bind groups skipped from
    /// per-buffer scope tracking [design/CP9 M-A01].
    sealed_groups: Vec<Arc<[Arc<Buffer>]>>,
}

impl Default for BufferUsageScope {
    fn default() -> Self {
        Self {
            state: Vec::new(),
            metadata: ResourceMetadata::new(),
            ordered_uses_mask: BufferUses::empty(),
            seen_bind_groups: crate::FastHashSet::default(),
            sealed_groups: Vec::new(),
        }
    }
}

impl BufferUsageScope {
    fn tracker_assert_in_bounds(&self, index: usize) {
        strict_assert!(index < self.state.len());
        self.metadata.tracker_assert_in_bounds(index);
    }
    pub fn clear(&mut self) {
        // Keep `state` length intact so pooled `BufferUsageScope::set_size` avoids
        // re-zeroing the entire device buffer array on every pass; `state[i]` is
        // only read when `metadata.owned[i]` is set, and `insert` overwrites it.
        self.metadata.clear();
        self.seen_bind_groups.clear();
        self.sealed_groups.clear();
    }

    /// Sets the size of all the vectors inside the tracker.
    ///
    /// Must be called with the highest possible Buffer ID before
    /// all unsafe functions are called.
    pub fn set_size(&mut self, size: usize) {
        if size > self.state.len() {
            self.state.resize(size, BufferUses::empty());
        } else if size < self.state.len() {
            self.state.truncate(size);
        }
        self.metadata.set_size(size);
    }

    pub fn set_ordered_uses_mask(&mut self, ordered_uses_mask: BufferUses) {
        self.ordered_uses_mask = ordered_uses_mask;
    }

    /// Extend the vectors to let the given index be valid.
    fn allow_index(&mut self, index: usize) {
        if index >= self.state.len() {
            self.set_size(index + 1);
        }
    }

    /// Merge the list of buffer states in the given bind group into this usage scope.
    ///
    /// If any of the resulting states is invalid, stops the merge and returns a usage
    /// conflict with the details of the invalid state.
    ///
    /// Because bind groups do not check if the union of all their states is valid,
    /// this method is allowed to return Err on the first bind group bound.
    ///
    /// # Safety
    ///
    /// [`Self::set_size`] must be called with the maximum possible Buffer ID before this
    /// method is called.
    pub unsafe fn merge_bind_group(
        &mut self,
        bind_group: &BufferBindGroupState,
    ) -> Result<(), ResourceUsageCompatibilityError> {
        let bg_ptr = core::ptr::from_ref(bind_group) as usize;
        if bind_group.all_read_only && self.seen_bind_groups.contains(&bg_ptr) {
            return Ok(());
        }
        unsafe { self.merge_bind_group_unique(bind_group, false)? };
        if bind_group.all_read_only {
            self.seen_bind_groups.insert(bg_ptr);
        }

        Ok(())
    }

    /// Like [`Self::merge_bind_group`] when the caller (`pass.rs` `merged_bind_groups`)
    /// has already deduplicated `bind_group` within the active render pass [design/CP8 M-T02].
    ///
    /// With `borrow_resources`, the encoder must own the entire bind group until
    /// the scope is promoted and cleared.
    pub unsafe fn merge_bind_group_unique(
        &mut self,
        bind_group: &BufferBindGroupState,
        borrow_resources: bool,
    ) -> Result<(), ResourceUsageCompatibilityError> {
        if let Some(sealed) = bind_group.try_sealed_buffers(self.ordered_uses_mask) {
            return self.merge_sealed_group(sealed);
        }
        for &(ref resource, state) in bind_group.buffers.iter() {
            self.materialize_if_tracked(resource, state)?;
            let index = resource.tracker_index().as_usize();

            unsafe {
                self.insert_or_merge(
                    index as _,
                    index,
                    BufferStateProvider::Direct { state },
                    if borrow_resources {
                        ResourceMetadataProvider::PassBorrow { resource }
                    } else {
                        ResourceMetadataProvider::Direct { resource }
                    },
                )?
            };
        }

        Ok(())
    }

    fn merge_sealed_group(
        &mut self,
        group: &Arc<[Arc<Buffer>]>,
    ) -> Result<(), ResourceUsageCompatibilityError> {
        if group.iter().any(|b| self.metadata.contains(b.tracker_index().as_usize())) {
            for buffer in group.iter() {
                self.merge_single(buffer, buffer.sealed_read_usage())?;
            }
        } else if !self.sealed_groups.iter().any(|existing| Arc::ptr_eq(existing, group)) {
            self.sealed_groups.push(group.clone());
        }
        Ok(())
    }

    fn materialize_if_tracked(
        &mut self,
        buffer: &Buffer,
        usage: BufferUses,
    ) -> Result<(), ResourceUsageCompatibilityError> {
        let read_usage = buffer.sealed_read_usage();
        let index = buffer.tracker_index();
        if !read_usage.is_empty() && usage != read_usage && self.sealed_groups.iter().any(|group| {
            group.binary_search_by_key(&index, |b| b.tracker_index()).is_ok()
        }) {
            for group in core::mem::take(&mut self.sealed_groups) {
                for buffer in group.iter() {
                    self.merge_single(buffer, buffer.sealed_read_usage())?;
                }
            }
        }
        Ok(())
    }

    /// Merge the list of buffer states in the given usage scope into this UsageScope.
    ///
    /// If any of the resulting states is invalid, stops the merge and returns a usage
    /// conflict with the details of the invalid state.
    ///
    /// If the given tracker uses IDs higher than the length of internal vectors,
    /// the vectors will be extended. A call to set_size is not needed.
    pub fn merge_usage_scope(
        &mut self,
        scope: &Self,
    ) -> Result<(), ResourceUsageCompatibilityError> {
        let incoming_size = scope.state.len();
        if incoming_size > self.state.len() {
            self.set_size(incoming_size);
        }

        for index in scope.metadata.owned_indices() {
            let buffer = unsafe { scope.metadata.get_resource_unchecked(index) };
            self.merge_single(buffer, scope.state[index])?;
        }
        for group in &scope.sealed_groups {
            self.merge_sealed_group(group)?;
        }

        Ok(())
    }

    /// Merge a single state into the UsageScope.
    ///
    /// If the resulting state is invalid, returns a usage
    /// conflict with the details of the invalid state.
    ///
    /// If the ID is higher than the length of internal vectors,
    /// the vectors will be extended. A call to set_size is not needed.
    pub fn merge_single(
        &mut self,
        buffer: &Arc<Buffer>,
        new_state: BufferUses,
    ) -> Result<(), ResourceUsageCompatibilityError> {
        self.materialize_if_tracked(buffer, new_state)?;
        let index = buffer.tracker_index().as_usize();

        self.allow_index(index);

        self.tracker_assert_in_bounds(index);

        unsafe {
            self.insert_or_merge(
                index as _,
                index,
                BufferStateProvider::Direct { state: new_state },
                ResourceMetadataProvider::Direct { resource: buffer },
            )?;
        }

        Ok(())
    }

    /// Does an insertion operation if the index isn't tracked
    /// in the current metadata, otherwise merges the given state
    /// with the current state. If the merging would cause
    /// a conflict, returns that usage conflict.
    ///
    /// # Safety
    ///
    /// Indexes must be valid indexes into all arrays passed in
    /// to this function, either directly or via metadata or provider structs.
    #[inline(always)]
    unsafe fn insert_or_merge(
        &mut self,
        index32: u32,
        index: usize,
        state_provider: BufferStateProvider<'_>,
        metadata_provider: ResourceMetadataProvider<'_, Arc<Buffer>>,
    ) -> Result<(), ResourceUsageCompatibilityError> {
        let currently_owned = unsafe { self.metadata.contains_unchecked(index) };

        if !currently_owned {
            unsafe {
                insert(
                    None,
                    &mut self.state,
                    &mut self.metadata,
                    index,
                    state_provider,
                    None,
                    metadata_provider,
                )
            };
            return Ok(());
        }

        unsafe {
            merge(
                &mut self.state,
                index32,
                index,
                state_provider,
                metadata_provider,
            )
        }
    }

    /// Removes the indicated usage from the scope.
    ///
    /// Note that multiple uses of the same type get merged. It is only
    /// safe to remove a usage if you are certain you aren't going to
    /// erase another usage you don't know about.
    pub fn remove_usage(&mut self, buffer: &Buffer, usage: BufferUses) {
        self.seen_bind_groups.clear();
        let index = buffer.tracker_index().as_usize();
        if self.metadata.contains(index) {
            // SAFETY: If the buffer is part of this usage scope, then the index
            // is in range.
            unsafe {
                *self.state.get_unchecked_mut(index) &= !usage;
            }
        }
    }
}

/// Stores all buffer state within a command buffer.
pub(crate) struct BufferTracker {
    start: Vec<BufferUses>,
    end: Vec<BufferUses>,

    metadata: ResourceMetadata<Arc<Buffer>>,

    temp: Vec<PendingTransition<BufferUses>>,

    ordered_uses_mask: BufferUses,

    /// Shader-read bind-group buffer slices deferred from pass
    /// scopes for O(1) submit-time epoch validation [design/CP9 M-A01].
    sealed_groups: Vec<Arc<[Arc<Buffer>]>>,

    /// A potentially sealed buffer used outside its shader-read state forces
    /// deferred groups to materialize so intra-encoder barriers stay exact.
    has_unsealed_usage: bool,
}

impl BufferTracker {
    pub fn new(ordered_uses_mask: BufferUses) -> Self {
        Self {
            start: Vec::new(),
            end: Vec::new(),

            metadata: ResourceMetadata::new(),

            temp: Vec::new(),

            ordered_uses_mask,

            sealed_groups: Vec::new(),
            has_unsealed_usage: false,
        }
    }

    fn tracker_assert_in_bounds(&self, index: usize) {
        strict_assert!(index < self.start.len());
        strict_assert!(index < self.end.len());
        self.metadata.tracker_assert_in_bounds(index);
    }

    pub fn clear(&mut self) {
        self.metadata.clear();
        self.temp.clear();
        self.sealed_groups.clear();
        self.has_unsealed_usage = false;
    }

    pub fn has_backing_capacity(&self) -> bool {
        self.start.capacity() > 0
    }

    /// Sets the size of all the vectors inside the tracker.
    ///
    /// Must be called with the highest possible Buffer ID before
    /// all unsafe functions are called.
    pub fn set_size(&mut self, size: usize) {
        if size > self.start.len() {
            self.start.resize(size, BufferUses::empty());
            self.end.resize(size, BufferUses::empty());
        } else if size < self.start.len() {
            self.start.truncate(size);
            self.end.truncate(size);
        }

        self.metadata.set_size(size);
    }

    /// Extend the vectors to let the given index be valid.
    fn allow_index(&mut self, index: usize) {
        if index >= self.start.len() {
            self.set_size(index + 1);
        }
    }

    /// Returns true if the given buffer is tracked.
    pub fn contains(&self, buffer: &Buffer) -> bool {
        let index = buffer.tracker_index();
        self.metadata.contains(index.as_usize())
            || self.sealed_groups.iter().any(|group| {
                group
                    .binary_search_by_key(&index, |b| b.tracker_index())
                    .is_ok()
            })
    }

    fn materialize_sealed_slice(&mut self, buffers: &[Arc<Buffer>]) {
        for buf in buffers {
            let index = buf.tracker_index().as_usize();
            self.allow_index(index);
            self.tracker_assert_in_bounds(index);
            unsafe {
                self.insert_or_barrier_update(
                    index,
                    BufferStateProvider::Direct {
                        state: buf.sealed_read_usage(),
                    },
                    None,
                    ResourceMetadataProvider::Direct { resource: buf },
                );
            }
        }
    }

    fn materialize_sealed_groups(&mut self) {
        let groups = core::mem::take(&mut self.sealed_groups);
        for group in groups {
            self.materialize_sealed_slice(&group);
        }
    }

    fn record_sealed_group(&mut self, group: &Arc<[Arc<Buffer>]>) {
        if self.has_unsealed_usage {
            self.materialize_sealed_slice(group);
        } else if !self
            .sealed_groups
            .iter()
            .any(|existing| Arc::ptr_eq(existing, group))
        {
            self.sealed_groups.push(Arc::clone(group));
        }
    }

    /// Returns a list of all buffers tracked.
    pub fn used_resources(&self) -> impl Iterator<Item = &Arc<Buffer>> + '_ {
        self.metadata.owned_resources()
    }

    /// Drains all currently pending transitions.
    pub fn drain_transitions<'a, 'b: 'a>(
        &'b mut self,
        snatch_guard: &'a SnatchGuard<'a>,
    ) -> impl Iterator<Item = BufferBarrier<'a, dyn hal::DynBuffer>> {
        let buffer_barriers = self.temp.drain(..).map(|pending| {
            let buf = unsafe { self.metadata.get_resource_unchecked(pending.id as _) };
            pending.into_hal(buf, snatch_guard)
        });
        buffer_barriers
    }

    fn note_unsealed_use(&mut self, buffer: &Buffer, state: BufferUses) {
        if buffer.immutable_uniform && state != buffer.sealed_read_usage() {
            self.has_unsealed_usage = true;
            if !self.sealed_groups.is_empty() {
                self.materialize_sealed_groups();
            }
        }
    }

    /// Sets the state of a single buffer.
    ///
    /// If a transition is needed to get the buffer into the given state, that transition
    /// is returned. No more than one transition is needed.
    ///
    /// If the ID is higher than the length of internal vectors,
    /// the vectors will be extended. A call to set_size is not needed.
    pub fn set_single(
        &mut self,
        buffer: &Arc<Buffer>,
        state: BufferUses,
    ) -> Option<PendingTransition<BufferUses>> {
        self.note_unsealed_use(buffer, state);
        let index: usize = buffer.tracker_index().as_usize();

        self.allow_index(index);

        self.tracker_assert_in_bounds(index);

        unsafe {
            self.insert_or_barrier_update(
                index,
                BufferStateProvider::Direct { state },
                None,
                ResourceMetadataProvider::Direct { resource: buffer },
            )
        };

        strict_assert!(self.temp.len() <= 1);

        self.temp.pop()
    }

    /// Sets the given state for all buffers in the given tracker.
    ///
    /// If a transition is needed to get the buffers into the needed state,
    /// those transitions are stored within the tracker. A subsequent
    /// call to [`Self::drain_transitions`] is needed to get those transitions.
    ///
    /// If the ID is higher than the length of internal vectors,
    /// the vectors will be extended. A call to set_size is not needed.
    pub fn set_from_tracker(&mut self, tracker: &Self) {
        let incoming_size = tracker.start.len();
        if incoming_size > self.start.len() {
            self.set_size(incoming_size);
        }

        if tracker.has_unsealed_usage {
            self.has_unsealed_usage = true;
            if !self.sealed_groups.is_empty() {
                self.materialize_sealed_groups();
            }
        }
        for group in &tracker.sealed_groups {
            self.record_sealed_group(group);
        }

        for index in tracker.metadata.owned_indices() {
            self.tracker_assert_in_bounds(index);
            tracker.tracker_assert_in_bounds(index);
            unsafe {
                self.insert_or_barrier_update(
                    index,
                    BufferStateProvider::Indirect {
                        state: &tracker.start,
                    },
                    Some(BufferStateProvider::Indirect {
                        state: &tracker.end,
                    }),
                    ResourceMetadataProvider::Indirect {
                        metadata: &tracker.metadata,
                    },
                )
            }
        }
    }

    /// Sets the given state for all buffers in the given UsageScope.
    ///
    /// If a transition is needed to get the buffers into the needed state,
    /// those transitions are stored within the tracker. A subsequent
    /// call to [`Self::drain_transitions`] is needed to get those transitions.
    ///
    /// If the ID is higher than the length of internal vectors,
    /// the vectors will be extended. A call to set_size is not needed.
    pub fn set_from_usage_scope(&mut self, scope: &BufferUsageScope) {
        let incoming_size = scope.state.len();
        if incoming_size > self.start.len() {
            self.set_size(incoming_size);
        }

        for index in scope.metadata.owned_indices() {
            let buffer = unsafe { scope.metadata.get_resource_unchecked(index) };
            self.note_unsealed_use(buffer, scope.state[index]);
        }
        for group in &scope.sealed_groups {
            self.record_sealed_group(group);
        }

        for index in scope.metadata.owned_indices() {
            self.tracker_assert_in_bounds(index);
            scope.tracker_assert_in_bounds(index);
            unsafe {
                self.insert_or_barrier_update(
                    index,
                    BufferStateProvider::Indirect {
                        state: &scope.state,
                    },
                    None,
                    ResourceMetadataProvider::Indirect {
                        metadata: &scope.metadata,
                    },
                )
            }
        }
    }

    /// Iterates through all buffers in the given bind group and adopts
    /// the state given for those buffers in the UsageScope. It also
    /// removes all touched buffers from the usage scope.
    ///
    /// If a transition is needed to get the buffers into the needed state,
    /// those transitions are stored within the tracker. A subsequent
    /// call to [`Self::drain_transitions`] is needed to get those transitions.
    ///
    /// This is a really funky method used by Compute Passes to generate
    /// barriers after a call to dispatch without needing to iterate
    /// over all elements in the usage scope. We use each the
    /// a given iterator of ids as a source of which IDs to look at.
    /// All the IDs must have first been added to the usage scope.
    ///
    /// # Panics
    ///
    /// If a resource identified by `index_source` is not found in the usage
    /// scope.
    pub fn set_and_remove_bind_group_from_usage_scope_sparse(
        &mut self,
        scope: &mut BufferUsageScope,
        bind_group: &BufferBindGroupState,
    ) {
        if let Some(sealed) = bind_group.sealed_buffers.as_ref() {
            if let Some(pos) = scope
                .sealed_groups
                .iter()
                .position(|group| Arc::ptr_eq(group, sealed))
            {
                let group = scope.sealed_groups.swap_remove(pos);
                self.record_sealed_group(&group);
                return;
            }
        }
        self.set_and_remove_from_usage_scope_sparse(
            scope,
            bind_group.used_resources().map(|b| b.tracker_index()),
        );
    }

    pub fn set_and_remove_from_usage_scope_sparse(
        &mut self,
        scope: &mut BufferUsageScope,
        index_source: impl IntoIterator<Item = TrackerIndex>,
    ) {
        let incoming_size = scope.state.len();
        if incoming_size > self.start.len() {
            self.set_size(incoming_size);
        }

        for index in index_source {
            let index = index.as_usize();

            scope.tracker_assert_in_bounds(index);

            if unsafe { !scope.metadata.contains_unchecked(index) } {
                continue;
            }

            let buffer = unsafe { scope.metadata.get_resource_unchecked(index) };
            self.note_unsealed_use(buffer, scope.state[index]);

            // SAFETY: we checked that the index is in bounds for the scope, and
            // called `set_size` to ensure it is valid for `self`.
            unsafe {
                self.insert_or_barrier_update(
                    index,
                    BufferStateProvider::Indirect {
                        state: &scope.state,
                    },
                    None,
                    ResourceMetadataProvider::Indirect {
                        metadata: &scope.metadata,
                    },
                )
            };

            unsafe { scope.metadata.remove(index) };
        }
    }

    /// If the resource isn't tracked
    /// - Inserts the given resource.
    /// - Uses the `start_state_provider` to populate `start_states`
    /// - Uses either `end_state_provider` or `start_state_provider`
    ///   to populate `current_states`.
    ///
    /// If the resource is tracked
    /// - Inserts barriers from the state in `current_states`
    ///   to the state provided by `start_state_provider`.
    /// - Updates the `current_states` with either the state from
    ///   `end_state_provider` or `start_state_provider`.
    ///
    /// Any barriers are added to the barrier vector.
    ///
    /// # Safety
    ///
    /// Indexes must be valid indexes into all arrays passed in
    /// to this function, either directly or via metadata or provider structs.
    #[inline(always)]
    unsafe fn insert_or_barrier_update(
        &mut self,
        index: usize,
        start_state_provider: BufferStateProvider<'_>,
        end_state_provider: Option<BufferStateProvider<'_>>,
        metadata_provider: ResourceMetadataProvider<'_, Arc<Buffer>>,
    ) {
        let currently_owned = unsafe { self.metadata.contains_unchecked(index) };

        if !currently_owned {
            unsafe {
                insert(
                    Some(&mut self.start),
                    &mut self.end,
                    &mut self.metadata,
                    index,
                    start_state_provider,
                    end_state_provider,
                    metadata_provider,
                )
            };
            return;
        }

        let update_state_provider =
            end_state_provider.unwrap_or_else(|| start_state_provider.clone());
        unsafe {
            barrier(
                &mut self.end,
                index,
                start_state_provider,
                &mut self.temp,
                self.ordered_uses_mask,
            )
        };

        unsafe { update(&mut self.end, index, update_state_provider) };
    }
}

/// Stores all buffer state within a device.
pub(crate) struct DeviceBufferTracker {
    current_states: Vec<BufferUses>,
    metadata: ResourceMetadata<Weak<Buffer>>,
    temp: Vec<PendingTransition<BufferUses>>,
    ordered_uses_mask: BufferUses,
}

impl DeviceBufferTracker {
    pub fn new(ordered_uses_mask: BufferUses) -> Self {
        Self {
            current_states: Vec::new(),
            metadata: ResourceMetadata::new(),
            temp: Vec::new(),
            ordered_uses_mask,
        }
    }

    fn tracker_assert_in_bounds(&self, index: usize) {
        strict_assert!(index < self.current_states.len());
        self.metadata.tracker_assert_in_bounds(index);
    }

    /// Extend the vectors to let the given index be valid.
    fn allow_index(&mut self, index: usize) {
        if index >= self.current_states.len() {
            self.current_states.resize(index + 1, BufferUses::empty());
            self.metadata.set_size(index + 1);
        }
    }

    /// Returns a list of all buffers tracked.
    pub fn used_resources(&self) -> impl Iterator<Item = &Weak<Buffer>> + '_ {
        self.metadata.owned_resources()
    }

    /// Inserts a single buffer and its state into the resource tracker.
    ///
    /// If the resource already exists in the tracker, it will be overwritten.
    pub fn insert_single(&mut self, buffer: &Arc<Buffer>, state: BufferUses) {
        let index = buffer.tracker_index().as_usize();

        self.allow_index(index);

        self.tracker_assert_in_bounds(index);

        unsafe {
            insert(
                None,
                &mut self.current_states,
                &mut self.metadata,
                index,
                BufferStateProvider::Direct { state },
                None,
                ResourceMetadataProvider::Direct {
                    resource: &Arc::downgrade(buffer),
                },
            )
        }
    }

    /// Sets the state of a single buffer.
    ///
    /// If a transition is needed to get the buffer into the given state, that transition
    /// is returned. No more than one transition is needed.
    pub fn set_single(
        &mut self,
        buffer: &Arc<Buffer>,
        state: BufferUses,
    ) -> Option<PendingTransition<BufferUses>> {
        let index: usize = buffer.tracker_index().as_usize();

        self.tracker_assert_in_bounds(index);

        let start_state_provider = BufferStateProvider::Direct { state };

        unsafe {
            barrier(
                &mut self.current_states,
                index,
                start_state_provider.clone(),
                &mut self.temp,
                self.ordered_uses_mask,
            )
        };
        unsafe { update(&mut self.current_states, index, start_state_provider) };
        if buffer.immutable_uniform {
            if state == buffer.sealed_read_usage() {
                buffer.mark_sealed_uniform_read();
            } else {
                buffer.invalidate_sealed_uniform_read();
            }
        }

        strict_assert!(self.temp.len() <= 1);

        self.temp.pop()
    }

    /// Sets the given state for all buffers in the given tracker.
    ///
    /// If a transition is needed to get the buffers into the needed state,
    /// those transitions are returned.
    pub fn set_from_tracker_and_drain_transitions<'a, 'b: 'a>(
        &'a mut self,
        tracker: &'a BufferTracker,
        snatch_guard: &'b SnatchGuard<'b>,
    ) -> impl Iterator<Item = BufferBarrier<'a, dyn hal::DynBuffer>> {
        for index in tracker.metadata.owned_indices() {
            self.tracker_assert_in_bounds(index);

            let start_state_provider = BufferStateProvider::Indirect {
                state: &tracker.start,
            };
            let end_state_provider = BufferStateProvider::Indirect {
                state: &tracker.end,
            };
            unsafe {
                let buf = tracker.metadata.get_resource_unchecked(index);
                barrier(
                    &mut self.current_states,
                    index,
                    start_state_provider,
                    &mut self.temp,
                    self.ordered_uses_mask,
                );
                update(&mut self.current_states, index, end_state_provider);
                if buf.immutable_uniform {
                    if *self.current_states.get_unchecked(index) == buf.sealed_read_usage() {
                        buf.mark_sealed_uniform_read();
                    } else {
                        buf.invalidate_sealed_uniform_read();
                    }
                }
            }
        }

        let mut sealed_barriers = Vec::new();
        if !tracker.sealed_groups.is_empty() {
            let mut sealed_pending = Vec::new();
            for group in &tracker.sealed_groups {
                for buf in group.iter() {
                    let usage = buf.sealed_read_usage();
                    let index = buf.tracker_index().as_usize();
                    self.tracker_assert_in_bounds(index);
                    unsafe {
                        if self.ordered_uses_mask.contains(usage)
                            && *self.current_states.get_unchecked(index) == usage
                        {
                            continue;
                        }
                        let provider = BufferStateProvider::Direct { state: usage };
                        barrier(
                            &mut self.current_states,
                            index,
                            provider.clone(),
                            &mut sealed_pending,
                            self.ordered_uses_mask,
                        );
                        update(&mut self.current_states, index, provider);
                        buf.mark_sealed_uniform_read();
                    }
                    for pending in sealed_pending.drain(..) {
                        sealed_barriers.push(pending.into_hal(buf, snatch_guard));
                    }
                }
            }
        }

        self.temp
            .drain(..)
            .map(|pending| {
                let buf = unsafe { tracker.metadata.get_resource_unchecked(pending.id as _) };
                pending.into_hal(buf, snatch_guard)
            })
            .chain(sealed_barriers)
    }
}

/// Source of Buffer State.
#[derive(Debug, Clone)]
enum BufferStateProvider<'a> {
    /// Get a state that was provided directly.
    Direct { state: BufferUses },
    /// Get a state from an an array of states.
    Indirect { state: &'a [BufferUses] },
}
impl BufferStateProvider<'_> {
    /// Gets the state from the provider, given a resource ID index.
    ///
    /// # Safety
    ///
    /// Index must be in bounds for the indirect source iff this is in the indirect state.
    #[inline(always)]
    unsafe fn get_state(&self, index: usize) -> BufferUses {
        match *self {
            BufferStateProvider::Direct { state } => state,
            BufferStateProvider::Indirect { state } => {
                strict_assert!(index < state.len());
                *unsafe { state.get_unchecked(index) }
            }
        }
    }
}

#[inline(always)]
unsafe fn insert<T: Clone>(
    start_states: Option<&mut [BufferUses]>,
    current_states: &mut [BufferUses],
    resource_metadata: &mut ResourceMetadata<T>,
    index: usize,
    start_state_provider: BufferStateProvider<'_>,
    end_state_provider: Option<BufferStateProvider<'_>>,
    metadata_provider: ResourceMetadataProvider<'_, T>,
) {
    let new_start_state = unsafe { start_state_provider.get_state(index) };
    let new_end_state =
        end_state_provider.map_or(new_start_state, |p| unsafe { p.get_state(index) });

    // This should only ever happen with a wgpu bug, but let's just double
    // check that resource states don't have any conflicts.
    strict_assert_eq!(invalid_resource_state(new_start_state), false);
    strict_assert_eq!(invalid_resource_state(new_end_state), false);

    unsafe {
        if let Some(&mut ref mut start_state) = start_states {
            *start_state.get_unchecked_mut(index) = new_start_state;
        }
        *current_states.get_unchecked_mut(index) = new_end_state;

        metadata_provider.insert_into(resource_metadata, index);
    }
}

#[inline(always)]
unsafe fn merge(
    current_states: &mut [BufferUses],
    _index32: u32,
    index: usize,
    state_provider: BufferStateProvider<'_>,
    metadata_provider: ResourceMetadataProvider<'_, Arc<Buffer>>,
) -> Result<(), ResourceUsageCompatibilityError> {
    let current_state = unsafe { current_states.get_unchecked_mut(index) };
    let new_state = unsafe { state_provider.get_state(index) };

    let merged_state = *current_state | new_state;

    if invalid_resource_state(merged_state) {
        return Err(ResourceUsageCompatibilityError::from_buffer(
            unsafe { metadata_provider.get(index) },
            *current_state,
            new_state,
        ));
    }

    *current_state = merged_state;

    Ok(())
}

#[inline(always)]
unsafe fn barrier(
    current_states: &mut [BufferUses],
    index: usize,
    state_provider: BufferStateProvider<'_>,
    barriers: &mut Vec<PendingTransition<BufferUses>>,
    ordered_uses_mask: BufferUses,
) {
    let current_state = unsafe { *current_states.get_unchecked(index) };
    let new_state = unsafe { state_provider.get_state(index) };

    if skip_barrier(current_state, ordered_uses_mask, new_state) {
        return;
    }

    barriers.push(PendingTransition {
        id: index as _,
        selector: (),
        usage: hal::StateTransition {
            from: current_state,
            to: new_state,
        },
    });
}

#[inline(always)]
unsafe fn update(
    current_states: &mut [BufferUses],
    index: usize,
    state_provider: BufferStateProvider<'_>,
) {
    let current_state = unsafe { current_states.get_unchecked_mut(index) };
    let new_state = unsafe { state_provider.get_state(index) };

    *current_state = new_state;
}
