//! An opt-in counting allocator, for tests that code makes no heap operation.
//!
//! Install it as the global allocator of the test binary and count in a test:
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
//! With it installed, [`TestApp::assert_steady`](crate::TestApp::assert_steady) also checks that a
//! steady frame makes no heap operation.
//!
//! A binary has one global allocator, and `framebind_android::app!` installs its own. Put the
//! counter in the tests of the crate that holds the app's UI, not in the `cdylib` with the `app!`
//! line.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

thread_local! {
    /// `Some(n)` while this thread counts. Const-initialised and without a destructor, so the
    /// allocator can read it without allocating.
    static COUNT: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Set by the allocator's first call.
static INSTALLED: AtomicBool = AtomicBool::new(false);

const NESTED: &str = "heap::count calls do not nest";

/// The heap operations of the first lock of a `std::sync::Mutex`, and again of dropping it after
/// that: 1 on Apple systems, where the standard library boxes the system's lock, and 0 elsewhere.
///
/// Add it to an exact count for each `Mutex` that the counted code locks for the first time and for
/// each it drops:
///
/// ```
/// use framebind_test::heap::MUTEX_BOX_OPS;
///
/// // 17 operations of its own. It locks one new `Mutex` and drops an older one.
/// const TAP_OPS: u64 = 17 + 2 * MUTEX_BOX_OPS;
/// # let _ = TAP_OPS;
/// ```
pub const MUTEX_BOX_OPS: u64 = if cfg!(target_vendor = "apple") { 1 } else { 0 };

const NOT_INSTALLED: &str =
    "framebind_test::heap::CountingAllocator is not this test binary's global allocator";

/// The system allocator, which also counts the heap operations of a thread while [`count`] runs on
/// it: allocations, reallocations and frees.
///
/// Tests that run in parallel do not see each other's operations, and work on other threads is not
/// counted.
pub struct CountingAllocator;

impl std::fmt::Debug for CountingAllocator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CountingAllocator")
    }
}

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
// returns its result. Counting touches only an atomic and a const-initialised thread-local `Cell`.
// It never allocates and cannot panic, so no method unwinds.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: the caller upholds the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: the caller upholds the contract of `alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump();
        // SAFETY: the caller upholds the contract of `realloc`, and every block of this allocator
        // comes from `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        bump();
        // SAFETY: the caller upholds the contract of `dealloc`, and every block of this allocator
        // comes from `System`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// Whether [`CountingAllocator`] is the global allocator of this binary.
pub fn is_installed() -> bool {
    INSTALLED.load(Ordering::Relaxed)
}

/// Ends the count on drop, so a panic in the counted code does not leave it on.
struct Counting;

impl Drop for Counting {
    fn drop(&mut self) {
        let _ = COUNT.try_with(|count| count.set(None));
    }
}

/// Runs `f` and returns its value with the number of heap operations this thread made meanwhile.
///
/// # Panics
///
/// When [`CountingAllocator`] is not the global allocator of this binary, and when this thread
/// already counts. [`TestApp::assert_steady`](crate::TestApp::assert_steady) counts too, so it
/// panics inside `f`.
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

/// [`count`], or a plain call without the allocator.
pub(crate) fn count_if_installed<R>(f: impl FnOnce() -> R) -> (R, Option<u64>) {
    if is_installed() {
        let (value, ops) = count(f);
        (value, Some(ops))
    } else {
        (f(), None)
    }
}
