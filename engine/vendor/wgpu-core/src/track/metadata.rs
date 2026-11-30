//! The `ResourceMetadata` type.

use alloc::vec::Vec;
use core::ptr::NonNull;

use wgt::strict_assert;

/// A pass can borrow the reference already kept by its encoder's bind group.
#[derive(Debug, Clone, Copy)]
pub(super) struct PassResource<T>(NonNull<T>);

// SAFETY: The pointer addresses immutable storage in an encoder-owned bind group.
// Its use is restricted to the pass that owns the encoder.
unsafe impl<T: Sync> Send for PassResource<T> {}
unsafe impl<T: Sync> Sync for PassResource<T> {}

#[derive(Debug, Clone)]
enum ResourceSlot<T> {
    Owned(T),
    Borrowed(PassResource<T>),
}

impl<T> ResourceSlot<T> {
    fn get(&self) -> &T {
        match self {
            Self::Owned(resource) => resource,
            // SAFETY: Only a pass can insert a borrow, and its encoder retains
            // the immutable bind group through scope promotion and clear.
            Self::Borrowed(resource) => unsafe { resource.0.as_ref() },
        }
    }
}

/// Compact L1-friendly open-addressed pointer set for pass-local bind-group
/// deduplication [design/CP9 M-A01]. Avoids heap allocation for typical passes
/// (`<= 64` unique bind groups) and clears in a few nanoseconds.
#[derive(Debug)]
pub(crate) struct CompactPtrSet {
    inline: [usize; 64],
    len: u8,
    overflow: Option<crate::FastHashSet<usize>>,
}

impl Default for CompactPtrSet {
    fn default() -> Self {
        Self {
            inline: [0; 64],
            len: 0,
            overflow: None,
        }
    }
}

impl CompactPtrSet {
    #[inline]
    pub(crate) fn insert(&mut self, ptr: usize) -> bool {
        debug_assert!(ptr != 0);
        if let Some(overflow) = self.overflow.as_mut() {
            return overflow.insert(ptr);
        }
        let len = self.len as usize;
        // Fast linear scan over L1-resident inline slice (<= 64 pointers = 8 cache lines).
        for &existing in &self.inline[..len] {
            if existing == ptr {
                return false;
            }
        }
        if len < self.inline.len() {
            self.inline[len] = ptr;
            self.len = (len + 1) as u8;
            return true;
        }
        let mut set = crate::FastHashSet::with_capacity_and_hasher(128, Default::default());
        for &existing in &self.inline {
            set.insert(existing);
        }
        let inserted = set.insert(ptr);
        self.overflow = Some(set);
        inserted
    }

    #[allow(dead_code)]
    #[inline]
    pub(crate) fn contains(&self, ptr: usize) -> bool {
        if let Some(overflow) = self.overflow.as_ref() {
            return overflow.contains(&ptr);
        }
        self.inline[..self.len as usize].contains(&ptr)
    }

    #[allow(dead_code)]
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.len = 0;
        if let Some(overflow) = self.overflow.as_mut() {
            overflow.clear();
        }
    }
}

/// A set of resources, holding a `T` (e.g. `Arc<Texture>` or `Arc<Buffer>`) for each member.
///
/// [design/CP8 M-T03 / CP9 M-A01] Uses a flat `Vec<u64>` word bitset plus a
/// tiny-scope inline index list (`<= SPARSE_INLINE_CAP` mutable bindings, typical
/// once static resources use `zero_track`) falling back cleanly to `touched_words`
/// for large scopes with zero overflow cliff.
const SPARSE_INLINE_CAP: usize = 32;

#[derive(Debug)]
pub(super) struct ResourceMetadata<T: Clone> {
    /// Logical resource index capacity (`== resources.len()`).
    size: usize,

    /// Bit `i` is set iff resource `i` is currently a member.
    owned: Vec<u64>,

    /// A vector holding clones of members' `T`s.
    resources: Vec<Option<ResourceSlot<T>>>,

    /// Distinct word indices in `owned` touched since the last `clear()`.
    touched_words: Vec<usize>,
    /// A word can become empty and get another insertion before `clear()`.
    word_touched: Vec<bool>,
    /// Compact inline index list for tiny pass scopes (`<= SPARSE_INLINE_CAP`).
    inline_indices: [u32; SPARSE_INLINE_CAP],
    inline_len: u8,
    inline_overflowed: bool,
}

impl<T: Clone> ResourceMetadata<T> {
    pub(super) fn new() -> Self {
        Self {
            size: 0,
            owned: Vec::new(),
            resources: Vec::new(),
            touched_words: Vec::new(),
            word_touched: Vec::new(),
            inline_indices: [0; SPARSE_INLINE_CAP],
            inline_len: 0,
            inline_overflowed: false,
        }
    }

    pub(super) fn set_size(&mut self, size: usize) {
        let words = size.div_ceil(64);
        if size > self.resources.len() {
            self.resources.resize(size, None);
            if words > self.owned.len() {
                self.owned.resize(words, 0);
                self.word_touched.resize(words, false);
            }
        } else if size < self.resources.len() {
            self.resources.truncate(size);
            self.owned.truncate(words);
            self.word_touched.truncate(words);
            if let Some(last) = self.owned.last_mut() {
                let rem = size & 63;
                if rem != 0 {
                    *last &= (1u64 << rem) - 1;
                }
            }
            self.touched_words.retain(|&w| w < words);
            self.inline_overflowed = true;
        }
        self.size = size;
    }

    pub(super) fn clear(&mut self) {
        if !self.inline_overflowed {
            let len = self.inline_len as usize;
            for i in 0..len {
                let index = self.inline_indices[i] as usize;
                let word_idx = index >> 6;
                if word_idx < self.owned.len() {
                    // SAFETY: bounds checked above.
                    unsafe {
                        *self.owned.get_unchecked_mut(word_idx) = 0;
                        *self.word_touched.get_unchecked_mut(word_idx) = false;
                    }
                }
                if index < self.resources.len() {
                    // SAFETY: bounds checked above.
                    unsafe {
                        *self.resources.get_unchecked_mut(index) = None;
                    }
                }
            }
            self.touched_words.clear();
            self.inline_len = 0;
            return;
        }
        for word_idx in self.touched_words.drain(..) {
            if word_idx >= self.owned.len() {
                continue;
            }
            self.word_touched[word_idx] = false;
            // SAFETY: `word_idx < self.owned.len()`.
            let mut word = unsafe {
                let slot = self.owned.get_unchecked_mut(word_idx);
                let w = *slot;
                *slot = 0;
                w
            };
            let base = word_idx * 64;
            while word != 0 {
                let tz = word.trailing_zeros() as usize;
                word &= word - 1;
                let index = base + tz;
                if index < self.resources.len() {
                    // SAFETY: `index < self.resources.len()`.
                    unsafe {
                        *self.resources.get_unchecked_mut(index) = None;
                    }
                }
            }
        }
        self.inline_len = 0;
        self.inline_overflowed = false;
    }

    /// Ensures a given index is in bounds for all arrays and does
    /// sanity checks of the presence of a refcount.
    ///
    /// In release mode this function is completely empty and is removed.
    pub(super) fn tracker_assert_in_bounds(&self, index: usize) {
        strict_assert!(index < self.size);
        strict_assert!(index < self.resources.len());
        strict_assert!(if self.contains(index) {
            self.resources[index].is_some()
        } else {
            true
        });
    }

    /// Returns true if the tracker owns no resources.
    pub(super) fn is_empty(&self) -> bool {
        self.touched_words
            .iter()
            .all(|&w| w >= self.owned.len() || self.owned[w] == 0)
    }

    /// Returns true if the set contains the resource with the given index.
    #[inline(always)]
    pub(super) fn contains(&self, index: usize) -> bool {
        if index >= self.size {
            return false;
        }
        let word = index >> 6;
        let bit = 1u64 << (index & 63);
        (self.owned[word] & bit) != 0
    }

    /// Returns true if the set contains the resource with the given index.
    ///
    /// # Safety
    ///
    /// The given `index` must be in bounds for this `ResourceMetadata`'s
    /// existing tables. See `tracker_assert_in_bounds`.
    #[inline(always)]
    pub(super) unsafe fn contains_unchecked(&self, index: usize) -> bool {
        let word = index >> 6;
        let bit = 1u64 << (index & 63);
        (unsafe { *self.owned.get_unchecked(word) } & bit) != 0
    }

    /// Insert a resource into the set.
    ///
    /// Add the resource with the given index, epoch, and reference count to the
    /// set.
    ///
    /// Returns a reference to the newly inserted resource.
    /// (This allows avoiding a clone/reference count increase in many cases.)
    ///
    /// # Safety
    ///
    /// The given `index` must be in bounds for this `ResourceMetadata`'s
    /// existing tables. See `tracker_assert_in_bounds`.
    #[inline(always)]
    pub(super) unsafe fn insert(&mut self, index: usize, resource: T) -> &T {
        unsafe { self.insert_slot(index, ResourceSlot::Owned(resource)).get() }
    }

    unsafe fn insert_slot(&mut self, index: usize, resource: ResourceSlot<T>) -> &ResourceSlot<T> {
        let word_idx = index >> 6;
        let bit = 1u64 << (index & 63);
        let word = unsafe { self.owned.get_unchecked_mut(word_idx) };
        let was_present = (*word & bit) != 0;
        if *word == 0 && !self.word_touched[word_idx] {
            self.touched_words.push(word_idx);
            self.word_touched[word_idx] = true;
        }
        *word |= bit;
        if !was_present && !self.inline_overflowed {
            let len = self.inline_len as usize;
            if len < SPARSE_INLINE_CAP && index <= u32::MAX as usize {
                self.inline_indices[len] = index as u32;
                self.inline_len = (len + 1) as u8;
            } else {
                self.inline_overflowed = true;
            }
        }
        let resource_dst = unsafe { self.resources.get_unchecked_mut(index) };
        resource_dst.insert(resource)
    }

    /// Get the resource with the given index.
    ///
    /// # Safety
    ///
    /// The given `index` must be in bounds for this `ResourceMetadata`'s
    /// existing tables. See `tracker_assert_in_bounds`.
    #[inline(always)]
    pub(super) unsafe fn get_resource_unchecked(&self, index: usize) -> &T {
        unsafe {
            self.resources
                .get_unchecked(index)
                .as_ref()
                .unwrap_unchecked()
                .get()
        }
    }

    /// Returns an iterator over the resources owned by `self`.
    pub(super) fn owned_resources(&self) -> impl Iterator<Item = &T> + '_ {
        if self.size > 0 {
            self.tracker_assert_in_bounds(self.size - 1);
        }
        self.owned_indices().map(move |index| {
            let resource = unsafe { self.resources.get_unchecked(index) };
            resource.as_ref().unwrap().get()
        })
    }

    /// Returns an iterator over the indices of all resources owned by `self`.
    pub(super) fn owned_indices(&self) -> OwnedIndices<'_> {
        OwnedIndices {
            touched_words: self.touched_words.iter(),
            owned: &self.owned,
            word: 0,
            base: 0,
            size: self.size,
        }
    }

    /// Remove the resource with the given index from the set.
    pub(super) unsafe fn remove(&mut self, index: usize) {
        unsafe {
            *self.resources.get_unchecked_mut(index) = None;
            let word = self.owned.get_unchecked_mut(index >> 6);
            *word &= !(1u64 << (index & 63));
        }
    }
}

pub(super) struct OwnedIndices<'a> {
    touched_words: core::slice::Iter<'a, usize>,
    owned: &'a [u64],
    word: u64,
    base: usize,
    size: usize,
}

impl Iterator for OwnedIndices<'_> {
    type Item = usize;

    #[inline(always)]
    fn next(&mut self) -> Option<usize> {
        loop {
            if self.word != 0 {
                let tz = self.word.trailing_zeros() as usize;
                self.word &= self.word - 1;
                let idx = self.base + tz;
                if idx < self.size {
                    return Some(idx);
                }
                self.word = 0;
            }
            let &word_idx = self.touched_words.next()?;
            if word_idx < self.owned.len() {
                let w = self.owned[word_idx];
                if w != 0 {
                    self.word = w;
                    self.base = word_idx * 64;
                }
            }
        }
    }
}

/// A source of resource metadata.
///
/// This is used to abstract over the various places
/// trackers can get new resource metadata from.
pub(super) enum ResourceMetadataProvider<'a, T: Clone> {
    /// Comes directly from explicit values.
    Direct { resource: &'a T },
    /// Valid through the pass via the encoder's ownership of the entire bind group.
    PassBorrow { resource: &'a T },
    /// Comes from another metadata tracker.
    Indirect { metadata: &'a ResourceMetadata<T> },
}
impl<T: Clone> ResourceMetadataProvider<'_, T> {
    /// The index must be valid. For `PassBorrow`, the encoder must own the
    /// source bind group until the recipient scope is promoted and cleared.
    #[inline(always)]
    pub(super) unsafe fn insert_into(&self, metadata: &mut ResourceMetadata<T>, index: usize) {
        match self {
            Self::PassBorrow { resource } => {
                let slot = ResourceSlot::Borrowed(PassResource(NonNull::from(*resource)));
                unsafe { metadata.insert_slot(index, slot) };
            }
            _ => {
                let resource = unsafe { self.get(index) };
                unsafe { metadata.insert(index, resource.clone()) };
            }
        }
    }

    /// Get a reference to the resource from this.
    ///
    /// # Safety
    ///
    /// - The index must be in bounds of the metadata tracker if this uses an indirect source.
    #[inline(always)]
    pub(super) unsafe fn get(&self, index: usize) -> &T {
        match self {
            Self::Direct { resource } | Self::PassBorrow { resource } => resource,
            Self::Indirect { metadata } => {
                metadata.tracker_assert_in_bounds(index);
                unsafe { metadata.get_resource_unchecked(index) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ResourceMetadata;

    #[test]
    fn pass_borrow_clones_only_when_promoted() {
        use alloc::sync::Arc;
        use super::ResourceMetadataProvider;

        let resource = Arc::new(42);
        let mut pass = ResourceMetadata::new();
        pass.set_size(1);
        let mut encoder = ResourceMetadata::new();
        encoder.set_size(1);

        unsafe {
            ResourceMetadataProvider::PassBorrow { resource: &resource }
                .insert_into(&mut pass, 0);
            assert_eq!(Arc::strong_count(&resource), 1);
            ResourceMetadataProvider::Indirect { metadata: &pass }
                .insert_into(&mut encoder, 0);
            assert!(Arc::ptr_eq(encoder.get_resource_unchecked(0), &resource));
        }

        assert_eq!(Arc::strong_count(&resource), 2);
        pass.clear();
        assert_eq!(Arc::strong_count(&resource), 2);
        encoder.clear();
        assert_eq!(Arc::strong_count(&resource), 1);
    }

    #[test]
    fn reinserting_into_an_emptied_word_visits_each_resource_once() {
        let mut metadata = ResourceMetadata::new();
        metadata.set_size(128);
        for _ in 0..100 {
            unsafe {
                metadata.insert(65, 1);
                metadata.remove(65);
            }
        }
        unsafe { metadata.insert(66, 2) };
        assert_eq!(metadata.owned_indices().collect::<alloc::vec::Vec<_>>(), [66]);
        metadata.clear();
        assert!(metadata.is_empty());
        unsafe { metadata.insert(65, 3) };
        assert_eq!(metadata.owned_indices().collect::<alloc::vec::Vec<_>>(), [65]);
    }

    #[test]
    fn compact_ptr_set_handles_inline_and_overflow() {
        use super::CompactPtrSet;

        let mut set = CompactPtrSet::default();
        for i in 1..=64usize {
            assert!(set.insert(i * 16));
            assert!(!set.insert(i * 16));
            assert!(set.contains(i * 16));
        }
        assert!(set.overflow.is_none());
        // 65th distinct pointer promotes seamlessly to overflow hash set.
        assert!(set.insert(65 * 16));
        assert!(set.overflow.is_some());
        assert!(!set.insert(16));
        assert!(!set.insert(65 * 16));
        assert!(set.contains(32));
        assert!(set.contains(65 * 16));
        set.clear();
        assert!(!set.contains(16));
        assert!(!set.contains(65 * 16));
        assert!(set.insert(16));
    }

    #[test]
    fn inline_sparse_clear_and_overflow_transition_preserve_exact_membership() {
        let mut metadata = ResourceMetadata::new();
        metadata.set_size(256);

        // Small scope (<= 32): stays on inline fast clear path.
        for i in [0usize, 13, 63, 64, 129, 255] {
            unsafe { metadata.insert(i, i) };
        }
        assert!(!metadata.inline_overflowed);
        metadata.clear();
        assert!(metadata.is_empty());
        for i in [0usize, 13, 63, 64, 129, 255] {
            assert!(!metadata.contains(i));
        }

        // Large scope (> 32): transitions cleanly to touched_words path and resets on clear.
        for i in 0..80usize {
            unsafe { metadata.insert(i * 3, i) };
        }
        assert!(metadata.inline_overflowed);
        assert_eq!(metadata.owned_indices().count(), 80);
        metadata.clear();
        assert!(metadata.is_empty());
        assert!(!metadata.inline_overflowed);
        unsafe { metadata.insert(7, 99) };
        assert_eq!(metadata.owned_indices().collect::<alloc::vec::Vec<_>>(), [7]);
    }
}
