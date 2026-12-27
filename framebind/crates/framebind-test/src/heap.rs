//! An opt-in counting allocator, for tests that pin "this makes no heap operation" (rule 11).
//!
//! Install it as the global allocator of the test binary, in the test crate's root or under
//! `#[cfg(test)]` in its `lib.rs`, and count in a test:
//!
//! ```
//! use framebind_test::heap::{CountingAllocator, count};
//!
//! #[global_allocator]
//! static HEAP: CountingAllocator = CountingAllocator;
//!
//! // In an app's test, the closure is `|| app.frame(now_ns)`.
//! let (vec, ops) = count(|| Vec::<u8>::with_capacity(1));
//! assert_eq!((vec.capacity(), ops), (1, 1));
//! ```
//!
//! [`TestApp::assert_steady`](crate::TestApp::assert_steady) then also asserts that each steady
//! frame counts 0.
//!
//! A binary holds one global allocator, and `framebind_android::app!` installs its own
//! (`ZeroOnFree`): put the counter in the test binary of the app's UI crate (an `rlib`), not in
//! the `cdylib` that holds the `app!` line.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

thread_local! {
    /// `Some(n)` while this thread counts. Const-initialised and without a destructor, so
    /// reading it from inside the allocator never allocates.
    static COUNT: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Set by the allocator's first call: it tells [`count`] that the allocator is this binary's.
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// What `count` panics with when it is called inside another `count`.
const NESTED: &str = "heap::count calls do not nest";

/// The heap operations of the first lock of a `std::sync::Mutex`, and again of its drop once it
/// was locked: 1 on Apple systems, where the standard library boxes the system's lock at its
/// first use, and 0 on the others.
///
/// An exact count recorded on one system holds on all of them with this constant added for each
/// `Mutex` the counted code locks for the first time and for each one it drops:
///
/// ```
/// use framebind_test::heap::MUTEX_BOX_OPS;
///
/// // 17 operations of its own; it makes and locks one `Mutex` and drops an older one.
/// const TAP_OPS: u64 = 17 + 2 * MUTEX_BOX_OPS;
/// # let _ = TAP_OPS;
/// ```
pub const MUTEX_BOX_OPS: u64 = if cfg!(target_vendor = "apple") { 1 } else { 0 };

const NOT_INSTALLED: &str =
    "framebind_test::heap::CountingAllocator is not this test binary's global allocator";

/// A global allocator that wraps the system's and counts the heap operations the calling thread
/// makes while [`count`] runs: allocations, zeroed allocations, reallocations and frees.
///
/// Counting is per thread, so tests that run in parallel do not see each other's operations, and
/// it needs no lock. The UI thread is the thread rule 11 is about; work on other threads (a
/// `spawn` job) is not counted.
pub struct CountingAllocator;

impl std::fmt::Debug for CountingAllocator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CountingAllocator")
    }
}

/// Counts one operation on this thread, if it is counting.
fn bump() {
    if !INSTALLED.load(Ordering::Relaxed) {
        INSTALLED.store(true, Ordering::Relaxed);
    }
    // `try_with`: the allocator also runs while a thread's locals are being torn down.
    let _ = COUNT.try_with(|count| {
        if let Some(n) = count.get() {
            // Wrapping, so counting can never panic inside the allocator.
            count.set(Some(n.wrapping_add(1)));
        }
    });
}

// SAFETY: every method counts, then calls the system allocator with the caller's arguments and
// returns its result unchanged, so the system allocator's guarantees hold for this one. The
// counting touches only a const-initialised thread-local `Cell` and an atomic, never allocates,
// and cannot panic (the count wraps, `try_with` does not unwind), so `GlobalAlloc`'s duty that
// its methods do not unwind holds.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract, and `layout` is passed on
        // as given.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract, and `layout` is
        // passed on as given.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump();
        // SAFETY: the caller upholds `GlobalAlloc::realloc`'s contract: `ptr` came from this
        // allocator with `layout`. This allocator's `alloc` and `alloc_zeroed` return only
        // `System`'s pointers, so `ptr` is one of `System`'s, and the arguments are passed on as
        // given.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        bump();
        // SAFETY: the caller upholds `GlobalAlloc::dealloc`'s contract: `ptr` came from this
        // allocator with `layout`. This allocator's `alloc` and `alloc_zeroed` return only
        // `System`'s pointers, so `ptr` is one of `System`'s, and the arguments are passed on as
        // given.
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// Whether [`CountingAllocator`] is this binary's global allocator: it has served a call.
pub fn is_installed() -> bool {
    INSTALLED.load(Ordering::Relaxed)
}

/// Ends the count of this thread when dropped, so a panic in the counted code leaves none
/// running.
struct Counting;

impl Drop for Counting {
    fn drop(&mut self) {
        let _ = COUNT.try_with(|count| count.set(None));
    }
}

/// Runs `f` and returns its value with the number of heap operations this thread made while it
/// ran. A closure that does nothing counts 0, and `Vec::with_capacity(1)` counts 1.
///
/// # Panics
///
/// When [`CountingAllocator`] is not the global allocator of this binary, so a test cannot pass
/// by measuring nothing, and when this thread already counts: calls do not nest (a `count`
/// around [`TestApp::assert_steady`](crate::TestApp::assert_steady), which counts too, panics).
pub fn count<R>(f: impl FnOnce() -> R) -> (R, u64) {
    assert!(is_installed(), "{NOT_INSTALLED}");
    assert!(COUNT.with(|count| count.get()).is_none(), "{NESTED}");
    COUNT.with(|count| count.set(Some(0)));
    let _ends = Counting;
    let value = f();
    let ops = COUNT
        .with(|count| count.replace(None))
        .expect("the count was started above and only this call ends it");
    (value, ops)
}

/// [`count`] when the allocator is installed, and the plain call when it is not: what
/// `assert_steady` uses.
pub(crate) fn count_if_installed<R>(f: impl FnOnce() -> R) -> (R, Option<u64>) {
    if is_installed() {
        let (value, ops) = count(f);
        (value, Some(ops))
    } else {
        (f(), None)
    }
}
