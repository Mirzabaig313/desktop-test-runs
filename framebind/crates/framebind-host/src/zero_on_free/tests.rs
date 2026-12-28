//! The recording inner allocator copies each block inside its `dealloc`, before it is freed, so no
//! test reads freed memory.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::ZeroOnFree;
use super::huge_pages::{HUGE_PAGE_BYTES, MIN_BLOCK_BYTES, whole_pages};
use crate::testing::WAIT;

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;

/// A block as the inner allocator received it.
struct Freed {
    ptr: usize,
    layout: Layout,
    bytes: Vec<u8>,
}

/// Passes every call to `System` and records it.
#[derive(Default)]
struct Recording {
    allocs: Mutex<Vec<Layout>>,
    zeroed_allocs: AtomicUsize,
    reallocs: AtomicUsize,
    freed: Mutex<Vec<Freed>>,
    /// Makes the next `alloc` return null.
    fail_next_alloc: AtomicBool,
}

fn lock<T>(record: &Mutex<T>) -> MutexGuard<'_, T> {
    record.lock().unwrap_or_else(PoisonError::into_inner)
}

// SAFETY: every block comes from `System` with the caller's layout and goes back with it. A block
// is only read inside `dealloc`, while it is still allocated. The records allocate from the test
// binary's own allocator, never from this one.
unsafe impl GlobalAlloc for Recording {
    /// # Safety
    ///
    /// The contract of `GlobalAlloc::alloc`.
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        lock(&self.allocs).push(layout);
        if self.fail_next_alloc.swap(false, Ordering::SeqCst) {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller upholds the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }

    /// # Safety
    ///
    /// The contract of `GlobalAlloc::alloc_zeroed`.
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        self.zeroed_allocs.fetch_add(1, Ordering::SeqCst);
        // SAFETY: the caller upholds the contract of `alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    /// # Safety
    ///
    /// The contract of `GlobalAlloc::realloc`.
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        self.reallocs.fetch_add(1, Ordering::SeqCst);
        // SAFETY: the caller upholds the contract of `realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    /// # Safety
    ///
    /// The contract of `GlobalAlloc::dealloc`, and every byte of the block is initialised. The
    /// tests fill their blocks, and `ZeroOnFree` writes zeros before this call.
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: a live block of `layout.size()` initialised bytes, by this function's contract.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, layout.size()) }.to_vec();
        lock(&self.freed).push(Freed {
            ptr: ptr as usize,
            layout,
            bytes,
        });
        // SAFETY: the caller upholds the contract of `dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn layout(size: usize, align: usize) -> Layout {
    Layout::from_size_align(size, align).expect("a valid test layout")
}

/// Never zero, and different by position, so that a copy or a wipe of the wrong range shows.
fn pattern(i: usize) -> u8 {
    (i % 251) as u8 + 1
}

fn filled(alloc: &ZeroOnFree<Recording>, layout: Layout) -> *mut u8 {
    // SAFETY: the test layouts have a non-zero size.
    let ptr = unsafe { alloc.alloc(layout) };
    assert!(
        !ptr.is_null(),
        "the system allocator has room for a test block"
    );
    // SAFETY: the live block just allocated, which is not null.
    unsafe { fill(ptr, layout.size()) };
    ptr
}

/// Writes [`pattern`] to the first `len` bytes.
///
/// # Safety
///
/// `ptr` is valid for writes of `len` bytes.
unsafe fn fill(ptr: *mut u8, len: usize) {
    for i in 0..len {
        // SAFETY: `i < len`, by this function's contract.
        unsafe { ptr.add(i).write(pattern(i)) };
    }
}

/// # Safety
///
/// `ptr` is valid for reads of `len` initialised bytes.
unsafe fn holds_pattern(ptr: *const u8, len: usize) -> bool {
    // SAFETY: by this function's contract.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    bytes.iter().enumerate().all(|(i, &b)| b == pattern(i))
}

fn assert_all_zero(freed: &Freed) {
    assert_eq!(freed.bytes.len(), freed.layout.size());
    assert!(
        freed.bytes.iter().all(|&b| b == 0),
        "every byte of the {}-byte block was zero when the inner free received it",
        freed.layout.size()
    );
}

fn only_freed(alloc: &ZeroOnFree<Recording>) -> MutexGuard<'_, Vec<Freed>> {
    let freed = lock(&alloc.inner.freed);
    assert_eq!(freed.len(), 1, "one inner free");
    freed
}

fn check_realloc(old: Layout, new_size: usize) {
    let alloc = ZeroOnFree::new(Recording::default());
    let ptr = filled(&alloc, old);

    // SAFETY: `ptr` was allocated by `alloc` with `old`, and callers pass a small non-zero size.
    let moved = unsafe { alloc.realloc(ptr, old, new_size) };

    assert!(!moved.is_null());
    // SAFETY: `moved` is live with `new_size` bytes, and `realloc` copied this many initialised
    // ones.
    let copied = unsafe { holds_pattern(moved, old.size().min(new_size)) };
    assert!(copied, "the old bytes were copied");
    {
        let freed = only_freed(&alloc);
        assert_eq!(freed[0].ptr, ptr as usize, "the old block was freed");
        assert_eq!(freed[0].layout, old, "with its own layout, tail included");
        assert_all_zero(&freed[0]);
    }
    assert_eq!(alloc.inner.reallocs.load(Ordering::SeqCst), 0);
    // SAFETY: `moved` is a live block of `new_size` bytes.
    unsafe { fill(moved, new_size) };
    // SAFETY: `moved` is live with the old alignment and the new size.
    unsafe { alloc.dealloc(moved, layout(new_size, old.align())) };
}

fn check_dealloc(block: Layout) {
    let alloc = ZeroOnFree::new(Recording::default());
    let ptr = filled(&alloc, block);

    // SAFETY: `ptr` was allocated by `alloc` with `block`.
    unsafe { alloc.dealloc(ptr, block) };

    let freed = only_freed(&alloc);
    assert_eq!(freed[0].ptr, ptr as usize);
    assert_eq!(freed[0].layout, block, "freed with its own layout");
    assert_all_zero(&freed[0]);
}

#[test]
fn dealloc_zeroes_every_byte_before_the_inner_free() {
    check_dealloc(layout(300, 8));
}

#[test]
fn blocks_of_64_kib_and_1_mib_are_wiped_in_full() {
    check_dealloc(layout(64 * KIB, 16));
    check_dealloc(layout(MIB, 16));
}

#[test]
fn a_one_byte_block_is_wiped() {
    check_dealloc(layout(1, 1));
}

#[test]
fn a_block_of_alignment_one_and_odd_size_is_wiped_and_reallocated() {
    check_dealloc(layout(777, 1));
    check_realloc(layout(777, 1), 333);
}

#[test]
fn realloc_growing_copies_then_zeroes_and_frees_the_old_block() {
    check_realloc(layout(64, 8), 200);
}

#[test]
fn realloc_shrinking_copies_the_prefix_and_zeroes_all_of_the_old_block() {
    check_realloc(layout(200, 8), 50);
}

#[test]
fn a_large_grow_copies_everything_and_wipes_the_old_block() {
    check_realloc(layout(64 * KIB, 16), MIB);
}

#[test]
fn a_large_shrink_copies_the_prefix_and_wipes_all_of_the_old_block() {
    check_realloc(layout(MIB, 16), 100);
}

#[test]
fn realloc_to_the_same_size_moves_the_block_and_wipes_the_old_one() {
    check_realloc(layout(4 * KIB, 8), 4 * KIB);
}

#[test]
fn realloc_keeps_the_alignment_of_an_over_aligned_block() {
    let alloc = ZeroOnFree::new(Recording::default());
    let old = layout(96, 4096);
    let ptr = filled(&alloc, old);

    // SAFETY: `ptr` was allocated by `alloc` with `old`; 300 rounded up to 4096 is small.
    let grown = unsafe { alloc.realloc(ptr, old, 300) };

    assert!(!grown.is_null());
    assert_eq!(
        grown as usize % 4096,
        0,
        "the new block keeps the alignment"
    );
    assert_eq!(
        lock(&alloc.inner.allocs).last(),
        Some(&layout(300, 4096)),
        "the inner allocator was asked for the old alignment"
    );
    // SAFETY: `grown` is live, and `realloc` copied the old block's 96 initialised bytes.
    assert!(unsafe { holds_pattern(grown, 96) });
    // SAFETY: `grown` is a live block of 300 bytes.
    unsafe { fill(grown, 300) };
    // SAFETY: `grown` is live with the old alignment and the new size.
    unsafe { alloc.dealloc(grown, layout(300, 4096)) };
}

#[test]
fn a_failed_realloc_returns_null_and_leaves_the_old_block_as_it_was() {
    let alloc = ZeroOnFree::new(Recording::default());
    let old = layout(128, 8);
    let ptr = filled(&alloc, old);
    alloc.inner.fail_next_alloc.store(true, Ordering::SeqCst);

    // SAFETY: `ptr` was allocated by `alloc` with `old`; 256 is non-zero and small.
    let moved = unsafe { alloc.realloc(ptr, old, 256) };

    assert!(moved.is_null(), "the failure reaches the caller");
    assert!(
        lock(&alloc.inner.freed).is_empty(),
        "the old block was not freed"
    );
    // SAFETY: the failed `realloc` left `ptr` allocated, with 128 initialised bytes.
    let unwiped = unsafe { holds_pattern(ptr, 128) };
    assert!(
        unwiped,
        "the old block is unwiped, as the caller still owns it"
    );
    // SAFETY: the failed `realloc` left `ptr` allocated with `old`.
    unsafe { alloc.dealloc(ptr, old) };
    assert_all_zero(&only_freed(&alloc)[0]);
}

#[test]
fn alloc_zeroed_passes_through() {
    let alloc = ZeroOnFree::new(Recording::default());
    let block = layout(256, 16);

    // SAFETY: the layout has a non-zero size.
    let ptr = unsafe { alloc.alloc_zeroed(block) };

    assert!(!ptr.is_null());
    assert_eq!(
        alloc.inner.zeroed_allocs.load(Ordering::SeqCst),
        1,
        "the inner `alloc_zeroed`"
    );
    assert!(
        lock(&alloc.inner.allocs).is_empty(),
        "not the inner `alloc`"
    );
    // SAFETY: `ptr` is a live block of 256 bytes, zeroed by the allocator.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, 256) };
    assert!(bytes.iter().all(|&b| b == 0));
    // SAFETY: `ptr` was allocated by `alloc` with `block`, and all its bytes are zero.
    unsafe { alloc.dealloc(ptr, block) };
}

#[test]
fn realloc_never_calls_the_inner_realloc() {
    let alloc = ZeroOnFree::new(Recording::default());
    let old = layout(32, 8);
    let ptr = filled(&alloc, old);

    // SAFETY: `ptr` was allocated by `alloc` with `old`.
    let grown = unsafe { alloc.realloc(ptr, old, 64) };
    assert!(!grown.is_null());
    // SAFETY: `grown` is a live block of 64 bytes.
    unsafe { fill(grown, 64) };
    // SAFETY: `grown` was allocated with the old alignment and 64 bytes; 16 is non-zero.
    let shrunk = unsafe { alloc.realloc(grown, layout(64, 8), 16) };

    assert_eq!(alloc.inner.reallocs.load(Ordering::SeqCst), 0);
    assert_eq!(lock(&alloc.inner.freed).len(), 2, "each old block freed");
    // SAFETY: `shrunk` is live with 16 bytes and the old alignment.
    unsafe { alloc.dealloc(shrunk, layout(16, 8)) };
}

#[test]
fn blocks_that_ask_for_huge_pages_are_wiped() {
    check_dealloc(layout(MIN_BLOCK_BYTES, 16));
    check_dealloc(layout(MIN_BLOCK_BYTES + HUGE_PAGE_BYTES + 1, 1));
    check_realloc(layout(MIB, 16), MIN_BLOCK_BYTES + 5);
    check_realloc(layout(MIN_BLOCK_BYTES + 5, 16), 100);
}

#[test]
fn small_blocks_ask_for_no_huge_page() {
    for len in [0, 1, HUGE_PAGE_BYTES, MIN_BLOCK_BYTES - 1] {
        assert_eq!(whole_pages(4 * HUGE_PAGE_BYTES, len), None, "{len}");
    }
}

#[test]
fn whole_pages_stay_inside_the_block() {
    let (page, least) = (HUGE_PAGE_BYTES, MIN_BLOCK_BYTES);
    assert_eq!(whole_pages(4 * page, least), Some((4 * page, least)));
    let from_the_next = Some((5 * page, least - page));
    assert_eq!(whole_pages(4 * page + 16, least), from_the_next);
    assert_eq!(whole_pages(5 * page - 1, least), from_the_next);
    assert_eq!(
        whole_pages(4 * page + 16, least + page - 16),
        Some((5 * page, least))
    );
}

#[test]
fn a_range_past_the_last_address_asks_nothing() {
    assert_eq!(whole_pages(usize::MAX - 5, MIN_BLOCK_BYTES), None);
    assert_eq!(whole_pages(HUGE_PAGE_BYTES, usize::MAX), None);
}

const THREADS: usize = 4;
const ROUNDS: usize = 64;

fn churn(alloc: &ZeroOnFree<Recording>, thread: usize) {
    for round in 0..ROUNDS {
        let size = 16 + (thread * ROUNDS + round) % 2000;
        let first = layout(size, 8);
        let ptr = filled(alloc, first);
        // SAFETY: `ptr` was allocated by `alloc` with `first`; `2 * size` is small.
        let grown = unsafe { alloc.realloc(ptr, first, 2 * size) };
        assert!(!grown.is_null());
        // SAFETY: `grown` is live, and `realloc` copied the old block's `size` initialised bytes.
        assert!(unsafe { holds_pattern(grown, size) });
        // SAFETY: `grown` is a live block of `2 * size` bytes.
        unsafe { fill(grown, 2 * size) };
        // SAFETY: `grown` is live with `2 * size` bytes and alignment 8, and `size / 2` is not
        // zero.
        let shrunk = unsafe { alloc.realloc(grown, layout(2 * size, 8), size / 2) };
        assert!(!shrunk.is_null());
        // SAFETY: `shrunk` is live with `size / 2` bytes, all copied from initialised ones.
        assert!(unsafe { holds_pattern(shrunk, size / 2) });
        // SAFETY: `shrunk` is live with `size / 2` bytes and alignment 8.
        unsafe { alloc.dealloc(shrunk, layout(size / 2, 8)) };
    }
}

#[test]
fn threads_sharing_one_allocator_have_every_freed_block_wiped() {
    let alloc = Arc::new(ZeroOnFree::new(Recording::default()));
    let (done, finished) = channel();
    let threads: Vec<_> = (0..THREADS)
        .map(|thread| {
            let alloc = Arc::clone(&alloc);
            let done = done.clone();
            std::thread::spawn(move || {
                churn(&alloc, thread);
                let _ = done.send(());
            })
        })
        .collect();
    drop(done);
    for _ in 0..THREADS {
        // Only guards against a hang. A thread that panics drops its sender, and the join reports
        // the panic.
        match finished.recv_timeout(WAIT) {
            Ok(()) => {}
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => panic!("a thread did not finish within WAIT"),
        }
    }
    for thread in threads {
        thread.join().expect("no thread panicked");
    }

    let freed = lock(&alloc.inner.freed);
    assert_eq!(freed.len(), THREADS * ROUNDS * 3, "every block freed once");
    freed.iter().for_each(assert_all_zero);
    assert_eq!(alloc.inner.reallocs.load(Ordering::SeqCst), 0);
}
