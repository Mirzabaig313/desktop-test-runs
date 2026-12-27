//! An allocator that keeps the largest sum of the live blocks of each thread. The memory test and
//! the fuzz target `image_decode` compile this file.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    /// The bytes of this thread's live blocks, and the most there were since [`peak_of`] began.
    /// Const-initialised without a destructor, so the allocator reads them without allocating.
    static LIVE: Cell<i64> = const { Cell::new(0) };
    static PEAK: Cell<i64> = const { Cell::new(0) };
}

/// The system's allocator, counted for each thread.
struct Counted;

fn count(change: i64) {
    let _ = LIVE.try_with(|live| {
        live.set(live.get() + change);
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(live.get())));
    });
}

// SAFETY: every method hands the caller's arguments to the system allocator and returns its answer,
// so the system allocator's guarantees hold. `realloc` keeps the trait's default, which makes the
// new block before it frees the old one, the most a growing vector ever holds. Counting touches
// const-initialised thread-locals only: it never allocates and never unwinds.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as i64);
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as i64);
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        count(-(layout.size() as i64));
        // SAFETY: the caller upholds `GlobalAlloc::dealloc`'s contract.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static COUNTED: Counted = Counted;

/// The bytes of this thread's live blocks.
pub(crate) fn live() -> i64 {
    LIVE.get()
}

/// What `step` answers, and the most bytes it held at once beyond what lived before it.
pub(crate) fn peak_of<T>(step: impl FnOnce() -> T) -> (T, u64) {
    let before = LIVE.get();
    PEAK.set(before);
    let answer = step();
    (answer, (PEAK.get() - before) as u64)
}
