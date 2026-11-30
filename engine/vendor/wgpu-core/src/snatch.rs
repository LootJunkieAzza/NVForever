use core::{
    cell::UnsafeCell,
    fmt,
    mem::ManuallyDrop,
    sync::atomic::{AtomicU64, Ordering},
};

use crate::lock::{rank, RankData, RwLock, RwLockReadGuard, RwLockWriteGuard};
use crate::resource::DestructibleResourceState;

/// A guard that provides read access to snatchable data.
pub struct SnatchGuard<'a> {
    guard: RwLockReadGuard<'a, ()>,
    generation: u64,
}
/// A guard that allows snatching the snatchable data.
pub struct ExclusiveSnatchGuard<'a>(#[expect(dead_code)] RwLockWriteGuard<'a, ()>);

/// A value that is mostly immutable but can be "snatched" if we need to destroy
/// it early.
///
/// In order to safely access the underlying data, the device's global snatchable
/// lock must be taken. To guarantee it, methods take a read or write guard of that
/// special lock.
pub struct SnatchableInner<T> {
    value: UnsafeCell<T>,
}

pub type Snatchable<T> = SnatchableInner<Option<T>>;

impl<T> Snatchable<T> {
    pub fn new(val: T) -> Self {
        SnatchableInner {
            value: UnsafeCell::new(Some(val)),
        }
    }

    #[allow(dead_code)]
    pub fn empty() -> Self {
        SnatchableInner {
            value: UnsafeCell::new(None),
        }
    }

    /// Get read access to the value. Requires a the snatchable lock's read guard.
    pub fn get<'a>(&'a self, _guard: &'a SnatchGuard) -> Option<&'a T> {
        unsafe { (*self.value.get()).as_ref() }
    }

    /// Take the value. Requires a the snatchable lock's write guard.
    pub fn snatch(&self, _guard: &mut ExclusiveSnatchGuard) -> Option<T> {
        unsafe { (*self.value.get()).take() }
    }

    /// Take the value without a guard. This can only be used with exclusive access
    /// to self, so it does not require locking.
    ///
    /// Typically useful in a drop implementation.
    pub fn take(&mut self) -> Option<T> {
        self.value.get_mut().take()
    }
}

// Can't safely print the contents of a snatchable object without holding
// the lock.
impl<T> fmt::Debug for SnatchableInner<T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "<snatchable>")
    }
}

unsafe impl<T> Sync for SnatchableInner<T> {}

/// A value that is mostly immutable but can be "snatched" if we need to destroy
/// it early.
///
/// In order to safely access the underlying data, the device's global snatchable
/// lock must be taken. To guarantee it, methods take a read or write guard of that
/// special lock.
pub type Snatchable2<T> = SnatchableInner<DestructibleResourceState<T>>;

impl<T> Snatchable2<T> {
    pub fn new(val: T) -> Self {
        SnatchableInner {
            value: UnsafeCell::new(DestructibleResourceState::Valid(val)),
        }
    }

    pub fn invalid() -> Self {
        SnatchableInner {
            value: UnsafeCell::new(DestructibleResourceState::Invalid),
        }
    }

    /// Get read access to the value. Requires a the snatchable lock's read guard.
    pub fn get<'a>(&'a self, _guard: &'a SnatchGuard) -> DestructibleResourceState<&'a T> {
        unsafe { (*self.value.get()).as_ref() }
    }

    /// Take the value. Requires a the snatchable lock's write guard.
    pub fn snatch(&self, _guard: &mut ExclusiveSnatchGuard) -> DestructibleResourceState<T> {
        unsafe { (*self.value.get()).take() }
    }

    /// Take the value without a guard. This can only be used with exclusive access
    /// to self, so it does not require locking.
    ///
    /// Typically useful in a drop implementation.
    pub fn take(&mut self) -> DestructibleResourceState<T> {
        self.value.get_mut().take()
    }
}

use trace::LockTrace;
#[cfg(all(debug_assertions, feature = "std"))]
mod trace {
    use core::{cell::Cell, fmt, panic::Location};
    use std::{backtrace::Backtrace, thread};

    pub(super) struct LockTrace {
        purpose: &'static str,
        caller: &'static Location<'static>,
        backtrace: Backtrace,
    }

    impl fmt::Display for LockTrace {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(
                f,
                "a {} lock at {}\n{}",
                self.purpose, self.caller, self.backtrace
            )
        }
    }

    impl LockTrace {
        #[track_caller]
        pub(super) fn enter(purpose: &'static str) {
            let new = LockTrace {
                purpose,
                caller: Location::caller(),
                backtrace: Backtrace::capture(),
            };

            if let Some(prev) = SNATCH_LOCK_TRACE.take() {
                let current = thread::current();
                let name = current.name().unwrap_or("<unnamed>");
                panic!(
                    "thread '{name}' attempted to acquire a snatch lock recursively.\n\
                 - Currently trying to acquire {new}\n\
                 - Previously acquired {prev}",
                );
            } else {
                SNATCH_LOCK_TRACE.set(Some(new));
            }
        }

        pub(super) fn exit() {
            SNATCH_LOCK_TRACE.take();
        }
    }

    std::thread_local! {
        static SNATCH_LOCK_TRACE: Cell<Option<LockTrace>> = const { Cell::new(None) };
    }
}
#[cfg(not(all(debug_assertions, feature = "std")))]
mod trace {
    pub(super) struct LockTrace {
        _private: (),
    }

    impl LockTrace {
        pub(super) fn enter(_purpose: &'static str) {}
        pub(super) fn exit() {}
    }
}

#[cfg(test)]
pub(crate) mod test_rendezvous {
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Condvar, Mutex};

    #[derive(Default)]
    struct State {
        bind_paused: bool,
        destroy_reached: bool,
        bind_paused_hits: usize,
        destroy_observed_paused_and_unbound: usize,
        contended_attempts: usize,
    }

    /// Test-only rendezvous installed on a `SnatchLock` to deterministically
    /// overlap `Device::create_bind_group` (while holding its snatch read guard
    /// right before publishing `in_bind_group`) with `Buffer::destroy` /
    /// `Texture::destroy` right before acquiring the exclusive snatch write lock.
    pub(crate) struct BindDestroyRendezvous {
        state: Mutex<State>,
        cv: Condvar,
    }

    impl BindDestroyRendezvous {
        pub(crate) fn new() -> Arc<Self> {
            Arc::new(Self {
                state: Mutex::new(State::default()),
                cv: Condvar::new(),
            })
        }

        pub(crate) fn pause_before_marker_publish(&self) {
            let mut s = self.state.lock().unwrap();
            s.bind_paused = true;
            s.bind_paused_hits += 1;
            self.cv.notify_all();
            while !s.destroy_reached {
                s = self.cv.wait(s).unwrap();
            }
            s.bind_paused = false;
        }

        pub(crate) fn wait_until_bind_paused(&self) {
            let mut s = self.state.lock().unwrap();
            while !s.bind_paused {
                s = self.cv.wait(s).unwrap();
            }
        }

        pub(crate) fn notify_before_destroy_exclusive_snatch(
            &self,
            bound: &AtomicBool,
            contended: bool,
        ) {
            let mut s = self.state.lock().unwrap();
            if s.bind_paused && !bound.load(Ordering::Acquire) {
                s.destroy_observed_paused_and_unbound += 1;
                if contended {
                    s.contended_attempts += 1;
                }
            }
            s.destroy_reached = true;
            self.cv.notify_all();
        }

        pub(crate) fn counts(&self) -> (usize, usize, usize) {
            let s = self.state.lock().unwrap();
            (
                s.bind_paused_hits,
                s.destroy_observed_paused_and_unbound,
                s.contended_attempts,
            )
        }
    }
}

/// A Device-global lock for all snatchable data.
pub struct SnatchLock {
    lock: RwLock<()>,
    /// Monotonic counter bumped under the exclusive write lock whenever any
    /// resource on the device may be snatched/destroyed. Starts at 1 so `0`
    /// can represent "never validated".
    generation: AtomicU64,
    #[cfg(test)]
    test_rendezvous:
        std::sync::Mutex<Option<alloc::sync::Arc<test_rendezvous::BindDestroyRendezvous>>>,
}

impl SnatchLock {
    /// The safety of `Snatchable::get` and `Snatchable::snatch` rely on their using of the
    /// right SnatchLock (the one associated to the same device). This method is unsafe
    /// to force force sers to think twice about creating a SnatchLock. The only place this
    /// method should be called is when creating the device.
    pub unsafe fn new(rank: rank::LockRank) -> Self {
        SnatchLock {
            lock: RwLock::new(rank, ()),
            generation: AtomicU64::new(1),
            #[cfg(test)]
            test_rendezvous: std::sync::Mutex::new(None),
        }
    }

    #[cfg(test)]
    pub(crate) fn install_test_rendezvous(
        &self,
        rendezvous: alloc::sync::Arc<test_rendezvous::BindDestroyRendezvous>,
    ) {
        *self.test_rendezvous.lock().unwrap() = Some(rendezvous);
    }

    #[cfg(test)]
    pub(crate) fn clear_test_rendezvous(&self) {
        *self.test_rendezvous.lock().unwrap() = None;
    }

    #[cfg(test)]
    pub(crate) fn test_before_bind_group_marker_publish(&self) {
        let hook = self.test_rendezvous.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook.pause_before_marker_publish();
        }
    }

    #[cfg(test)]
    pub(crate) fn test_before_destroy_exclusive_snatch(
        &self,
        bound: &core::sync::atomic::AtomicBool,
    ) {
        let hook = self.test_rendezvous.lock().unwrap().clone();
        if let Some(hook) = hook {
            let contended = self.lock.try_write().is_none();
            hook.notify_before_destroy_exclusive_snatch(bound, contended);
        }
    }

    /// Request read access to snatchable resources.
    #[track_caller]
    pub fn read(&self) -> SnatchGuard<'_> {
        LockTrace::enter("read");
        let guard = self.lock.read();
        let generation = self.generation.load(Ordering::Relaxed);
        SnatchGuard { guard, generation }
    }

    /// Request write access to snatchable resources, invalidating cached
    /// `BindGroup::try_raw` validations on this device.
    ///
    /// This should only be called when a resource needs to be snatched. This has
    /// a high risk of causing lock contention if called concurrently with other
    /// wgpu work.
    #[track_caller]
    pub fn write(&self) -> ExclusiveSnatchGuard<'_> {
        LockTrace::enter("write");
        let guard = self.lock.write();
        self.generation.fetch_add(1, Ordering::Relaxed);
        ExclusiveSnatchGuard(guard)
    }

    /// Test the first-binding marker only after all prior read guards have left.
    /// Bind-group creation publishes the marker before releasing its read guard.
    #[track_caller]
    pub(crate) fn write_for_binding(&self, bound: &core::sync::atomic::AtomicBool) -> ExclusiveSnatchGuard<'_> {
        let guard = self.write_without_bind_group_invalidation();
        if bound.load(Ordering::Relaxed) {
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
        guard
    }

    /// Request write access to snatchable resources when the caller has proven
    /// that no live `BindGroup` references the resource being snatched (e.g. a
    /// swapchain surface texture or transient buffer never placed in a bind group).
    #[track_caller]
    pub fn write_without_bind_group_invalidation(&self) -> ExclusiveSnatchGuard<'_> {
        LockTrace::enter("write");
        ExclusiveSnatchGuard(self.lock.write())
    }

    #[track_caller]
    pub unsafe fn force_unlock_read(&self, data: RankData) {
        // This is unsafe because it can cause deadlocks if the lock is held.
        // It should only be used in very specific cases, like when a resource
        // needs to be snatched in a panic handler.
        LockTrace::exit();
        unsafe { self.lock.force_unlock_read(data) };
    }
}

impl SnatchGuard<'_> {
    /// Device snatch generation observed while holding this read guard.
    /// No resource on the device can be snatched while this guard is held,
    /// and any prior snatch bumped the generation under the write lock.
    #[inline]
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Forget the guard, leaving the lock in a locked state with no guard.
    ///
    /// This is equivalent to `std::mem::forget`, but preserves the information about the lock
    /// rank.
    pub fn forget(this: Self) -> RankData {
        // Cancel the drop implementation of the current guard.
        let manually_drop = ManuallyDrop::new(this);

        // As we are unable to destructure out of this guard due to the drop implementation,
        // so we manually read the inner value.
        // SAFETY: This is safe because we never access the original guard again.
        let inner_guard = unsafe { core::ptr::read(&manually_drop.guard) };

        RwLockReadGuard::forget(inner_guard)
    }
}

impl Drop for SnatchGuard<'_> {
    fn drop(&mut self) {
        LockTrace::exit();
    }
}

impl Drop for ExclusiveSnatchGuard<'_> {
    fn drop(&mut self) {
        LockTrace::exit();
    }
}
